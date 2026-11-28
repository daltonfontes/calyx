//! `calyx eval`: runs the cases of a program's `eval`s and grades each
//! answer with the eval's `score`, a `def`.
//!
//! Each case is a run like any other, with its journal (so `calyx runs`,
//! `calyx replay` and Calyx Studio show what the agent did), unless
//! `--no-journal`. The score runs apart, without a journal: a pure function
//! of the case's `expected` and the graph's answer.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use super::{Mode, command, conforms, dir_of, load_config, read_source, runs, usage_error};

/// The graph that calls the score: added to the program only to grade.
const SCORER: &str = "calyx_eval_score_";

struct Flags {
    file: PathBuf,
    only: Option<String>,
    models: Vec<String>,
    fake_models: bool,
    config: Option<PathBuf>,
    min: Option<f64>,
    json: bool,
    no_journal: bool,
}

fn parse(args: &[String]) -> Result<Flags, ExitCode> {
    let mut file = None;
    let mut f = Flags {
        file: PathBuf::new(),
        only: None,
        models: Vec::new(),
        fake_models: false,
        config: None,
        min: None,
        json: false,
        no_journal: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--eval" => match it.next() {
                Some(n) => f.only = Some(n.clone()),
                None => return Err(usage_error("--eval expects the name of an eval")),
            },
            "--models" => match it.next() {
                Some(m) => {
                    f.models = m
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                None => return Err(usage_error("--models expects models, as `lite,flash`")),
            },
            "--config" => match it.next() {
                Some(c) => f.config = Some(PathBuf::from(c)),
                None => return Err(usage_error("--config expects a file")),
            },
            "--min" => match it.next().and_then(|m| m.parse::<f64>().ok()) {
                Some(m) if (0.0..=1.0).contains(&m) => f.min = Some(m),
                _ => return Err(usage_error("--min expects a score from 0 to 1, as `0.9`")),
            },
            "--fake-models" => f.fake_models = true,
            "--json" => f.json = true,
            "--no-journal" => f.no_journal = true,
            a if a.starts_with("--") => return Err(usage_error(&format!("unknown option `{a}`"))),
            a if file.is_none() => file = Some(PathBuf::from(a)),
            a => {
                return Err(usage_error(&format!(
                    "eval takes a single file, got `{a}` too"
                )));
            }
        }
    }
    match file {
        Some(p) => {
            f.file = p;
            Ok(f)
        }
        None => Err(usage_error("eval needs a file")),
    }
}

/// One case: where it is, its arguments and what the score expects.
struct Case {
    line: usize,
    name: String,
    args: Value,
    expected: Value,
}

/// Reads an eval's cases and checks each against the graph's parameters
/// and the score's `expected`, before any call is made.
fn read_cases(path: &Path, schema: &Value) -> Result<Vec<Case>, Vec<String>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return Err(vec![format!("cannot read `{}`: {e}", path.display())]),
    };
    let mut cases = Vec::new();
    let mut problems = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let where_ = format!("{}:{line_no}", path.display());
        let v: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                problems.push(format!("{where_}: not JSON: {e}"));
                continue;
            }
        };
        if let Err(e) = conforms(&v, schema) {
            problems.push(format!("{where_}: {e}"));
            continue;
        }
        cases.push(Case {
            line: line_no,
            name: v["name"]
                .as_str()
                .map_or_else(|| format!("line {line_no}"), str::to_owned),
            args: v["args"].clone(),
            expected: v.get("expected").cloned().unwrap_or(Value::Null),
        });
    }
    if cases.is_empty() && problems.is_empty() {
        problems.push(format!("{}: no cases", path.display()));
    }
    if problems.is_empty() {
        Ok(cases)
    } else {
        Err(problems)
    }
}

/// What one run of one case gave.
struct Outcome {
    case: usize,
    run: Option<String>,
    /// From 0 to 1; `None` when the run or the score failed.
    grade: Option<f64>,
    answer: Option<Value>,
    error: Option<String>,
    stats: Value,
}

/// The program with every model replaced by `id`.
fn with_model(ir: &Value, id: &str) -> String {
    let mut ir = ir.clone();
    if let Some(models) = ir["models"].as_array_mut() {
        for m in models {
            m["id"] = Value::String(id.to_owned());
        }
    }
    ir.to_string()
}

fn short(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let s = s.replace('\n', " ");
    if s.chars().count() > 120 {
        let cut: String = s.chars().take(117).collect();
        format!("{cut}...")
    } else {
        s
    }
}

fn num(stats: &Value, key: &str) -> f64 {
    stats[key].as_f64().unwrap_or(0.0)
}

