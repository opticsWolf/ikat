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

/// A directory under `%TEMP%` for one test, removed when it drops: stage P2
/// made the test sandboxes clean up after themselves instead of leaving
/// `ikat-binary-*` trees behind.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ikat-binary-{tag}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("sandbox");
        Self(dir)
    }
}

impl std::ops::Deref for Sandbox {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sandbox(tag: &str) -> Sandbox {
    Sandbox::new(tag)
}

/// `vendor/pdfium/<platform>/` in this checkout, once
/// `scripts/fetch_pdfium.py` has run there.
///
/// The pdfium lookup's source-checkout step is a **debug**-build convenience
/// (`src/render.rs`), and stage P2's hardening removed the current-directory
/// walk entirely, so the spawned binary is handed the library explicitly
/// instead of relying on where it happens to be built or run.
fn pdfium_dir() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("vendor")
        .join("pdfium")
        .join(_core::render::platform_dir());
    dir.join(_core::render::library_file_name())
        .is_file()
        .then_some(dir)
}

/// Run the binary with nothing a Python could hide behind.
fn ikat(args: &[&str]) -> Output {
    let mut command = Command::new(IKAT);
    command
        .args(args)
        .env("PATH", "")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("VIRTUAL_ENV")
        .env_remove("IKAT_PDFIUM");
    if let Some(dir) = pdfium_dir() {
        command.env("IKAT_PDFIUM", dir);
    }
    command.output().expect("run the ikat binary")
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

/// Stage P2 of `docs/PLAN-RENDER.md`: the pdfium verbs run in the binary,
/// with no interpreter anywhere near, and write the files the plan names.
#[cfg(feature = "render")]
#[test]
fn render_writes_one_image_per_page_without_python() {
    let dir = sandbox("render");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render/three-pages.pdf");
    let fixture = fixture.to_str().unwrap();
    let out = dir.join("pages");

    let output = ikat(&["render", fixture, "-o", out.to_str().unwrap()]);
    assert!(output.status.success(), "{}", stderr_of(&output));

    let stdout = stdout_of(&output);
    let written: Vec<&str> = stdout.lines().collect();
    let names: Vec<&str> = written
        .iter()
        .map(|path| {
            Path::new(path)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
        })
        .collect();
    // One written path per line, `-p<NN>` in page order.
    assert_eq!(
        names,
        vec![
            "three-pages-p1.png",
            "three-pages-p2.png",
            "three-pages-p3.png"
        ],
        "{}",
        stdout_of(&output)
    );
    for path in &written {
        assert!(Path::new(path).is_file(), "{path} was never written");
    }

    // `--pages 1` on its own is the release smoke step's command line.
    let one = dir.join("one");
    let output = ikat(&[
        "render",
        fixture,
        "-o",
        one.to_str().unwrap(),
        "--pages",
        "1",
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert_eq!(
        stdout_of(&output).lines().count(),
        1,
        "{}",
        stdout_of(&output)
    );
}

#[cfg(feature = "render")]
#[test]
fn overview_splits_sheets_and_can_write_a_pdf() {
    let dir = sandbox("overview");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render/three-pages.pdf");
    let fixture = fixture.to_str().unwrap();

    // Three pages, two per sheet: two files, the stem numbered from -01.
    let out = dir.join("sheet.png");
    let output = ikat(&[
        "overview",
        fixture,
        "--per-sheet",
        "2",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    let stdout = stdout_of(&output);
    let written: Vec<&str> = stdout.lines().collect();
    assert_eq!(written.len(), 2, "{}", stdout_of(&output));
    assert!(written[0].ends_with("sheet-01.png"), "{}", written[0]);
    assert!(written[1].ends_with("sheet-02.png"), "{}", written[1]);
    for path in &written {
        let bytes = std::fs::read(path).expect("png bytes");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{path} is not a png");
    }

    // `--format pdf`: one vector N-up file, one sheet per PDF page.
    let pdf = dir.join("nup.pdf");
    let output = ikat(&[
        "overview",
        fixture,
        "--format",
        "pdf",
        "-o",
        pdf.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert_eq!(stdout_of(&output).lines().count(), 1);
    let bytes = std::fs::read(&pdf).expect("pdf bytes");
    assert!(bytes.starts_with(b"%PDF"), "{}", pdf.display());
}

/// The two verbs are absent where the `render` feature is: a wheel built
/// without pdfium keeps the R0 command list, and `ikat render` is a usage
/// error, not a crash.
#[cfg(not(feature = "render"))]
#[test]
fn render_verbs_are_absent_without_the_feature() {
    let output = ikat(&["render", "paper.pdf"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr_of(&output));
    assert!(!stdout_of(&output).contains("render"));
}

/// Stage R6: `ikat mcp` speaks MCP on stdio — no Python, no MCP SDK.
///
/// One `initialize`, the `initialized` notification and one
/// `tools/list` are written up front and stdin is closed, so the server
/// answers in order and exits on EOF: the test never blocks on a pipe.
#[cfg(feature = "mcp")]
#[test]
fn mcp_serves_the_registry_over_stdio() {
    use std::io::Write;
    let mut child = Command::new(IKAT)
        .arg("mcp")
        .env("PATH", "")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("VIRTUAL_ENV")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn the ikat binary");
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ikat-test","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
    ];
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for request in requests {
            writeln!(stdin, "{request}").expect("write request");
        }
        stdin.flush().expect("flush");
    }
    drop(child.stdin.take()); // EOF: the server finishes and exits
    let output = child.wait_with_output().expect("wait for mcp");
    let stdout = stdout_of(&output);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr_of(&output));

    let messages: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str(line).unwrap_or_else(|e| panic!("not JSON: {line}: {e}"))
        })
        .collect();

    let initialize = messages
        .iter()
        .find(|message| message["id"] == 1)
        .unwrap_or_else(|| panic!("no initialize response in {stdout}"));
    assert_eq!(initialize["result"]["serverInfo"]["name"], "ikat");
    assert_eq!(
        initialize["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert!(
        initialize["result"]["capabilities"]["tools"].is_object(),
        "{initialize}"
    );

    let listed = messages
        .iter()
        .find(|message| message["id"] == 2)
        .unwrap_or_else(|| panic!("no tools/list response in {stdout}"));
    let tools = listed["result"]["tools"].as_array().expect("tools");
    assert_eq!(tools.len(), 14, "{listed}");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"weave_document"), "{names:?}");
    assert!(names.contains(&"version"), "{names:?}");
}
