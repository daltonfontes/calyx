# Changelog

Calyx follows [semantic versioning](https://semver.org) loosely while it is
below 1.0: a minor version (0.x.0) may change the language or the CLI, a
patch version (0.x.y) does not. Runs started by one version are resumed by
the binary of that version, which the installers keep (see
[docs/operacao.md](docs/operacao.md), section 4). Every release, with its
binaries, is on the [releases page](https://github.com/daltonfontes/calyx/releases).

## 0.37.0 (2026-11-29)

- Dates in the pure layer. A `Date` is its `YYYY-MM-DD` text, so `<`,
  `min`, `max` and `sort` order dates. `date("2026-11-29")` reads one (or
  the start of an ISO date and time); a day that does not exist is a
  failure that `try` catches. `add_days(d, n)`, `days_between(a, b)` and
  `weekday(d)` (1 for Monday to 7). There is no `today()`: the pure layer
  gives the same answer on every run and resume, so today comes in as a
  parameter. Wrong arguments are `E0662`.
- `calyx run --param 2026-11-29` takes a `Date` parameter as written,
  checking its form, instead of reading it as JSON.
- Two evals for the main examples, `examples/evals/atendimento.clyx` (the
  customer-service triage) and `examples/evals/roteador.clyx` (the model
  router), and [docs/evaluation/modelos-reais.md](docs/evaluation/modelos-reais.md):
  how to run them with an API key.

## 0.36.0 (2026-11-28)

- Modules: `import "file.clyx"` puts another file's declarations in the
  program (one namespace). The path is relative to the importing file;
  each file comes in once, also in a cycle; a missing file, an absolute
  path or a file that is not `.clyx` is `E0115` on the `import`, and a
  name declared in two files is `E0201`.
- Diagnostics name the file they are in (`Location: lib/types.clyx:5:6`;
  `file`, `line`, `column`, `start` and `end` in that file in
  `--format json`). In the editor (LSP) and in Calyx Studio, a problem in
  an imported file shows on the `import` that brings it in; Studio never
  reads an import outside its folder.
- `check`, `run`, `resume`, `replay`, `serve`, `eval` and `calyx build`
  read the imports; a built binary carries every file and runs without
  them. An imported file's evals are not run with the importing file's.

## 0.35.0 (2026-11-28)

- Calyx Studio has a **Providers** tab: each model of the file, the
  provider that serves its id (from `calyx.toml`, or the built-in ones),
  the variable its API key is read from, and whether it is set. A missing
  key can be pasted there for the session: it is kept only in the Studio's
  memory (never on disk, never sent back to the page), given to the runs,
  evals and MCP servers the Studio starts, and only for a variable a
  provider of the program uses. A model no provider serves gets the
  `calyx.toml` lines to add one.

## 0.34.0 (2026-11-28)

- Membership in preconditions: `requires state.status in [Delivered,
  Returned]`, `requires to in state.owners`. A list of values may be
  written in a `requires`; `in` reaches the tool as `{"op": "in", "l",
  "r"}` (an item of a list, a part of a text, a key of a map), and
  `examples/tools/fake_store.py` checks it.

## 0.33.0 (2026-11-28)

- Calyx Studio has an **Evals** tab: the file's evals, each run from the
  page (fake or real models, models to compare, jobs, Regrade), with each
  case's grade, answer and expected value, and a button that opens the
  case's run (or its judge's) as any past run.
- `calyx eval --json` also gives each case's `expected`.

## 0.32.0 (2026-11-28)

- `calyx eval` runs cases at the same time: `--jobs N` (4 by default,
  `--jobs 1` for one at a time). Each case, and its judge, runs in a
  process of its own; the report keeps the cases' order and says both the
  time of the runs added up and the time it took.

## 0.31.0 (2026-11-28)

- `calyx eval --regrade`: grades the answers of an eval's last results
  again, with the score as it is now, without running the cases: change
  the `def` (or the judge) and see what it does, without paying for the
  agent's calls again. Each eval's results are kept in
  `.calyx/evals/<eval>/<id>.json` (not with `--no-journal`), with every
  case's arguments; a case is the same when its name and arguments are,
  and the answers of cases no longer in the file are left out. A judge is
  asked again.
- Fix: a run that died while a `fork` was being copied (before the copy's
  first snapshot) could not be resumed ("cannot read the first snapshot").
  Such a copy was never used by a call: the resumed run makes it again.

## 0.30.0 (2026-11-28)

- An eval's `score` can be a graph: a judge, which asks a model. It takes
  `(answer)` or `(expected, answer)` and gives `Bool` or a number, like a
  `def`. Each grade is a run with its journal (`judge_run` in `--json`),
  and the judge's calls, tokens and cost are counted apart from the
  agent's. A judge only reads (`E0734`), and a graph does not grade itself.
- `--models` leaves the judge's models as they are: the answers change,
  the grader does not.
- Fix: `calyx eval --models` no longer changes the program to change its
  models; the ids are replaced when each call is made. In 0.29.0 the
  runs of an eval with `--models`, or whose prompts have a type, could
  not be replayed (`differs from the one in the journal`).

## 0.29.0 (2026-11-28)

- Agent evals. An `eval name on graph:` declaration names a file of cases
  (`cases "file.jsonl"`, one `{"args": {...}, "expected": ...}` per line),
  a `score` (a `def` taking `(answer)` or `(expected, answer)` and giving
  `Bool` or a number from 0 to 1) and, optionally, `repeat n`. The
  compiler checks it (`E0730`-`E0733`). An eval is not part of the program
  that runs, nor of its hash: adding or changing one does not stop runs
  from resuming.
- `calyx eval file.clyx` runs every case and grades it. Each case is first
  checked against the graph's parameters and the score's `expected`, with
  the line of each problem, before any call is made. Each case is a run
  with its journal, and a failing case names its run (`calyx replay`, or
  Runs in Calyx Studio). `--models a,b` runs the cases once per model and
  compares score, calls, tokens, cost and time; `--min 0.9` exits with 1
  below it, for CI; `--json` prints every result.
- The runtime's answer (`calyx_run`) also says what the run cost:
  `"stats"`, with model and tool calls, tokens, USD and seconds.

## 0.28.0 (2026-11-19)

- Slices, as in Python: `x[a:b]` is the items of a list, or the characters
  of a text, from position `a` up to, not including, `b`. Either end can be
  left out (`xs[1:]`, `xs[:3]`, `name[:1]`), and a negative position counts
  from the end (`xs[-2:]`, the last two). A slice never fails: a position
  past either end stops there. Texts are cut by characters, not bytes.
  Anything but a list or a text, or a position that is not a whole number,
  is `E0662`.

## 0.27.0 (2026-11-19)

- New built-ins. For texts: `split(text, separator)`, `replace(text, old,
  new)`, `starts_with(text, prefix)` and `ends_with(text, suffix)`. For
  numbers: `round(x)` (an `Int`), `round(x, places)`, `abs`, and `min` and
  `max`, of several values or of a list (an empty list is a failure that
  `try` catches). For lists: `sort` (numbers or texts, stable) and
  `reverse`. A name the program declares still wins over them; wrong
  arguments are `E0662`. Calyx Studio completes them.
- A number inside a text prints in its shortest exact form: `{price}` gives
  `99.46`, not `99.459999999999994`. JSON and the journal are unchanged.

## 0.26.0 (2026-11-19)

- Calyx Studio's editor completes names as you type: keywords, built-ins,
  what the file declares (models, tools, prompts, types and their
  variants, graphs, `def`s), and the parameters and steps of the graph the
  caret is in; after `order.`, the fields of `order`'s type, with their
  types. Inside a text it completes only in `{...}`, and never in a
  comment. Arrows choose, Enter or Tab take, Escape closes, Ctrl+Space
  asks. It works from the syntax, so it keeps working while the code does
  not check yet.

## 0.25.0 (2026-11-19)

- Calyx Studio's **MCP** tab serves the open program as an MCP server, as
  Claude Desktop or another agent would start it (`calyx serve`, by
  stdio, with fake or real models), and shows what that agent sees: each
  graph as a tool, with its description, its parameters and its
  annotations (read only, idempotency key). Call one from a form made from
  its input schema, with an idempotency key if it writes: the answer, the
  run it made (open it), and every JSON-RPC message both ways. A second
  call with the same key says it is the first call's answer, from the
  journal, and nothing ran again. Restart serves the file as saved; Stop
  ends the server and what it started.

## 0.24.0 (2026-11-19)

- A text's `{...}` may hold texts and braces of its own:
  `"{counts["done"]} done"`, `"{join(names, ", ")}"`, a map literal,
  `"{"many" if n > 1 else "one"}"`. A `"` inside `{...}` opens and closes
  a text of its own, not the outer one. `\{` is still a brace, and a `{`
  that does not close on its line is just a brace, as before.
- The studio's editor and the VS Code extension color and rename these
  the same way the compiler reads them.

## 0.23.1 (2026-11-19)

- The examples use what 0.22 and 0.23 added: `examples/team.clyx` picks
  values with `a if cond else b` (its three `def`s lost their `if`
  blocks), and the tutorial's report opens with a `headline` written with
  both (`"{len(lines)} {word}, {len(late)} not delivered yet"`). The
  tutorial explains them in step 4. `team.clyx` is a new program, so its
  pinned hash changed; a run of it started by an older version resumes
  with that version, as always.

## 0.23.0 (2026-11-19)

- `a if cond else b` on one line, as in Python, anywhere an expression
  goes: a step, a `def`, a handler, a text's `{...}`; chained too. Only
  the chosen branch is computed, so `xs[0] if len(xs) > 0 else fallback`
  never fails on the index. Without `else` it is `E0114`. In a list
  comprehension, the `if` after `in list` is still the filter.

## 0.22.0 (2026-11-19)

- A text's `{...}` takes any pure expression, not only a name or a field:
  `"{len(items)} items, the first is {items[0]}"`, `"{total * 2}"`,
  `"{orders[0].customer}"`, `"{label(xs)}"` with a `def`. A call with
  effects inside `{...}` is refused (`E0403`): it is a step, with a name
  the journal records, and the text uses the name. Inside `{...}` there
  are no quotes or braces (`E0402`). A prompt's template still takes only
  names and fields: compute in the graph, pass the value.
- Programs that used only `{name}` and `{name.field}` compile to the same
  IR as before (their hashes do not change).

## 0.21.0 (2026-11-19)

- Calyx Studio edits from the graph. A bar over the graph adds a step: a
  model call (a model and a prompt the program declares), a tool call, a
  `for each` over a list, or a wait for a message (`receive`, with its
  timeout and what happens then, from the message's type). A form shows the
  line it writes, with each argument taken from a step or parameter of the
  right type. It goes after the selected step, or before `return`.
- The selected step can be renamed (where the graph uses it changes too,
  in `{...}` inside texts as well, never a field of the same name) or
  deleted.
- Every edit is an edit of the code, as if typed: Ctrl+Z undoes it, the
  rest of the file is untouched, and the graph is drawn again from the
  code. The graph frames itself again when steps come or go.

## 0.20.0 (2026-11-19)

- Calyx Studio keeps the runs. The **Runs** tab lists the open program's
  runs, newest first (from the journals in its folder): status, when, how
  many calls and resumes, and what each waits for. Click one to see it as
  it ended: its steps on the graph, its calls and answers, its output.
  **Resume** continues a run that failed, was interrupted or stopped
  (`calyx resume`: what is in its journal is not done again).
- A run waiting on `receive` shows what it waits for, and why (`about`),
  and **Deliver** opens a form made from the message's type (a choice of
  variants, a field for each field); the message is checked as
  `calyx deliver` checks it, and the run resumes. The waiting step is
  marked on the graph.

## 0.19.0 (2026-11-19)

- Calyx Studio runs programs. **Run** asks for the graph's parameters (a
  field for each, by its type) and whether to use fake models, saves the
  file if it changed, and runs it with `calyx run` in the file's folder
  (its `calyx.toml`, its journal). Each step's card shows whether it is
  running, done or failed, with its calls, tokens and time; the Run panel
  shows the output (or the failure), the trace, and every call from the
  journal (step, item, effect, answer, tokens, time, cost), or only the
  selected step's. **Stop** ends the run and the tools it started.

