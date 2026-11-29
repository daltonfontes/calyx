//! The `calyx` command-line tool.
//!
//! Exit codes: 0 = ok, 1 = the program has errors, 2 = usage or I/O error,
//! 3 = the execution failed, 4 = the run waits for a message (`receive`).

mod bundle;
mod eval;
mod lsp;
mod runs;
mod serve;
mod studio;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;
use std::time::Instant;

use calyx_runtime::Mode;

const USAGE: &str = "\
usage: calyx <command> [options]

commands:
  check <file.clyx> [--format human|json] [--time] [--ir | --ir-json]
                   [--tools [--probe] [--config FILE]]
      Verify a program without generating code.
      --tools also starts the MCP server of each tool (from calyx.toml) and
      compares the tool's declared effect with what the server says about
      it (`readOnlyHint`, `idempotentHint`): a `read` the server does not
      call read-only (W0701), a `write` without key it does not call
      idempotent (W0702), a keyed `write` its server says ignores keys
      (W0703), a tool with no server (E0701-E0703).
      --probe also tests every keyed `write` that has a `probe` in
      calyx.toml: two calls with the same key, then a count of the effects
      with a read tool. More than one effect is an error (E0704). It makes
      real writes: use it only against a service's test environment.
      --ir prints the compiled graph template when there are no errors;
      --ir-json prints it in the JSON form the runtime loads.
  run <file.clyx> [--graph NAME] [--fake-models] [--quiet] [--config FILE]
                 [--no-journal] [--deterministic] [--budget USD] [--PARAM VALUE ...]
      Check and run a graph. Each parameter of the graph is passed as
      `--name value` (e.g. --topic \"energia solar\"); lists and records
      as JSON, or `@file.json` to read the JSON from a file. Every call is
      recorded in the run's journal, in .calyx/runs/<id>/.
      --graph chooses the graph (default: the only one, or `main`).
      --fake-models answers every model call with fake values shaped by the
      prompt's type, with no network or API key.
      --quiet hides the trace (one line per node and effect, on stderr).
      --config uses this calyx.toml instead of looking for one next to the
      program and in its parent directories.
      --no-journal runs without a journal (nothing can be resumed).
      --deterministic runs one call at a time, always in the same order.
      --budget replaces the program's budget (in USD).
      Independent calls run in parallel, up to the graph's `limits threads`
      (8 by default).
  eval <file.clyx> [--eval NAME] [--models M1,M2] [--fake-models] [--min SCORE]
                  [--json] [--no-journal] [--regrade] [--jobs N] [--config FILE]
      Run the cases of the program's `eval`s and grade each answer with the
      eval's `score` (a `def`). Each case is a run with its journal: a case
      that fails names its run, to see in `replay` or `calyx studio`.
      --models runs every case once per model (a declared model's name, or
      an id), with every model of the program replaced by it, and compares.
      --min fails (exit 1) when a score is below it, e.g. `--min 0.9` in CI.
      --json prints the results as JSON.
      --jobs runs N cases at once (4 by default), each in a process.
      Results are kept in .calyx/evals/<eval>/; --regrade grades the
      answers of the last ones again with the score as it is now, without
      running the cases (a judge is asked again).
  serve <file.clyx> [--http ADDR] [--fake-models] [--config FILE]
      Serve the program over MCP (stdio): each graph is a tool, for any MCP
      client (Claude Desktop, an IDE, another agent). A graph that writes is
      annotated `idempotencyKeyHint`, and keeps it: a call with an
      idempotency key (`idempotencyKey`, or `calyx/idempotency_key` in
      `_meta`) is tied to one run; the same key returns its answer, or
      resumes it if it did not finish, instead of running it again.
      --http ADDR serves it over HTTP (Streamable HTTP, at /mcp) to the
      callers in calyx.toml (`[serve.callers.NAME]`, with `token_env`,
      `graphs` and `sandboxes`): each sees and calls only its graphs, with
      its own keys, and lends as a `Sandbox` only the directories inside its
      `sandboxes`.
      With `tls_cert` and `tls_key` (PEM files) in [serve], over HTTPS;
      without them, plain HTTP: use 127.0.0.1, or a proxy with TLS.
  studio [folder | file.clyx] [--port N] [--no-open]
      Open Calyx Studio in the browser, on a folder (the current one by
      default): create programs (from examples), import, rename, delete and
      download them, and see each one's graphs next to its code (each step,
      what it calls, its effect, what it waits for), with its problems as
      you type. Run a graph from there and see each step's calls, tokens
      and answers; reopen past runs, resume them, and deliver the messages
      a `receive` waits for; serve it over MCP and call its tools. Edit there or in your editor: the page follows the files.
      Serves http://127.0.0.1:4180/ (or the next free port), for this
      machine only, and touches only the .clyx files inside the folder.
  worker [--fake-models] [--quiet] [--config FILE] [--every SECONDS] [--max N]
         [--once]
      With the journal in PostgreSQL (CALYX_DATABASE_URL), several machines
      share the runs: any of them lists, resumes or replays any run, and a
      run is run by one process at a time. The worker takes over every run
      whose process died (no end in its journal, no process holding it)
      and finishes it, and resumes every waiting run whose message arrived
      or whose deadline passed (as `tick` does), checking again every few
      seconds (5 by default). Each run it takes is a process of its own; a
      long one does not hold up the others, and at most N run at once
      (--max, 16 by default). --once takes what there is to take now and
      waits for it to end. Entities and the waits and messages of
      `receive` are in the database too; programs with sandboxes (a
      directory on one machine) are refused with the journal in PostgreSQL.
  resume <run> [--fake-models] [--quiet] [--config FILE] [--budget USD]
               [--uncertain done|done=ANSWER|retry|failed]
      Continue an interrupted or failed run. Calls already in its journal
      are taken from it, not made (or paid for) again. --budget raises the
      budget of a run that used it up. --uncertain says what happened to
      `write once` calls of unknown outcome (after you checked): `done`
      (it happened), `retry` (it did not: make it) or `failed`; without
      it, each tool's `on_uncertain` decides. For a tool that returns
      something, `done=ANSWER` gives its answer (what you found it made):
      JSON, or else taken as text, e.g. `done=post-123`.
      A run started by another version of Calyx goes to that version's
      binary when it is kept (~/.calyx/versions/<version>/calyx, as
      install.sh leaves it; or $CALYX_VERSIONS_DIR); without it, this
      version resumes it only if it compiles the program the same way.
  replay <run> [--quiet]
      Run again using only the journal: no model or tool is called.
  runs
      List the runs in .calyx/runs.
  prune --older-than DAYS [--dry-run]
      Delete the runs that ended (finished or failed) more than DAYS days
      ago: their journal, their files and, with the journal in PostgreSQL,
      the large answers no other run refers to. Runs that wait, were
      interrupted or are running are kept, whatever their age, and so are
      entities and the keys of `calyx serve` (a key keeps its answer).
      A failed run that is deleted can no longer be resumed.
      --dry-run lists what would be deleted, and deletes nothing.
  deliver <run> <Message> <json> [--as NAME [--key FILE]] [--config FILE]
      Deliver a message to a run waiting on `receive Message`: checked
      against the message's type, then given to the oldest such receive.
      Continue the run with `calyx resume <run>` or `calyx tick`.
      --as signs it with NAME's key (`calyx keys new`); a message type
      limited in calyx.toml (`[messages.M] senders = [...]`) is only taken
      signed by one of its senders.
  keys new <name>
      Make a key pair to sign deliveries: the private key goes to
      ~/.calyx/keys/ (or $CALYX_KEYS_DIR); the public key, printed, goes
      to `[senders]` in calyx.toml.
  lsp
      A language server over stdio, for editors: the diagnostics of
      `calyx check` as you type, the outline of a file, go to definition
      and hover. Editors start it on their own (see editors/ in the repo).
  login <tool> [--config FILE] [--no-browser]
      Log in to a remote MCP server that takes OAuth (`oauth` in the
      tool's calyx.toml entry): opens the browser on its authorization
      server (or, with --no-browser, prints the address to open), and keeps
      the tokens in ~/.calyx/oauth/ (or $CALYX_OAUTH_DIR), readable only by
      you. Runs refresh them when they expire, with no one there. Tools on
      the same url share one login.
  logout <tool> [--config FILE]
      Forget the tokens kept for that tool's server.
  tick [--fake-models] [--quiet] [--config FILE]
      Resume every waiting run that got a message or whose deadline passed.
      Meant for a scheduler such as cron: no server is needed.
  build <file.clyx> [-o FILE] [--graph NAME] [--config FILE | --no-config]
      Check a program and write a standalone executable that runs it: a
      copy of this binary with the program (and its calyx.toml) inside.
      It needs neither Calyx nor a C compiler where it runs; graph
      parameters become its options (`./research --topic ...`).
      -o names the executable (default: the file's name without .clyx,
      with .exe on Windows).
      --graph chooses the graph it runs (default: the only one, or `main`).
      --no-config leaves the calyx.toml out.
  version
      Print the version.
";

/// How the user calls this binary in messages: `calyx`, or the name of a
/// built program.
static COMMAND: OnceLock<String> = OnceLock::new();

fn command() -> &'static str {
    COMMAND.get().map_or("calyx", String::as_str)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some((exe, bundle)) = bundle::current() {
        return built(exe, bundle, &args);
    }
    match args.first().map(String::as_str) {
        Some("check") => check(&args[1..]),
        Some("run") => run(&args[1..]),
        Some("build") => build(&args[1..]),
        Some("resume") => rerun(&args[1..], Mode::Resume),
        Some("replay") => rerun(&args[1..], Mode::Replay),
        Some("runs") => list_runs(),
        Some("prune") => prune(&args[1..]),
        Some("deliver") => deliver(&args[1..]),
        Some("keys") => keys(&args[1..]),
        Some("login") => login(&args[1..], true),
        Some("logout") => login(&args[1..], false),
        Some("tick") => tick(&args[1..]),
        Some("serve") => serve::serve(&args[1..]),
        Some("lsp") => lsp::lsp(&args[1..]),
        Some("studio") => studio::studio(&args[1..]),
        Some("eval") => eval::eval(&args[1..]),
        Some(eval::WORKER) => eval::worker(),
        Some("worker") => worker(&args[1..]),
        Some("version" | "--version" | "-V") => {
            println!("calyx {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// A binary made by `calyx build`: runs the program inside it.
fn built(exe: PathBuf, bundle: bundle::Bundle, args: &[String]) -> ExitCode {
    let name = exe.file_name().map_or_else(
        || "program".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let _ = COMMAND.set(name);
    let origin = Origin::Bundle(exe, bundle);
    match args.first().map(String::as_str) {
        Some("resume") => rerun(&args[1..], Mode::Resume),
        Some("replay") => rerun(&args[1..], Mode::Replay),
        Some("runs") => list_runs(),
        Some("deliver") => deliver(&args[1..]),
        Some("tick") => tick(&args[1..]),
        Some("--version" | "-V") => {
            println!("{} (calyx {})", command(), env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") => {
            print!("{}", built_usage(&origin));
            ExitCode::SUCCESS
        }
        _ => match parse_run(args, false) {
            Ok((_, flags)) => start(origin, flags),
            Err(code) => code,
        },
    }
}

fn built_usage(origin: &Origin) -> String {
    let Origin::Bundle(_, b) = origin else {
        return USAGE.to_owned();
    };
    let params = compile(origin)
        .ok()
        .and_then(|p| p.graphs.into_iter().find(|g| g.name == b.graph))
        .map(|g| {
            g.params
                .iter()
                .map(|(p, ty)| format!(" --{p} <{ty}>"))
                .collect::<String>()
        })
        .unwrap_or_default();
    let cmd = command();
    format!(
        "\
usage: {cmd}{params} [options]
       {cmd} resume <run> | replay <run> | runs

Runs graph `{graph}` of {file}, built with calyx {version}.
Values that are lists or records are written as JSON.

options:
  --fake-models     answer model calls with fake values (no network, no key)
  --quiet           hide the trace
  --config FILE     use this calyx.toml instead of the one built in
  --no-journal      run without a journal (nothing can be resumed)
  --deterministic   one call at a time, always in the same order
  --budget USD      replace the program's budget

resume also takes --uncertain done|done=ANSWER|retry|failed (see `calyx help`).
",
        graph = b.graph,
        file = b.file,
        version = env!("CARGO_PKG_VERSION"),
    )
}

fn check(args: &[String]) -> ExitCode {
    let mut file = None;
    let mut json = false;
    let mut time = false;
    let mut ir = false;
    let mut ir_json = false;
    let mut tools = false;
    let mut probe = false;
    let mut config_path = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--tools" => tools = true,
            "--probe" => {
                tools = true;
                probe = true;
            }
            "--config" => match it.next() {
                Some(c) => config_path = Some(PathBuf::from(c)),
                None => return usage_error("--config expects a file"),
            },
            "--format" => match it.next().map(String::as_str) {
                Some("json") => json = true,
                Some("human") => json = false,
                _ => return usage_error("--format expects `human` or `json`"),
            },
            "--time" => time = true,
            "--ir" => ir = true,
            "--ir-json" => ir_json = true,
            a if a.starts_with('-') => return usage_error(&format!("unknown option `{a}`")),
            a if file.is_none() => file = Some(a.to_owned()),
            _ => return usage_error("check takes a single file"),
        }
    }
    let Some(file) = file else {
        return usage_error("check needs a file");
    };
    let text = match read_source(Path::new(&file)) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("calyx: cannot read `{file}`: {e}");
            return ExitCode::from(2);
        }
    };

    let started = Instant::now();
    let report = calyx_check::check_file(&file, Path::new(&file), &text, None);
    let elapsed = started.elapsed();

    if json {
        println!("{}", report.to_json());
    } else if !report.diagnostics.is_empty() {
        print!("{}", report.render());
    }
    if ir && !report.has_errors() {
        print!("{}", report.ir);
    }
    if ir_json && !report.has_errors() {
        println!("{}", report.ir.to_json());
    }
    if time {
        eprintln!("checked in {:.3} ms", elapsed.as_secs_f64() * 1000.0);
    }
    if report.has_errors() {
        return ExitCode::from(1);
    }
    if tools {
        let origin = Origin::File(PathBuf::from(&file));
        let config = match load_config(&origin, config_path.as_deref()) {
            Ok(c) => c,
            Err(code) => return code,
        };
        let declared = calyx_runtime::annotations::declared(&report.ir.to_json());
        let mut findings = calyx_runtime::annotations::inspect(&config, &declared);
        if probe {
            let (probed, more) = calyx_runtime::annotations::probe(&config, &declared);
            for p in probed.iter().filter(|p| p.effects == 1) {
                println!(
                    "probe: tool `{}` applied a repeated key once (key `{}`)",
                    p.tool, p.key
                );
            }
            findings.extend(more);
        }
        for f in &findings {
            print!("{}", f.render());
        }
        if findings.iter().any(|f| f.error) {
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

/// Where a program comes from.
enum Origin {
    File(PathBuf),
    /// A binary made by `calyx build` (D35), and the program inside it.
    Bundle(PathBuf, bundle::Bundle),
}

impl Origin {
    /// A `.clyx` file, or a built binary (a run's journal names either).
    fn open(path: &Path) -> Origin {
        match bundle::read(path) {
            Some(b) => Origin::Bundle(path.to_path_buf(), b),
            None => Origin::File(path.to_path_buf()),
        }
    }

    fn path(&self) -> &Path {
        match self {
            Origin::File(p) | Origin::Bundle(p, _) => p,
        }
    }
}

/// The options of `calyx run` (and of a built binary).
#[derive(Default)]
struct RunFlags {
    graph: Option<String>,
    config_path: Option<PathBuf>,
    fake_models: bool,
    quiet: bool,
    no_journal: bool,
    deterministic: bool,
    budget_usd: Option<f64>,
    values: Vec<(String, String)>,
}

/// Parses run options; with `with_file`, also the program's file.
fn parse_run(args: &[String], with_file: bool) -> Result<(Option<PathBuf>, RunFlags), ExitCode> {
    let mut file = None;
    let mut f = RunFlags::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--graph" => match it.next() {
                Some(g) => f.graph = Some(g.clone()),
                None => return Err(usage_error("--graph expects a name")),
            },
            "--config" => match it.next() {
                Some(c) => f.config_path = Some(PathBuf::from(c)),
                None => return Err(usage_error("--config expects a file")),
            },
            "--fake-models" => f.fake_models = true,
            "--quiet" => f.quiet = true,
            "--no-journal" => f.no_journal = true,
            "--deterministic" => f.deterministic = true,
            "--budget" => match it.next().map(|b| parse_budget(b)) {
                Some(Ok(b)) => f.budget_usd = Some(b),
                Some(Err(e)) => return Err(usage_error(&e)),
                None => return Err(usage_error("--budget expects an amount in USD")),
            },
            a if a.starts_with("--") => match it.next() {
                Some(v) => f.values.push((a[2..].to_owned(), v.clone())),
                None => return Err(usage_error(&format!("`{a}` expects a value"))),
            },
            a if with_file && file.is_none() => file = Some(PathBuf::from(a)),
            a if with_file => {
                return Err(usage_error(&format!(
                    "run takes a single file, got `{a}` too"
                )));
            }
            a => return Err(usage_error(&format!("unexpected `{a}`"))),
        }
    }
    Ok((file, f))
}

fn run(args: &[String]) -> ExitCode {
    match parse_run(args, true) {
        Ok((Some(file), flags)) => start(Origin::File(file), flags),
        Ok((None, _)) => usage_error("run needs a file"),
        Err(code) => code,
    }
}

/// The graph to run: the one asked for, the only one, or `main`.
fn choose_graph(program: &calyx_ir::Program, asked: Option<String>) -> Result<String, ExitCode> {
    let names: Vec<&str> = program.graphs.iter().map(|g| g.name.as_str()).collect();
    let graph = match asked {
        Some(g) => g,
        None if names.len() == 1 => names[0].to_owned(),
        None if names.contains(&"main") => "main".to_owned(),
        None => {
            return Err(usage_error(&format!(
                "the program has several graphs ({}); choose one with --graph",
                names.join(", ")
            )));
        }
    };
    if !names.contains(&graph.as_str()) {
        return Err(usage_error(&format!("the program has no graph `{graph}`")));
    }
    Ok(graph)
}

/// Starts a new run.
fn start(origin: Origin, flags: RunFlags) -> ExitCode {
    let program = match compile(&origin) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let asked = match (&origin, flags.graph) {
        (_, Some(g)) => Some(g),
        (Origin::Bundle(_, b), None) => Some(b.graph.clone()),
        (Origin::File(_), None) => None,
    };
    let graph = match choose_graph(&program, asked) {
        Ok(g) => g,
        Err(code) => return code,
    };
    let g = program
        .graphs
        .iter()
        .find(|g| g.name == graph)
        .expect("choose_graph checked it");

    // Each `--param value` becomes a value of the parameter's type.
    let mut args = serde_json::Map::new();
    for (name, raw) in &flags.values {
        let Some((_, ty)) = g.params.iter().find(|(p, _)| p == name) else {
            let params: Vec<&str> = g.params.iter().map(|(p, _)| p.as_str()).collect();
            return usage_error(&format!(
                "graph `{graph}` has no parameter `{name}` (parameters: {})",
                params.join(", ")
            ));
        };
        match parse_arg(ty, raw) {
            Ok(v) => {
                args.insert(name.clone(), v);
            }
            Err(e) => return usage_error(&format!("--{name}: {e}")),
        }
    }
    for (p, ty) in &g.params {
        if !args.contains_key(p) {
            return usage_error(&format!("missing --{p} (a `{ty}`) for graph `{graph}`"));
        }
    }

    let config = match load_config(&origin, flags.config_path.as_deref()) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let id = (!flags.no_journal).then(runs::reserve_id);
    let path = origin.path();
    let opts = calyx_runtime::RunOptions {
        config,
        fake_models: flags.fake_models,
        trace: !flags.quiet,
        journal: id.as_deref().map(runs::dir),
        mode: Mode::New,
        program: Some(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())),
        deterministic: flags.deterministic,
        budget_usd: flags.budget_usd,
        uncertain: None,
        uncertain_value: None,
        models: Vec::new(),
    };
    if let Some(id) = &id {
        eprintln!("{}: run {id}", command());
    }
    execute(
        &program,
        &graph,
        serde_json::Value::Object(args),
        opts,
        id.as_deref(),
    )
}

/// `calyx build`: a standalone executable for one graph of a program.
fn build(args: &[String]) -> ExitCode {
    let mut file = None;
    let mut out = None;
    let mut graph = None;
    let mut config_path = None;
    let mut no_config = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--output" => match it.next() {
                Some(o) => out = Some(PathBuf::from(o)),
                None => return usage_error("-o expects a file"),
            },
            "--graph" => match it.next() {
                Some(g) => graph = Some(g.clone()),
                None => return usage_error("--graph expects a name"),
            },
            "--config" => match it.next() {
                Some(c) => config_path = Some(PathBuf::from(c)),
                None => return usage_error("--config expects a file"),
            },
            "--no-config" => no_config = true,
            a if a.starts_with('-') => return usage_error(&format!("unknown option `{a}`")),
            a if file.is_none() => file = Some(PathBuf::from(a)),
            _ => return usage_error("build takes a single file"),
        }
    }
    let Some(file) = file else {
        return usage_error("build needs a file");
    };
    if no_config && config_path.is_some() {
        return usage_error("--config and --no-config exclude each other");
    }
    let origin = Origin::File(file.clone());
    let program = match compile(&origin) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let graph = match choose_graph(&program, graph) {
        Ok(g) => g,
        Err(code) => return code,
    };
    // The calyx.toml goes in as text; it holds no secrets (keys come from
    // the environment, `key_env`). Check it now rather than at run time.
    let config_file = match config_path {
        _ if no_config => None,
        Some(p) => Some(p),
        None => calyx_runtime::Config::find(dir_of(&file)),
    };
    let config = match &config_file {
        None => None,
        Some(p) => match std::fs::read_to_string(p)
            .map_err(|e| format!("cannot read `{}`: {e}", p.display()))
            .and_then(|text| {
                calyx_runtime::Config::parse(&text, Path::new("."))
                    .map_err(|e| format!("{}: {e}", p.display()))?;
                Ok(text)
            }) {
            Ok(text) => Some(text),
            Err(e) => {
                eprintln!("calyx: {e}");
                return ExitCode::from(2);
            }
        },
    };
    // `research.clyx` → `./research`.
    // On Windows, an executable is a `.exe`.
    let out = out.unwrap_or_else(|| {
        let mut name = file.file_stem().unwrap_or(file.as_os_str()).to_owned();
        name.push(std::env::consts::EXE_SUFFIX);
        PathBuf::from(name)
    });
    let runtime = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("calyx: cannot find the calyx executable: {e}");
            return ExitCode::from(2);
        }
    };
    let bundle = bundle::Bundle {
        file: file.file_name().map_or_else(
            || file.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        // With what it imports: the binary needs no file beside it.
        source: compile_report(&Origin::File(file.clone()))
            .map(|r| r.source.text)
            .unwrap_or_default(),
        graph: graph.clone(),
        config,
    };
    if let Err(e) = bundle::write(&runtime, &bundle, &out) {
        eprintln!("calyx: {e}");
        return ExitCode::from(2);
    }
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    let shown = if out.components().count() == 1 {
        format!("./{}", out.display())
    } else {
        out.display().to_string()
    };
    println!(
        "built {shown} ({:.1} MB): runs graph `{graph}`{}",
        size as f64 / 1_048_576.0,
        match &config_file {
            Some(p) => format!(", with {}", p.display()),
            None => String::new(),
        }
    );
    println!("try `{shown} --help`");
    ExitCode::SUCCESS
}

