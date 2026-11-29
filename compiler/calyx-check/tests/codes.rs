//! The diagnostic codes, kept in `docs/codigos.md` (docs/estabilidade.md):
//! a code keeps its meaning, and is never reused for another. This test
//! reads every code the compiler and the CLI give, with the messages it
//! comes with, and compares them with the registry: a code that appears,
//! disappears or says something else shows in review as a change to that
//! file. Write it again with `CALYX_UPDATE_CODES=1 cargo test -p calyx-check
//! --test codes`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().filter_map(Result::ok) {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The text of the string literal at the start of `s` (after spaces and an
/// optional `format!(`), without its escapes resolved.
fn literal_after(s: &str) -> Option<String> {
    let s = s.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    let s = s.strip_prefix("format!(").map_or(s, str::trim_start);
    let s = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for c in s.chars() {
        match (escaped, c) {
            (true, c) => {
                out.push(c);
                escaped = false;
            }
            (false, '\\') => escaped = true,
            (false, '"') => return Some(out),
            (false, c) => out.push(c),
        }
    }
    None
}

fn registry() -> String {
    let mut files = Vec::new();
    for d in [
        "compiler/calyx-syntax/src",
        "compiler/calyx-check/src",
        "compiler/calyx-cli/src",
        "runtime/rs",
    ] {
        rust_files(&root().join(d), &mut files);
    }
    files.sort();
    let mut codes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        // Tests are not what a user reads.
        let text = text.split("#[cfg(test)]").next().unwrap_or("");
        let mut rest = text;
        while let Some(i) = rest.find('"') {
            let after = &rest[i + 1..];
            let is_code = after.len() > 6
                && matches!(after.as_bytes()[0], b'E' | b'W')
                && after.as_bytes()[1..5].iter().all(u8::is_ascii_digit)
                && after.as_bytes()[5] == b'"';
            if is_code {
                let code = after[..5].to_owned();
                let msgs = codes.entry(code).or_default();
                if let Some(m) = literal_after(&after[6..]).filter(|m| !m.is_empty()) {
                    msgs.insert(m);
                }
                rest = &after[6..];
            } else {
                rest = after;
            }
        }
    }
    let mut out = String::from(
        "# Códigos de diagnóstico\n\n\
         Cada código que o `calyx check` (e o resto da CLI) dá, com as mensagens\n\
         que ele traz. Um código mantém o sentido e nunca é reaproveitado para\n\
         outra coisa ([estabilidade](estabilidade.md)); este arquivo é gerado do\n\
         código-fonte, e um teste (`compiler/calyx-check/tests/codes.rs`) confere\n\
         que ele está em dia. `E` é erro (o programa não roda), `W` é aviso.\n\
         `{}` numa mensagem é um nome ou um valor do programa. O que cada\n\
         verificação quer dizer está na [spec](spec/calyx.md).\n\n\
         | Código | Mensagens |\n|---|---|\n",
    );
    for (code, msgs) in &codes {
        let shown: Vec<String> = msgs
            .iter()
            .map(|m| format!("{}", m.replace('|', "\\|").replace('`', "'")))
            .collect();
        let shown = if shown.is_empty() {
            "*(mensagem montada no código)*".to_owned()
        } else {
            shown.join("<br>")
        };
        out.push_str(&format!("| `{code}` | {shown} |\n"));
    }
    out
}

#[test]
fn the_registry_of_codes_is_up_to_date() {
    let path = root().join("docs/codigos.md");
    let now = registry();
    if std::env::var_os("CALYX_UPDATE_CODES").is_some() {
        fs::write(&path, &now).unwrap();
        return;
    }
    let was = fs::read_to_string(&path).unwrap_or_default();
    assert!(
        was == now,
        "docs/codigos.md is not up to date: a diagnostic code appeared, disappeared or \
         says something else. Check that no code changed its meaning, then write it again \
         with CALYX_UPDATE_CODES=1 cargo test -p calyx-check --test codes"
    );
}