## 0.18.0 (2026-11-19)

- `calyx studio`, with no file, opens the browser on the current folder
  (or the folder given): a sidebar with its `.clyx` files, and a start page
  to create a program from an example (empty, a typed answer, a team of
  agents) or import files (a button, or dropping them on the page). Files
  are renamed, deleted and downloaded there; unsaved edits are kept while
  you move between files. `calyx studio file.clyx` opens its folder with
  that file. `--no-open` does not open the browser.
- The studio reads and writes only `.clyx` files inside the folder: no
  `..`, no absolute paths, no hidden folders, no symbolic links out of it;
  a new file never replaces one already there.

## 0.17.0 (2026-11-19)

- `calyx studio <file.clyx>`: the program in the browser, its code next to
  its graphs. Each step is a card with what it calls, its effect (pure,
  read, model, write), its type, and for a `for each` or a loop the steps
  inside it; arrows are what each step waits for. Clicking a step shows its
  code, and moving in the code shows its step. The errors appear as you
  type, and the graph keeps the last version that checked. Edit there
  (Ctrl+S saves) or in another editor: the page follows the file. The page
  is inside the binary and loads nothing from the network; the server
  answers only on 127.0.0.1, only to its own page, and writes only the file
  it was started with.

## 0.16.0 (2026-11-13)