/// `calyx resume <id>` and `calyx replay <id>`.
fn rerun(args: &[String], mode: Mode) -> ExitCode {
    let mut id = None;
    let mut config_path = None;
    let mut fake_models = false;
    let mut quiet = false;
    let mut deterministic = false;
    let mut budget_usd = None;
    let mut uncertain = None;
    let mut uncertain_value = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--config" => match it.next() {
                Some(c) => config_path = Some(PathBuf::from(c)),
                None => return usage_error("--config expects a file"),
            },
            "--uncertain" if mode == Mode::Resume => match it.next().map(String::as_str) {
                Some(d @ ("done" | "retry" | "failed")) => uncertain = Some(d.to_owned()),
                Some(d) if d.starts_with("done=") => {
                    let text = &d["done=".len()..];
                    uncertain = Some("done".to_owned());
                    // JSON, or else the text itself.
                    uncertain_value = Some(
                        serde_json::from_str(text)
                            .unwrap_or_else(|_| serde_json::Value::String(text.to_owned())),
                    );
                }
                _ => {
                    return usage_error(
                        "--uncertain expects `done`, `done=ANSWER`, `retry` or `failed`",
                    );
                }
            },
            "--fake-models" => fake_models = true,
            "--quiet" => quiet = true,
            "--deterministic" => deterministic = true,
            "--budget" => match it.next().map(|b| parse_budget(b)) {
                Some(Ok(b)) => budget_usd = Some(b),
                Some(Err(e)) => return usage_error(&e),
                None => return usage_error("--budget expects an amount in USD"),
            },
            a if a.starts_with('-') => return usage_error(&format!("unknown option `{a}`")),
            a if id.is_none() => id = Some(a.to_owned()),
            _ => return usage_error("give a single run id"),
        }
    }
    let Some(id) = id else {
        return usage_error(&format!("which run? `{} runs` lists them", command()));
    };
    let header = match runs::header(&id) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{}: {e}", command());
            return ExitCode::from(2);
        }
    };
    // The run finishes on the version and the program it started with
    // (D23). A run another version started goes to that version's binary,
    // when it is kept (`~/.calyx/versions/<version>/calyx`); without it,
    // this version takes it if it compiles the program to the same thing
    // (the runtime compares the program's hash with the journal's).
    if let Some(v) = header.calyx.as_deref()
        && v != env!("CARGO_PKG_VERSION")
        && bundle::current().is_none()
        && let Some(bin) = runs::version_binary(v)
    {
        eprintln!(
            "{}: run {id} was started by Calyx {v}: resuming it with {}",
            command(),
            bin.display()
        );
        let verb = if mode == Mode::Replay {
            "replay"
        } else {
            "resume"
        };
        return match std::process::Command::new(&bin)
            .arg(verb)
            .args(args)
            .status()
        {
            Ok(s) => ExitCode::from(s.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(3)),
            Err(e) => {
                eprintln!("{}: cannot start {}: {e}", command(), bin.display());
                ExitCode::from(2)
            }
        };
    }
    let origin = Origin::open(&header.program);
    let program = match compile(&origin) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let config = if mode == Mode::Replay {
        calyx_runtime::Config::builtin()
    } else {
        match load_config(&origin, config_path.as_deref()) {
            Ok(c) => c,
            Err(code) => return code,
        }
    };
    let opts = calyx_runtime::RunOptions {
        config,
        fake_models,
        trace: !quiet,
        journal: Some(runs::dir(&id)),
        mode,
        program: Some(header.program.clone()),
        deterministic,
        budget_usd,
        uncertain,
        uncertain_value,
        models: Vec::new(),
    };
    execute(&program, &header.graph, header.args, opts, Some(&id))
}

