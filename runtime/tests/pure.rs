//! The pure layer (milestone M7): `def`, `true`/`false`, `[... for ...]`,
//! `in` and the built-in functions, run by the interpreter.

use calyx_runtime::{Config, RunOptions, run};
use serde_json::{Value, json};

fn eval(src: &str, args: Value) -> Value {
    let report = calyx_check::check("t.clyx", src);
    assert!(!report.has_errors(), "{}", report.render());
    let opts = RunOptions {
        config: Config::builtin(),
        ..RunOptions::default()
    };
    run(&report.ir.to_json(), "g", &args, opts).unwrap()
}

const DEFS: &str = r#"
type Contract:
    parties: List[Text]
    value: Float

def check(c: Contract) -> List[Text]:
    problems = []
    if len(c.parties) < 2:
        problems = problems + ["menos de duas partes"]
    if c.value <= 0:
        problems = problems + ["valor inválido"]
    elif c.value > 1000:
        note = "valor alto"
        problems = problems + [note]
    return problems

def grade(score: Nat) -> Text:
    label = "baixa"
    if score >= 80:
        label = "alta"
    elif score >= 50:
        label = "média"
    return label
"#;

#[test]
fn defs_give_names_new_values_and_branch() {
    let src = format!(
        "{DEFS}\ngraph g(parties: List[Text], value: Float) -> List[Text]:\n    return check(Contract(parties=parties, value=value))\n"
    );
    assert_eq!(
        eval(&src, json!({"parties": ["a"], "value": 5000})),
        json!(["menos de duas partes", "valor alto"])
    );
    assert_eq!(
        eval(&src, json!({"parties": ["a", "b"], "value": 0})),
        json!(["valor inválido"])
    );
    assert_eq!(
        eval(&src, json!({"parties": ["a", "b"], "value": 10})),
        json!([])
    );
}

#[test]
fn elif_chains_pick_the_first_that_holds() {
    let src = format!("{DEFS}\ngraph g(s: Nat) -> Text:\n    return grade(s)\n");
    assert_eq!(eval(&src, json!({"s": 90})), json!("alta"));
    assert_eq!(eval(&src, json!({"s": 60})), json!("média"));
    assert_eq!(eval(&src, json!({"s": 10})), json!("baixa"));
}

#[test]
fn comprehensions_membership_and_builtins() {
    let src = r#"
graph g(words: List[Text]) -> Text:
    short = [upper(w) for w in words if len(w) <= 4]
    lens = [len(w) for w in words]
    has = "rio" in words
    part = "ont" in "montanha"
    yes = true and not false
    first = join(take(words, 2), "+")
    trimmed = trim("  oi  ")
    total = sum(lens)
    low = lower("AÇÃO")
    return "{short}|{lens}|{has}|{part}|{yes}|{first}|{trimmed}|{total}|{low}"
"#;
    let out = eval(src, json!({"words": ["sol", "montanha", "rio", "ação"]}));
    let text = out.as_str().unwrap();
    assert!(text.starts_with("- SOL\n- RIO\n- AÇÃO|"), "{text}");
    assert!(
        text.contains("|true|true|true|sol+montanha|oi|18|"),
        "{text}"
    );
}

