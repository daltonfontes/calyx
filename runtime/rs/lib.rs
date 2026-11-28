//! The Calyx runtime.
//!
//! The interpreter is written in C (decision D10) and lives in
//! `runtime/src`. This crate builds it and adds what C is poorly suited
//! for: the shared verifier ([`verify`]) and the I/O layer the interpreter
//! calls for effects (models over HTTPS, tools over MCP; see [`io`]).
//! It is also a static library, so a C program links one archive.

pub mod annotations;
pub mod config;
pub mod io;
mod isolate;
mod llm;
mod mcp;
pub mod oauth;
pub mod pg;
pub mod sandbox;
pub mod senders;
pub mod telemetry;
pub mod verify;

use std::ffi::{CStr, CString, c_char};
use std::path::PathBuf;

pub use config::Config;

unsafe extern "C" {
    fn calyx_run(
        ir_json: *const c_char,
        graph: *const c_char,
        args_json: *const c_char,
        options_json: *const c_char,
    ) -> *mut c_char;
    fn calyx_run_free(s: *mut c_char);
}

/// What to do with the run's journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// A new run.
    #[default]
    New,
    /// Continue an interrupted run: calls already in its journal are not
    /// made again.
    Resume,
    /// Run again from the journal only, without calling models or tools.
    Replay,
}

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub config: Config,
    /// Models answer with fake values shaped by the prompt's type.
    pub fake_models: bool,
    /// One line per node and call on stderr.
    pub trace: bool,
    /// The run's directory (journal and blobs). `None`: no journal.
    pub journal: Option<PathBuf>,
    pub mode: Mode,
    /// The source file, recorded in the journal to find it again.
    pub program: Option<PathBuf>,
    /// One worker and one call at a time: the same order on every run.
    pub deterministic: bool,
    /// Replaces the program's `budget` (in USD), e.g. to continue a run
    /// that used it up.
    pub budget_usd: Option<f64>,
    /// When resuming: what happened to `write once` calls of unknown
    /// outcome: `done`, `retry` or `failed`. `None`: each tool's
    /// `on_uncertain` decides.
    pub uncertain: Option<String>,
    /// With `done`: the answer of the uncertain call, when its tool has one
    /// (`--uncertain done=<answer>`).
    pub uncertain_value: Option<serde_json::Value>,
    /// Model ids to ask in place of the program's, `(program's, asked)`:
    /// `calyx eval --models`. The program, and its hash, do not change.
    pub models: Vec<(String, String)>,
}