- An entity's handler may change the state **and** answer (`next` lines
  and a `return`): `x = send E(k).Take()` is the answer. Taking an item
  from a queue, or giving a task to someone, is one message, so nobody
  changes the entity between the change and the answer. The answer, like
  each `next`, is computed on the state before the message, and the entity
  keeps it with the message's id: a run resumed after a crash gets the same
  answer and does not apply the message again. `ask` stays for handlers
  that only answer (`E0656`).
- `examples/team.clyx` claims a task in one message instead of two.

## 0.15.0 (2026-11-13)

- `list[n]`: the item at position `n` of a list, from 0. A position the
  list does not have is a failure, which `try` catches (like a missing key
  of a map). Before, the only ways to one item were `take` and `for each`.
- New example, [`examples/team.clyx`](examples/team.clyx): a team of
  agents around a shared task board. The board is an entity, so helpers
  running at the same time never take the same task; a helper solves its
  task or splits it into smaller ones, which go back to the board.

## 0.14.1 (2026-11-13)

- Each release has the VS Code extension as a file, `calyx-vscode.vsix`,
  to install with "Install from VSIX..." (or `code --install-extension`):
  no clone and no npm. The release checks that the extension has the
  version of the binary.
- CI: the isolate test must run under Landlock on Linux (it could pass by
  checking only that a kernel without it refuses); the fuzz job uses a
  clang the runner image has.

