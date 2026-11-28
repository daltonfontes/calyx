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

/// A judge: a graph as the score, which asks a model. It is a run with
/// its journal, it costs apart from the agent, and `--models` leaves its
/// model as it is. The agent's model has no provider: only `--models`
/// (`fake-other`) makes it answer.
const JUDGED: &str = r#"
model agent = "nowhere-agent"
model judge = "JUDGE"

type Grade:
    score: Float

prompt answer(q: Text) -> Text:
    """
    {q}
    """

prompt grade(expected: Text, got: Text) -> Grade:
    """
    Expected {expected}, got {got}.
    """

graph reply(q: Text) -> Text:
    return agent(answer(q))

graph judged(expected: Text, got: Text) -> Float:
    g = judge(grade(expected, got))
    return g.score

eval quality on reply:
    cases "judged.jsonl"
    score judged
"#;

fn judged(d: &Dir, judge: &str) {
    std::fs::write(d.0.join("j.clyx"), JUDGED.replace("JUDGE", judge)).unwrap();
    std::fs::write(
        d.0.join("judged.jsonl"),
        "{\"args\": {\"q\": \"hi\"}, \"expected\": \"hello\"}\n",
    )
    .unwrap();
}

#[test]
fn a_judge_is_a_graph_with_its_own_run_and_model() {
    let d = Dir::new("judge");
    judged(&d, "fake-judge");
    let out = json(&d.calyx(&["eval", "j.clyx", "--models", "fake-other", "--json"]));
    let r = &out[0]["results"][0];
    assert_eq!(r["model_calls"], 1.0);
    assert_eq!(r["judge"]["graph"], "judged");
    assert_eq!(r["judge"]["model_calls"], 1.0);
    let case = &r["cases"][0];
    assert!(case["grade"].is_number(), "{case}");
    // Both runs are in the journal, and replay: `--models` did not change
    // the program.
    for run in [&case["run"], &case["judge_run"]] {
        let replay = d.calyx(&["replay", run.as_str().unwrap()]);
        assert!(replay.status.success(), "{}", text(&replay.stderr));
    }
}

#[test]
fn models_leaves_the_judges_model_as_it_is() {
    let d = Dir::new("judge-kept");
    judged(&d, "nowhere-judge");
    let out = json(&d.calyx(&[
        "eval",
        "j.clyx",
        "--models",
        "fake-other",
        "--json",
        "--no-journal",
    ]));
    let case = &out[0]["results"][0]["cases"][0];
    assert!(case["answer"].is_string(), "the agent answered: {case}");
    let err = case["error"].as_str().unwrap();
    assert!(
        err.contains("nowhere-judge"),
        "the judge kept its model: {err}"
    );
}

#[test]
fn regrade_grades_the_last_answers_again_without_running_them() {
    let d = Dir::new("regrade");
    let first = json(&d.calyx(&["eval", "p.clyx", "--eval", "parity", "--json"]));
    let runs_before = std::fs::read_dir(d.0.join(".calyx/runs")).unwrap().count();
    assert_eq!(first[0]["results"][0]["passed"], 2);
    // A new score: every answer passes. The cases are the same, but for
    // one that is no longer in the file.
    std::fs::write(
        d.0.join("p.clyx"),
        PROGRAM.replace("return answer == expected", "return true"),
    )
    .unwrap();
    std::fs::write(
        d.0.join("cases.jsonl"),
        CASES.replace("{\"args\": {\"n\": 3}, \"expected\": \"Odd\"}\n", ""),
    )
    .unwrap();
    let o = d.calyx(&["eval", "p.clyx", "--eval", "parity", "--regrade"]);
    let out = text(&o.stdout);
    assert!(o.status.success(), "{out}{}", text(&o.stderr));
    assert!(out.contains("grading again the answers in"), "{out}");
    assert!(
        out.contains("1 answer(s) of cases no longer in cases.jsonl left out"),
        "{out}"
    );
    assert!(
        out.contains("score 1.00 (2/2 passed), 0 model call(s)"),
        "{out}"
    );
    // Nothing ran again.
    assert_eq!(
        std::fs::read_dir(d.0.join(".calyx/runs")).unwrap().count(),
        runs_before
    );
    // The regraded results are the last ones: a second regrade reads them.
    let again = json(&d.calyx(&["eval", "p.clyx", "--eval", "parity", "--regrade", "--json"]));
    assert!(again[0]["regraded"].is_string());
    assert_eq!(again[0]["results"][0]["passed"], 2);
}

#[test]
fn regrade_needs_results_and_no_models() {
    let d = Dir::new("regrade-none");
    let o = d.calyx(&["eval", "p.clyx", "--eval", "parity", "--regrade"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("has no results to grade again"));
    let o = d.calyx(&["eval", "p.clyx", "--regrade", "--models", "fake-a"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn jobs_run_cases_at_the_same_time_and_keep_their_order() {
    let d = Dir::new("jobs");
    std::fs::write(
        d.0.join("slow.clyx"),
        r#"
model m = "fake-slow-400"

prompt echo(q: Text) -> Text:
    """
    {q}
    """

graph reply(q: Text) -> Text:
    return m(echo(q))

def says(expected: Text, answer: Text) -> Bool:
    return expected in answer

eval slow on reply:
    cases "slow.jsonl"
    score says
"#,
    )
    .unwrap();
    let lines: String = (0..6)
        .map(|i| {
            format!(
                "{{\"name\": \"c{i}\", \"args\": {{\"q\": \"q{i}\"}}, \"expected\": \"q{i}\"}}\n"
            )
        })
        .collect();
    std::fs::write(d.0.join("slow.jsonl"), lines).unwrap();
    let time = |jobs: &str| {
        let t = std::time::Instant::now();
        let out = json(&d.calyx(&[
            "eval",
            "slow.clyx",
            "--jobs",
            jobs,
            "--json",
            "--no-journal",
        ]));
        (t.elapsed(), out)
    };
    let (one, a) = time("1");
    let (six, b) = time("6");
    // Six cases of 0.4 s: at least 2.4 s one at a time, about 0.4 s all
    // at once. Compared with each other, not with a clock, so a busy
    // machine slowing both does not fail it.
    assert!(one.as_secs_f64() > 2.3, "{one:?}");
    assert!(
        six.as_secs_f64() < one.as_secs_f64() * 0.6,
        "{six:?} against {one:?}"
    );
    for out in [&a, &b] {
        let cases = out[0]["results"][0]["cases"].as_array().unwrap();
        let names: Vec<&str> = cases.iter().map(|c| c["case"].as_str().unwrap()).collect();
        assert_eq!(names, ["c0", "c1", "c2", "c3", "c4", "c5"]);
        assert_eq!(out[0]["results"][0]["passed"], 6);
    }
}
