//! Whole builds without Python: the entry point stage R4's native binary
//! calls. `cargo test` runs this without the `python` feature, so the
//! build path (toml read, `[template]` files, local-figure stat and PDF
//! page count, weave) has to work on plain Rust alone.

use std::path::{Path, PathBuf};

use _core::{build_paths, BuildSpec};

fn sandbox(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ikat-build-paths-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("sandbox");
    dir
}

/// The local-figure policy stats the file and checks the extension; the
/// bytes only have to be a PNG signature, not a decodable image.
fn png() -> Vec<u8> {
    b"\x89PNG\r\n\x1a\n".to_vec()
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

#[test]
fn builds_a_document_from_files_on_disk() {
    let dir = sandbox("plain");
    write(
        &dir.join("doc.md"),
        b"# T\n\n## 1. Intro\n\nHello from disk.\n",
    );
    write(
        &dir.join("ikat.toml"),
        b"[template]\npreamble_append = [\"% disk\"]\n",
    );
    let result = build_paths(
        &dir.join("doc.md"),
        &dir.join("ikat.toml"),
        &BuildSpec::default(),
    )
    .expect("build from paths");
    assert!(result.tex.contains("\\begin{document}"), "{}", result.tex);
    assert!(result.tex.contains("Hello from disk."), "{}", result.tex);
    assert!(result.tex.contains("% disk"), "{}", result.tex);
    assert_eq!(result.title, "T");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolves_local_figures_without_a_host_language() {
    let dir = sandbox("figures");
    write(&dir.join("a.png"), &png());
    write(
        &dir.join("doc.md"),
        b"# T\n\n## 1. I\n\n![A caption](a.png)\n",
    );
    write(&dir.join("ikat.toml"), b"");
    let result = build_paths(
        &dir.join("doc.md"),
        &dir.join("ikat.toml"),
        &BuildSpec::default(),
    )
    .expect("build with a local figure");
    assert!(result.body.contains("\\includegraphics"), "{}", result.body);
    assert!(result.body.contains("a.png"), "{}", result.body);
    assert!(result.body.contains("A caption"), "{}", result.body);
    assert!(
        result
            .notes
            .iter()
            .any(|note| note.contains("embedded from")),
        "{:?}",
        result.notes
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reads_the_template_head_relative_to_the_toml() {
    let dir = sandbox("head");
    write(&dir.join("doc.md"), b"# T\n\n## 1. I\n\nBody.\n");
    write(
        &dir.join("ikat.toml"),
        b"[template]\npreamble_file = \"head.tex\"\n",
    );
    write(
        &dir.join("head.tex"),
        b"\\documentclass{article}\n\\begin{document}\n{{title}}\n{{body}}\n\\end{document}\n",
    );
    let result = build_paths(
        &dir.join("doc.md"),
        &dir.join("ikat.toml"),
        &BuildSpec::default(),
    )
    .expect("build with a head file");
    assert!(
        result.tex.starts_with("\\documentclass{article}"),
        "{}",
        result.tex
    );
    assert!(result.tex.contains("Body."), "{}", result.tex);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_manuscript_reports_the_path_and_line() {
    let dir = sandbox("error");
    write(
        &dir.join("doc.md"),
        b"# T\n\n```mermaid {inline}\nsequenceDiagram\nparticipant A\nloop x\n```\n",
    );
    write(&dir.join("ikat.toml"), b"");
    let spec = BuildSpec {
        diagrams: vec![_core::DiagramEntry {
            key: "x".to_string(),
            caption: "C.".to_string(),
            mode: "inline".to_string(),
            path_prefix: String::new(),
        }],
        ..BuildSpec::default()
    };
    let err = build_paths(&dir.join("doc.md"), &dir.join("ikat.toml"), &spec).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("doc.md:"), "{text}");
    assert!(text.contains("mermaid fence #0"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