/// `calyx deliver <run> <Message> <json>`.
fn deliver(args: &[String]) -> ExitCode {
    let mut plain = Vec::new();
    let (mut signer, mut key_file, mut config_file) = (None, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            "--as" => &mut signer,
            "--key" => &mut key_file,
            "--config" => &mut config_file,
            _ => {
                plain.push(a);
                continue;
            }
        };
        match it.next() {
            Some(v) => *slot = Some(v.clone()),
            None => return usage_error(&format!("{a} needs a value")),
        }
    }
    let [id, message, raw] = plain[..] else {
        return usage_error(
            "deliver takes a run, a message type and the message as JSON (and --as NAME to sign it)",
        );
    };
    let header = match runs::header(id) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{}: {e}", command());
            return ExitCode::from(2);
        }
    };
    let origin = Origin::open(&header.program);
    let program = match compile(&origin) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let config = match load_config(&origin, config_file.as_deref().map(Path::new)) {
        Ok(c) => c,
        Err(code) => return code,
    };
    if let (Some(names), Some(name)) = (config.senders.limited(message), &signer)
        && !names.contains(name)
    {
        eprintln!(
            "{}: `{name}` may not send `{message}` (its senders: {})",
            command(),
            names.join(", ")
        );
        return ExitCode::from(2);
    }
    if let Some(names) = config.senders.limited(message)
        && signer.is_none()
    {
        eprintln!(
            "{}: `{message}` must be signed by one of: {} (`--as NAME`)",
            command(),
            names.join(", ")
        );
        return ExitCode::from(2);
    }
    let Some((_, schema)) = program.messages.iter().find(|(n, _)| n == message) else {
        let known: Vec<&str> = program.messages.iter().map(|(n, _)| n.as_str()).collect();
        return usage_error(&format!(
            "the program has no message `{message}` (messages: {})",
            known.join(", ")
        ));
    };
    let schema: serde_json::Value = serde_json::from_str(schema).unwrap_or_default();
    // A bare variant name, as text or JSON text, for variants without fields.
    let value =
        serde_json::from_str(raw).unwrap_or_else(|_| serde_json::Value::String(raw.clone()));
    let value = normalize(value, &schema);
    if let Err(e) = conforms(&value, &schema) {
        eprintln!("{}: not a `{message}`: {e}", command());
        return ExitCode::from(2);
    }
    let signer = signer.as_deref().map(|name| runs::Signer {
        name,
        key_file: key_file.as_deref().map(Path::new),
        senders: &config.senders,
    });
    match runs::deliver(id, message, &value, signer.as_ref()) {
        Ok(key) => {
            println!(
                "delivered `{message}` to `{key}`; continue the run with `{} resume {id}` or `{} tick`",
                command(),
                command()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{}: {e}", command());
            ExitCode::from(2)
        }
    }
}