pub fn eval(args: &[String]) -> ExitCode {
    let flags = match parse(args) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let source = match read_source(&flags.file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: cannot read `{}`: {e}", command(), flags.file.display());
            return ExitCode::from(2);
        }
    };
    let name = flags.file.display().to_string();
    let report = calyx_check::check(&name, &source);
    if report.has_errors() {
        print!("{}", report.render());
        return ExitCode::from(1);
    }
    let program = report.ir;
    let evals: Vec<&calyx_ir::Eval> = program
        .evals
        .iter()
        .filter(|e| flags.only.as_ref().is_none_or(|n| *n == e.name))
        .collect();
    if evals.is_empty() {
        return usage_error(&match &flags.only {
            Some(n) => format!("the program has no eval `{n}`"),
            None => "the program has no `eval` (see `eval name on graph:` in the spec)".to_owned(),
        });
    }
    let origin = super::Origin::File(flags.file.clone());
    let config = match load_config(&origin, flags.config.as_deref()) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let ir: Value = serde_json::from_str(&program.to_json()).unwrap_or_default();
    // `--models lite,flash`: a declared model's name stands for its id.
    let choices: Vec<(String, Option<String>)> = if flags.models.is_empty() {
        vec![(String::new(), None)]
    } else {
        flags
            .models
            .iter()
            .map(|m| {
                let id = program
                    .models
                    .iter()
                    .find(|d| d.name == *m)
                    .map_or_else(|| m.clone(), |d| d.id.clone());
                (m.clone(), Some(id))
            })
            .collect()
    };
    let program_path = std::fs::canonicalize(&flags.file).unwrap_or_else(|_| flags.file.clone());
    let mut all = Vec::new();
    let mut below = false;
    for ev in evals {
        let schema: Value = serde_json::from_str(&ev.case_schema).unwrap_or_default();
        let cases_path = dir_of(&flags.file).join(&ev.cases);
        let cases = match read_cases(&cases_path, &schema) {
            Ok(c) => c,
            Err(problems) => {
                for p in &problems {
                    eprintln!("{}: eval `{}`: {p}", command(), ev.name);
                }
                eprintln!(
                    "{}: each line is `{{\"args\": {{...}}{}}}`, with the arguments of graph `{}`",
                    command(),
                    if ev.expected.is_some() {
                        ", \"expected\": ..."
                    } else {
                        ""
                    },
                    ev.graph
                );
                return ExitCode::from(2);
            }
        };
        // The score, as a graph of its own next to the program.
        let wrapper = match &ev.expected {
            Some(e) => format!(
                "\n\ngraph {SCORER}(expected: {e}, answer: {}) -> {}:\n    return {}(expected, answer)\n",
                ev.answer, ev.grade, ev.score
            ),
            None => format!(
                "\n\ngraph {SCORER}(answer: {}) -> {}:\n    return {}(answer)\n",
                ev.answer, ev.grade, ev.score
            ),
        };
        let scored = calyx_check::check(&name, &format!("{source}{wrapper}"));
        if scored.has_errors() {
            print!("{}", scored.render());
            eprintln!("{}: eval `{}`: cannot build its score", command(), ev.name);
            return ExitCode::from(1);
        }
        let scorer_ir = scored.ir.to_json();
        if !flags.json {
            println!(
                "eval {} on {}: {} case(s){}, score {}",
                ev.name,
                ev.graph,
                cases.len(),
                if ev.repeat > 1 {
                    format!(" x {} runs", ev.repeat)
                } else {
                    String::new()
                },
                ev.score
            );
        }
        let mut per_model = Vec::new();
        for (label, id) in &choices {
            let ir_json = match id {
                Some(id) => with_model(&ir, id),
                None => ir.to_string(),
            };
            if !flags.json && !label.is_empty() {
                println!("\nmodel {label}");
            }
            let mut outcomes = Vec::new();
            for (ci, case) in cases.iter().enumerate() {
                for _ in 0..ev.repeat {
                    let run = (!flags.no_journal).then(runs::reserve_id);
                    let opts = calyx_runtime::RunOptions {
                        config: config.clone(),
                        fake_models: flags.fake_models,
                        trace: false,
                        journal: run.as_deref().map(runs::dir),
                        mode: Mode::New,
                        program: Some(program_path.clone()),
                        ..Default::default()
                    };
                    let (result, stats) =
                        calyx_runtime::run_with_stats(&ir_json, &ev.graph, &case.args, opts);
                    let mut o = Outcome {
                        case: ci,
                        run,
                        grade: None,
                        answer: None,
                        error: None,
                        stats,
                    };
                    match result {
                        Err(e) => o.error = Some(e),
                        Ok(answer) => {
                            let mut sargs = serde_json::Map::new();
                            if ev.expected.is_some() {
                                sargs.insert("expected".into(), case.expected.clone());
                            }
                            sargs.insert("answer".into(), answer.clone());
                            let sopts = calyx_runtime::RunOptions {
                                config: calyx_runtime::Config::builtin(),
                                ..Default::default()
                            };
                            match calyx_runtime::run(
                                &scorer_ir,
                                SCORER,
                                &Value::Object(sargs),
                                sopts,
                            ) {
                                Ok(Value::Bool(b)) => o.grade = Some(if b { 1.0 } else { 0.0 }),
                                Ok(Value::Number(n)) => {
                                    o.grade = Some(n.as_f64().unwrap_or(0.0).clamp(0.0, 1.0));
                                }
                                Ok(v) => o.error = Some(format!("the score gave {v}")),
                                Err(e) => o.error = Some(format!("the score failed: {e}")),
                            }
                            o.answer = Some(answer);
                        }
                    }
                    outcomes.push(o);
                }
            }
            let runs_n = outcomes.len() as f64;
            let mean = outcomes.iter().map(|o| o.grade.unwrap_or(0.0)).sum::<f64>() / runs_n;
            let passed = outcomes.iter().filter(|o| o.grade == Some(1.0)).count();
            let total = |k: &str| outcomes.iter().map(|o| num(&o.stats, k)).sum::<f64>();
            if flags.min.is_some_and(|m| mean < m) {
                below = true;
            }
            if !flags.json {
                for (ci, case) in cases.iter().enumerate() {
                    let mine: Vec<&Outcome> = outcomes.iter().filter(|o| o.case == ci).collect();
                    let ok = mine.iter().filter(|o| o.grade == Some(1.0)).count();
                    let grade = mine.iter().map(|o| o.grade.unwrap_or(0.0)).sum::<f64>()
                        / mine.len() as f64;
                    let mark = if ok == mine.len() { "ok  " } else { "FAIL" };
                    println!("  {mark} {:<24} {ok}/{}  {grade:.2}", case.name, mine.len());
                    if let Some(bad) = mine.iter().find(|o| o.grade != Some(1.0)) {
                        if let Some(e) = &bad.error {
                            println!("       failed: {}", short(&Value::String(e.clone())));
                        } else if let Some(a) = &bad.answer {
                            println!("       answer:   {}", short(a));
                            if ev.expected.is_some() {
                                println!("       expected: {}", short(&case.expected));
                            }
                        }
                        if let Some(r) = &bad.run {
                            println!(
                                "       run {r} (`{} replay {r}`, or Runs in `calyx studio`)",
                                command()
                            );
                        }
                    }
                }
                let usd = total("cost_usd");
                println!(
                    "  score {mean:.2} ({passed}/{} passed), {} model call(s), {} tokens{}, {:.1} s",
                    outcomes.len(),
                    total("model_calls"),
                    total("input_tokens") + total("output_tokens"),
                    if usd > 0.0 {
                        format!(", {usd:.4} USD")
                    } else {
                        String::new()
                    },
                    total("seconds")
                );
            }
            per_model.push(json!({
                "model": if label.is_empty() { Value::Null } else { json!(label) },
                "score": mean,
                "passed": passed,
                "runs": outcomes.len(),
                "model_calls": total("model_calls"),
                "tool_calls": total("tool_calls"),
                "input_tokens": total("input_tokens"),
                "output_tokens": total("output_tokens"),
                "cost_usd": total("cost_usd"),
                "seconds": total("seconds"),
                "cases": outcomes.iter().map(|o| json!({
                    "case": cases[o.case].name,
                    "line": cases[o.case].line,
                    "run": o.run,
                    "grade": o.grade,
                    "answer": o.answer,
                    "error": o.error,
                })).collect::<Vec<_>>(),
            }));
        }
        if !flags.json && per_model.len() > 1 {
            println!(
                "\n  {:<20} {:>6} {:>9} {:>7} {:>9} {:>9} {:>7}",
                "model", "score", "passed", "calls", "tokens", "USD", "s"
            );
            for m in &per_model {
                println!(
                    "  {:<20} {:>6.2} {:>9} {:>7} {:>9} {:>9.4} {:>7.1}",
                    m["model"].as_str().unwrap_or(""),
                    num(m, "score"),
                    format!("{}/{}", m["passed"], m["runs"]),
                    num(m, "model_calls"),
                    num(m, "input_tokens") + num(m, "output_tokens"),
                    num(m, "cost_usd"),
                    num(m, "seconds")
                );
            }
        }
        all.push(json!({
            "eval": ev.name,
            "graph": ev.graph,
            "cases": cases.len(),
            "repeat": ev.repeat,
            "results": per_model,
        }));
    }
    if flags.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&Value::Array(all)).unwrap_or_default()
        );
    }
    if below {
        if let Some(m) = flags.min {
            eprintln!("{}: a score is below --min {m}", command());
        }
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
