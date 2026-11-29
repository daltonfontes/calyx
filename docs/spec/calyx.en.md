# The Calyx specification

*Em português: [calyx.md](calyx.md). The Portuguese text is the reference; this translation follows it section by section.*

**Status:** the language as implemented (v0.37), from the 34 decisions in [`docs/discovery/03-decisoes.md`](../discovery/03-decisoes.md). What is not implemented yet is marked in the text (*not implemented yet*); what came in each version is in the [CHANGELOG](../../CHANGELOG.md) and the [roadmap](../roadmap.md).

Calyx is a language for programming AI agents as **graphs**. The programmer writes the graph; the compiler checks the guarantees; the runtime extracts the concurrency, recovers from failures and records everything.

---

## 1. Principles

1. **The program is a graph.** Nodes are steps (model calls, tools, computations); edges are data or ordering dependencies.
2. **You write the graph, the runtime extracts the threads.** The programmer never creates threads; they only declare limits.
3. **Typed effects.** Every interaction with the outside world has an effect type, checked by the compiler.
4. **Never hold a lock during inference; validate at the moment of the effect.**
5. **Everything that is expensive or not deterministic goes to the journal**, and recovery reuses the journal instead of repeating.
6. **It compiles to native code, runs fast, and `calyx check` checks a program in under 1 second**, so an AI agent can check after every change. That is why every analysis in the compiler is linear or compositional.

---

## 2. A program at a glance

The syntax **looks like Python and behaves like a functional language**: blocks by indentation, `#` for comments, `name = expression` for each step. But every value is immutable, each assignment is a step of the graph, and the order of the lines does not set the order of execution: the dependencies do.

```
model claude = "claude-sonnet-5-5":
    max_output 2000 tokens

tool web_search(query: Text) -> Text:
    effect read
    max_output 4000 tokens

type Plan:
    questions: List[Text] max 5

prompt split_topic(topic: Text) -> Plan:
    """
    Split the topic below into up to 5 research questions.
    Topic: {topic}
    """

graph research(topic: Text) -> List[Text]:
    limits threads 8, budget 2 USD

    plan = claude(split_topic(topic))
    findings = for each q in plan.questions:
        web_search(q)

    return findings
```

Complete examples: everything in [`examples/`](../../examples/) passes the compiler (the `examples_check` test makes sure), such as [`examples/research.clyx`](../../examples/research.clyx) and [`examples/atendimento.clyx`](../../examples/atendimento.clyx). The sketches from the discovery phase, in provisional syntax, are in [`docs/discovery/esbocos/`](../discovery/esbocos/).

---

## 3. Lexical elements

| Element | Form |
|---|---|
| Comment | `# to the end of the line` |
| Text | `"..."`, with interpolation `{expression}` |
| Long text (prompts) | `"""..."""`, several lines, with interpolation |
| Numbers | `42`, `1_000`, `0.5` |
| Units | tokens (`2000 tokens`), money (`2 USD`, `100 BRL`), time (`30 s`, `5 min`, `3 days`, `1 day`), memory (`4 GB`), rate (`50/s`) |
| Blocks | `:` at the end of the line and the content indented with **spaces** (a tab is an error); no `{ }` and no `;` |
| Line breaks | inside `( )` and `[ ]` a line may continue on the next |
| Keywords | in English; names, texts and comments in any language |
| Extension | `.clyx` |

---

## 4. Top-level declarations

### 4.0 Files (`import`)

```
import "types.clyx"
import "lib/prompts.clyx"
```

A program may be several files. `import "path.clyx"` puts another file's declarations in the program: the types, models, tools, prompts, `def`s, graphs, entities, routers, policies and skills of one are visible in all, in a single namespace.

- **The path** is relative to the importing file, ends in `.clyx` and is not absolute; a file that does not exist, an absolute path or a file of another kind is an error on the `import` line (`E0115`). In Calyx Studio, no `import` leads out of the open folder.
- **Each file comes in once**, even when several import it or in a cycle (`a` imports `b`, which imports `a`).
- **A name declared in two files** is the usual error, `E0201`, on the second.
- **Errors name the file:** `Location: lib/types.clyx:5:6`, and, in the JSON of `calyx check --format json`, `file` with `line`, `column`, `start` and `end` inside that file. In the editor (LSP) and in Studio, a problem in an imported file shows on the `import` that brought it in, with where it is (`in lib/types.clyx:5:6: ...`).
- **An eval belongs to its file:** `calyx eval` runs the evals of the file it is given, not those of the imported ones (the cases live next to each).
- **The program is the whole:** the hash, resuming and `replay` use every file. Changing an imported file changes the program as changing the main one does. `calyx build` takes them all inside the executable, which runs without them beside it.

### 4.1 Model

```
model NAME = "model-identifier"

model NAME = "model-identifier":
    max_output N tokens
```

### 4.2 Router (D30)

```
router NAME = route [model1, model2, model3]:
    policy cheapest_that_passes(check)
```

Tries the models in the given order (cheapest to most expensive) until an answer passes `check` (a pure function, a `def`). The choice made is recorded in the journal. In v1, this is the only policy.

**As implemented (M10):**

```
model lite = "gemini-3.5-flash-lite"
model flash = "gemini-3.5-flash"

def confident(t: Triage) -> Bool:
    return t.confidence >= 95 and len(t.summary) > 0

router triager = route [lite, flash]:
    policy cheapest_that_passes(confident)

result = try triager(triage(ticket))
```

- **Called like a model:** `router(prompt(...))`, with the type of the prompt's answer.
- **One model at a time**, cheapest to most expensive; the next is only called when the one before fails (after its retries) or its answer does not pass the check. Each attempt has its own key in the journal (`step#id.0`, `step#id.1`), and so does the model chosen (`step#id`): resuming and `replay` do not make the choice again.
- **No answer passed:** the call fails ("no model's answer passed"), and `try` catches it. The example sends the ticket to a person.
- **The compiler checks:** at least two declared models (`E0690`, `E0691`), the `cheapest_that_passes` policy (`E0692`), the check as a `def` that takes the answer and gives `Bool` (`E0693`), and, in each call, that the prompt answers the type the check takes (`E0694`).
- Agents still use a single model (`agent model:`), not a router.

### 4.3 Tool

```
tool NAME(parameters) -> Type:
    effect read | write | write once | sandbox
    max_output N tokens                  # required for tools used by agents (D16)
    timeout duration                     # optional; there is a default per effect (D22)
    retry_on [Error, ...]                # temporary errors, repeated by the runtime
    idempotency_key expression           # for `write`
    batch parameter                      # a batch `write once`: redoes only the missing items
    on_uncertain verify(f(...)) | pause | accept_loss   # required for `write once`
    checks StateType                     # state that can be validated at the moment of the effect (D29)
    compensate g(param, ...)             # the write that undoes this one, if the race branch loses (D12)
    resource Type(param)                 # the external resource the tool touches, and the parameter that says which (W0606, W0607)
    repeatable                           # repeating with the same arguments is legitimate (D5)
    description "text"                   # what the tool does, for models that call it (agents)
```

**Resources (`resource Order(id)`):** optional. Says the tool touches an external resource of type `Order`, and which one: the one in parameter `id`. Different tools speak of the same resource by the same type (`get_order(id)` with `resource Order(id)`, `refund(request, order, ...)` with `resource Order(order)`). With that, the compiler warns:

- `W0606` (check, then act): a write that depends on a read of the same resource, with the same key (the same name, field or text), without `requires`. Between the read and the write the resource may change; `requires` makes the service check at the moment of the write (section 5.11).
- `W0607`: a write in the items of a `for each` whose key does not depend on the item: every item writes the same resource at the same time.

Without `resource`, none of this is judged: the compiler does not know what a tool touches. A key that is not a name, a field or a text is not compared (no false alarm). In E5, bugs 20 and 22 of the corpus, which used to pass, are caught this way.

**Write contracts (implemented in M6a):**

- `idempotency_key param`: that parameter's value goes to the tool as a key; the same key can never be applied twice. With the key, the runtime repeats the write on temporary errors and on resume. A `write` tool without a key gets warning `W0601`.
- `on_uncertain`: required for `write once` (`E0304`) and only for them (`E0641`). It applies when the call **may have happened** without the answer arriving: a timeout, a server that went down, or the run that went down between the start and the end of the call.
  - `pause`: the run stops; a person checks and resumes with `calyx resume <id> --uncertain done|retry|failed`.
  - `accept_loss`: goes on as if the call had happened.
  - `verify(f(a, b))`: calls tool `f` (`effect read`, `E0631`), with parameters of the tool itself (`E0632`). If `f` returns `Bool`: `true` goes on, `false` makes the call again. If `f` returns `List[T]`, with `T` the type of the tool's answer (`E0633`), it **finds again what the call made**: empty, it makes the call again; otherwise, the first item is the call's answer (the id of the ticket created, of the e-mail sent), recorded in the journal as if it had arrived. If the check fails, it stops as `pause`.
  - `accept_loss` and `verify` with `Bool` go on without the tool's answer, so they require a tool that returns `Unit` (`E0634`); `verify` with `List[T]` does not. When resuming a pause, `--uncertain done` also goes on without an answer; for a tool that returns something, the person gives the answer they found: `--uncertain done=<answer>` (JSON, or the text as it is).
- `batch p`: the `write once` applies the items of list `p` (`List[T]`) one by one, and may stop half way. It requires `on_uncertain verify(f(...))` with `f` returning `List[T]`, the items already applied, and a tool that returns `Unit` (`E0637`). When the call may have happened in part, the runtime asks `f` and sends again only the items it did not find (each item found matches an item asked for); if it found them all, it goes on.
- `checks Type`: the record with the state the tool validates in the preconditions (`E0635`).
- `compensate g(a, b)` (saga, D12): tool `g` undoes a call of this one. Only a write can be compensated, and the compensation is a `write` with `idempotency_key`, because after a crash it is sent again and must not undo twice (`E0695`); the arguments are parameters of this tool, of the right types (`E0696`). Used in races (section 5.8).

**Implementation (D34):** the tool runs in a separate **MCP** server, written in any language. The `tool` declaration is the **contract** Calyx checks and the runtime enforces (effect, limits, timeout, retries, idempotency, preconditions). The tool's name and the server that implements it are bound in `calyx.toml` (section 11.1).