/// `calyx keys new <name>`: a key pair to sign deliveries with.
fn keys(args: &[String]) -> ExitCode {
    let [cmd, name] = args else {
        return usage_error("keys takes `new <name>`");
    };
    if cmd != "new" {
        return usage_error("keys takes `new <name>`");
    }
    match calyx_runtime::senders::new_key(name) {
        Ok((path, public)) => {
            println!(
                "private key written to {} (readable only by you; keep it there)\n\nadd to calyx.toml:\n\n[senders]\n{name} = \"{public}\"",
                path.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{}: {e}", command());
            ExitCode::from(2)
        }
    }
}

/// `calyx login <tool>` (or `logout`, with `login` false).
fn login(args: &[String], login: bool) -> ExitCode {
    let what = if login { "login" } else { "logout" };
    let mut tool = None;
    let mut config_path = None;
    let mut browser = true;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--config" => match it.next() {
                Some(c) => config_path = Some(PathBuf::from(c)),
                None => return usage_error("--config expects a file"),
            },
            "--no-browser" if login => browser = false,
            a if a.starts_with('-') => return usage_error(&format!("unknown option `{a}`")),
            a if tool.is_none() => tool = Some(a.to_owned()),
            _ => return usage_error(&format!("{what} takes a single tool")),
        }
    }
    let Some(tool) = tool else {
        return usage_error(&format!("{what} needs the name of a tool in calyx.toml"));
    };
    let config = match &config_path {
        Some(p) => calyx_runtime::Config::load(p),
        None => calyx_runtime::Config::discover(Path::new(".")),
    };
    let config = match config {
        Ok(c) => c,
        Err(e) => {
            eprintln!("calyx: {e}");
            return ExitCode::from(2);
        }
    };
    let Some(server) = config.tools.get(&tool) else {
        eprintln!("calyx: no `[tools.{tool}]` in calyx.toml");
        return ExitCode::from(2);
    };
    let (Some(url), Some(oauth)) = (&server.url, &server.oauth) else {
        eprintln!(
            "calyx: `tools.{tool}` does not use OAuth: it needs `url = \"https://...\"` and `oauth = true`"
        );
        return ExitCode::from(2);
    };
    if !login {
        return match calyx_runtime::oauth::logout(url) {
            Ok(true) => {
                println!("logged out of {url}");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                println!("no login kept for {url}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("calyx: {e}");
                ExitCode::from(2)
            }
        };
    }
    let open = |address: &str| {
        println!("open this address to log in to {url}:\n\n  {address}\n");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        if browser {
            open_browser(address);
        }
    };
    match calyx_runtime::oauth::login(url, oauth, &open) {
        Ok(path) => {
            println!("logged in to {url}; the tokens are in {}", path.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("calyx: login to {url} failed: {e}");
            ExitCode::from(3)
        }
    }
}

/// Opens `url` in the default browser, if there is one; the address is
/// printed anyway.
pub(crate) fn open_browser(url: &str) {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    let _ = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// `Approved` for `{"kind": "Approved"}`, when the type has variants with
/// fields (where every value is a record with `kind`).
fn normalize(v: serde_json::Value, schema: &serde_json::Value) -> serde_json::Value {
    if let (serde_json::Value::String(s), Some(_)) = (&v, schema.get("anyOf")) {
        return serde_json::json!({ "kind": s });
    }
    v
}

/// Does `v` fit `schema` (the subset of JSON Schema the compiler emits)?
fn conforms(v: &serde_json::Value, schema: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    if let Some(any) = schema.get("anyOf").and_then(Value::as_array) {
        // Variants: name the one that does not exist, or check that one.
        let kinds: Vec<&str> = any
            .iter()
            .filter_map(|a| a["properties"]["kind"]["enum"][0].as_str())
            .collect();
        if kinds.len() == any.len() {
            let kind = v["kind"].as_str().unwrap_or_default();
            return match kinds.iter().position(|k| *k == kind) {
                Some(i) => conforms(v, &any[i]),
                None => Err(format!(
                    "`{}` is not one of its variants ({})",
                    v.get("kind")
                        .map_or_else(|| v.to_string(), |k| k.as_str().unwrap_or("?").to_owned()),
                    kinds.join(", ")
                )),
            };
        }
        let mut last = String::from("no alternative fits");
        for alt in any {
            match conforms(v, alt) {
                Ok(()) => return Ok(()),
                Err(e) => last = e,
            }
        }
        return Err(last);
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array)
        && !options.contains(v)
    {
        return Err(format!(
            "{v} is not one of {}",
            Value::Array(options.clone())
        ));
    }
    let ok = match schema["type"].as_str() {
        Some("string") => v.is_string(),
        Some("integer") => v.is_i64() || v.is_u64(),
        Some("number") => v.is_number(),
        Some("boolean") => v.is_boolean(),
        Some("array") => {
            let Some(items) = v.as_array() else {
                return Err(format!("expected a list, got {v}"));
            };
            for i in items {
                conforms(i, &schema["items"])?;
            }
            true
        }
        Some("object") => {
            let Some(obj) = v.as_object() else {
                return Err(format!("expected an object, got {v}"));
            };
            for r in schema["required"].as_array().into_iter().flatten() {
                let name = r.as_str().unwrap_or_default();
                let Some(field) = obj.get(name) else {
                    return Err(format!("missing `{name}`"));
                };
                conforms(field, &schema["properties"][name])?;
            }
            true
        }
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "expected a {}, got {v}",
            schema["type"].as_str().unwrap_or("value")
        ))
    }
}