/// The user's home directory: `HOME`, or `USERPROFILE` on Windows.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// What identifies a compiled program in a run's journal (D23): the
/// SHA-256 of its IR in JSON, without the object fields that are `null`.
/// A field a later version adds to the IR is `null` in programs that do
/// not use it, so a new Calyx can resume the runs an older one started
/// as long as it compiles their program to the same thing; when it does
/// not, the run is resumed by the version that started it (see
/// docs/operacao.md). `tests/program_hashes.rs` pins the examples' hashes.
pub fn program_hash(ir_json: &str) -> Result<String, String> {
    fn strip(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(m) => {
                m.retain(|_, x| !x.is_null());
                m.values_mut().for_each(strip);
            }
            serde_json::Value::Array(xs) => xs.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v: serde_json::Value =
        serde_json::from_str(ir_json).map_err(|e| format!("invalid IR: {e}"))?;
    strip(&mut v);
    Ok(sandbox::sha256(v.to_string().as_bytes()))
}

/// Runs `graph` of a compiled program (the IR in JSON) with `args` (a JSON
/// object of parameter name to value). Returns the result as JSON.
pub fn run(
    ir_json: &str,
    graph: &str,
    args: &serde_json::Value,
    opts: RunOptions,
) -> Result<serde_json::Value, String> {
    run_with_stats(ir_json, graph, args, opts).0
}

/// What a run cost: `model_calls`, `tool_calls`, `input_tokens`,
/// `output_tokens`, `cost_usd` and `seconds`, finished or not.
pub type Stats = serde_json::Value;

/// [`run`], and what the run cost.
pub fn run_with_stats(
    ir_json: &str,
    graph: &str,
    args: &serde_json::Value,
    opts: RunOptions,
) -> (Result<serde_json::Value, String>, Stats) {
    match run_inner(ir_json, graph, args, opts) {
        Ok((result, stats)) => (result, stats),
        Err(e) => (Err(e), serde_json::Value::Null),
    }
}

type Outcome = (Result<serde_json::Value, String>, Stats);

fn run_inner(
    ir_json: &str,
    graph: &str,
    args: &serde_json::Value,
    opts: RunOptions,
) -> Result<Outcome, String> {
    let (args, sandboxes) = prepare_sandboxes(ir_json, graph, args, &opts)?;
    let args = &args;
    let options = serde_json::json!({
        "program_hash": program_hash(ir_json)?,
        "trace": opts.trace,
        "journal": opts.journal.as_ref().map(|p| p.display().to_string()),
        "mode": match opts.mode {
            Mode::New => "new",
            Mode::Resume => "resume",
            Mode::Replay => "replay",
        },
        "program": opts.program.as_ref().map(|p| p.display().to_string()),
        "deterministic": opts.deterministic,
        "budget_usd": opts.budget_usd,
        "uncertain": opts.uncertain,
        "uncertain_value": opts.uncertain_value,
    });
    telemetry::configure(&opts.config.telemetry);
    isolate::set_sandboxes(sandboxes.iter().map(|(_, p)| p.clone()).collect());
    io::configure(opts.config, opts.fake_models);
    io::replace_models(opts.models);
    io::declare(annotations::declared(ir_json));
    let c = |s: &str| CString::new(s).map_err(|_| "text contains NUL".to_owned());
    let (ir, g, a, o) = (
        c(ir_json)?,
        c(graph)?,
        c(&args.to_string())?,
        c(&options.to_string())?,
    );
    // SAFETY: valid NUL-terminated strings; the result is released below.
    let out = unsafe { calyx_run(ir.as_ptr(), g.as_ptr(), a.as_ptr(), o.as_ptr()) };
    io::shutdown();
    telemetry::shutdown();
    for (name, path) in &sandboxes {
        eprintln!("calyx: sandbox `{name}` is at {}", path.display());
    }
    if out.is_null() {
        return Err("the runtime returned nothing (out of memory?)".into());
    }
    // SAFETY: `out` is a NUL-terminated string from `calyx_run`.
    let text = unsafe { CStr::from_ptr(out) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: released once, with the matching function.
    unsafe { calyx_run_free(out) };
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("invalid runtime output: {e}"))?;
    let stats = v.get("stats").cloned().unwrap_or_default();
    let result = match v.get("ok") {
        Some(value) => Ok(value.clone()),
        None => Err(v["error"].as_str().unwrap_or("unknown error").to_owned()),
    };
    Ok((result, stats))
}

/// The graph's `Sandbox` parameters (decision D13). A new run works on a
/// copy of each directory, inside the run's directory (the original never
/// changes); the copy's path replaces the argument, so the journal records
/// it. Resuming puts each copy back to where the journal left it.
fn prepare_sandboxes(
    ir_json: &str,
    graph: &str,
    args: &serde_json::Value,
    opts: &RunOptions,
) -> Result<(serde_json::Value, Vec<(String, PathBuf)>), String> {
    let mut args = args.clone();
    let mut out = Vec::new();
    let ir: serde_json::Value = serde_json::from_str(ir_json).unwrap_or_default();
    let Some(g) = ir["graphs"]
        .as_array()
        .and_then(|gs| gs.iter().find(|g| g["name"] == graph))
    else {
        return Ok((args, out));
    };
    let names = g["params"].as_array().cloned().unwrap_or_default();
    let types = g["param_types"].as_array().cloned().unwrap_or_default();
    let mut journaled = None;
    for (name, ty) in names.iter().zip(&types) {
        let (Some(name), Some("Sandbox")) = (name.as_str(), ty.as_str()) else {
            continue;
        };
        let Some(given) = args[name].as_str().map(PathBuf::from) else {
            continue; // reported as a missing argument
        };
        match opts.mode {
            Mode::New => {
                let dest = match &opts.journal {
                    Some(dir) => dir.join("sandboxes").join(name),
                    None => std::env::temp_dir()
                        .join(format!("calyx-sandbox-{}", std::process::id()))
                        .join(name),
                };
                sandbox::create(&given, &dest).map_err(|e| format!("sandbox `{name}`: {e}"))?;
                let dest = dest.canonicalize().unwrap_or(dest);
                args[name] = serde_json::Value::String(dest.display().to_string());
                out.push((name.to_owned(), dest));
            }
            Mode::Resume => {
                let Some(dir) = &opts.journal else { continue };
                let j = journaled.get_or_insert_with(|| sandbox::journaled(dir));
                sandbox::recover(&given, j).map_err(|e| format!("sandbox `{name}`: {e}"))?;
                out.push((name.to_owned(), given));
            }
            Mode::Replay => {}
        }
    }
    Ok((args, out))
}
