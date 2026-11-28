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
    regrade: bool,
    /// How many cases run at once, each in a process of its own.
    jobs: usize,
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
        regrade: false,
        jobs: 4,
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
            "--regrade" => f.regrade = true,
            "--jobs" => match it.next().and_then(|n| n.parse::<usize>().ok()) {
                Some(n) if (1..=64).contains(&n) => f.jobs = n,
                _ => {
                    return Err(usage_error(
                        "--jobs expects how many cases run at once, 1 to 64",
                    ));
                }
            },
            a if a.starts_with("--") => return Err(usage_error(&format!("unknown option `{a}`"))),
            a if file.is_none() => file = Some(PathBuf::from(a)),
            a => {
                return Err(usage_error(&format!(
                    "eval takes a single file, got `{a}` too"
                )));
            }
        }
    }
    if f.regrade && !f.models.is_empty() {
        return Err(usage_error(
            "--regrade grades the answers of the last eval again, with the models they came from: without --models",
        ));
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
    /// The judge's run, when the score is a graph.
    judge_run: Option<String>,
    /// From 0 to 1; `None` when the run or the score failed.
    grade: Option<f64>,
    answer: Option<Value>,
    error: Option<String>,
    stats: Value,
    /// What the judge cost: apart from what the agent cost.
    judge_stats: Value,
}

/// What `--models` asks in place of the program's models: every model id,
/// except the judge's (the answers change, the grader does not).
fn replacing(program: &calyx_ir::Program, id: &str, keep: &[usize]) -> Vec<(String, String)> {
    let kept: Vec<&str> = keep
        .iter()
        .filter_map(|&i| program.models.get(i).map(|m| m.id.as_str()))
        .collect();
    let mut out: Vec<(String, String)> = program
        .models
        .iter()
        .filter(|m| !kept.contains(&m.id.as_str()))
        .map(|m| (m.id.clone(), id.to_owned()))
        .collect();
    out.dedup();
    out
}

