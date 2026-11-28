//! `calyx eval`: each case of an `eval` is a run with its journal, graded
//! by the eval's `score`, a `def`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROGRAM: &str = r#"
type Kind = Even | Odd

graph classify(n: Nat) -> Kind:
    return Even if n % 2 == 0 else Odd

def right(expected: Kind, answer: Kind) -> Bool:
    return answer == expected

def half(answer: Kind) -> Float:
    return 0.5

eval parity on classify:
    cases "cases.jsonl"
    score right

eval partial on classify:
    cases "cases.jsonl"
    score half
    repeat 2
"#;

// The third case expects the wrong answer: it fails.
const CASES: &str = r#"{"name": "two", "args": {"n": 2}, "expected": "Even"}
{"args": {"n": 3}, "expected": "Odd"}

# a comment, and a blank line above
{"name": "five", "args": {"n": 5}, "expected": "Even"}
"#;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("calyx-eval-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("p.clyx"), PROGRAM).unwrap();
        std::fs::write(dir.join("cases.jsonl"), CASES).unwrap();
        Dir(dir)
    }

    fn calyx(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_calyx"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn json(o: &Output) -> serde_json::Value {
    assert!(o.status.success(), "{}{}", text(&o.stdout), text(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

#[test]
fn each_case_is_graded_and_its_run_kept() {
    let d = Dir::new("graded");
    let out = json(&d.calyx(&["eval", "p.clyx", "--eval", "parity", "--json"]));
    let r = &out[0]["results"][0];
    assert_eq!(out[0]["cases"], 3);
    assert_eq!(r["passed"], 2);
    assert_eq!(r["runs"], 3);
    assert!((r["score"].as_f64().unwrap() - 2.0 / 3.0).abs() < 1e-9);
    let cases = r["cases"].as_array().unwrap();
    assert_eq!(cases[0]["case"], "two");
    assert_eq!(cases[1]["case"], "line 2");
    assert_eq!(cases[2]["case"], "five");
    assert_eq!(cases[2]["line"], 5);
    assert_eq!(cases[2]["grade"], 0.0);
    assert_eq!(cases[2]["answer"], "Odd");
    // The failing case's run is in the journal, and replays.
    let run = cases[2]["run"].as_str().unwrap();
    assert!(
        d.0.join(".calyx/runs")
            .join(run)
            .join("journal.jsonl")
            .exists()
    );
    let replay = d.calyx(&["replay", run]);
    assert!(replay.status.success(), "{}", text(&replay.stderr));
    assert_eq!(text(&replay.stdout).trim(), "Odd");
}

#[test]
fn the_report_names_what_failed() {
    let d = Dir::new("report");
    let o = d.calyx(&["eval", "p.clyx", "--eval", "parity", "--no-journal"]);
    let out = text(&o.stdout);
    assert!(o.status.success(), "{out}{}", text(&o.stderr));
    assert!(
        out.contains("eval parity on classify: 3 case(s), score right"),
        "{out}"
    );
    assert!(out.contains("FAIL five"), "{out}");
    assert!(
        out.contains("answer:   Odd") && out.contains("expected: Even"),
        "{out}"
    );
    assert!(out.contains("score 0.67 (2/3 passed)"), "{out}");
    assert!(!d.0.join(".calyx/runs").exists());
}

#[test]
fn a_score_can_be_a_number_and_cases_repeat() {
    let d = Dir::new("partial");
    let out = json(&d.calyx(&[
        "eval",
        "p.clyx",
        "--eval",
        "partial",
        "--json",
        "--no-journal",
    ]));
    let r = &out[0]["results"][0];
    assert_eq!(r["runs"], 6);
    assert_eq!(r["passed"], 0);
    assert_eq!(r["score"], 0.5);
}

#[test]
fn min_fails_below_it() {
    let d = Dir::new("min");
    let args = [
        "eval",
        "p.clyx",
        "--eval",
        "parity",
        "--no-journal",
        "--min",
    ];
    let low = d.calyx(&[&args[..], &["0.5"]].concat());
    assert!(low.status.success(), "{}", text(&low.stderr));
    let high = d.calyx(&[&args[..], &["0.9"]].concat());
    assert_eq!(high.status.code(), Some(1));
    assert!(text(&high.stderr).contains("below --min 0.9"));
}

#[test]
fn cases_are_checked_before_any_run() {
    let d = Dir::new("cases");
    std::fs::write(
        d.0.join("cases.jsonl"),
        "{\"args\": {\"n\": -1}, \"expected\": \"Even\"}\n{\"args\": {\"n\": 2}, \"expected\": \"Zero\"}\n",
    )
    .unwrap();
    let o = d.calyx(&["eval", "p.clyx", "--eval", "parity"]);
    assert_eq!(o.status.code(), Some(2));
    let err = text(&o.stderr);
    assert!(
        err.contains("cases.jsonl:2: \"Zero\" is not one of"),
        "{err}"
    );
    assert!(
        !d.0.join(".calyx/runs").exists(),
        "no run before the cases check"
    );
}

#[test]
fn models_are_compared() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/evals/triagem.clyx")
        .canonicalize()
        .unwrap();
    let d = Dir::new("models");
    let o = d.calyx(&[
        "eval",
        example.to_str().unwrap(),
        "--models",
        "fake-a,fake-b",
        "--no-journal",
        "--json",
    ]);
    let out = json(&o);
    let results = out[0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["model"], "fake-a");
    assert_eq!(results[1]["model"], "fake-b");
    for r in results {
        assert_eq!(r["runs"], 12);
        assert_eq!(r["model_calls"], 12.0);
        assert!(r["input_tokens"].as_f64().unwrap() > 0.0);
    }
}
