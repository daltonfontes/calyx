//! The Calyx verifier.
//!
//! There is exactly one verifier (decision D10): the CLI uses it as a Rust
//! library, and the C runtime links it through the C ABI in `calyx-runtime`,
//! to check graphs generated at run time before running them.
//!
//! Every analysis is linear or compositional, so `calyx check` stays under
//! one second.

mod lower;
mod sema;
mod types;

use std::path::{Path, PathBuf};

use calyx_syntax::ast::Decl;
use calyx_syntax::{Diagnostic, Severity, Source, Span, parse};

/// Result of checking one source file.
#[derive(Debug)]
pub struct Report {
    pub source: Source,
    /// Sorted by position in the file.
    pub diagnostics: Vec<Diagnostic>,
    /// The compiled template. Only meaningful when there are no errors.
    pub ir: calyx_ir::Program,
    /// For each file of the program (as in `source.files()`), the `import`
    /// of the first file that brought it in: where a problem in it is shown
    /// to an editor of the first file.
    pub via: Vec<Option<Span>>,
}

impl Report {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }

    /// Human-readable output, one block per diagnostic.
    pub fn render(&self) -> String {
        self.diagnostics
            .iter()
            .map(|d| d.render(&self.source))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Machine-readable output for agents and the runtime.
    pub fn to_json(&self) -> String {
        Diagnostic::list_to_json(&self.diagnostics, &self.source)
    }

    /// The diagnostics as an editor of the first file shows them: one in an
    /// imported file is put on the `import` that brought it in, with where
    /// it is in its own file.
    pub fn in_first_file(&self) -> Vec<Diagnostic> {
        self.diagnostics
            .iter()
            .map(|d| {
                let i = self.source.file_index(d.span.start);
                match self.via.get(i).copied().flatten() {
                    Some(at) if i > 0 => {
                        let lc = self.source.line_col(d.span.start);
                        let mut moved = d.clone();
                        moved.message = format!(
                            "in {}:{}:{}: {}",
                            self.source.file_name(d.span.start),
                            lc.line,
                            lc.col,
                            d.message
                        );
                        moved.span = at;
                        moved
                    }
                    _ => d.clone(),
                }
            })
            .collect()
    }
}

/// Checks the program in `path`, whose text is `text` (as an editor has it,
/// saved or not), with the files it imports, and theirs. `name` is how the
/// first file is called in messages; an imported one, by its path from the
/// first one's folder. With `within`, no import may lead out of that folder
/// (Calyx Studio's workspace).
pub fn check_file(name: &str, path: &Path, text: &str, within: Option<&Path>) -> Report {
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let base = std::fs::canonicalize(&dir).unwrap_or(dir.clone());
    let mut files: Vec<(String, String)> = vec![(name.to_owned(), text.to_owned())];
    let mut dirs: Vec<PathBuf> = vec![dir];
    let mut seen: Vec<PathBuf> = std::fs::canonicalize(path).into_iter().collect();
    let mut via: Vec<Option<Span>> = vec![None];
    // Problems with an import: in which file, where in it, what.
    let mut problems: Vec<(usize, Span, String, String)> = Vec::new();
    let mut i = 0;
    while i < files.len() {
        let (program, _) = parse(&files[i].1);
        for d in &program.decls {
            let Decl::Import(imp) = d else { continue };
            let mut fail =
                |what: &str, why: String| problems.push((i, imp.span, what.to_owned(), why));
            let written = Path::new(&imp.path);
            // `/x.clyx` too, which on Windows is not "absolute" (no drive)
            // but still starts at a root.
            if written.is_absolute()
                || written.has_root()
                || imp.path.starts_with(['/', '\\'])
                || imp.path.is_empty()
            {
                fail(
                    "an import is a path relative to this file",
                    format!("`{}`", imp.path),
                );
                continue;
            }
            if written.extension().is_none_or(|e| e != "clyx") {
                fail("only `.clyx` files are imported", format!("`{}`", imp.path));
                continue;
            }
            let full = match std::fs::canonicalize(dirs[i].join(written)) {
                Ok(f) if f.is_file() => f,
                _ => {
                    fail(
                        "no such file to import",
                        format!("`{}`, from this file's folder", imp.path),
                    );
                    continue;
                }
            };
            if let Some(w) = within
                && !std::fs::canonicalize(w).is_ok_and(|w| full.starts_with(w))
            {
                fail(
                    "an import may not lead out of the workspace",
                    format!("`{}`", imp.path),
                );
                continue;
            }
            if seen.contains(&full) {
                continue; // each file once, also in a cycle
            }
            let read = std::fs::read_to_string(&full).map(|t| t.replace("\r\n", "\n"));
            let Ok(t) = read else {
                fail("cannot read the file to import", format!("`{}`", imp.path));
                continue;
            };
            // With `/` on every system, as written in the `import`.
            let shown = full
                .strip_prefix(&base)
                .map_or_else(|_| full.display().to_string(), |p| p.display().to_string())
                .replace('\\', "/");
            seen.push(full.clone());
            dirs.push(full.parent().map_or_else(PathBuf::new, Path::to_path_buf));
            via.push(if i == 0 { Some(imp.span) } else { via[i] });
            files.push((shown, t));
        }
        i += 1;
    }
    let source = Source::with_files(&files);
    let starts: Vec<u32> = source.files().iter().map(|(s, _)| *s).collect();
    let extra: Vec<Diagnostic> = problems
        .into_iter()
        .map(|(f, span, what, why)| {
            let shift = starts[f];
            Diagnostic::error(
                "E0115",
                what,
                Span {
                    start: span.start + shift,
                    end: span.end + shift,
                },
            )
            .observed(why)
        })
        .collect();
    let mut report = check_source(source, extra);
    report.via = via;
    report
}