/// The models a graph asks, directly, through routers or through the
/// graphs it calls.
fn models_of(ir: &Value, graph: &str) -> Vec<usize> {
    fn walk(ir: &Value, v: &Value, seen: &mut Vec<usize>, out: &mut Vec<usize>) {
        match v {
            Value::Object(o) => {
                let idx = |k: &str| o.get(k).and_then(Value::as_u64).map(|i| i as usize);
                match o.get("k").and_then(Value::as_str) {
                    Some("model" | "agent") => out.extend(idx("model")),
                    Some("route") => {
                        if let Some(r) = idx("router") {
                            for m in ir["routers"][r]["models"].as_array().into_iter().flatten() {
                                out.extend(m.as_u64().map(|i| i as usize));
                            }
                        }
                    }
                    Some("graph") => {
                        if let Some(g) = idx("graph")
                            && !seen.contains(&g)
                        {
                            seen.push(g);
                            walk(ir, &ir["graphs"][g], seen, out);
                        }
                    }
                    _ => {}
                }
                for x in o.values() {
                    walk(ir, x, seen, out);
                }
            }
            Value::Array(xs) => xs.iter().for_each(|x| walk(ir, x, seen, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    let Some((i, g)) = ir["graphs"]
        .as_array()
        .and_then(|gs| gs.iter().enumerate().find(|(_, g)| g["name"] == graph))
    else {
        return out;
    };
    walk(ir, g, &mut vec![i], &mut out);
    out.sort_unstable();
    out.dedup();
    out
}

/// Where each eval's results are kept: `.calyx/evals/<eval>/<id>.json`.
const EVALS_DIR: &str = ".calyx/evals";

fn save_record(eval: &str, record: &Value) -> Option<PathBuf> {
    let dir = Path::new(EVALS_DIR).join(eval);
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{}.json", runs::new_id()));
    let text = serde_json::to_string_pretty(record).ok()?;
    std::fs::write(&path, text).ok()?;
    Some(path)
}

/// The last results of an eval, and where they are.
fn last_record(eval: &str) -> Option<(PathBuf, Value)> {
    let dir = Path::new(EVALS_DIR).join(eval);
    // The newest: by when it was written (two in one second have ids in
    // no order), then by name.
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let t = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (t, p)
        })
        .collect();
    files.sort();
    let (_, path) = files.pop()?;
    let v = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    Some((path, v))
}

/// What a process of `calyx eval` runs: one case, and its judge.
fn job(
    flags: &Flags,
    graph: &str,
    args: &Value,
    models: &[(String, String)],
    judge: Option<Value>,
) -> Value {
    json!({
        "file": flags.file,
        "config": flags.config,
        "fake_models": flags.fake_models,
        "journal": !flags.no_journal,
        "graph": graph,
        "args": args,
        "models": models,
        "judge": judge,
    })
}

/// Runs the jobs, `n` at a time, each in a process of its own (the
/// runtime runs one program at a time in a process). The answers come in
/// the jobs' order.
fn run_jobs(jobs: &[Value], n: usize) -> Vec<Value> {
    use std::io::Write;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("calyx"));
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Value>> = Mutex::new(vec![Value::Null; jobs.len()]);
    std::thread::scope(|scope| {
        for _ in 0..n.min(jobs.len()).max(1) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(j) = jobs.get(i) else { break };
                    let answer = std::process::Command::new(&exe)
                        .arg(WORKER)
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::piped())
                        .spawn()
                        .and_then(|mut child| {
                            if let Some(mut stdin) = child.stdin.take() {
                                let _ = stdin.write_all(j.to_string().as_bytes());
                            }
                            child.wait_with_output()
                        });
                    let v = match answer {
                        Ok(o) => serde_json::from_slice::<Value>(&o.stdout).unwrap_or_else(|_| {
                            let err = String::from_utf8_lossy(&o.stderr).trim().to_owned();
                            json!({"error": format!("the case's process stopped: {err}")})
                        }),
                        Err(e) => json!({"error": format!("cannot start a case's process: {e}")}),
                    };
                    if let Ok(mut out) = out.lock() {
                        out[i] = v;
                    }
                }
            });
        }
    });
    out.into_inner().unwrap_or_default()
}

/// The hidden command a case runs in: a job on stdin, its answer on stdout.
pub const WORKER: &str = "__eval-case";

pub fn worker() -> ExitCode {
    let mut input = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
    let reply = case_in_process(&input);
    println!("{reply}");
    ExitCode::SUCCESS
}