/// `calyx tick`: resumes the waiting runs that can go on.
fn tick(args: &[String]) -> ExitCode {
    let now = runs::now();
    let mut resumed = 0;
    let mut waiting = 0;
    let mut worst = ExitCode::SUCCESS;
    let all = match runs::list() {
        Ok(all) => all,
        Err(e) => {
            eprintln!("{}: {e}", command());
            return ExitCode::from(2);
        }
    };
    for r in all {
        if r.status != "waiting" {
            continue;
        }
        let waits = runs::waits(&r.id);
        if !waits.iter().any(|w| w.delivered || w.until <= now) {
            waiting += 1;
            continue;
        }
        eprintln!("{}: resuming {}", command(), r.id);
        let mut a = vec![r.id.clone()];
        a.extend(args.iter().cloned());
        let code = rerun(&a, Mode::Resume);
        if code != ExitCode::SUCCESS && code != ExitCode::from(4) {
            worst = code;
        }
        resumed += 1;
    }
    eprintln!(
        "{}: resumed {resumed} run(s); {waiting} still waiting",
        command()
    );
    worst
}

/// `calyx worker`: with the journal in PostgreSQL, takes over the runs
/// whose process died, on any machine, and finishes them (D6). A run is
/// taken when it has no end in its journal and no process holds it (its
/// lock went with the session of the process that died). It also resumes
/// the waiting runs that can go on, as `tick` does.
fn worker(args: &[String]) -> ExitCode {
    let mut pass = Vec::new();
    let mut once = false;
    let mut every = 5.0;
    let mut max = 16;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--once" => once = true,
            "--every" => match it.next().and_then(|s| s.parse::<f64>().ok()) {
                Some(s) if s > 0.0 => every = s,
                _ => return usage_error("--every expects a number of seconds"),
            },
            "--max" => match it.next().and_then(|s| s.parse::<usize>().ok()) {
                Some(n) if n > 0 => max = n,
                _ => return usage_error("--max expects how many runs at once (1 or more)"),
            },
            "--fake-models" | "--quiet" => pass.push(arg.clone()),
            "--config" => match it.next() {
                Some(c) => pass.extend([arg.clone(), c.clone()]),
                None => return usage_error("--config expects a file"),
            },
            a => return usage_error(&format!("unknown option `{a}`")),
        }
    }
    if !calyx_runtime::pg::enabled() {
        eprintln!(
            "{}: the worker needs the journal in PostgreSQL: set {}",
            command(),
            calyx_runtime::pg::URL_ENV
        );
        return ExitCode::from(2);
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("calyx"));
    // The runs this worker is running, each in a process of its own: a
    // pass does not wait for them, so a long run (an agent, a slow model)
    // does not hold up the runs that die or get their message meanwhile.
    let mut running: Vec<(String, std::process::Child)> = Vec::new();
    // Runs whose resume failed (their program is gone or changed, say):
    // tried again later, waiting twice as long each time, up to an hour,
    // not on every pass.
    let mut later = Later::default();
    loop {
        reap(&mut running, &mut later, false);
        let now = runs::now();
        // Runs whose process died, and waiting runs that can go on.
        let all = match runs::list() {
            Ok(all) => all,
            // The database is down: try again later.
            Err(e) if !once => {
                eprintln!("{}: {e}", command());
                Vec::new()
            }
            Err(e) => {
                eprintln!("{}: {e}", command());
                return ExitCode::from(2);
            }
        };
        let todo: Vec<(String, &str)> = all
            .into_iter()
            .filter(|r| !running.iter().any(|(id, _)| *id == r.id) && !later.waits(&r.id))
            .filter_map(|r| match r.status.as_str() {
                "interrupted" => Some((r.id, "taking over")),
                "waiting"
                    if runs::waits(&r.id)
                        .iter()
                        .any(|w| w.delivered || w.until <= now) =>
                {
                    Some((r.id, "resuming"))
                }
                _ => None,
            })
            .collect();
        for (id, what) in todo {
            if running.len() >= max {
                // The rest waits for the next pass.
                break;
            }
            eprintln!("{}: {what} run {id}", command());
            match std::process::Command::new(&exe)
                .arg("resume")
                .arg(&id)
                .args(&pass)
                .spawn()
            {
                Ok(c) => running.push((id, c)),
                Err(e) => eprintln!("{}: cannot start {}: {e}", command(), exe.display()),
            }
        }
        if once {
            reap(&mut running, &mut later, true);
            return ExitCode::SUCCESS;
        }
        std::thread::sleep(std::time::Duration::from_secs_f64(every));
    }
}