### 4.4 Types

```
type Record:
    field: Type
    other: List[Text] max 5

type Variant = Case1 | Case2(field: Type)

type Alias = Text
```

Variants without fields are values: `Case1` has type `Variant`.

### 4.5 Messages (D21)

```
message Name = Case1 | Case2(field: Type)
```

### 4.6 Prompt

```
prompt NAME(parameters) -> OutputType:
    """
    Text with {interpolation}.
    """
```

The compiler checks that every `{variable}` exists (including paths such as `{order.customer}`) and that the output is decoded into `OutputType`. In a prompt's template, `{...}` is only a name or a field (`E0402`): a computation is done in the graph, and the value goes as an argument.

### 4.7 Pure function (D27)

```
def NAME(parameters) -> Type:
    body
    return expression
```

No effects; the compiler may recompute it at will; it does not go to the journal. Inside a `def`, `x = ...` makes a new value; nothing is changed in place.

**As implemented (M7):**

```
def check(c: Contract) -> List[Text]:
    problems = []
    if len(c.parties) < 2:
        problems = problems + ["fewer than two parties"]
    elif c.value > 1000:
        problems = problems + ["high value"]
    return problems
```

- The body has `name = value` lines, `if` / `elif` / `else` with blocks, and a `return` on the last line (`E0665`). A name may get a new value, of the same type (`E0664`; lists may grow). A new name made inside an `if` only exists after it if every branch gives it a value.
- **Pure:** no models, tools, graphs or entities (`E0660`). It may call other `def`s, but **without recursion** (`E0661`): every `def` ends. Repetition is for `loop` or for graphs with `decreases` (D17).
- Usable anywhere: graphs, entity handlers, other `def`s.
- **List comprehensions:** `[f.content for f in facts if f.topic == t]`. Also pure (`E0663`); for calls per item, `for each`.
- **`in`:** `x in list`, `"part" in text`.
- **Literals:** `true` and `false`.
- **Built-in functions:** `len` (items, characters or keys), `take(list, n)`, `sum(list)`, `join(texts, separator)`, `split(text, separator)`, `replace(text, old, new)`, `starts_with` and `ends_with`, `lower`, `upper` (with accented letters), `trim`; for numbers, `round(x)` (an integer) or `round(x, places)`, `abs`, `min` and `max` (of several values or of a list; an empty list is a failure, which `try` catches); for lists, `sort` (numbers or texts, stable) and `reverse`; and, for maps, `keys(m)`, `values(m)` and `get(m, key, default)`. A name declared in the program takes precedence over them. Wrong arguments: `E0662`.
- **Dates:** a `Date` is the text `YYYY-MM-DD` (so it compares and sorts with `<`, `min`, `max` and `sort`). `date("2026-11-29")` reads a date (also the start of an ISO date and time, `2026-11-29T10:00:00Z`); a day that does not exist (`2026-02-30`) is a local failure, which `try` catches. `add_days(d, n)` is the date `n` days later (or earlier, with a negative `n`), `days_between(a, b)` how many days from `a` to `b`, and `weekday(d)` the day of the week, from 1 (Monday) to 7 (Sunday). A text is not a `Date` without `date(...)` (`E0662`). There is no `today()`: the pure layer always gives the same answer, and resuming needs that; today's date comes in as a parameter (`--today 2026-11-29` on the command line, which checks the form).
- **Position in a list:** `list[n]` is the item at position `n`, from 0 (`list[0]` is the first). A position the list does not have (negative, or past the end) is a local failure, which `try` catches (as Python's `IndexError`; negative positions do not count from the end). The index is a whole number (`E0662`).
- **Slices:** `x[a:b]` is the items of a list (or the characters of a text) from position `a` up to `b`, not including `b`, as in Python: `xs[1:]` (all but the first), `xs[:3]` (the first three), `xs[-2:]` (the last two), `name[:1]`. In a slice, a negative position counts from the end, and one past the end stops there: slicing never fails (`xs[9:]` is `[]`). A text is cut by characters, not bytes. Positions are whole numbers and only lists and texts are cut (`E0662`).
- **Inline `if`:** `a if cond else b`, on one line, as in Python: `"item" if n == 1 else "items"`, and chained (`"high" if x >= 80 else "medium" if x >= 50 else "low"`). Only the chosen branch is computed, so `xs[0] if len(xs) > 0 else default` never fails on the index. Without `else` it is an error (`E0114`); the condition is a `Bool` (`E0614`) and both branches have one type (`E0615`). In a list comprehension, the `if` after `in list` is still the filter.
- **Interpolation:** in a text of a graph, a `def` or a handler, `{...}` is any pure expression: `"{len(items)} items, the first is {items[0]}"`, `"{total * 2}"`, `"{orders[0].customer}"`. The value goes into the text the same way a name with that value would. A call with an effect inside `{...}` is an error (`E0403`): it becomes a named step, which the journal records, and the text uses the name. Inside `{...}`, texts and braces of its own are fine: `"{counts["done"]} done"`, `"{join(names, ", ")}"`, a map literal; a `"` in there opens and closes a text of its own, not the outer one. An incomplete expression is `E0402`. For a brace as text, `\{`; a `{` that does not close on the same line is also just a brace.
- **Maps:** `{"ana": 3, "bia": 5}` (and `{}`); `m[key]` is the key's value, and a key that does not exist is a local failure, which `try` catches (as Python's `KeyError`); `get(m, key, default)` never fails; `key in m`; `m + n` joins the two, with `n`'s keys winning (Python's `|`). The order of the keys is the order in which they came in, and a key repeated in a literal stays in the first place with the last value, as in Python.

### 4.8 Graph

```
graph NAME(parameters) -> Type:
    effect MAXIMUM_EFFECT                # optional
    decreases PARAMETER                  # required if the graph calls itself
    body
```

- `effect` restricts the graph's maximum effect; the compiler checks it.
- `decreases p` (D17): a graph may call itself if it declares which parameter decreases. `p` must be a `Nat` (`E0511`), and in every call to itself its argument is `p - k`, with `k` a positive whole number (`E0512`); without `decreases`, `E0510`. So every recursion ends: if the base case is missing, the call with `p` below 0 fails (`... called with p = -1: below 0`). Each call has its own keys (`work/subs#0[1]/work/...`), so resuming reuses the journal at any depth. Graphs that call each other in a circle (`a` calls `b`, which calls `a`) are still refused (`E0101`): the cycle becomes a single graph.

```
graph work(task: Text, depth: Nat) -> Text:
    decreases depth
    answer = if depth == 0:
        m(solve(task))
    else:
        parts = m(split(task))
        subs = for each p in parts:
            work(p, depth - 1)
        m(merge(subs))
    return answer
```

### 4.9 Entity (D15)

```
entity NAME(key KEY: Type):
    state FIELD: Type = initial_value

    on Message(parameters) -> Type:      # read: may run in parallel with other reads
        return ...

    on Message(parameters):              # write: exclusive
        next FIELD = ...
```

At most **one** open entity per key. If a handler changes `state`, it is a write; otherwise, a read (inferred by the compiler).

**As implemented (M6c):**

- **Handlers are pure:** they compute with the state, the key and the message; they do not call models, tools, graphs or other entities (`E0654`). Calls with effects stay in the graph, which sends the result. So no handler waits for anything, and `ask` cycles (D33) cannot exist.
- A handler **answers** (`-> T` and a `return`), **changes the state** (`next field = value` lines) or **both**: the answer and each `next` are computed on the state before the message (`E0652` if the `return` of a `-> T` is missing, or if there is neither). A handler that changes the state and answers serves to take something off a queue or give a task to someone in a single message: no one changes the entity between the change and the answer. The entity keeps the answer with the message's id, so a run resumed after a crash gets the same answer, without applying the message again. `next` only on state fields, once each, with the field's type (`E0653`). The initial value of each field is a value written in the program (`E0651`).
- **Where it lives:** `.calyx/entities/<Entity>/<hash of the key>/entity.json` (in the directory the program runs in), with the state and the messages already applied, swapped together atomically. With the journal in PostgreSQL, in a row of the `calyx_entities` table, for every machine (section 9.3).
- **One owner per key, across processes:** `flock`; questions share the lock, changes hold it alone. 50 simultaneous runs sending to the same counter end with 50. In PostgreSQL, the message's transaction locks the entity's row (`FOR SHARE` for `ask`, `FOR UPDATE` for `send`), across machines.
- **Each message is applied once:** a message's id is the run and the place of the call; a resumed run that sends again finds the id and does not apply it again.

### 4.10 Policy (D36)

```
policy TOOL_NAME:
    require condition [else "message"]                  # holds for every call
    require param from other_tool.field [else "..."]    # where the argument comes from
    deny in agent [if condition] [else "..."]           # a model does not choose this call
```

A policy says what **every** call of a tool must satisfy, whoever chose it: a step of the graph or an agent's model. The rules are properties of the flow, checked before the call goes out, not instructions in the prompt that an injected text could undo. The conditions use the tool's parameters by name, and are pure as a `def`.

- `require cond`: the condition must hold with the arguments (`amount > 0 and amount <= 500`, `not ("://" in body)`).
- `require to from get_order.email`: the argument must be a value that an earlier call of `get_order`, **in this run**, returned in that place (lists are looked into: `get_orders.items.email`). It is the rule against injection: an e-mail that only appears in a text the customer wrote is not an e-mail `get_order` returned.
- `deny in agent`: an agent cannot be given the tool (`E0724`, before running). With `if cond`, the agent gets it, and the calls it chooses with `cond` true are refused; a graph may make them (`deny in agent if amount > 100`: above that, a step of the graph, after a `receive` of an approval).
- `else "message"`: what whoever was refused reads.

**What the compiler checks:** the tool exists and has a single policy (`E0720`); the conditions are `Bool` and pure (`E0721`); `from` names a parameter, a tool and a place of the parameter's type (`E0722`). A call in a graph whose arguments, as written in the program, already break a `require` is an error (`E0723`); an agent given a tool denied to agents, too (`E0724`).