## 0.14.0 (2026-11-07)

- `isolate = true` on a tool in calyx.toml: its MCP server runs under
  Landlock, the Linux kernel's sandbox for unprivileged processes. It
  writes only in the run's sandboxes and a temporary directory of its own,
  reads only the system and its own script's directory (not the project,
  where a `.env` may be, nor `~/.ssh` or the tokens of `calyx login`), and
  opens no TCP connections. `isolate = { network = true, read = [...],
  write = [...] }` allows more. Where Landlock is missing (macOS, Windows,
  an old kernel), an isolated tool does not run: it never runs without it.
  A test runs a tool that tries to read a secret, write outside its
  sandbox and connect, with and without `isolate`.

- A tutorial ([docs/tutorial.md](docs/tutorial.md), in Portuguese in
  [docs/tutorial.pt.md](docs/tutorial.pt.md)): a store's support agent in
  four steps, from a tool and a prompt to an agent with skills and
  `compact`, refunds that are never paid twice (with a crash and a
  resume), and a `for each` with a map. Its programs are in
  `examples/tutorial/`, checked and run by CI.

## 0.13.0 (2026-11-07)

- Maps, as in Python: `{"ana": 3}` and `{}`; `m[key]`, a failure without
  the key that `try` catches; `get(m, key, default)`; `key in m`;
  `keys(m)`, `values(m)`, `len(m)`; and `m + n`, `n`'s keys winning. Keys
  are texts, or a type whose variants have no fields (`E0699` for other
  key types, since maps are JSON objects, in the journal too); the order
  is the order the keys were added in. All pure, so they work in `def`s.