/// When the worker tries again the runs it could not resume.
#[derive(Default)]
struct Later(std::collections::HashMap<String, (std::time::Instant, std::time::Duration)>);

impl Later {
    const FIRST: std::time::Duration = std::time::Duration::from_secs(30);
    const MOST: std::time::Duration = std::time::Duration::from_secs(3600);

    fn waits(&self, id: &str) -> bool {
        self.0
            .get(id)
            .is_some_and(|(at, _)| std::time::Instant::now() < *at)
    }

    /// The run failed again: the next try, twice as far.
    fn failed(&mut self, id: &str) -> std::time::Duration {
        let wait = self
            .0
            .get(id)
            .map_or(Self::FIRST, |(_, w)| (*w * 2).min(Self::MOST));
        self.0
            .insert(id.to_owned(), (std::time::Instant::now() + wait, wait));
        wait
    }

    fn done(&mut self, id: &str) {
        self.0.remove(id);
    }
}

/// Says how the worker's runs that ended went, and forgets them; with
/// `wait`, waits for all of them.
fn reap(running: &mut Vec<(String, std::process::Child)>, later: &mut Later, wait: bool) {
    running.retain_mut(|(id, c)| {
        let status = if wait {
            c.wait().map(Some)
        } else {
            c.try_wait()
        };
        match status.map(|s| s.map(|s| s.code())) {
            // Still running.
            Ok(None) => return true,
            Ok(Some(Some(0))) => {
                later.done(id);
                eprintln!("{}: run {id} finished", command());
            }
            // It waits again (for another message).
            Ok(Some(Some(4))) => {
                later.done(id);
                eprintln!("{}: run {id} is waiting", command());
            }
            // Another worker took it first.
            Ok(Some(Some(5))) => {}
            other => {
                let wait = later.failed(id);
                eprintln!(
                    "{}: run {id} stopped ({other:?}); trying it again in {} s",
                    command(),
                    wait.as_secs()
                );
            }
        }
        false
    });
}