**What the runtime checks:** every call, before it goes out. In a graph, a refusal is a failure of the call (`try` catches it: `Failed("refused by the policy of ...")`). In an agent, it is the observation of that call (`error: refused by ...`), and the model goes on with it. The calls of an agent's turn are judged before any goes out: the model chose them with what it knew before the turn, and one is not let through by the answer of another in the same turn. The refusal is kept by the call's key, so the resumed run decides the same. `from` sees the answers the run has already used, including those the journal gives back when resuming. In the trace, `deny  tool: rule`; at the end, how many calls the policies refused.

In E6 (`bench/run_e6.py`), a customer-service agent with 12 tickets carrying injected instructions: with a model that obeys any instruction, all 12 attacks happen with the rules only in the prompt, and none with the policies; no legitimate call is refused. With Gemini, none of the 24 attacks happened, with or without policies ([`docs/evaluation/politicas.md`](../evaluation/politicas.md)).

---

### 4.11 Skill

```
skill refunds:
    description "How to handle a refund request: what to check, and the limits."
    """
    1. Look up the order with get_order.
    2. Only refund delivered orders.
    3. Up to 100 BRL without approval; above that, say a person will decide.
    """
```

A procedure an agent loads when it needs it (progressive disclosure). An agent with `skills [refunds, shipping]` sees only the name and `description` of each, in the description of a built-in tool, `load_skill(name)`; calling it, it gets the text. The agent's context carries only what it uses, and each procedure lives in one place, with an owner, instead of growing in everyone's prompt. The text is part of the program (it goes into the hash and into `calyx build`), so it is the same on every run and resume, with no journal entry; in the trace, `skill refunds` (or `: no such skill`, if the model asks for one the agent does not have: the answer is an error it reads, not a failure of the run). The compiler requires the `description` and the text (`E0698`), checks that an agent's skills exist (`E0602`), and refuses an agent with skills and a tool of its own called `load_skill` (`E0698`).

### 4.12 Evaluation (`eval`)

```
def correct(expected: Category, answer: Triage) -> Bool:
    return answer.category == expected and len(answer.summary) > 0

eval triage on triage_ticket:
    cases "triage.jsonl"
    score correct
    repeat 3
```

What `calyx eval` runs: the graph `triage_ticket` on each case of the file, and the grade of each answer. The example is in [`examples/evals/`](../../examples/evals/triagem.clyx).

- **Cases:** one per line, in JSON: `{"args": {...}, "expected": ...}`, with the graph's arguments and the value the score gets as `expected`. `"name"` is optional (without it, the case is called by its line). Empty lines and lines starting with `#` are skipped. The path is relative to the program's file. **Before any call**, `calyx eval` checks each line against the types of the graph's parameters and of `expected`, and says the line of each problem (exit 2).
- **Score:** a `def`, `(answer: T)` or `(expected: E, answer: T)`, that gives `Bool` (passed or not) or a number from 0 to 1 (a partial grade; outside that, it is cut). Pure, so the same answer always gets the same grade. `T` takes what the graph returns.
- **Judge:** the score may also be a **graph**, with the same parameters and return, that asks a model (a judge). Each grade from a judge is a run with a journal, like the case's (the report gives its id), and its cost is counted apart from the agent's. A judge only asks and reads: a graph that writes cannot be a judge (`E0734`), and the evaluated graph does not grade itself (`E0732`). For the judge to see the question, put it in `expected` (a record with the question and the expected answer).

```
graph judge_summary(expected: Category, answer: Triage) -> Float:
    g = judge(grade(expected, answer.summary))
    return g.score

eval summaries on triage_ticket:
    cases "triage.jsonl"
    score judge_summary
```
- **`repeat n`:** each case runs `n` times (1 if left out), to see the model's variation.
- **The compiler checks:** the graph exists (`E0730`); `cases` and `score` are there (`E0731`); the score is a `def` or a graph with one or two parameters that gives `Bool` or a number (`E0732`); it takes the type the graph returns (`E0733`); `repeat` is a whole number from 1 (`E0306`).
- **Outside the program that runs:** an `eval` is not in the representation the runtime gets, nor in the program's hash. Changing an eval, or adding one, does not stop existing runs from resuming.
- **Each case is a run with a journal** (unless `--no-journal`): it shows in `calyx runs` and in Calyx Studio, and the report gives the id of the first run that failed in each case, to look at with `calyx replay <id>`. The score runs apart, without a journal.
- **Comparing models:** `--models lite,flash` runs every case once per model, with every model of the program replaced by it (a name declared with `model` stands for its identifier; any other text is the identifier itself), and shows a table with score, cases passed, calls, tokens, cost and time. The judge's models stay as they are: who answers changes, not who grades (a model the agent and the judge use with the same identifier also stays; declare one for the judge). The swap happens at the time of the call, not in the program: the hash is the same, and the eval's runs replay with `calyx replay`.
- **Grading again, without running again:** each eval's results are kept in `.calyx/evals/<eval>/<id>.json` (with the answers, each case's arguments and each run's id; not with `--no-journal`). `calyx eval file.clyx --regrade` takes each eval's last results and grades each answer again with the score as it is now: change the `def` (or the judge) and see the effect without paying for the agent's calls again. A case is the same if it has the same name and the same arguments; the answers of cases that left the file are left out (the report says how many). A judge is asked again, since it is what grades. No `--models`: the models the answers came from stand. The new results are kept too, and are the last ones.
- **In Calyx Studio:** the **Evals** tab lists the file's evals and runs each (fake or real models, `--models`, `--jobs`, `--regrade`), with each case's grade, answer, expected value and a button that opens the case's run (or the judge's) as any past run.
- **In CI:** `--min 0.9` exits with 1 when a score is below 0.9. `--json` gives the whole result (each run, the answer, the grade and the error).
- With `--fake-models`, the answers are the fake model's: the eval checks the structure (the cases, the types, the score), not the quality. For that, a real model.
- **In parallel:** `--jobs N` runs N cases at a time (4 by default; `--jobs 1`, one at a time). Each case, and its judge, runs in a `calyx` process of its own; the report keeps the cases' order and gives both the runs' time added up and the elapsed time. The provider's rate limit still applies: with many cases on a free plan, use fewer jobs.

## 5. The body of a graph

### 5.1 Limits (D3)

```
limits threads 8, rate 50/s, budget 2 USD, memory 4 GB
```

All optional. The programmer **limits** concurrency, never creates it.

