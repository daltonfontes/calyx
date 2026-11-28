//! `import "file.clyx"`: a program in several files.

use std::path::PathBuf;
use std::process::{Command, Output};

struct Dir(PathBuf);

impl Dir {
    /// `app.clyx` imports `shared.clyx`, which imports `lib/types.clyx`,
    /// which imports `shared.clyx` again (a cycle: each file once).
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("calyx-imports-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        let write = |p: &str, t: &str| std::fs::write(dir.join(p), t).unwrap();
        write(
            "lib/types.clyx",
            "import \"../shared.clyx\"\n\ntype Category = Billing | Bug | Other\n\ntype Triage:\n    category: Category\n    summary: Text\n",
        );
        write(
            "shared.clyx",
            "import \"lib/types.clyx\"\n\nmodel lite = \"fake\"\n\nprompt triage(ticket: Text) -> Triage:\n    \"\"\"\n    Classify: {ticket}\n    \"\"\"\n\ndef is_billing(t: Triage) -> Bool:\n    return t.category == Billing\n",
        );
        write(
            "app.clyx",
            "import \"shared.clyx\"\n\ngraph triar(ticket: Text) -> Triage:\n    return lite(triage(ticket))\n\neval billing on triar:\n    cases \"cases.jsonl\"\n    score is_billing\n",
        );
        write(
            "cases.jsonl",
            "{\"args\": {\"ticket\": \"charged twice\"}}\n",
        );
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

#[test]
fn a_program_in_several_files_checks_runs_and_evaluates() {
    let d = Dir::new("run");
    let out = d.calyx(&["check", "app.clyx"]);
    assert!(
        out.status.success(),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    let out = d.calyx(&["run", "app.clyx", "--quiet", "--ticket", "charged twice"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["category"], "Billing");
    // The run resumes and replays from the same program, imports included.
    let id = text(&out.stderr)
        .lines()
        .find_map(|l| l.strip_prefix("calyx: run "))
        .unwrap()
        .trim()
        .to_owned();
    let replay = d.calyx(&["replay", &id, "--quiet"]);
    assert!(replay.status.success(), "{}", text(&replay.stderr));
    // An eval of the first file, with a `def` from an imported one.
    let out = d.calyx(&["eval", "app.clyx", "--json", "--no-journal"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let r: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r[0]["results"][0]["passed"], 1);
}

#[test]
fn a_built_binary_carries_what_its_program_imports() {
    let d = Dir::new("build");
    let out = d.calyx(&["build", "app.clyx", "-o", "triar", "--no-config"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    // Without the imported files beside it.
    std::fs::remove_file(d.0.join("shared.clyx")).unwrap();
    std::fs::remove_dir_all(d.0.join("lib")).unwrap();
    let exe = d.0.join("triar");
    let out = Command::new(exe)
        .args(["--ticket", "x", "--fake-models", "--quiet", "--no-journal"])
        .current_dir(&d.0)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("Billing"));
}

#[test]
fn problems_name_the_file_they_are_in() {
    let d = Dir::new("problems");
    std::fs::write(
        d.0.join("lib/broken.clyx"),
        "type Y:\n    a: Nat\n\ngraph broken() -> Nat:\n    return nope\n",
    )
    .unwrap();
    std::fs::write(
        d.0.join("bad.clyx"),
        "import \"lib/broken.clyx\"\nimport \"missing.clyx\"\nimport \"/abs.clyx\"\nimport \"notes.txt\"\n\ngraph g() -> Nat:\n    return 1\n",
    )
    .unwrap();
    let out = d.calyx(&["check", "bad.clyx"]);
    assert_eq!(out.status.code(), Some(1));
    let said = text(&out.stdout);
    assert!(said.contains("Location: lib/broken.clyx:5:12"), "{said}");
    assert!(
        said.contains("no such file to import") && said.contains("Location: bad.clyx:2:1"),
        "{said}"
    );
    assert!(
        said.contains("an import is a path relative to this file"),
        "{said}"
    );
    assert!(said.contains("only `.clyx` files are imported"), "{said}");
    // JSON says the file, and where in it.
    let out = d.calyx(&["check", "--format", "json", "bad.clyx"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let broken = v
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["code"] == "E0602")
        .unwrap();
    assert_eq!(broken["file"], "lib/broken.clyx");
    assert_eq!(broken["line"], 5);
    let src = std::fs::read_to_string(d.0.join("lib/broken.clyx")).unwrap();
    let start = broken["start"].as_u64().unwrap() as usize;
    assert_eq!(&src[start..start + 4], "nope", "offsets in its own file");
    // A name declared twice, in two files.
    std::fs::write(
        d.0.join("dup.clyx"),
        "import \"shared.clyx\"\n\ntype Triage:\n    x: Nat\n",
    )
    .unwrap();
    let said = text(&d.calyx(&["check", "dup.clyx"]).stdout);
    assert!(said.contains("name already declared"), "{said}");
}