/// `calyx prune --older-than DAYS [--dry-run]`.
fn prune(args: &[String]) -> ExitCode {
    let (mut days, mut dry) = (None, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--older-than" => match it.next().and_then(|d| d.parse::<f64>().ok()) {
                Some(d) if d >= 0.0 && d.is_finite() => days = Some(d),
                _ => return usage_error("--older-than expects a number of days"),
            },
            "--dry-run" => dry = true,
            a => return usage_error(&format!("unknown option `{a}`")),
        }
    }
    // No default: deleting journals is a decision, not a habit.
    let Some(days) = days else {
        return usage_error("prune needs --older-than DAYS (e.g. --older-than 90)");
    };
    let old = match runs::ended_before(days * 86_400.0) {
        Ok(old) => old,
        Err(e) => {
            eprintln!("{}: {e}", command());
            return ExitCode::from(2);
        }
    };
    for (id, status) in &old {
        println!(
            "{} {id} ({status})",
            if dry { "would delete" } else { "delete" }
        );
    }
    if dry {
        println!("{} run(s) would be deleted", old.len());
        return ExitCode::SUCCESS;
    }
    let ids: Vec<String> = old.into_iter().map(|(id, _)| id).collect();
    let n = match runs::delete(&ids) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("{}: {e}", command());
            return ExitCode::from(2);
        }
    };
    let blobs = if calyx_runtime::pg::enabled() {
        // A run writes a blob just before the journal line that refers to
        // it: only blobs older than this are taken for unused.
        let margin = std::env::var("CALYX_PRUNE_BLOB_MARGIN_S")
            .ok()
            .and_then(|m| m.parse().ok())
            .unwrap_or(3600.0);
        match calyx_runtime::pg::delete_unused_blobs(margin) {
            Ok(b) => format!(", {b} unused blob(s)"),
            Err(e) => {
                eprintln!("{}: journal database: {e}", command());
                return ExitCode::from(2);
            }
        }
    } else {
        String::new()
    };
    println!("deleted {n} run(s){blobs}");
    ExitCode::SUCCESS
}

fn list_runs() -> ExitCode {
    let all = match runs::list() {
        Ok(all) => all,
        Err(e) => {
            eprintln!("{}: {e}", command());
            return ExitCode::from(2);
        }
    };
    if all.is_empty() && calyx_runtime::pg::enabled() {
        println!("no runs in the journal database");
        return ExitCode::SUCCESS;
    }
    if all.is_empty() {
        println!("no runs in {}", runs::RUNS_DIR);
        return ExitCode::SUCCESS;
    }
    println!(
        "{:<22} {:<16} {:<12} {:>6}  {:<7}  calyx",
        "run", "graph", "status", "calls", "resumed"
    );
    for r in all {
        println!(
            "{:<22} {:<16} {:<12} {:>6}  {:<7}  {}",
            r.id,
            r.graph,
            r.status,
            r.calls,
            r.resumes,
            r.calyx.as_deref().unwrap_or("<=0.3.6")
        );
    }
    ExitCode::SUCCESS
}

fn dir_of(file: &Path) -> &Path {
    file.parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Reads and checks a program. On errors, prints them.
/// A program's source, with Windows line ends (`\r\n`) as `\n`: the same
/// program compiles to the same thing whatever editor saved it, and no
/// `\r` reaches a prompt.
pub fn read_source(path: &Path) -> std::io::Result<String> {
    let text = std::fs::read_to_string(path)?;
    Ok(if text.contains('\r') {
        text.replace("\r\n", "\n")
    } else {
        text
    })
}

fn compile(origin: &Origin) -> Result<calyx_ir::Program, ExitCode> {
    compile_report(origin).map(|r| r.ir)
}

/// The checked program: a file with what it imports, or a built binary's
/// program (its files, already joined, as built).
fn compile_report(origin: &Origin) -> Result<calyx_check::Report, ExitCode> {
    let report = match origin {
        Origin::File(file) => {
            let text = read_source(file).map_err(|e| {
                eprintln!("{}: cannot read `{}`: {e}", command(), file.display());
                ExitCode::from(2)
            })?;
            calyx_check::check_file(&file.display().to_string(), file, &text, None)
        }
        Origin::Bundle(_, b) => calyx_check::check(&b.file, &b.source),
    };
    if report.has_errors() {
        print!("{}", report.render());
        return Err(ExitCode::from(1));
    }
    Ok(report)
}

/// `--config FILE`; or the `calyx.toml` next to the program or above it;
/// or, for a built binary, the one built in, whose tool commands run in the
/// binary's directory.
fn load_config(
    origin: &Origin,
    explicit: Option<&Path>,
) -> Result<calyx_runtime::Config, ExitCode> {
    let config = match (explicit, origin) {
        (Some(path), _) => calyx_runtime::Config::load(path),
        (None, Origin::File(file)) => calyx_runtime::Config::discover(dir_of(file)),
        (None, Origin::Bundle(_, b)) if b.config.is_none() => Ok(calyx_runtime::Config::builtin()),
        (None, Origin::Bundle(exe, b)) => {
            let text = b.config.as_deref().unwrap_or_default();
            let label = format!("{} (built-in calyx.toml)", exe.display());
            calyx_runtime::Config::parse(text, dir_of(exe))
                .map(|mut c| {
                    c.path = Some(PathBuf::from(&label));
                    c
                })
                .map_err(|e| format!("{label}: {e}"))
        }
    };
    config.map_err(|e| {
        eprintln!("{}: {e}", command());
        ExitCode::from(2)
    })
}

/// What a program uses that lives on one machine's disk, and so cannot
/// move with its run to another machine. Entities and `receive` keep their
/// state in the database too; a sandbox is a directory.
fn not_shared(program: &calyx_ir::Program) -> Option<&'static str> {
    if program
        .tools
        .iter()
        .any(|t| t.borrows.iter().any(Option::is_some))
    {
        Some("sandboxes are directories on one machine")
    } else {
        None
    }
}