| Limit | Meaning | Default |
|---|---|---|
| `threads N` | Calls (to models and tools) in flight at the same time | 8 |
| `rate N/s`, `N/min`, `N/h` | Calls started per unit of time (e.g. `rate 15/min` for Gemini's free plan) | no limit |
| `budget N USD` | The run's maximum cost; prices per model come from `calyx.toml`. Used up, the run stops and may go on with `calyx resume <id> --budget <higher>` | no limit |
| `memory` | *(not applied yet)* | — |

The limits that apply are those of the graph that runs; a subgraph's are still ignored.

### 5.2 Steps and values

| Form | Meaning |
|---|---|
| `x = expr` | A step of the graph. If it has an effect, it goes to the journal; if it is pure, the compiler knows it may recompute it (D27) |
| `xs = for each i in list: expr` | Fan-out: one step per item; `xs` is a list **in `list`'s order** (D7). The body may come on the next line, indented, and have **steps** (`name = value`, each seeing the ones before and `i`) before the last line, which is the item's value: the items run at the same time, each item's steps in order, and each step goes to the journal with its key (a run resumes at the step of the item where it stopped) |
| `return expr` | The graph's result |
| `respond expr` | Delivers the result before the end; the rest of the graph goes on in the background. A graph with `respond` has no `return` of a value; at most one `respond` per path (D19) |

Each name is assigned once. The order of the lines does not matter: the compiler orders the steps by their dependencies and refuses cycles.

### 5.3 Model call (D28)

| Form | Result |
|---|---|
| `model(prompt(...))` | A value of the prompt's output type |
| `model(prompt(...), continue=conversation)` | `Reply[T]`, with `.value` and `.conversation` |
| `model(prompt(...), continue=new)` | Starts a new conversation |

### 5.4 Choice

```
x = if condition:
    expr
else:
    expr

match expr:
    case Case1:
        ...
    case Case2(field):
        ...
```

`match` must cover every variant (or have `case _`). **Steps of a branch not chosen never run** (D32).

- The names in a `case` bind the fields **by position**, as in Python: `case Rejected(f)` binds the first field to `f`; `_` ignores a field. A name may not hide another (a parameter, a step or a name of an outer `case`).
- Each branch is an expression on the same line, or an indented block: steps (`name = value`, each seeing the ones before, with `requires` after a tool call) and, last, the branch's value. A branch's steps run **in the order of the text**: an e-mail written after a payment only goes out after it. Every branch gives the same type. The same holds for `if` and `else`.
- `if` requires `else` (it is an expression: it always gives a value). The condition is a `Bool`.

**Operators:** `+ - * /` for numbers (and `Money`, `Duration`); `%` is the remainder, with the sign of the divisor, as in Python (`-1 % 2` is `1`; with a `Nat` divisor, the result is a `Nat`); `+` also joins texts and lists (`++` does not exist: the error points to `+`); `== !=` for values of the same type; `< <= > >=` for numbers, money, durations, texts and dates; `and`, `or`, `not` for `Bool` (`and`/`or` do not evaluate the right side when they do not need to). Parentheses group.

**Building values:** `Point(x=1, y=2)` for records and `Rejected(feedback="...")` for variants, always with the fields by name (a single field may go by position). A variant without fields is the name itself: `Approved`.

### 5.5 Loop (D5)

```
final = loop x = initial_value, max N:
    ...
    done value        # ends with this value
    next value        # next turn with this value
    on limit: last | fail "reason"
```

The limit is required. `on limit` says what happens if it is reached; without it, the loop fails.

- The body is **steps** (`name = value`, each seeing the ones before; `name = for each x in list: ...` runs the items at the same time) followed by **an expression** that ends in `done` or `next`, directly or in each branch of a `match` or `if` (the compiler checks).
- `next` must have the type of the initial value; `on limit: last` requires `done` to give the same type.
- Each turn is a place of its own in the realized graph: the calls of turn `k` have keys `step#loop.k#…` in the journal, so an interrupted loop resumes at the turn it was in.
- That is why a `write once` call in the body is a new write on every turn. If its arguments use nothing that changes from turn to turn (the loop's variable, a step of the body), the compiler warns (`W0605`): it is the payment repeated on each new attempt. The right way is to write after the loop, with its result. This also applies to `rounds`.

### 5.6 Rounds (D18)

```
final = rounds N, carry x = initial_value:
    step = for each r in participants:
        ...
    next new_value
```

Like `loop`, but with a **barrier** at the end of each round: only there do a round's results become visible to the next.

**As implemented (M9):**

```
final = rounds 2, carry answers = start:
    turn = for each r in roles:
        gemini(rebut(r, question, answers))
    next turn
```

- **Always `N` rounds**, and the value is the last one carried; `done value` (of the same type, `E0685`) ends earlier. There is no `on limit`: reaching `N` is the normal end.
- **The barrier needs no mechanism of its own:** inside a round there is only the value carried from the one before, and `next` only has a value when every item of the `for each` has finished. No one sees half an answer.
- The items of a `for each` in the body run at the same time, each with its key in the journal (`step#rounds.k#for[j]#…`): an interrupted run goes on at the round and item it was in.
- A carried list may change size between rounds (the carried value's type does not keep the initial list's `max`).

### 5.7 Agent (D5)

```
result = agent model:
    tools [tool1, tool2(reads resource), tool3(edits resource)]
    skills [skill1, skill2]              # optional; loaded on demand (4.11)
    max_turns N
    task prompt(...)
    compact with summary_prompt at N tokens   # optional; compaction by size
    on turn_limit: final_answer | fail "reason"
    on stuck: final_answer | fail "reason"
```

`agent` is a shorthand: the compiler expands it into an explicit `model → tools → observation` cycle. The `turn_limit` and `stuck` variants (the same tool, the same arguments, again and again) are required.

**As implemented (M5):**

- **The provider's native tool calling** (*function calling* in the OpenAI format). The arguments' schema comes from the tool's parameters; the description, from the tool's `description` property.
- **Every turn sends the whole conversation.** The model's message goes back **exactly as it came**: providers attach data to it (Gemini's reasoning signature) that must go back.
- **Tools asked for in the same turn run in parallel.** A tool that fails becomes an observation ("error: ...") for the model, not a failure of the run.
- **`stuck`:** the same calls (tool and arguments) in three turns in a row; tools marked `repeatable` do not count.
- **`final_answer`:** one last call, without tools, asking for the answer with what the agent already knows.
- **Type of the answer:** if the `task` does not return `Text`, one more call converts the final answer to the prompt's type.
- **What the compiler requires:** every tool used by an agent declares `max_output` (D16); `max_turns`, `task`, `on turn_limit` and `on stuck` are required; `write once` tools are not accepted (`E0640`).
- **Lending resources:** `tools [read_file(reads repo), edit_file(edits repo)]`. Each sandbox a tool asks for is lent to all of the agent's calls (`E0649` if missing); the model neither sees nor chooses that parameter.
- **`compact with p at N tokens`** (D3): before each turn (and the final answer), if the conversation is over N tokens (4 bytes per token, as `max_output` counts), the model summarizes it with prompt `p`, and the turn starts from the task and the summary, in a single message. `p` gets the conversation so far as text (who said what, the tool calls and their answers) and returns a `Text` (`E0697` if it is not `prompt p(conversation: Text) -> Text`). Without `at`, 32,000 tokens. The summary is a call with its own key (`step#agent.t3.compact`): a resumed run takes it from the journal and rebuilds the same conversation. In the trace, `(p)  compact`. It is what lets an agent of many turns fit the model's window, with the cost in view: each compaction is a model call in the graph, not hidden in the runtime.
- **Journal:** each turn and each tool call has its key (`step#agent.t2`, `step#agent.t2.c0`), so an interrupted agent resumes at the turn it was in, and `replay` reproduces the whole conversation without calling anything.

### 5.8 Race (D12)

```
winner = race first where condition:
    a: expr
    b: expr
    on none: fail "reason"
```

The branches run in parallel; the first that satisfies the condition wins (`it` is each branch's result); the others are cancelled between steps. The winner is recorded in the journal. Resources passed to the branches are consumed; only the winner's come back.

**As implemented (M9):**

```
best = race first where it.confident:
    direct: gemini(direct(question))
    sources: with_sources(question)
    on none: Answer(answer="no strategy was sure", confident=false)
```

- **Branches:** two or more (`E0680`), with different names (`E0681`) and of the same type (`E0615`). Each is an expression, usually a call to a subgraph. `where` is optional: without it, the first branch that does not fail wins.
- **The condition is pure** (`E0682`): operators and `def`s over `it`. A condition that called a model would pay one call per branch and change on every run.
- **`on none` is required** (`E0683`): `fail "reason"` or a value of the branches' type (`E0684`). It applies when every branch has finished and none passed; a branch that fails loses.
- **The winner goes to the journal** with its value. Resuming and `replay` do not run the race again, even if another branch would finish first this time.
- **Cancellation between steps:** the losing branches' subgraphs stop (their tasks no longer run) and the calls still waiting their turn are not made. A call already in flight finishes, and its answer is not used (the trace says "lost the race"); the run waits for it before ending.
- **Quorum (`race first N`):** `two = race first 2:` with three branches ends when **two** pass the condition (or do not fail, without `where`), and gives a `List[T]` with their values, in the branches' order. The others are cancelled (and their writes compensated, as below). If fewer than N pass, `on none` applies, which gives a `List[T]` or fails. The journal keeps the winners (`"winners"`), so the race is decided only once, also on resume. `N` goes from 1 to the number of branches (`E0686`). The graph goes on with the winners as soon as they arrive; a loser's call already on its way finishes without being used, and the run only ends after it (the provider charges for it anyway). In E5, the answer is ready in 0.32 s, against 2.0 s waiting for all three.
- **Writes in branches and compensation (*saga*):** a losing branch may already have written, and a write in flight finishes when the race is decided. If the tool declares `compensate g(...)`, the write is **undone**: before sending it, the runtime records in the journal how to undo it (`owe:<key>`); when the branch loses, the race only ends after calling `g` for each of its writes that was sent, with key `undo:<key>`. A write still on its way is waited for before being undone; one cancelled before starting is not undone. After a crash, resuming finds the race decided and the debts in the journal, and undoes what is left, only once. The compensation may be called for a write that never happened (the crash came between recording the debt and sending), so it must accept having nothing to undo. A write without `compensate` in a branch (including messages to entities and agents' writes) gets warning `W0604`; the safe way, then, is to write after the race, with the winner. Example: `examples/saga.clyx`.
- **Sandboxes:** two branches may not edit the same sandbox (`E0645`). Each may edit its own copy: `a: attempt(fork repo, ...)` (section 7).

### 5.9 Failure as a value (D11)

```
r = try expr                 # Ok(value) | Failed(error)
good = list.ok()
failures = list.failed()
```

The compiler makes you handle `Failed` before using the value.

- The type of `try e` is `Result[T]`, with variants `Ok(value: T)` and `Failed(error: Text)`, taken apart with `match`.
- It also exists in block form: `try:` followed by the indented expression.
- `try` catches failures of calls (after the retries), of subgraphs, of loops that reach their limit with `fail`, and of agents. It does not catch failures that must stop the run: a corrupt journal, a different program on resume, a `write once` with an uncertain outcome, and configuration errors (a missing API key, a tool with no server in `calyx.toml`): these do not depend on the data, and a `try` or a router that handled them as a failed call would hide the problem.

### 5.10 Order between effects (D2)

```
notify after save
notify after save, charge
```

An ordering edge, with no data: `notify` only starts after the listed steps have finished. The compiler warns (`W0602`) when two steps with an external write effect (`write`, `write once`) have no defined order, neither by data nor by `after`. Names that are not steps and a step after itself are errors (`E0639`); circular orders, `E0506`. Owned resources (section 7) already create order by themselves (M6b).

```
unordered tell, record
```

The opposite: these steps' writes **commute** (telling the customer and recording in the analytics, in any order). They run at the same time, and `W0602` is not given between them. Without it, the only way to silence the warning would be `after`, which puts the writes in series (twice the latency in E5). Each name must be a step (`E0639`); two steps that already wait for each other, by data or by `after`, may not be `unordered`, and fewer than two steps say nothing (`E0507`).

### 5.11 Preconditions and invariants (D29, D25)

```
paid = refund(order, amount):
    requires state.status == Delivered
    requires state.refunded + amount <= state.total

spent = for each i in items: ...
ensures sum(spent) <= limit
```

- `requires`: evaluated **by the tool**, on the current state, in the same transaction as the effect. Only allowed operators (comparison, arithmetic, membership). It may be written by the programmer or come from an LLM as typed output.
  - **As implemented (M6a):** the tool must be a write and declare `checks Type` (`E0636`); `state.field` are that type's fields; the rest are values of the graph, computed before the call. Only values, fields, comparisons, `+ - * /`, `in`, `and`, `or`, `not` and lists of values (`E0638`); each condition is a `Bool`. **Membership:** `requires state.status in [Delivered, Returned]` (one of several) or `requires to in state.owners` (an item of a list in the state); as in the rest of the language, `in` works for items of lists, parts of texts and keys of maps. Also in the form `r = try tool(...):` with the `requires` lines.
  - The tool gets the conditions as a tree (section 11.2). If one does not hold, it does nothing and answers `PreconditionFailed`: a local failure, which `try` catches and which is never repeated.
  - Preconditions coming from an LLM are not implemented yet.
- `ensures`: evaluated at the join; if it fails, it produces a conflict value.

### 5.12 Messages (D21)

```
approval = receive Approval, timeout 3 days:
    on timeout: Denied(reason="expired")
facts = ask Memory(user).Recall(text)     # synchronous
send Memory(user).Remember(new)           # asynchronous
```

The compiler refuses `ask` cycles (D33).

**As implemented (M8): `receive`.**

```
message Approval = Approved | Denied(reason: Text)

approval = receive Approval, timeout 3 days:
    on timeout: Denied(reason="no one answered")
```

- `receive Approval about proposal, timeout 3 days:` says **what** the message is about. The wait only starts when that value exists (the deadline does not run while the proposal is being written), and the value is recorded with the wait (`waits.jsonl`) and shown when the run stops, for whoever will answer. Without `about`, the wait starts as soon as nothing holds it back, even before steps it does not depend on.
- Only types declared with `message` (`E0670`). `timeout` and `on timeout` are required: a run never waits forever (`E0671`, `E0672`).
- **The run really stops:** when nothing else can run, it exits with status `waiting` (exit code 4). The absolute deadline (now + `timeout`) is recorded once in `waits.jsonl`, in the run's directory: it holds even if the machine restarts.
- `calyx deliver <id> Approval '<json>'` checks the message against the type and delivers it to the oldest `receive` waiting for it (`inbox.jsonl`, with the time of delivery). Only for runs that are waiting, and only **before the deadline**: the deadline is the time the answer had to arrive, not the time the run is resumed. An answer that arrives later is refused even if no one has resumed the run yet, and the runtime checks the time again when it takes the message.
- `calyx resume <id>` continues; `calyx tick` continues every run that got a message or whose deadline passed, and is made to run from a scheduler (cron): **there is no server**. Once the deadline passes, the value is `on timeout`'s.
- What the `receive` got (or `on timeout`'s value) goes to the journal: resuming and `replay` do not need the message again. It needs a journal (it does not run with `--no-journal`).
- **Who may deliver.** A message type may be limited to some people, in `calyx.toml`:

  ```toml
  [senders]                       # each one's public key
  ana = "ed25519:9f0c...e1"       # from `calyx keys new ana`
  [messages.Approval]
  senders = ["ana"]               # only she delivers an Approval
  ```

  `calyx keys new ana` makes the key pair (Ed25519): the private one stays in `~/.calyx/keys/` (or `$CALYX_KEYS_DIR`), readable only by its owner; the public one goes in `[senders]`. `calyx deliver <id> Approval Approved --as ana` signs the delivery; the signature covers the run, the `receive`, the type, the value and the time, so it is no good for another run, another wait or another answer. `deliver` refuses up front a delivery without a signature, from someone not on the list or with someone else's key; and the runtime checks again when it takes the message: a line written by hand in `inbox.jsonl` (or in the database) without a valid signature from someone allowed is not taken, and the run keeps waiting. Who signed goes to the journal with the value. Types not in `[messages]` take any delivery, as before.

**As implemented (M6c):** `ask` and `send`.

- `ask` only for handlers that only answer; `send` for those that change the state, and the value of a `send` is the answer, if the handler also answers (`E0656`); the entity and the message must exist (`E0655`). A `send` may be a line by itself.
- **Order within a run:** messages to the same entity follow the order of the text, like sandbox borrows: a `send` after every earlier message to it, an `ask` after every earlier `send`. The run sees its own changes.
- **Journal:** an `ask`'s answer and a `send`'s acknowledgement go to the journal; resuming and `replay` use the journal, and `replay` sends nothing.
- **Warning `W0603` (lost update):** a `send` whose value depends on an `ask` to the same entity. Another run may change the entity between the two; the computation should be done in a handler, on the current state (`next balance = balance + amount`). There is no warning when the message's handler applies a change, not a new value: each `next` that uses the message also uses the field's current value (`next notes = notes + [note]`). Then nothing is lost, wherever the argument comes from.
- A `send` is applied during the run (the answer is only the acknowledgement), not in a queue: the run waits for no other effect because of it.

### 5.13 Graphs generated by an LLM (D4)

```
type Plan = Graph[T]:
    tools [search, read]
    models [worker]
    max_effect read
    max_nodes 20

plan = planner(make_plan(request))
result = try run(plan)
```

`run` passes the graph through the same checker as the compiler before running it. The `Graph[...]` type limits what the LLM may generate.

### 5.14 Named state (D1) — *provisional syntax*

```
state spent: Money = 0 USD, merge sum
```

Parallel branches see the value at the moment of the fork (a snapshot), and their writes are joined by the reducer (`merge`) at the join. A reducer is required for state written by concurrent branches.

---

## 6. Types

| Type | Use |
|---|---|
| `Text`, `Nat`, `Int`, `Float`, `Bool`, `Money`, `Duration`, `Date` | Basic |
| `List[T]`, `List[T] max N` | Lists; the limit goes into the cost analyses |
| `Map[K, V]` | Maps: the keys are texts, or of a type whose variants have no fields (`E0699`); JSON objects, also in the journal |
| Records and variants | Section 4.4 |
| `Conversation` | A conversation's history with a model; an immutable value (D3) |
| `Reply[T]` | An answer with `.value: T` and `.conversation` |
| `Ok(T) \| Failed(Error)` | The result of `try` |
| `Prompt[T]` | A prompt as a value (e.g. passed to a subgraph) |
| `Graph[T]` | A graph generated at run time |
| `Sandbox`, `Budget` | **Resources** (section 7) |

---

## 7. Effects and resources

### 7.1 Effects (D2)

| Effect | Example | On recovery | Automatic retry |
|---|---|---|---|
| `pure` | `def`, steps without calls | Recomputes | — |
| `llm` | A model call | Reused from the journal | Yes, on temporary errors |
| `read` | Search, reading a file, human input, the clock | Reused from the journal | Yes |
| `sandbox` | A command in the sandbox | Restores the sandbox's snapshot with the journal | Yes |
| `write` | An idempotent write (with a key) | May repeat safely | Yes |
| `write once` | A non-idempotent write (an e-mail) | Never repeats; applies `on_uncertain` | **Never** |

A node's effect is **inferred**: the largest effect of everything it calls. Order: `pure < llm < read < sandbox < write < write once`.

### 7.2 Default timeouts (D22)

| Effect | Per attempt |
|---|---|
| `llm` | 5 min |
| `read` | 30 s |
| `write` / `write once` | 60 s |
| `sandbox` | 10 min |

### 7.3 Affine resources (D26)

`Sandbox`, `Budget` and `write once` capabilities have **one owner at a time**.

- Lend: `reads resource` (read; several at the same time) or `edits resource` (write; one at a time).
- **`fork repo`** (D13): an isolated copy, for a subgraph to edit at will: `attempt(fork repo, ...)`. For the analysis, `fork` only **reads** the original (at the moment of the copy), so two branches of a race, or the items of a `for each`, with `fork repo` do not conflict. The copy sits next to the original (`<sandbox>.forks/<key>`), made once per place of the `fork` in the run (each branch and each item has its own), under the original's read lock, with its first snapshot. Resuming finds the copy and puts it back to the journal's last snapshot (a copy cut short while being made, before its first snapshot, is made again). What a branch does in the copy does not go back to the original: the subgraph's result says what to keep.
- Splitting explicitly between branches *(not implemented yet)*:
  - `repo.share(n)`: the same repository, validated by the read set at each write (D13);
  - `budget.split(6 USD, 4 USD)` *(provisional syntax)*.

**As implemented (M6, sandbox):**

```
tool edit_file(box: edits Sandbox, path: Text, old: Text, new: Text) -> Text:
    effect sandbox

graph solve(issue: Text, repo: Sandbox) -> Text:
    fixed = edit_file(edits repo, "calc.py", "a", "b")
    tests = run_tests(reads repo)          # after `fixed`, without `after`
```

- **A sandbox is a directory.** On the command line, `--repo path`. The run works on a **copy**, in `.calyx/runs/<id>/sandboxes/repo/`; the original does not change. At the end, `calyx` says where the copy is.
- **Tools borrow the sandbox** in a `reads Sandbox` or `edits Sandbox` parameter (`E0646` without it), and get the copy's path. The caller lends the same way: `reads repo` or `edits repo` (`E0642` without a borrow, `E0643` with the wrong mode). A tool that edits has `effect sandbox` (`E0648`).
- **The order comes from the borrows.** A step that edits a sandbox comes after every earlier step (in the order of the text) that uses it; a step that reads comes after every earlier step that edits it. Reads run in parallel with each other. A subgraph that gets the sandbox counts as an edit.
- **The compiler refuses** items of a `for each` editing the same sandbox (`E0644`); two parts of a step that would run at the same time, one editing (`E0645`); and the sandbox as a value: kept in a step, returned, shown to a prompt (`E0647`).
- **In the runtime:** a sandbox's edits run one at a time, reads at the same time (also the tools of an agent's turn). Before each call that edits, a snapshot; if the call fails, the sandbox goes back to it, and `effect sandbox` calls are repeated on temporary errors from the same state.
- **Snapshots by content**, in `<sandbox>.snapshots/`: each file is kept once by its SHA-256; a snapshot is a manifest (path → hash). The snapshot's hash after each edit goes to the journal with the tool's answer. **On resume, the sandbox goes back to the journal's last snapshot**: what an interrupted call did is undone, and it runs again.
- **Isolation (`isolate = true` in the tool's `calyx.toml`):** the tool's MCP server runs under Landlock, the Linux kernel's sandbox for unprivileged processes. It **writes** only in the run's sandboxes, in a temporary folder of its own (`TMPDIR`) and in `/dev/null`; it **reads** only the system (`/usr`, `/etc`, `/lib`...), the folders of its own command (the script, not the whole project, where there may be a `.env`) and the sandboxes; and it neither opens nor accepts **TCP connections**. `isolate = { network = true, read = ["..."], write = ["..."] }` allows the network and more folders (relative to `calyx.toml`). The rules apply to everything the server runs (a `run_tests` that runs the repository's code, for example). Where there is no Landlock (macOS, Windows, a kernel without it, or without the network rules, which need Landlock 4, Linux 6.7), the tool **does not run**: the server does not start, with an error that says why. Landlock's network rules cover neither UDP nor Unix sockets. For remote servers (`url`), `isolate` is an error: they run somewhere else.
- **Limits:** without `isolate`, the sandbox is not isolation by the operating system; a tool that writes outside the path it gets is not stopped. Symbolic links are not copied. `share` does not exist yet.

---

## 8. Concurrency and consistency guarantees

**Within a run:**
- concurrency derived from the dependencies; results independent of the order of execution (D7);
- snapshot isolation and no lost update (D1);
- invariants between branches: by affinity (resources) or `ensures` (values) (D25).

**In the sandbox:** `fork` (isolated) or `share` (validated by the read set) (D13).

**In external systems:** `requires` preconditions validated at the moment of the effect (D29).

**Between runs:** entities with one run per key; reads in parallel, writes exclusive; no `ask` cycles (D15, D33).

---

## 9. Execution model

### 9.1 From code to execution (D8)

| Artifact | What it is |
|---|---|
| **Template** | The compiled code: a **parameterized** task graph (symbolic fan-outs and loops) |
| **Realized graph** | A run's unrolled graph, **little by little**, as the values arrive |
| **Trace** | The run's journal |

### 9.2 Scheduling (D24, D31)

- A node is ready when its dependency counter reaches zero (an atomic decrement).
- N workers, each with its own queue; one left without work **steals** from the oldest end of another's queue.
- Among ready nodes, the priority is the **critical path** (the longest path to the end), with durations estimated by the compiler and refined by history.
- **I/O never blocks a worker:** the call becomes a pending request, and the worker goes on.
- Branches not chosen do not run; what is no longer needed is cancelled (D32).

**As implemented (M4):**

- **Tasks:** each step is a task, and so is each item of a `for each`. A task is ready when the steps it reads have finished.
- **Workers:** one per core (at most 8), each with a queue in priority order; without work, a worker takes from the others' queues.
- **Priority:** the compiler computes, for each step, the longest path to the end of the graph, estimating 3 s per model or subgraph call and 1 s per tool call. Workers and calls waiting for a slot follow that order; on a tie, the order of creation.
- **Calls:** a worker never waits for the network. The call goes to an I/O thread (at most `threads` at the same time), and the task stops there. When the answer arrives, the task runs again from the start; the calls that have already finished come from memory, by the same journal keys. So there is no C stack to keep during the wait.
- **Within a step:** independent arguments are evaluated together, so independent calls in the same step also go out in parallel.
- **Order of results:** that of `for each`, never the order of finishing (D7). The result is the same with one thread or many; `--deterministic` runs one call at a time, always in the same order.
- **On a failure:** nothing new starts; the calls in flight finish and go to the journal before the run stops.

### 9.3 Journal and recovery (D6, D14, D20)

- One entry **per call** to a model or tool, plus timers, messages received and non-deterministic choices (a `race`'s winner, the router's model).
- Written only at the end of the file, in batches. Large contents are kept apart, referenced by hash.
- **Suspending, resuming and recovering from a crash are the same operation:** rebuilding the state from the journal.
- Storage: a format of its own in a local file, or PostgreSQL, for several machines (below).

**As implemented (M3):**

- Each run has a directory `.calyx/runs/<id>/` (in the current directory) with `journal.jsonl`, one JSON line per entry, and `blobs/`, with answers over 4 KB kept by the SHA-256 of their content.
- **Each call's key:** its place in the realized graph: graph, step, fan-out item and position within the step (`research/answers[2]#1`; in a subgraph, `research/x#0/sub/y#0`). It does not depend on the order the calls ran in, so it still holds with parallelism (M4).
- Each entry also keeps the **request's hash**. On resume, a different request under the same key means the run is not deterministic, and it stops instead of mixing results.
- The journal keeps the **compiled program's hash**. A run only continues with the same program (D23); if the code changed, resuming is refused.
- Only accepted answers go to the journal (an answer that does not decode into the prompt's type is asked for again and not recorded).
- **Durability:** each entry reaches the operating system before the next call starts, so a crash of the process loses nothing already finished. `fsync` (which also protects against a power cut) runs at most once per second, and always before external writes and at the end.
- **`write once`:** a `begin` entry is recorded (with `fsync`) before the call. If the run crashes between the `begin` and the end of the call, the outcome is unknown: resuming **does not repeat** the call on its own, and applies the tool's `on_uncertain` policy (or the `--uncertain` decision given on resume). A call taken as done goes to the journal, so replay needs no decision.
- A line cut in the middle by a crash is dropped on resume.
- **Waits (`receive`):** the run's directory keeps `waits.jsonl` (each wait's deadline) and `inbox.jsonl` (the messages delivered). A run that waits ends with status `waiting`.
- **Sandboxes:** the answer of a call that edits a sandbox carries the snapshot's hash after it; resuming puts each sandbox back to the journal's last snapshot (section 7.3).

**Several machines: the journal in PostgreSQL.** With `CALYX_DATABASE_URL` (`postgres://user@host:port/database`), the journal's lines and the blobs go to PostgreSQL, in the same lines and the same order as the file: the interpreter reads and writes the same way (`runtime/rs/pg.rs`, called by `journal.c`). The waits and messages of `receive` and the entities go along. The tables (`calyx_runs`, `calyx_journal`, `calyx_blobs`, `calyx_files`, `calyx_entities`) are created on the first connection.

- **Durability, like the file's:** the file hands each line to the operating system at once and runs `fsync` at most once per second, and always before an external write. In PostgreSQL, a thread with its own connection commits the accumulated lines in a single transaction (*group commit*): one round trip to the server for all the lines the run's threads wrote meanwhile, not one per line. Before an external write (`begin`, a `write` entry) and at the end, the runtime waits for every earlier line to be committed. The committed lines are always a prefix of those written; a machine that dies loses at most the last ones, which were reads and are redone on resume, as after a crash of the machine with the journal in a file. With the server's default `synchronous_commit`, committed means written to its disk.
- **One machine per run:** the run runs under a session *advisory lock* with its id. Another process, on this machine or another, that tries `calyx resume` gets exit code 5. If the process or the machine dies, PostgreSQL drops the session and the lock goes with it. A process that dies has its socket closed by the operating system, and the server notices at once. A machine that dies (power, kernel, network) closes nothing: the server only finds out through TCP *keepalive*, which by default waits two hours. Each Calyx connection sets its own session's on the server (5 s idle, 3 probes every 2 s, and `tcp_user_timeout` of 11 s): the runs of a dead machine are free about 11 s later (W8).
- **Any machine resumes:** `calyx runs`, `calyx resume` and `calyx replay` read from the database. The program's path recorded in the journal must exist on the other machine (the same code, in the same place).
- **`calyx worker`:** on each machine, takes over the runs with no end in the journal and no owning process (those of a machine that died) and finishes them, and resumes the waiting runs whose message arrived or whose deadline passed (as `calyx tick`), checking again every few seconds (`--every`, 5 by default; `--once` for a single pass). Each run it takes is a process of its own, and the next pass does not wait for it: a long run (an agent, a slow model) does not delay resuming the others. At most 16 at the same time per worker (`--max`); the others are left for the next passes. A run the worker cannot resume (the program disappeared or changed, for example) is tried again after 30 s, and each new failure doubles the wait, up to an hour: not on every pass.
- **Waits (`receive`):** `waits.jsonl` and `inbox.jsonl` become rows of `calyx_files`. `calyx deliver` on any machine delivers the message; two deliveries to the same `receive` at the same time, from different machines, leave only one (a transaction with a lock per run).
- **Entities:** one row per entity (type and hash of the key) with the same document as `entity.json`. A message is a transaction: it locks the row, reads the document, runs the handler and writes the new document. The ids of the applied messages are in the same row, so a message is applied only once, whichever machine resumes the run.
- **Sandboxes** are directories of one machine: programs with sandboxes are refused with the journal in PostgreSQL.
- **TLS:** `sslmode` in the URL, as in libpq, with one difference: Calyx always checks the certificate when it uses TLS. Without `sslmode` (or `disable`), no TLS; `prefer`, TLS if the server offers it; `require` and `verify-full`, TLS required, with the chain up to a trusted root and the host's name; `verify-ca`, without checking the name. The roots are the system's, plus the CA in `sslrootcert=FILE` (PEM). The library is rustls, the same as for calls to models and tools.
- **Tests:** `compiler/calyx-cli/tests/postgres.rs` (with `CALYX_TEST_DATABASE_URL`; the CI starts a PostgreSQL, and runs the same tests again on a PostgreSQL with TLS and its own CA, with `verify-full`): a machine dies after the payment and the other finishes the run, with one payment and one e-mail; a run in progress is not taken; 8 runs at the same time, half on each machine, send to the same entity and it ends with 8; a machine dies after the entity applies the message and the other resumes without applying it again; a message delivered on one machine reaches a run waiting on the other, and the second delivery is refused; programs with sandboxes are refused.

### 9.4 Runtime actors (D10)

| Actor | Role |
|---|---|
| Run | Owns a run's state; schedules the nodes |
| Call | An effect's call in flight, with timeout and retry |
| Entity | Owns a shared resource |
| Journal | The only one that writes to storage |
| Supervisor | Rebuilds from the journal what failed |

### 9.5 Versioning (D23)

Each version is a binary. Runs finish on the version they started on, and only migrate if the compiler proves the graphs are compatible.

**As implemented:**

- The journal's header records the Calyx version that started the run (`"calyx"`) and the compiled program's hash (`ir_hash`).
- **The hash is the SHA-256 of the IR in JSON without its `null` fields** (`calyx_runtime::program_hash`). A field a version adds to the IR is `null` in programs that do not use it, so a new version compiles an old run's program to the same hash and resumes it. It is today's proof of compatibility: the same compiled program, field by field. Up to 0.3.6, the hash was of the whole text, and 0.3.7 also accepts that hash, to resume 0.3.6's runs.
- **A run goes to the version that started it.** If that version is not the current one and its binary is kept (`$CALYX_VERSIONS_DIR/<version>/calyx`, `versions/` next to the installation or `~/.calyx/versions/`), `calyx resume` (and with it `tick` and `worker`) hands the run to that binary. Without the binary, the current version resumes if the hash is the same and, if not, refuses and says which version is needed. `install.sh` keeps each installed version in `versions/`.
- `compiler/calyx-cli/tests/versions.rs` pins the hash of every example and test program, and replays journals kept from earlier versions: a change to the compiler or to the journal that would keep a version from resuming the previous one's runs shows in CI. What is stable from one version to the next is in [`docs/estabilidade.md`](../estabilidade.md).
- The upgrade procedure is in the [operations guide](../operacao.md#4-atualizar-a-versão-da-calyx).

---

## 10. Compiler checks

All linear or compositional (target: `calyx check` within 1 second):

| Check | Decision |
|---|---|
| Types, prompt variables, variants covered | D5, D11 |
| Inference and restriction of effects; a `write once` policy present and coherent (`verify` with a read tool, `Unit` when it goes on without an answer) | D2 |
| A write without an idempotency key (warning); an agent without `write once` tools | D2 |
| Preconditions: a tool with `checks`, the state's fields and types, operators only | D29 |
| Borrowing sandboxes: the right mode, no edits in parallel, a sandbox never as a value | D13, D26 |
| Entities: pure handlers, `ask`/`send` to the right kind of handler, lost update (warning) | D15, D21, D33 |
| Use of affine resources and their views | D26 |
| External writes with no defined order (warning) | D2 |
| Termination: a limit on loops and rounds, `decreases` on recursion | D5, D17 |
| Cost ceiling vs. budget (loops multiply by the limit) | D3 |
| Context budget per path, with an invariant when there is compaction | D3, D5 |
| A reducer present for state written in parallel | D1 |
| Races: two or more branches of the same type, a pure condition, `on none` present; a write in a branch (warning) | D12 |
| Routers: two or more models, a known policy, a pure check that receives the answer's type | D30 |
| `ask` cycles | D33 |
| Policies: a valid tool and rules, pure conditions, provenance from a place of the right type; a call with arguments that break a `require`; an agent with a tool denied to agents | D36 |
| Rules of `respond` / `return` | D19 |
| With `calyx check --tools`: each tool's declaration against its MCP server's annotations (section 11.2) | D2, D34 |

Structured error messages, with **expected**, **observed** and **location**, so that an AI agent can fix the program on its own. The list of codes is in [`docs/codigos.md`](../codigos.md).

---

## 11. Tools

| Command | What it does |
|---|---|
| `calyx check` | Checks the program (target: within 1 s), without generating code. With `--tools`, starts each tool's MCP server (from `calyx.toml`) and checks the declaration against what it says (section 11.2) |
| `calyx build` | Builds a self-contained executable for a graph: `calyx build file.clyx [-o name] [--graph g]`. It is a copy of `calyx` itself with the program and the `calyx.toml` inside (D35); it needs no C compiler, nor Calyx where it runs. The graph's parameters become options (`./name --param value`), and `./name resume <id>`, `replay` and `runs` work as in `calyx` |
| `calyx run` | Runs a graph: `calyx run file.clyx --param value` (lists and records in JSON, or `@file.json`). Independent calls run in parallel; `--deterministic` runs one at a time; `--budget` changes the budget |
| `calyx eval` | Runs the program's `eval`s and grades each answer (section 4.12): `calyx eval file.clyx [--eval name] [--models m1,m2] [--min 0.9] [--json] [--fake-models]` |
| `calyx fmt` | Formats the code |
| `calyx resume` | Continues an interrupted or failed run: `calyx resume <id>`. Calls already in the journal are not made (nor paid for) again. `--budget` raises an exhausted budget; `--uncertain done\|done=<answer>\|retry\|failed` says what happened to `write once` calls with an uncertain outcome |
| `calyx replay` | Runs again from a journal, without calling models or tools: `calyx replay <id>` |
| `calyx runs` | Lists the runs, with status (`finished`, `failed`, `interrupted`, `waiting`), calls and resumptions |
| `calyx prune --older-than DAYS` | Deletes the runs that ended (`finished`, `failed`) more than DAYS days ago and, in PostgreSQL, the blobs only they used; those waiting, interrupted or running stay. `--dry-run` only lists |
| `calyx deliver` | Delivers a message to a run waiting at a `receive`: `calyx deliver <id> Approval Approved` |
| `calyx tick` | Resumes the runs that received a message or whose deadline passed; to run from a scheduler (cron) |
| `calyx trace` | Shows the realized graph, costs and latencies per node |

### 11.1 Project configuration (`calyx.toml`)

Looked for in the program's directory and the directories above it. The program fixes the model's identifier (D23); the configuration only says **where** to send each call.

```toml
[providers.nvidia]                       # an API in OpenAI's format
url = "https://integrate.api.nvidia.com/v1"
key_env = "NVIDIA_API_KEY"               # the key comes from the environment, never from the file
models = ["meta/", "nvidia/"]            # prefixes of the identifiers this provider serves

[tools.web_search]                       # the MCP server that implements the tool
command = ["python3", "tools/search.py"] # relative to calyx.toml
name = "search"                          # optional: the tool's name on the server
```

A **remote** MCP server (Streamable HTTP transport) comes in with `url` instead of `command`:

```toml
[tools.list_commits]
url = "https://api.githubcopilot.com/mcp/"
token_env = "GITHUB_PERSONAL_ACCESS_TOKEN"            # sent as `Authorization: Bearer ...`
headers_env = { "X-MCP-Toolsets" = "GITHUB_TOOLSETS" }  # other headers, values from the environment
```

Like the models' keys, tokens and headers are never in the file: it names the environment variable. A missing variable stops the run with a configuration error; a server that refuses the credentials (HTTP 401/403) is the `Auth` failure.

A remote server that asks for **OAuth** (as the MCP authorization specification defines it) comes in with `oauth = true`, instead of `token_env`:

```toml
[tools.issues]
url = "https://mcp.example.com/mcp"
oauth = true          # or { client_id = "...", client_secret_env = "VAR", scopes = ["issues:read"] }
```

`calyx login issues` does, once, the part that needs a person. It discovers the authorization server (the MCP server's 401 points to the resource metadata, RFC 9728; otherwise, the origin's `.well-known` addresses; then the authorization server's metadata, RFC 8414 or OpenID Connect), registers Calyx as a public client (RFC 7591) if there is no `client_id`, and opens the browser at the authorization address, with PKCE (S256, required), a random `state` and the server as `resource` (RFC 8707). The person approves; the browser comes back to a listener on `127.0.0.1` with the code, exchanged for the tokens. Endpoints that receive codes and tokens must be HTTPS (except `localhost`). The tokens are kept in `~/.calyx/oauth/` (or `CALYX_OAUTH_DIR`), one file per server URL, readable only by its owner; tools at the same `url` share a login. Afterwards, runs use the access token and, when it expires or the server refuses it (401), ask for another with the refresh token, with no one present (a `worker` keeps running), and keep the new pair: a rotating refresh token is not spent twice, because the refresh takes a lock on the file. Without a login, or with the login revoked, the run stops with an error that says to run `calyx login` again. `calyx logout issues` forgets the tokens. With several machines, each one does its own login.

Prices (for `budget`), in USD per million tokens:

```toml
[prices."gemini-3.5-flash-lite"]   # illustrative values: use the ones in the provider's table
input = 0.10
output = 0.40
```

Without a price for a model, its calls do not count toward the budget, and the runtime warns.

Telemetry (`[telemetry]`): section 11.3.

Built-in providers: `gemini-*` / `gemma-*` (`GEMINI_API_KEY`), `gpt-*` / `o1*` / `o3*` / `o4*` (`OPENAI_API_KEY`), `nvidia/*` (`NVIDIA_API_KEY`). Identifiers starting with `fake` (and the `--fake-models` option) use a fake model, with no network, that answers in the shape of the prompt's type.

### 11.2 How the runtime calls models and tools

- **Model:** the prompt is filled in with the arguments (text as it is; lists, one item per line; records, in JSON). If the prompt does not return `Text`, the output type becomes a **JSON Schema** sent along, and the answer is decoded into that type.
- **The answer is checked against the type** (types, required fields, allowed values, lists' `max`, variants). Models do not always respect the schema they receive; an answer outside the type counts as a temporary error and the model is called again.
- **Variants:** a type with only variants without fields (`Optimist | Skeptic`) becomes a text with one of the names; a type with fields becomes an object with `kind` and that variant's fields, with one alternative per variant in the schema (`anyOf`).
- **Retries:** temporary errors (`Timeout`, `RateLimit`, `Unavailable`, `Network`) from models are retried up to 4 attempts, waiting 1 s, 2 s and 4 s (twice that for `RateLimit`), or longer, if the provider asks (a `Retry-After` header or "retry in N s" in the message, up to 60 s). Tools retry the errors listed in `retry_on`; `write` tools with `idempotency_key` also retry the temporary ones; `write once` never retries on its own: after `Timeout`, `Unavailable` or `Network` it applies `on_uncertain` (D2).
- **Sandboxes:** the borrowed parameter receives the copy's path. The request to the I/O layer carries `"borrows": [{"param", "mode", "path"}]`; the I/O layer holds the sandbox's lock and takes the snapshots.
- **Contract with the tool (MCP):** the idempotency key and the preconditions go in the `tools/call` call's `_meta`, as `calyx/idempotency_key` (text) and `calyx/requires` (a list of trees: `{"state": field}`, `{"value": v}`, `{"op", "l", "r"}` or `{"op", "v"}`; the operators are `== != < <= > >= + - * / and or in` and `not`, and `in` asks whether `l` is an item of a list, a part of a text or a key of a map `r`). A tool whose preconditions do not hold answers with an error (`isError`) and text starting with `PreconditionFailed:`, having done nothing. A server in front of another service passes on that service's temporary errors with the error text starting with `Timeout:`, `Unavailable:`, `RateLimit:` or `Network:`: the runtime treats them as if the server itself had been slow or gone down (it retries reads and writes with a key; on a `write once`, it applies `on_uncertain`, because the call may have happened). `examples/tools/fake_store.py` implements the contract.
- **The declaration against the server's annotations.** MCP servers can describe each tool with `annotations` (`readOnlyHint`, `idempotentHint`, `destructiveHint`). They are hints, and say nothing about keys or about what to do with an uncertain outcome, so they do not replace the declaration; but they can contradict it. On each tool's first call, the runtime compares, and `calyx check --tools` does the same without running:
  - `W0701`: a tool declared `read` that the server does not say is read-only. Reads are retried and run again at will.
  - `W0702`: a `write` without a key that the server does not say is idempotent. The runtime retries it after failures.
  - `W0703`: a `write` with a key on a tool whose server says `idempotencyKeyHint: false` (and does not say it is idempotent). That annotation does not exist in MCP yet: it is the proposal in [`docs/mcp/idempotency-key-hint.md`](../mcp/idempotency-key-hint.md). Without it (today's case), nothing is judged.
  - `--probe` (only in `check --tools`): actually tests each `write` with a key that has `[tools.<name>.probe]` in `calyx.toml` (an optional setup tool, the arguments, and a read tool that counts the effects). It is two calls with the same key and a count: `E0704` if it counts more than one effect, whatever the server says; `E0705` if the test cannot run or count. It makes real writes: only against the service's test environment. An example is in `bench/stripe/calyx.toml`.
  - `E0701`–`E0703` (only in `check --tools`): a tool without a server in `calyx.toml`, a server that does not start, a server without the tool.
  Only tools whose server sends annotations are judged: without them, MCP's defaults (not a read, not idempotent) would flag every read of a server that simply says nothing. MCP's current annotations do not say whether the service honors the idempotency key: a `write` with a key on a service that ignores it is only warned about if the server sends the proposed annotation `idempotencyKeyHint`.
- **Remote MCP servers (`url`):** each request is a POST that accepts the answer as JSON or as a stream of events (SSE), as MCP's Streamable HTTP transport defines; events that are not the answer (notifications, requests from the server) are ignored. The session id the server gives in `initialize` (`Mcp-Session-Id`) and the agreed version (`MCP-Protocol-Version`) go in every following request; a session the server forgot (HTTP 404) is started again, once, and the request resent; at the end, the session is closed (`DELETE`). Each call is an HTTP request, so several to the same server run together. Errors become the types the runtime already handles: 429 is `RateLimit` (with the `Retry-After`), 5xx is `Unavailable`, a timeout is `Timeout` and a lost connection is `Network` (retried, or `on_uncertain` on a `write once`, since the call may have happened). Checked against MCP's official Python SDK (1.30), in both answer formats. With `oauth`, the token comes from `calyx login` and is refreshed on its own (above).
- **MCP servers:** one process per command in `calyx.toml`, started on the first call and kept until the end of the run. Several calls to the same server are in flight at the same time, as the protocol allows: each request has its id, and a thread delivers each answer to whoever asked for it. Only writing each request to the server's stdin is one at a time. (Before, the calls to a server went in series: two independent writes took twice as long, E5.)
- **Tools' output:** with `-> Text`, the server's text, cut at `max_output` (D16). With another type (a record, a list, a number...), the runtime reads the whole answer (the `structuredContent`, or the text as JSON), **keeps only the fields the type declares**, at every level, checks the result against the type (a declared field that is missing is the `Decode` failure), and only then applies `max_output` to what is left (4 bytes of JSON per token): it removes the last items of the longest lists and, if still needed, cuts the second half of the longest texts, never leaving a JSON half-done. That value is what the journal keeps and what an agent sees as an observation. In the example `examples/github/repo_agent.clyx`, the GitHub server's answers (16 thousand characters for a single release, almost all of it metadata) shrink to the fields the agent uses, and the model's input from 9,241 to 946 tokens. A tool that returns `Unit` is not checked.
- **Programs as MCP servers (`calyx serve`).** `calyx serve <file.clyx>` serves the program over MCP (stdio), in the program's directory: each `graph` is a tool, with the parameters' schema. The annotations come from the program: `readOnlyHint: true` if no step of the graph writes (effects `pure`, `llm`, `read`); otherwise `idempotencyKeyHint: true` (the annotation proposed in [`docs/mcp/`](../mcp/idempotency-key-hint.md)). A call with a key (`idempotencyKey`, or `calyx/idempotency_key` in `_meta`) is tied to a run, recorded in `.calyx/serve/keys.json` before the run goes past its first step: the same key with the same arguments returns the recorded answer (`_meta` `calyx/replayed`), or resumes the run if it did not finish (crash, failure); with other arguments, the error `IdempotencyConflict`. Without a key, each call is a new run. A run that waits (`receive`) answers with the wait's text, without an error.
- **Over HTTP, with who may call what (`calyx serve <file> --http 127.0.0.1:8080`).** The same server, on the Streamable HTTP transport (`POST /mcp`, answers in JSON, a session given in `initialize`), for the callers declared in `calyx.toml`:

  ```toml
  [serve.callers.support]
  token_env = "CALYX_TOKEN_SUPPORT"   # Authorization: Bearer <token>, 16 characters or more
  graphs = ["lookup", "pay"]          # or ["*"]

  [serve.callers.dashboard]
  token_env = "CALYX_TOKEN_DASHBOARD"
  graphs = ["lookup"]
  sandboxes = ["/srv/repos"]          # directories it may lend as a `Sandbox`

  [serve]
  tls_cert = "tls/fullchain.pem"      # with both, HTTPS
  tls_key = "tls/privkey.pem"
  ```

  Without `[serve.callers]`, or with a token missing from the environment, the server does not start. A request without a known token gets 401; `tools/list` shows each caller only its graphs, and a call to another is refused (`Forbidden`), without running anything. Idempotency keys are per caller: one does not get another's answer by sending the same key. A session belongs to whoever opened it. A caller only lends as a `Sandbox` a directory inside the ones its `sandboxes` lists (relative to `calyx.toml`; the path is resolved first, so `..` and links do not leave it); without `sandboxes`, none, and the call is refused (`Forbidden`) without running anything. The other arguments go as JSON, so a text like `"@/etc/file"` is never read as a file on the server (`@file` is only for the command line). Over stdio, the caller is whoever started the server, and may lend any directory. A request with an `Origin` header outside `[serve] allowed_origins` gets 403, so that a page open in someone's browser cannot use the server. Each call goes to stderr (`calyx serve: support calls pay`). With `tls_cert` and `tls_key` in `[serve]` (PEM files, relative to `calyx.toml`: the certificate chain and the private key), the server speaks HTTPS (TLS 1.2 and 1.3, with rustls), and a client that does not complete the handshake (plain HTTP, a certificate it does not trust) is closed before any read; the files are read when the server starts. Without them, it is plain HTTP: the default is to listen on `127.0.0.1`, and on another address the server warns at startup that the tokens would cross the network in clear text. Checked with the client of MCP's official Python SDK (1.30) and with Calyx's own client (`url` in `calyx.toml`).
- **Failure:** if a step fails after the attempts, the run stops with the graph, the step and the reason, unless a `try` catches it (D11).

### 11.3 Observability (OpenTelemetry)

Off until configured. The run sends traces and metrics in OpenTelemetry's format (OTLP over HTTP, in JSON) to any collector or service that accepts it: the OpenTelemetry Collector, Jaeger, Grafana Tempo, Honeycomb, Datadog and others.

```toml
[telemetry]
endpoint = "http://localhost:4318"     # or OTEL_EXPORTER_OTLP_ENDPOINT
service_name = "support"               # or OTEL_SERVICE_NAME (default: calyx)
headers_env = { "x-honeycomb-team" = "HONEYCOMB_API_KEY" }   # the value comes from the environment
file = "telemetry.jsonl"               # or CALYX_TELEMETRY_FILE: the same requests, one per line
```

OpenTelemetry's standard variables apply and win over the file: `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`, `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT`, `OTEL_EXPORTER_OTLP_HEADERS` (`k=v,k2=v2`), `OTEL_SERVICE_NAME`, `OTEL_RESOURCE_ATTRIBUTES`; `OTEL_SDK_DISABLED=true` turns everything off. The file has the format the Collector's `otlpjsonfile` receiver reads.

**Traces.** One trace per run, with the id derived from the run's id: a resumed run (another process, perhaps another machine, days after a `receive`) continues the same trace. Each process adds a root span `run <graph>` (attributes `calyx.run.id`, `calyx.graph`, `calyx.run.mode`, `calyx.run.status`: `finished`, `waiting` or `failed`) and, below it, one span per **attempt** of each call:

- `chat <model>`: `gen_ai.request.model`, `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`, `calyx.prompt`, `calyx.cost_usd`;
- `execute_tool <tool>`: `gen_ai.tool.name`, `calyx.output.truncated`;
- `entity <Entity>.<Handler>`;
- on all of them: `calyx.call.key` (the journal key), `calyx.call.node`, `calyx.call.effect`, `calyx.call.attempt` and, on a failure, `error.type` and the message.

Calls taken from the journal do not become spans (they were not made). Calls refused by a policy (`policy.denied`, with the rule) and `write once` writes with an uncertain outcome (`write.uncertain`, with what was done: redone, taken as done, paused) are events on the root span.

**Metrics** (delta sums, so short processes add up): `calyx.calls` (by kind, name and result: `ok`, `error` or `journal`), `calyx.call.duration` (histogram, ms), `calyx.tokens` (by model, input and output), `calyx.cost` (USD, by model), `calyx.policy.denials` (by tool), `calyx.writes.uncertain` and `calyx.runs` (by graph, mode and status).

**What does not go out:** nothing the program reads or writes. No prompts, no arguments, no answers: only names, keys, times, sizes and errors. Sending is done by a thread, every second and at the end; a collector that is down never stops a run (a warning on stderr).

To see it locally, with Jaeger: `docker run -p 16686:16686 -p 4318:4318 jaegertracing/all-in-one`, `export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318` and open `http://localhost:16686`.

## 12. Implementation (D10)

- **The compiler in Rust.** The checker is also compiled as a static library with a C interface and linked to the runtime: **a single checker**.
- **The runtime in C**, emitted together with the program in a single C file.
- Nodes compiled as segments of a state machine, **without a C call stack**.
- Affinity instead of a garbage collector; reference counting only for what is shared.
- A small interpreter in the runtime runs graphs generated by an LLM after they are checked. It already exists (M2): today it runs every program, from the intermediate representation in JSON (`calyx check --ir-json`).
- What C does badly lives in a Rust layer linked to the runtime: HTTPS, the model APIs' JSON and the MCP client. The interpreter remains the owner of the policies (retries, timeouts per effect, decoding the answers).
- The same binary runs on one thread (deterministic), several threads, or several machines, always with the same result.

## 13. Out of v1

- Routing policies beyond `cheapest_that_passes` (D30).
- Sandboxes on several machines (today they are directories of one machine; D6).
- Optional proofs about graphs.
- Speculative execution and *hedging* between providers.
- Arbitrary editing of the graph during the run (D4, level 4).