- A list or map literal takes its widest type: `[1, n]` with `n: Nat` is a
  `List[Nat]`. It was refused when the literal came first (`[n, 1]` was
  accepted).

## 0.12.0 (2026-11-07)

- `%`, the remainder, with the sign of the divisor as in Python (`-1 % 2`
  is `1`); with a `Nat` divisor the result is a `Nat`. Division by zero is
  a failure, as with `/`.
- `++` gets an error that points to `+`, which already joins lists and
  texts, as in Python. Before, it said "planned for a later milestone".

## 0.11.0 (2026-11-06)

- Skills: `skill name:` with a `description` and the procedure as a text;
  an agent with `skills [a, b]` sees only their names and descriptions, in
  a built-in tool `load_skill`, and gets a skill's text when it calls it.
  The text is part of the program (in its hash and in `calyx build`), so
  it is the same on every run and resume. `E0698` for a skill without a
  description or a text, and for an agent with skills and a tool of its
  own called `load_skill`. The trace shows `skill name`.

## 0.10.0 (2026-11-06)

- `compact with summarize at 20000 tokens` in an `agent`: before a turn
  (and the final answer), a conversation past that size is summed up by the
  prompt `summarize` (a `Text` in, a `Text` out; `E0697` otherwise), and the
  turn starts from the task and the summary. Without `at`, 32 000 tokens.
  Each summary is a call of its own in the journal, so a run that crashes
  anywhere resumes to the same answer, with no call made twice (a test
  crashes after every call of an agent and checks it).
- `editors/vscode`: the packaging tool updated, and a patched `minimatch`
  forced, for two moderate advisories in development dependencies (nothing
  in the extension itself).

## 0.9.0 (2026-11-06)

- `calyx lsp`: a language server over stdio. Diagnostics as you type (the
  checks of `calyx check`, with their code, expected and observed), the
  outline of a file, go to definition and hover for the names it declares.
  Positions in UTF-16 units, as editors count them; CRLF files work.