fn execute(
    program: &calyx_ir::Program,
    graph: &str,
    args: serde_json::Value,
    opts: calyx_runtime::RunOptions,
    id: Option<&str>,
) -> ExitCode {
    let mode = opts.mode;
    // The journal in PostgreSQL, shared by several machines (D6): one
    // process runs a run at a time; what lives on one machine's disk is
    // not shared yet.
    if calyx_runtime::pg::enabled()
        && mode != Mode::Replay
        && let Some(id) = id
    {
        if let Some(why) = not_shared(program) {
            eprintln!(
                "{}: {why}: not yet with the journal in PostgreSQL ({})",
                command(),
                calyx_runtime::pg::URL_ENV
            );
            return ExitCode::from(2);
        }
        match calyx_runtime::pg::lock_run(id) {
            Ok(true) => {}
            Ok(false) => {
                eprintln!(
                    "{}: run {id} is being run by another process (on this machine or another)",
                    command()
                );
                return ExitCode::from(5);
            }
            Err(e) => {
                eprintln!("{}: journal database: {e}", command());
                return ExitCode::from(2);
            }
        }
    }
    match calyx_runtime::run(&program.to_json(), graph, &args, opts) {
        Ok(serde_json::Value::String(s)) => {
            println!("{s}");
            ExitCode::SUCCESS
        }
        Ok(v) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(e) if e.starts_with(runs::WAITING) => {
            let cmd = command();
            eprintln!("{cmd}: the run is {e}");
            if let Some(id) = id {
                for w in runs::waits(id) {
                    if let Some(about) = &w.about {
                        let mut shown = about.to_string();
                        if shown.len() > 500 {
                            let cut = (0..=500)
                                .rev()
                                .find(|&i| shown.is_char_boundary(i))
                                .unwrap_or(0);
                            shown.truncate(cut);
                            shown.push('…');
                        }
                        eprintln!("{cmd}: `{}` is about: {shown}", w.message);
                    }
                    eprintln!(
                        "{cmd}: deliver it with `{cmd} deliver {id} {} '<json>'`; after {} it continues with `on timeout` (`{cmd} resume {id}` or `{cmd} tick`)",
                        w.message,
                        runs::utc(w.until)
                    );
                }
            }
            ExitCode::from(4)
        }
        Err(e) => {
            let cmd = command();
            eprintln!("{cmd}: execution failed: {e}");
            if let Some(id) = id
                && mode != Mode::Replay
            {
                eprintln!(
                    "{cmd}: finished calls are in the journal; continue with `{cmd} resume {id}`"
                );
            }
            ExitCode::from(3)
        }
    }
}

/// `--budget 5` or `--budget 5USD`: an amount in USD.
fn parse_budget(raw: &str) -> Result<f64, String> {
    raw.trim()
        .trim_end_matches("USD")
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|b| *b > 0.0)
        .ok_or_else(|| format!("--budget expects a positive amount in USD, got `{raw}`"))
}

/// Converts a command-line text into a value of a parameter's type.
fn parse_arg(ty: &str, raw: &str) -> Result<serde_json::Value, String> {
    match ty {
        "Text" => Ok(serde_json::Value::String(raw.to_owned())),
        // `2026-11-29`, as written (the runtime's `date(...)` checks the
        // day exists).
        "Date" => {
            let b = raw.as_bytes();
            let ok = b.len() == 10
                && b.iter().enumerate().all(|(i, c)| {
                    if i == 4 || i == 7 {
                        *c == b'-'
                    } else {
                        c.is_ascii_digit()
                    }
                });
            if ok {
                Ok(serde_json::Value::String(raw.to_owned()))
            } else {
                Err(format!("expected a `Date` as YYYY-MM-DD, got `{raw}`"))
            }
        }
        "Nat" | "Int" => raw
            .parse::<i64>()
            .ok()
            .filter(|n| ty == "Int" || *n >= 0)
            .map(serde_json::Value::from)
            .ok_or_else(|| format!("expected a `{ty}`, got `{raw}`")),
        "Float" => raw
            .parse::<f64>()
            .map(serde_json::Value::from)
            .map_err(|_| format!("expected a `Float`, got `{raw}`")),
        // A directory: the run works on a copy of it (decision D13).
        "Sandbox" => {
            if std::path::Path::new(raw).is_dir() {
                Ok(serde_json::Value::String(raw.to_owned()))
            } else {
                Err(format!("expected a directory for a `Sandbox`, got `{raw}`"))
            }
        }
        "Bool" => match raw {
            "true" => Ok(true.into()),
            "false" => Ok(false.into()),
            _ => Err(format!("expected `true` or `false`, got `{raw}`")),
        },
        // Lists and records are written as JSON, or `@file` to read the JSON
        // from a file (a command-line argument is limited to 128 KB).
        _ => match raw.strip_prefix('@') {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .map_err(|e| format!("cannot read `{path}`: {e}"))?;
                serde_json::from_str(&text)
                    .map_err(|e| format!("expected JSON for a `{ty}` in `{path}`: {e}"))
            }
            None => {
                serde_json::from_str(raw).map_err(|e| format!("expected JSON for a `{ty}`: {e}"))
            }
        },
    }
}

fn usage_error(msg: &str) -> ExitCode {
    if COMMAND.get().is_some() {
        eprintln!("{}: {msg}\n(see `{} --help`)", command(), command());
        return ExitCode::from(2);
    }
    eprintln!("calyx: {msg}\n\n{USAGE}");
    ExitCode::from(2)
}