#[test]
fn entity_handlers_use_defs_and_comprehensions() {
    let src = r#"
type Fact:
    topic: Text
    content: Text

def matches(f: Fact, topic: Text) -> Bool:
    return lower(topic) in lower(f.topic)

entity Notes(key id: Text):
    state facts: List[Fact] = []

    on About(topic: Text) -> List[Text]:
        return [f.content for f in facts if matches(f, topic)]

    on Add(f: Fact):
        next facts = facts + [f]

graph g(id: Text) -> List[Text]:
    send Notes(id).Add(Fact(topic="Gatos", content="Pipoca"))
    send Notes(id).Add(Fact(topic="Cidade", content="Recife"))
    return ask Notes(id).About("gato")
"#;
    let dir = std::env::temp_dir().join(format!("calyx-pure-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let here = std::env::current_dir().unwrap();
    std::env::set_current_dir(&dir).unwrap();
    let out = eval(src, json!({"id": "x"}));
    std::env::set_current_dir(here).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out, json!(["Pipoca"]));
}

#[test]
fn the_remainder_has_the_sign_of_the_divisor() {
    let src = "graph g(a: Int, b: Int) -> Int:\n    return a % b\n";
    // As in Python: 7 % 3 == 1, -7 % 3 == 2, 7 % -3 == -2, -7 % -3 == -1.
    for (a, b, want) in [(7, 3, 1), (-7, 3, 2), (7, -3, -2), (-7, -3, -1), (6, 3, 0)] {
        assert_eq!(eval(src, json!({"a": a, "b": b})), json!(want), "{a} % {b}");
    }
    let report = calyx_check::check("t.clyx", src);
    let opts = RunOptions {
        config: Config::builtin(),
        ..RunOptions::default()
    };
    let err = run(&report.ir.to_json(), "g", &json!({"a": 1, "b": 0}), opts).unwrap_err();
    assert!(format!("{err:?}").contains("division by zero"), "{err:?}");
}

#[test]
fn maps_keep_the_order_keys_were_added_and_the_right_one_wins() {
    let src = r#"
type Seen:
    names: List[Text]
    values: List[Nat]
    merged: Map[Text, Nat]
    ana: Nat
    missing: Nat
    has_bia: Bool
    size: Nat

graph g(m: Map[Text, Nat]) -> Seen:
    merged = m + {"bia": 5, "ana": 9}
    return Seen(names = keys(merged), values = values(merged), merged = merged, ana = merged["ana"], missing = get(merged, "zé", 0), has_bia = "bia" in merged, size = len({}))
"#;
    assert_eq!(
        eval(src, json!({"m": {"ana": 3, "caio": 1}})),
        json!({
            "names": ["ana", "caio", "bia"],
            "values": [9, 1, 5],
            "merged": {"ana": 9, "caio": 1, "bia": 5},
            "ana": 9,
            "missing": 0,
            "has_bia": true,
            "size": 0,
        })
    );
    // A key given twice in one literal: its first place, its last value.
    let src = "graph g(x: Nat) -> List[Nat]:\n    m = {\"a\": 1, \"b\": 2, \"a\": x}\n    return values(m)\n";
    assert_eq!(eval(src, json!({"x": 7})), json!([7, 2]));
}

#[test]
fn a_missing_key_is_a_failure_that_try_catches() {
    let src = "graph g(m: Map[Text, Nat]) -> Nat:\n    return m[\"zé\"]\n";
    let report = calyx_check::check("t.clyx", src);
    let opts = RunOptions {
        config: Config::builtin(),
        ..RunOptions::default()
    };
    let err = run(&report.ir.to_json(), "g", &json!({"m": {"a": 1}}), opts).unwrap_err();
    assert!(
        format!("{err:?}").contains("the map has no key `zé`"),
        "{err:?}"
    );
}

#[test]
fn a_list_is_read_by_position_from_zero() {
    let src = "graph g(xs: List[Text], n: Int) -> Text:\n    return xs[n]\n";
    assert_eq!(
        eval(src, json!({"xs": ["a", "b", "c"], "n": 0})),
        json!("a")
    );
    assert_eq!(
        eval(src, json!({"xs": ["a", "b", "c"], "n": 2})),
        json!("c")
    );
    let report = calyx_check::check("t.clyx", src);
    for (n, said) in [(3, "no item 3 (it has 3)"), (-1, "no item -1")] {
        let opts = RunOptions {
            config: Config::builtin(),
            ..RunOptions::default()
        };
        let err = run(
            &report.ir.to_json(),
            "g",
            &json!({"xs": ["a", "b", "c"], "n": n}),
            opts,
        )
        .unwrap_err();
        assert!(format!("{err:?}").contains(said), "{err:?}");
    }
    // `try` catches it, as it does a missing key.
    let src = "graph g(xs: List[Nat]) -> Nat:\n    x = try:\n        xs[5]\n    return match x:\n        case Ok(v): v\n        case Failed(e): 0\n";
    assert_eq!(eval(src, json!({"xs": [1]})), json!(0));
}

#[test]
fn a_text_interpolates_any_pure_expression() {
    let src = r#"
type Order:
    id: Text
    total: Float

def label(xs: List[Text]) -> Text:
    return "{len(xs)} items, first {xs[0]}"

graph g(xs: List[Text], orders: List[Order], n: Nat) -> Text:
    total = sum([o.total for o in orders])
    return "{label(xs)}; {n + 1}; {total * 2}; {orders[0].id}; {xs[n % len(xs)]}; {[n, n]}"
"#;
    assert_eq!(
        eval(
            src,
            json!({"xs": ["a", "b", "c"], "orders": [{"id": "A1", "total": 10.5}, {"id": "A2", "total": 2}], "n": 4})
        ),
        json!("3 items, first a; 5; 25; A1; b; - 4\n- 4")
    );
}

#[test]
fn a_texts_interpolation_may_hold_texts_and_braces() {
    let src = r#"
graph g(names: List[Text]) -> Text:
    counts = {"done": 2}
    return "{counts["done"]} done; {join(names, ", ")}; {get({"a": 1}, "a", 0)}; {"many" if len(names) > 1 else "one"}; \{as is\}; a { b"
"#;
    assert_eq!(
        eval(src, json!({"names": ["ana", "bia"]})),
        json!("2 done; ana, bia; 1; many; {as is}; a { b")
    );
}

#[test]
fn built_ins_for_texts_and_numbers() {
    let src = r#"
type Out:
    parts: List[Text]
    replaced: Text
    starts: Bool
    ends: Bool
    rounded: Int
    cents: Float
    distance: Nat
    low: Nat
    high: Float
    first: Text
    sorted: List[Nat]
    backwards: List[Text]

graph g(csv: Text, scores: List[Nat], names: List[Text]) -> Out:
    return Out(parts = split(csv, ","), replaced = replace(csv, ",", "; "), starts = starts_with(csv, "a,"), ends = ends_with(csv, "x"), rounded = round(2.5), cents = round(12.34567, 2), distance = abs(-7), low = min(scores), high = max(1, 2.5, 2), first = min(names), sorted = sort(scores), backwards = reverse(names))
"#;
    assert_eq!(
        eval(
            src,
            json!({"csv": "a,b,,c", "scores": [5, 3, 9, 1], "names": ["bia", "ana", "caio"]})
        ),
        json!({
            "parts": ["a", "b", "", "c"], "replaced": "a; b; ; c", "starts": true, "ends": false,
            "rounded": 3, "cents": 12.35, "distance": 7, "low": 1, "high": 2.5, "first": "ana",
            "sorted": [1, 3, 5, 9], "backwards": ["caio", "ana", "bia"],
        })
    );
    // The smallest of nothing is a failure, which `try` catches.
    let src = "graph g(xs: List[Nat]) -> Nat:\n    x = try:\n        min(xs)\n    return match x:\n        case Ok(v): v\n        case Failed(e): 0\n";
    assert_eq!(eval(src, json!({"xs": []})), json!(0));
}

#[test]
fn slices_cut_lists_and_texts_as_python_does() {
    let src = r#"
type Out:
    tail: List[Int]
    head: List[Int]
    last: List[Int]
    middle: List[Int]
    past: List[Int]
    backwards: List[Int]
    first: Text
    end: Text
    inner: Text
    all: Text

graph g(xs: List[Int], t: Text) -> Out:
    return Out(tail = xs[1:], head = xs[:2], last = xs[-2:], middle = xs[1:-1], past = xs[9:], backwards = xs[3:1], first = t[:3], end = t[-3:], inner = t[2:4], all = t[:])
"#;
    assert_eq!(
        eval(src, json!({"xs": [1, 2, 3, 4], "t": "ação ok"})),
        json!({
            "tail": [2, 3, 4], "head": [1, 2], "last": [3, 4], "middle": [2, 3], "past": [],
            "backwards": [], "first": "açã", "end": " ok", "inner": "ão", "all": "ação ok",
        })
    );
}

#[test]
fn dates_are_read_moved_compared_and_counted() {
    let src = r#"
type Out:
    due: Date
    days: Int
    back: Int
    week: Nat
    late: Bool
    leap: Date
    new_year: Date
    sorted: List[Date]
    first: Date

graph g(delivered: Date, today: Date) -> Out:
    due = add_days(delivered, 30)
    return Out(due = due, days = days_between(delivered, today), back = days_between(today, delivered), week = weekday(today), late = today > due, leap = date("2024-02-29T10:00:00Z"), new_year = add_days(date("2024-12-31"), 1), sorted = sort([today, delivered]), first = min(today, delivered))
"#;
    assert_eq!(
        eval(
            src,
            json!({"delivered": "2026-11-01", "today": "2026-11-29"})
        ),
        json!({
            "due": "2026-12-01", "days": 28, "back": -28, "week": 7, "late": false,
            "leap": "2024-02-29", "new_year": "2025-01-01",
            "sorted": ["2026-11-01", "2026-11-29"], "first": "2026-11-01",
        })
    );
    // A day that does not exist is a failure, which `try` catches.
    for bad in ["2026-02-30", "2025-02-29", "2026-13-01", "29/11/2026", ""] {
        let src = format!(
            "graph g() -> Text:\n    x = try:\n        date(\"{bad}\")\n    return match x:\n        case Ok(d): \"{{d}}\"\n        case Failed(e): \"no\"\n"
        );
        assert_eq!(eval(&src, json!({})), json!("no"), "{bad}");
    }
}