/// Checks a Calyx program, as one text: its `import`s are not read (see
/// [`check_file`]).
pub fn check(name: &str, text: &str) -> Report {
    check_source(Source::new(name, text), Vec::new())
}

fn check_source(source: Source, extra: Vec<Diagnostic>) -> Report {
    let (mut program, mut diagnostics) = parse(&source.text);
    diagnostics.extend(extra);
    // An imported file's evals are its own: `calyx eval` runs the first
    // file's, with cases next to it.
    if let Some(&(second, _)) = source.files().get(1) {
        program
            .decls
            .retain(|d| !matches!(d, Decl::Eval(e) if e.span.start >= second));
    }
    let mut ir = sema::check_program(&program, &mut diagnostics);
    // "Value is never used" is noise while the program still has errors.
    if diagnostics.iter().any(|d| d.severity == Severity::Error) {
        diagnostics.retain(|d| d.code != "W0801");
    } else {
        lower::lower(&program, &mut ir);
    }
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end));
    let via = vec![None; source.files().len()];
    Report {
        source,
        diagnostics,
        ir,
        via,
    }
}

/// Lexes a program without parsing it. Used to keep files that use
/// constructs from later milestones (such as the examples) lexically valid.
pub fn lex_only(name: &str, text: &str) -> Report {
    let source = Source::new(name, text);
    let (_, diagnostics) = calyx_syntax::lex(&source.text);
    Report {
        source,
        diagnostics,
        ir: calyx_ir::Program::default(),
        via: vec![None],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(src: &str) -> Vec<&'static str> {
        check("t.clyx", src)
            .diagnostics
            .iter()
            .map(|d| d.code)
            .collect()
    }

    const PRELUDE: &str = r#"
model claude = "m"

tool search(q: Text) -> Text:
    effect read

type Plan:
    questions: List[Text] max 5

prompt split(topic: Text) -> Plan:
    """{topic}"""

prompt summarize(items: List[Text]) -> Text:
    """{items}"""
"#;

    fn with_prelude(body: &str) -> String {
        format!("{PRELUDE}\n{body}")
    }

    #[test]
    fn valid_program_has_no_diagnostics() {
        let r = check(
            "ok.clyx",
            &with_prelude(
                "graph g(topic: Text) -> Text:\n    plan = claude(split(topic))\n    found = for each q in plan.questions: search(q)\n    out = claude(summarize(found))\n    return out\n",
            ),
        );
        assert!(r.diagnostics.is_empty(), "{}", r.render());
        let g = &r.ir.graphs[0];
        assert_eq!(g.effect, Some(calyx_ir::Effect::Read));
        assert_eq!(g.nodes.len(), 3);
        assert_eq!(g.nodes[1].ty, "List[Text] max 5");
    }

    #[test]
    fn steps_may_be_written_in_any_order() {
        let r = check(
            "t.clyx",
            &with_prelude(
                "graph g(topic: Text) -> Text:\n    out = claude(summarize(plan.questions))\n    plan = claude(split(topic))\n    return out\n",
            ),
        );
        assert!(r.diagnostics.is_empty(), "{}", r.render());
        assert_eq!(r.ir.graphs[0].nodes[0].name, "plan");
    }

    #[test]
    fn pure_steps_are_inferred() {
        let r = check(
            "t.clyx",
            &with_prelude(
                "graph g(topic: Text) -> Text:\n    label = \"tema: {topic}\"\n    return label\n",
            ),
        );
        assert!(r.diagnostics.is_empty(), "{}", r.render());
        assert_eq!(r.ir.graphs[0].effect, Some(calyx_ir::Effect::Pure));
    }

    #[test]
    fn reports_semantic_errors() {
        assert_eq!(
            codes(&with_prelude(
                "graph g() -> Text:\n    a = search(1)\n    return a\n"
            )),
            vec!["E0608"]
        );
        assert_eq!(
            codes(&with_prelude(
                "graph g(t: Text) -> Text:\n    a = split(t)\n    return a\n"
            )),
            vec!["E0606"]
        );
        assert_eq!(
            codes(&with_prelude(
                "graph g() -> Nat:\n    a = search(\"x\")\n    return a\n"
            )),
            vec!["E0610"]
        );
        assert_eq!(
            codes(&with_prelude(
                "graph g() -> Text:\n    a = b\n    b = a\n    return a\n"
            )),
            vec!["E0506"]
        );
    }

    #[test]
    fn effect_limit_is_enforced() {
        assert_eq!(
            codes(&with_prelude(
                "graph g(t: Text) -> Text:\n    effect llm\n    a = search(t)\n    return a\n"
            )),
            vec!["E0701"]
        );
    }

    #[test]
    fn write_once_needs_a_policy() {
        assert_eq!(
            codes("tool send(to: Text) -> Unit:\n    effect write once\n"),
            vec!["E0304"]
        );
    }

    #[test]
    fn unused_llm_result_is_a_warning() {
        let r = check(
            "t.clyx",
            &with_prelude("graph g(t: Text) -> Text:\n    a = claude(split(t))\n    return t\n"),
        );
        assert_eq!(r.diagnostics.len(), 1, "{}", r.render());
        assert_eq!(r.diagnostics[0].code, "W0801");
        assert!(!r.has_errors());
    }

    #[test]
    fn the_same_write_once_on_every_turn_is_a_warning() {
        let program = |args: &str| {
            format!(
                "tool send(to: Text, text: Text) -> Unit:\n    effect write once\n    on_uncertain pause\n\n\
                 graph g(to: Text) -> Int:\n    r = loop n = 1, max 3:\n        \
                 sent = send({args})\n        next n + 1\n        on limit: last\n    return r\n"
            )
        };
        assert_eq!(codes(&program("to, \"oi\"")), vec!["W0605"]);
        // What changes from turn to turn, directly or inside a text, is a new write.
        assert!(codes(&program("to, \"tentativa {n}\"")).is_empty());
        assert!(codes(&program("\"{to}\", \"oi {n}\"")).is_empty());
    }

    #[test]
    fn a_verify_that_finds_what_was_made_gives_its_answer() {
        let program = |find: &str| {
            format!(
                "tool find(to: Text) -> {find}:\n    effect read\n\n\
                 tool create(to: Text) -> Text:\n    effect write once\n    on_uncertain verify(find(to))\n\n\
                 graph g(to: Text) -> Text:\n    return create(to)\n"
            )
        };
        // A list of the tool's answer: found again, it is the answer.
        assert!(codes(&program("List[Text]")).is_empty());
        // `Bool` only says it happened: there is no answer to go on with.
        assert_eq!(codes(&program("Bool")), vec!["E0634"]);
        assert_eq!(codes(&program("List[Int]")), vec!["E0634", "E0633"]);
    }

    #[test]
    fn a_batch_names_a_list_and_verifies_its_items() {
        let program = |props: &str, find: &str, ret: &str| {
            format!(
                "tool sent(to: Text, xs: List[Text]) -> {find}:\n    effect read\n\n\
                 tool send_all(to: Text, xs: List[Text]) -> {ret}:\n{props}\n\n\
                 graph g(to: Text) -> Text:\n    s = send_all(to, [\"a\"])\n    return \"ok\"\n"
            )
        };
        let ok = "    effect write once\n    batch xs\n    on_uncertain verify(sent(to, xs))";
        assert!(codes(&program(ok, "List[Text]", "Unit")).is_empty());
        // The verify tool finds items, not a yes or no.
        assert_eq!(codes(&program(ok, "Bool", "Unit")), vec!["E0633"]);
        // A batch returns Unit; it names a list; it verifies.
        assert_eq!(codes(&program(ok, "List[Text]", "Text")), vec!["E0637"]);
        let not_list = ok.replace("batch xs", "batch to");
        assert_eq!(
            codes(&program(&not_list, "List[Text]", "Unit")),
            vec!["E0637"]
        );
        let pause = "    effect write once\n    batch xs\n    on_uncertain pause";
        assert_eq!(codes(&program(pause, "List[Text]", "Unit")), vec!["E0637"]);
    }

    #[test]
    fn a_compensated_write_may_race_and_its_undo_is_a_keyed_write() {
        let program = |charge_props: &str, undo_props: &str| {
            format!(
                "tool charge(request: Text, amount: Float) -> Unit:\n{charge_props}\n\n\
                 tool refund(request: Text) -> Unit:\n{undo_props}\n\n\
                 graph pay(request: Text) -> Text:\n    c = charge(request, 1.0)\n    return request\n\n\
                 graph g(r: Text) -> Text:\n    won = race first:\n        \
                 a: pay(\"{{r}}-a\")\n        b: pay(\"{{r}}-b\")\n        \
                 on none: fail \"none\"\n    return won\n"
            )
        };
        let keyed = "    effect write\n    idempotency_key request";
        let ok = format!("{keyed}\n    compensate refund(request)");
        // Undone when its branch loses: no W0604.
        assert!(codes(&program(&ok, keyed)).is_empty());
        // Without `compensate`, the race warns, as before.
        assert_eq!(codes(&program(keyed, keyed)), vec!["W0604", "W0604"]);
        // The undo is sent again after a crash: it needs a key.
        assert_eq!(
            codes(&program(
                &ok,
                "    effect write once\n    on_uncertain pause"
            )),
            vec!["E0695"]
        );
        // Its arguments are the tool's parameters, of the right types.
        let bad = format!("{keyed}\n    compensate refund(amount)");
        assert_eq!(codes(&program(&bad, keyed)), vec!["E0696"]);
        let missing = format!("{keyed}\n    compensate refund(order)");
        assert_eq!(codes(&program(&missing, keyed)), vec!["E0696"]);
    }

    #[test]
    fn sending_back_what_was_read_warns_only_when_it_overwrites() {
        let program = |update: &str| {
            format!(
                "entity Notes(key id: Text):\n    state notes: List[Text] = []\n\n    \
                 on All() -> List[Text]:\n        return notes\n\n    \
                 on Put(note: Text):\n        next notes = {update}\n\n\
                 graph g(id: Text) -> Text:\n    seen = ask Notes(id).All()\n    \
                 send Notes(id).Put(\"{{seen}}\")\n    return \"ok\"\n"
            )
        };
        // A new value computed from what was read: another run's note is lost.
        assert_eq!(codes(&program("[note]")), vec!["W0603"]);
        // A change to the current value: nothing is lost.
        assert!(codes(&program("notes + [note]")).is_empty());
    }
}