fn case_in_process(input: &str) -> Value {
    let Ok(j) = serde_json::from_str::<Value>(input) else {
        return json!({"error": "invalid job"});
    };
    let file = PathBuf::from(j["file"].as_str().unwrap_or_default());
    let source = match read_source(&file) {
        Ok(s) => s,
        Err(e) => return json!({"error": format!("cannot read `{}`: {e}", file.display())}),
    };
    let report = calyx_check::check_file(&file.display().to_string(), &file, &source, None);
    if report.has_errors() {
        return json!({"error": format!("the program does not check:\n{}", report.render())});
    }
    let ir = report.ir.to_json();
    let origin = super::Origin::File(file.clone());
    let config_path = j["config"].as_str().map(PathBuf::from);
    let Ok(config) = load_config(&origin, config_path.as_deref()) else {
        return json!({"error": "cannot load calyx.toml"});
    };
    let models: Vec<(String, String)> =
        serde_json::from_value(j["models"].clone()).unwrap_or_default();
    let journal = j["journal"].as_bool().unwrap_or(true);
    let program = std::fs::canonicalize(&file).unwrap_or(file);
    let one = |graph: &str, args: &Value| {
        let run = journal.then(runs::reserve_id);
        let opts = calyx_runtime::RunOptions {
            config: config.clone(),
            fake_models: j["fake_models"].as_bool().unwrap_or(false),
            journal: run.as_deref().map(runs::dir),
            mode: Mode::New,
            program: Some(program.clone()),
            models: models.clone(),
            ..Default::default()
        };
        let (result, stats) = calyx_runtime::run_with_stats(&ir, graph, args, opts);
        let mut v = json!({"run": run, "stats": stats});
        match result {
            Ok(a) => v["ok"] = a,
            Err(e) => v["error"] = json!(e),
        }
        v
    };
    let mut reply = one(j["graph"].as_str().unwrap_or_default(), &j["args"]);
    // The judge grades the answer in the same process, after it.
    if let (Some(answer), Some(judge)) = (
        reply.get("ok").cloned(),
        j.get("judge").filter(|x| !x.is_null()),
    ) {
        let mut args = serde_json::Map::new();
        if let Some(p) = judge["expected_param"].as_str() {
            args.insert(p.to_owned(), judge["expected"].clone());
        }
        args.insert(
            judge["answer_param"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            answer,
        );
        reply["judge"] = one(
            judge["graph"].as_str().unwrap_or_default(),
            &Value::Object(args),
        );
    }
    reply
}

/// A grade from what the score gave: `true` is 1, a number is cut to 0..1.
fn grade_of(v: Result<Value, String>) -> Result<f64, String> {
    match v {
        Ok(Value::Bool(b)) => Ok(if b { 1.0 } else { 0.0 }),
        Ok(Value::Number(n)) => Ok(n.as_f64().unwrap_or(0.0).clamp(0.0, 1.0)),
        Ok(v) => Err(format!("the score gave {v}")),
        Err(e) => Err(format!("the score failed: {e}")),
    }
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
    let report = calyx_check::check_file(&name, &flags.file, &source, None);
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
    // The IR's text as the compiler wrote it: parsed only to look into it,
    // never written again (another order of keys would be another request
    // for each call, and `replay` would refuse the run).
    let ir_text = program.to_json();
    let ir: Value = serde_json::from_str(&ir_text).unwrap_or_default();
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
        // A `def` grades through a graph of its own next to the program; a
        // judge is a graph already, with its own parameter names.
        let judge_params: Vec<String> = program
            .graphs
            .iter()
            .find(|g| ev.judge && g.name == ev.score)
            .map(|g| g.params.iter().map(|(n, _)| n.clone()).collect())
            .unwrap_or_default();
        let judge_models = if ev.judge {
            models_of(&ir, &ev.score)
        } else {
            Vec::new()
        };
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
        let scored = calyx_check::check_file(
            &name,
            &flags.file,
            &if ev.judge {
                source.clone()
            } else {
                format!("{source}{wrapper}")
            },
            None,
        );
        if scored.has_errors() {
            print!("{}", scored.render());
            eprintln!("{}: eval `{}`: cannot build its score", command(), ev.name);
            return ExitCode::from(1);
        }
        let scorer_ir = scored.ir.to_json();
        // `--regrade`: the answers of the last results, graded again.
        let previous = if flags.regrade {
            match last_record(&ev.name) {
                Some(p) => Some(p),
                None => {
                    eprintln!(
                        "{}: eval `{}` has no results to grade again (in {EVALS_DIR}/{}/): run `{} eval` without --regrade (and without --no-journal) first",
                        command(),
                        ev.name,
                        ev.name,
                        command()
                    );
                    return ExitCode::from(2);
                }
            }
        } else {
            None
        };
        let labels: Vec<(String, Option<String>)> = match &previous {
            Some((_, p)) => p["results"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| (r["model"].as_str().unwrap_or_default().to_owned(), None))
                .collect(),
            None => choices.clone(),
        };
        if let (Some((path, _)), false) = (&previous, flags.json) {
            println!(
                "grading again the answers in {} (no model call for the answers)",
                path.display()
            );
        }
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
        for (ri, (label, id)) in labels.iter().enumerate() {
            let ir_json = &ir_text;
            let models = id
                .as_deref()
                .map(|id| replacing(&program, id, &judge_models))
                .unwrap_or_default();
            if !flags.json && !label.is_empty() {
                println!("\nmodel {label}");
            }
            // Grades `answer` to `case` with the eval's score.
            let grade = |case: &Case, answer: &Value, o: &mut Outcome| {
                let graded = if ev.judge {
                    // The judge asks a model: a run with its journal, like
                    // the case's.
                    let names = &judge_params;
                    let mut jargs = serde_json::Map::new();
                    if ev.expected.is_some() {
                        jargs.insert(names[0].clone(), case.expected.clone());
                    }
                    jargs.insert(names.last().cloned().unwrap_or_default(), answer.clone());
                    o.judge_run = (!flags.no_journal).then(runs::reserve_id);
                    let jopts = calyx_runtime::RunOptions {
                        config: config.clone(),
                        fake_models: flags.fake_models,
                        journal: o.judge_run.as_deref().map(runs::dir),
                        program: Some(program_path.clone()),
                        models: models.clone(),
                        ..Default::default()
                    };
                    let (r, st) = calyx_runtime::run_with_stats(
                        ir_json,
                        &ev.score,
                        &Value::Object(jargs),
                        jopts,
                    );
                    o.judge_stats = st;
                    grade_of(r)
                } else {
                    let mut sargs = serde_json::Map::new();
                    if ev.expected.is_some() {
                        sargs.insert("expected".into(), case.expected.clone());
                    }
                    sargs.insert("answer".into(), answer.clone());
                    let sopts = calyx_runtime::RunOptions {
                        config: calyx_runtime::Config::builtin(),
                        ..Default::default()
                    };
                    grade_of(calyx_runtime::run(
                        &scorer_ir,
                        SCORER,
                        &Value::Object(sargs),
                        sopts,
                    ))
                };
                match graded {
                    Ok(g) => o.grade = Some(g),
                    Err(e) => o.error = Some(e),
                }
                o.answer = Some(answer.clone());
            };
            let mut outcomes = Vec::new();
            let mut gone = 0;
            let started = std::time::Instant::now();
            if let Some((_, p)) = &previous {
                // The same case: the same name and the same arguments.
                for c in p["results"][ri]["cases"].as_array().into_iter().flatten() {
                    let Some(ci) = cases.iter().position(|k| {
                        k.args == c["args"] && k.name == c["case"].as_str().unwrap_or_default()
                    }) else {
                        gone += 1;
                        continue;
                    };
                    let mut o = Outcome {
                        case: ci,
                        run: c["run"].as_str().map(str::to_owned),
                        judge_run: None,
                        grade: None,
                        answer: None,
                        error: None,
                        stats: Value::Null,
                        judge_stats: Value::Null,
                    };
                    match c.get("answer").filter(|a| !a.is_null()) {
                        Some(answer) => grade(&cases[ci], answer, &mut o),
                        None => o.error = c["error"].as_str().map(str::to_owned),
                    }
                    outcomes.push(o);
                }
                if gone > 0 && !flags.json {
                    println!(
                        "  {gone} answer(s) of cases no longer in {} left out",
                        ev.cases
                    );
                }
                if outcomes.is_empty() {
                    eprintln!(
                        "{}: eval `{}`: none of the last answers is of a case in {}",
                        command(),
                        ev.name,
                        ev.cases
                    );
                    return ExitCode::from(2);
                }
            }
            if previous.is_none() {
                // Every run of every case, `--jobs` at a time.
                let mut which = Vec::new();
                let mut jobs = Vec::new();
                for (ci, case) in cases.iter().enumerate() {
                    for _ in 0..ev.repeat {
                        let judge = ev.judge.then(|| {
                            json!({
                                "graph": ev.score,
                                "expected_param": ev.expected.as_ref().map(|_| judge_params[0].clone()),
                                "expected": case.expected,
                                "answer_param": judge_params.last(),
                            })
                        });
                        which.push(ci);
                        jobs.push(job(&flags, &ev.graph, &case.args, &models, judge));
                    }
                }
                for (ci, r) in which.into_iter().zip(run_jobs(&jobs, flags.jobs)) {
                    let mut o = Outcome {
                        case: ci,
                        run: r["run"].as_str().map(str::to_owned),
                        judge_run: r["judge"]["run"].as_str().map(str::to_owned),
                        grade: None,
                        answer: None,
                        error: None,
                        stats: r["stats"].clone(),
                        judge_stats: r["judge"]["stats"].clone(),
                    };
                    match (r.get("ok"), &r["judge"]) {
                        (None, _) => {
                            o.error =
                                Some(r["error"].as_str().unwrap_or("unknown failure").to_owned());
                        }
                        (Some(answer), Value::Null) => grade(&cases[ci], answer, &mut o),
                        (Some(answer), judged) => {
                            o.answer = Some(answer.clone());
                            let result = match judged.get("ok") {
                                Some(v) => Ok(v.clone()),
                                None => Err(judged["error"]
                                    .as_str()
                                    .unwrap_or("unknown failure")
                                    .to_owned()),
                            };
                            match grade_of(result) {
                                Ok(g) => o.grade = Some(g),
                                Err(e) => o.error = Some(e),
                            }
                        }
                    }
                    outcomes.push(o);
                }
            }
            let elapsed = started.elapsed().as_secs_f64();
            let runs_n = outcomes.len() as f64;
            let mean = outcomes.iter().map(|o| o.grade.unwrap_or(0.0)).sum::<f64>() / runs_n;
            let passed = outcomes.iter().filter(|o| o.grade == Some(1.0)).count();
            let total = |k: &str| outcomes.iter().map(|o| num(&o.stats, k)).sum::<f64>();
            let judged = |k: &str| outcomes.iter().map(|o| num(&o.judge_stats, k)).sum::<f64>();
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
                        if let Some(r) = &bad.judge_run {
                            println!("       judged in run {r}");
                        }
                    }
                }
                let usd = total("cost_usd");
                println!(
                    "  score {mean:.2} ({passed}/{} passed), {} model call(s), {} tokens{}, {:.1} s of runs in {elapsed:.1} s",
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
                if ev.judge {
                    let usd = judged("cost_usd");
                    println!(
                        "  judge {}: {} model call(s), {} tokens{}, {:.1} s",
                        ev.score,
                        judged("model_calls"),
                        judged("input_tokens") + judged("output_tokens"),
                        if usd > 0.0 {
                            format!(", {usd:.4} USD")
                        } else {
                            String::new()
                        },
                        judged("seconds")
                    );
                }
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
                "elapsed": elapsed,
                "judge": if ev.judge {
                    json!({
                        "graph": ev.score,
                        "model_calls": judged("model_calls"),
                        "input_tokens": judged("input_tokens"),
                        "output_tokens": judged("output_tokens"),
                        "cost_usd": judged("cost_usd"),
                        "seconds": judged("seconds"),
                    })
                } else {
                    Value::Null
                },
                "cases": outcomes.iter().map(|o| json!({
                    "case": cases[o.case].name,
                    "line": cases[o.case].line,
                    "args": cases[o.case].args,
                    "expected": cases[o.case].expected,
                    "run": o.run,
                    "judge_run": o.judge_run,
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
        let record = json!({
            "eval": ev.name,
            "graph": ev.graph,
            "score": ev.score,
            "cases": cases.len(),
            "repeat": ev.repeat,
            "regraded": previous.as_ref().map(|(p, _)| p.display().to_string()),
            "results": per_model,
        });
        // Kept, to grade again with `--regrade` (not without a journal:
        // nothing of the run is kept then).
        if !flags.no_journal
            && let Some(path) = save_record(&ev.name, &record)
            && !flags.json
        {
            println!("  results in {}", path.display());
        }
        all.push(record);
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
