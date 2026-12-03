//! Stage R4: the built binary, with no Python in reach.
//!
//! `cargo test --features cli` builds `[[bin]] ikat` and hands its path
//! to the test as `CARGO_BIN_EXE_ikat`. Every case runs it with an
//! empty `PATH` and no `PYTHONPATH`, so a stray interpreter could not
//! help even if it wanted to — this is the "one Rust crate, thin
//! wrapper" claim measured instead of described.
//!
//! The `.tex` a `weave` produces is also compared against the library
//! entry the same build calls (`_core::build_paths`), so the binary and
//! the API cannot drift apart.

#![cfg(feature = "cli")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use _core::{BuildSpec, DiagramEntry};

const IKAT: &str = env!("CARGO_BIN_EXE_ikat");

const MD: &str = "# T\n\n## 1. Intro\n\nBody text with *emphasis*.\n\n\
                  ```mermaid {span=column}\ngraph TD\na[x]-->b[y]\n```\n";

fn sandbox(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ikat-binary-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("sandbox");
    dir
}

/// Run the binary with nothing a Python could hide behind.
fn ikat(args: &[&str]) -> Output {
    Command::new(IKAT)
        .args(args)
        .env("PATH", "")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("VIRTUAL_ENV")
        .output()
        .expect("run the ikat binary")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A tiny document plus the `--spec` JSON that registers its one
/// mermaid fence: the same `BuildSpec` serde schema the library reads.
fn document(dir: &Path) -> (PathBuf, PathBuf, PathBuf, BuildSpec) {
    let md = dir.join("doc.md");
    std::fs::write(&md, MD).expect("write md");
    let toml = dir.join("ikat.toml");
    std::fs::write(&toml, "[template]\npreamble_append = [\"% disk\"]\n").expect("write toml");
    let spec = BuildSpec {
        diagrams: vec![DiagramEntry {
            key: "fig-a".to_string(),
            caption: "A fence.".to_string(),
            mode: "inline".to_string(),
            ..DiagramEntry::default()
        }],
        ..BuildSpec::default()
    };
    let spec_path = dir.join("spec.json");
    std::fs::write(
        &spec_path,
        serde_json::to_string(&spec).expect("spec json"),
    )
    .expect("write spec");
    (md, toml, spec_path, spec)
}

#[test]
fn builds_a_document_without_python() {
    let dir = sandbox("build");
    let (md, toml, spec_path, spec) = document(&dir);
    let out = dir.join("out");
    let output = ikat(&[
        "build",
        md.to_str().unwrap(),
        "--toml",
        toml.to_str().unwrap(),
        "--spec",
        spec_path.to_str().unwrap(),
        "--outdir",
        out.to_str().unwrap(),
        "--no-pdf",
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    let stdout = stdout_of(&output);
    assert!(stdout.starts_with("tex: "), "{stdout}");
    assert!(stdout.contains("diagrams=1"), "{stdout}");

    let tex = std::fs::read_to_string(out.join("doc.tex")).expect("read tex");
    // The library entry the same build calls, for the same inputs.
    let expected = _core::build_paths(&md, &toml, &spec)
        .expect("library build")
        .tex;
    assert_eq!(tex.replace("\r\n", "\n"), expected);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn weave_prints_the_same_tex_without_python() {
    let dir = sandbox("weave");
    let (md, toml, spec_path, _) = document(&dir);
    let output = ikat(&[
        "weave",
        md.to_str().unwrap(),
        "--toml",
        toml.to_str().unwrap(),
        "--spec",
        spec_path.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    let stdout = stdout_of(&output);
    assert!(stdout.contains("\\documentclass[conference]{IEEEtran}"), "{stdout}");
    assert!(stdout.contains("\\section{Intro}"), "{stdout}");
    assert!(stdout.contains("% disk"), "the toml preamble was dropped");
    assert!(stdout.contains("\\begin{tikzpicture}"), "the mermaid fence is missing");
    assert!(stdout.ends_with('\n'), "stdout must end with a newline");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bare_invocation_prints_help_and_exits_zero() {
    let output = ikat(&[]);
    assert_eq!(output.status.code(), Some(0));
    let stdout = stdout_of(&output);
    for command in ["build", "weave", "layout", "check", "skills", "help", "version"] {
        assert!(stdout.contains(command), "help never lists {command}");
    }
}

#[test]
fn a_malformed_command_line_exits_two() {
    let output = ikat(&["nope"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr_of(&output));
    assert!(!stderr_of(&output).is_empty());
}

#[test]
fn a_failed_operation_exits_one_with_pythons_wording() {
    let output = ikat(&["weave", "does-not-exist.md"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("ikat weave: [Errno 2] No such file or directory: 'does-not-exist.md'"),
        "{stderr}"
    );
    let output = ikat(&["build", "x.md", "--author-affil", "bad", "--no-pdf"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        "--author-affil wants 'AUTHOR:AFF[,AFF…]' (1-based), got 'bad'\n"
    );
}

#[test]
fn version_and_templates_need_no_interpreter() {
    let output = ikat(&["version"]);
    assert_eq!(stdout_of(&output), format!("{}\n", env!("CARGO_PKG_VERSION")));
    let output = ikat(&["templates"]);
    let listed = stdout_of(&output);
    let names: Vec<&str> = listed.split_whitespace().collect();
    assert_eq!(names.len(), 9, "{names:?}");
    assert!(names.contains(&"arxiv"), "{names:?}");
    let output = ikat(&["help", "build"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout_of(&output).contains("--no-pdf"));
}

#[test]
fn help_json_dumps_the_registry_without_python() {
    // `src/registry.rs` answers; the R0 fixture pins the same
    // definitions (stored at its own indent, so compare as JSON).
    let output = ikat(&["help", "--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let fixture = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/port/registry_llm_tool_definitions.txt"
    ))
    .unwrap();
    let got: serde_json::Value = serde_json::from_str(&stdout_of(&output)).unwrap();
    let want: serde_json::Value = serde_json::from_str(&fixture).unwrap();
    assert_eq!(got, want);
}