- `editors/vscode`: a VS Code extension that starts it, with syntax colors
  (a TextMate grammar) and indentation rules. Other editors with an LSP
  client run `calyx lsp` directly (the extension's README shows Neovim).

## 0.8.0 (2026-11-06)

- `for each` bodies take steps: `name = value` lines, each seeing the ones
  before and the item, then a last line with the item's value. The items
  run at once, the steps of each in order; each step has its own key in
  the journal, so a run resumes at the step of the item where it stopped.
  The checks on the items (`W0607`, `E0644`) see the steps too. Before, a
  body with more than one line was refused, and a subgraph was needed.

  ```python
  notes = for each t in topics:
      found = m(research(t))
      short = m(summarize(t, found))
      Note(topic = t, summary = short)
  ```

## 0.7.0 (2026-11-06)

- OAuth for remote MCP servers, as the MCP authorization spec asks of a
  client: `oauth = true` on a tool with a `url`, then `calyx login <tool>`
  once. It finds the authorization server (RFC 9728, RFC 8414), registers
  Calyx as a client when there is no `client_id` (RFC 7591), and opens the
  browser with PKCE (S256), a random `state` and the server as `resource`
  (RFC 8707). The tokens are kept readable only by their owner; runs use
  them, refresh them when they expire or are refused, and keep rotated
  refresh tokens, with no one there. `calyx logout <tool>` forgets them.

## 0.6.0 (2026-11-06)

- `calyx serve --http` speaks HTTPS: with `tls_cert` and `tls_key` (PEM
  files) in `[serve]`, it needs no proxy in front. A client that fails the
  handshake is closed before anything is read. Without them it is plain
  HTTP as before, and on an address other than 127.0.0.1 it now warns when
  it starts.

## 0.5.2 (2026-11-03): security

- `calyx serve --http`: a caller could reach the server's own files. It
  could pass any directory of the server (`/root`, `/etc`) as a `Sandbox`,
  and its agent would read it; and a text like `"@/path/file.json"` given
  for a list or record parameter was read from the server's disk. Now a
  caller lends only directories inside the `sandboxes` its
  `[serve.callers.NAME]` lists (none by default), and arguments go to the
  run as JSON, never as `@file`. Over stdio nothing changes. Upgrade if you
  run `serve --http`.
- `calyx serve` gives `Sandbox`, `Nat`, `Date`, `Duration`, `Money` and the
  items of lists their JSON Schema types.

## 0.5.1 (2026-11-03): public beta

- The README says what state Calyx is in, adds a first program that needs no
  clone (`examples/readme/hello.clyx`), and lists the security limits: a
  sandbox is a copy, not an isolation; `serve --http` needs a TLS proxy;
  remote MCP servers take a static token.
- New: `CHANGELOG.md`, `SECURITY.md`, `CONTRIBUTING.md`, issue templates.
- New example: `examples/revisor.clyx`, a code reviewer agent that can only
  read the repository, and ends with a typed report.

## 0.5.0 (2026-10-28)

- `calyx prune --older-than DAYS [--dry-run]` deletes the runs that ended
  (finished or failed), and, with the journal in PostgreSQL, the blobs only
  they used (blobs younger than `CALYX_PRUNE_BLOB_MARGIN_S`, one hour by
  default, are kept).
- Windows: parallel `receive`s could lose a wait, because the C library
  writes in append mode as a seek and a write. Appends now take a lock.

## 0.4.1 (2026-10-28)

- The TLS stack updated for its security advisories; `cargo audit` runs in
  CI on every push and every week.

## 0.4.0 (2026-10-27)

- Windows, natively (no WSL): `calyx.exe`, `install.ps1`, and the fixes
  Windows showed (CRLF sources, non-UTF-8 MCP output, run ids from paths).

## 0.3.9 (2026-10-27)

- A production rehearsal (Stripe in test mode, Gemini, a signed approval,
  PostgreSQL, a `kill -9`, the worker), and the three things its first run
  found.

## 0.3.8 (2026-10-12)

- `calyx worker` runs each run in a process of its own: a long run no
  longer holds up the others (`--max`, 16 by default), and runs that cannot
  resume back off.
- Signed deliveries were refused about 1 time in 8 (a float that did not
  round-trip); fixed.

## 0.3.7 (2026-10-11)

- Policies (D36): rules every call of a tool must meet, checked before it
  goes out, whoever chose the call.
- Telemetry: OpenTelemetry traces and metrics for every run.
- Remote MCP servers over Streamable HTTP, with tokens from the environment.
- Signed deliveries: only allowed senders can answer a `receive`.
- `calyx serve --http`, with callers and tokens, each limited to its graphs.

## 0.3.6 (2026-10-10)

- Structured tool returns: only the declared fields are kept and checked.
- `unordered`, several MCP calls at once per server, `race first N`, `fork`,
  recursion with `decreases`, and `resource`.

## 0.3.5 (2026-10-10)

- Sagas: a race undoes what its losing branches wrote (`compensate`).
- Several machines: the journal, entities and `receive` in PostgreSQL, with
  TLS.

## 0.3.0 to 0.3.4 (2026-10-02 to 2026-10-09)

- Effect rules mechanized in Lean 4; `calyx check --tools` compares each
  declaration with the MCP server's annotations; batch writes that resume
  only what is missing; README and paper in English.

## 0.2.0 (2026-10-01)

- `rounds` and `race` (M9); model routers (M10).

## 0.1.0 (2026-10-01)

- Safe external writes (`write`, `write once`, `on_uncertain`, `requires`),
  sandboxes, entities, the pure layer, and durable `receive`.

## 0.0.1 (2026-10-01)

- Parallelism derived from the graph, agents, loops, `match`, `try`, a
  single binary and `calyx build`.
