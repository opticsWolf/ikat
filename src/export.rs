//! Host entry point for an in-memory build (stage B0 of
//! `docs/PLAN-BACKEND.md`): Markdown + TOML + a spec in, PDF bytes out.
//!
//! Every existing entry point either takes paths (`document::build_paths`)
//! or stops at the `.tex` (`doc::build_document`), and the CLI's
//! `cmd_build` is the only place where "weave, write, compile, read the
//! bytes" is wired together. A host application has neither a manuscript
//! file nor a place to put one, so this module repeats that wiring over a
//! temp work dir: the assets arrive as bytes, everything ikat writes lives
//! in a directory it made itself, and the compile is the same
//! `compile::compile_pdf` the CLI runs.
//!
//! The work dir is disposable on success and deliberately kept on a
//! compile failure: the host cannot see the engine's log any other way,
//! so [`ExportError::Compile`] names the directory and carries its tail.
//!
//! No `tempfile` dependency and no new crates: pid + clock + a counter for
//! the name, `create_dir` for the atomic take.

use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::document;
use crate::model::{BuildResult, BuildSpec};

/// The one document name a build writes; `compile.rs` derives the engine
/// log and PDF names from its stem (`main.log`, `main.pdf`).
const MAIN_TEX: &str = "main.tex";

/// Bibliography name used when the spec carries no choice of its own.
const DEFAULT_BIB_NAME: &str = "refs";

/// How many trailing log lines a failed compile reports.
const LOG_TAIL_LINES: usize = 40;

/// Everything an in-memory build needs: the manuscript text, the
/// `ikat.toml` text, the spec, the side files, and the engine.
#[derive(Debug, Clone)]
pub struct ExportInput<'a> {
    /// The manuscript.
    pub md: &'a str,
    /// `ikat.toml` source (empty for the defaults).
    pub toml: &'a str,
    /// The document spec, owned: the build fills in bibliography keys and
    /// the figure directory without touching the caller's value.
    pub spec: BuildSpec,
    /// `.bib` source text. Its keys become the citation filter and it is
    /// staged as `<bib_name>.bib` so bibtex can find it.
    pub bib: Option<&'a str>,
    /// Relative path → bytes, written into the work dir: local figures,
    /// plot PDFs, a `.bst` the build needs.
    pub assets: Vec<(String, Vec<u8>)>,
    /// `pdflatex` | `tectonic` | `texres`, plus `typst` when the `typst`
    /// feature is built.
    pub engine: &'a str,
    /// Probe the preamble and `tlmgr install` what is missing.
    pub ensure_packages: bool,
}

/// What a successful build hands back: the PDF bytes, the document source
/// that produced them, and the weave's adaptation notes.
#[derive(Debug, Clone)]
pub struct ExportOutput {
    /// The compiled PDF, in memory.
    pub pdf: Vec<u8>,
    /// The whole document the engine was given: the `.tex` for a TeX engine,
    /// or the Typst source when the `typst` feature built it (B2 of
    /// `docs/PLAN-BACKEND.md`). Either way it is the source of what the PDF
    /// renders, so a host can save it next to the PDF.
    pub source: String,
    /// Weave notes plus the bibliography note: what a CLI would print on
    /// stderr, so the host can surface the same information.
    pub notes: Vec<String>,
}

/// Why a build produced no PDF.
#[derive(Debug, Clone)]
pub enum ExportError {
    /// The weave refused the manuscript: an unknown citation key, a bad
    /// TOML value, a diagram it cannot route. The text already carries
    /// the manuscript line when there is one.
    Weave(String),
    /// The engine name is not one `compile::compile_pdf` knows. Checked
    /// before anything is written, so a typo costs no weave and leaves no
    /// work dir behind.
    Engine(String),
    /// An asset path could not be accepted: empty, absolute, or holding a
    /// `..` component. Nothing outside the work dir is ever touched, and a
    /// refused name writes nothing at all.
    Asset(String),
    /// The work dir could not be made or filled, or a written file could
    /// not be read back.
    Io(String),
    /// The engine failed, or was not run at all. The work dir is kept so
    /// the host can read the full log; nothing is removed for it.
    Compile {
        /// The driver's message: the engine's transcript tail, or why it
        /// never ran (no binary on `PATH`).
        message: String,
        /// The kept work dir.
        workdir: PathBuf,
        /// The last [`LOG_TAIL_LINES`] lines of the engine's own log, when
        /// it wrote one (empty otherwise).
        log_tail: String,
    },
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Weave(message) => write!(f, "weave failed: {message}"),
            Self::Engine(name) => write!(
                f,
                "unknown engine {} ({})",
                crate::error::py_repr(name),
                engines().join("|")
            ),
            Self::Asset(message) => write!(f, "asset refused: {message}"),
            Self::Io(message) => write!(f, "io failed: {message}"),
            Self::Compile {
                message,
                workdir,
                log_tail,
            } => {
                write!(f, "compile failed: {message}")?;
                if !log_tail.is_empty() {
                    write!(f, "\nengine log (last lines):\n{log_tail}")?;
                }
                // The in-process Typst build has no work dir to keep, so the
                // line is absent rather than empty.
                if !workdir.as_os_str().is_empty() {
                    write!(f, "\nwork dir kept: {}", document::path_str(workdir))?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ExportError {}

/// Markdown + TOML + spec → PDF bytes, with no file on disk outside a
/// temp work dir ikat makes and removes.
///
/// The weave is `document::build_document` (which resolves local figures
/// against the work dir filled from `input.assets`), the compile is
/// `compile::compile_pdf`, and the source rides back out with the PDF so a
/// host can save the source of what it just rendered.
///
/// Engine `typst` — only when the `typst` feature is built — takes the other
/// path: the same slots (assets, `.bib`) but no work dir at all, because the
/// Typst compiler reads from an in-memory world. Everything else, including
/// the asset-name rules and the refusal order, is shared.
pub fn markdown_to_pdf(input: ExportInput<'_>) -> Result<ExportOutput, ExportError> {
    if input.engine == "typst" {
        #[cfg(feature = "typst")]
        return typst_build(&input);
        // Without the feature it is an unknown engine, refused before
        // anything is written — the same answer a typo gets.
        #[cfg(not(feature = "typst"))]
        return Err(ExportError::Engine(input.engine.to_string()));
    }
    let (workdir, result) = prepare(&input)?;
    finish(&input, workdir, result)
}

/// The engine names this build accepts: the TeX drivers, plus `typst` when
/// the feature is compiled in.
fn engines() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = crate::compile::ENGINES.to_vec();
    #[cfg(feature = "typst")]
    names.push("typst");
    names
}

/// The `typst` engine's build: weave, render the IR as Typst, compile in
/// memory.
///
/// No temp work dir: [`crate::typst_backend::typst_to_pdf`] takes the assets
/// as bytes, so nothing is written anywhere. The `.bib` is staged by name
/// (which is all `#bibliography` needs) and its keys become the citation
/// filter, exactly as the TeX path does it.
#[cfg(feature = "typst")]
fn typst_build(input: &ExportInput<'_>) -> Result<ExportOutput, ExportError> {
    for (name, _) in &input.assets {
        checked_name(name)?;
    }
    let bib = bib_name(input);
    if let Some(name) = &bib {
        checked_name(&bib_file(name))?;
    }
    crate::notes::clear();
    let mut spec = input.spec.clone();
    if let Some(name) = &bib {
        let source = input.bib.unwrap_or_default();
        spec.bib_keys = crate::table::bib_keys_of(source).into();
        spec.bib_name = name.clone();
    }
    let nodes =
        crate::ir::lower(input.md, &spec).map_err(|error| ExportError::Weave(error.to_string()))?;
    let source = crate::typst_backend::ir_to_typst(&nodes, &spec)
        .map_err(|error| ExportError::Weave(error.to_string()))?;
    let mut files: Vec<(String, Vec<u8>)> = input.assets.clone();
    if let Some(name) = bib {
        let text = input.bib.unwrap_or_default();
        // The same newline rule the staged `.bib` gets, so a citation reads
        // the same on every platform.
        files.push((
            bib_file(&name),
            document::platform_newlines(text).as_bytes().to_vec(),
        ));
    }
    let pdf = crate::typst_backend::typst_to_pdf(&source, &files).map_err(|message| {
        ExportError::Compile {
            message,
            workdir: PathBuf::new(),
            log_tail: String::new(),
        }
    })?;
    let mut notes = Vec::new();
    crate::notes::drain_into(&mut notes);
    Ok(ExportOutput { pdf, source, notes })
}

/// Compile the staged work dir and read its PDF back out.
fn finish(
    input: &ExportInput<'_>,
    workdir: PathBuf,
    result: BuildResult,
) -> Result<ExportOutput, ExportError> {
    let mut notes = result.notes.clone();
    // N-2's warning, which the CLI prints before compiling: a host has no
    // stderr, so it arrives as a note instead of a silently `[?]` PDF.
    if let Some(note) = crate::compile::bib_note(&workdir, MAIN_TEX) {
        notes.push(note);
    }
    let pdf_path = crate::compile::compile_pdf(
        &workdir,
        MAIN_TEX,
        input.ensure_packages,
        input.engine,
    )
    .map_err(|error| ExportError::Compile {
        message: error.0,
        workdir: workdir.clone(),
        log_tail: log_tail(&workdir),
    })?;
    let pdf = std::fs::read(&pdf_path).map_err(|error| {
        ExportError::Io(format!(
            "could not read the PDF {}: {error}",
            document::path_str(&pdf_path)
        ))
    });
    // The engine succeeded, so the work dir has served its purpose: only a
    // failed compile keeps it (the log is the reason it exists at all).
    let _ = std::fs::remove_dir_all(&workdir);
    Ok(ExportOutput {
        pdf: pdf?,
        source: result.tex,
        notes,
    })
}

/// The side-effect half of a build, split out so the staging rules (asset
/// paths, the `.bib`, the figure directory, the `.tex` newlines) are
/// testable without a TeX engine: it returns the work dir and the weave,
/// and leaves the compile to the caller.
///
/// The work dir is removed again when staging fails — no engine ran, so
/// there is nothing in it worth keeping.
fn prepare(input: &ExportInput<'_>) -> Result<(PathBuf, BuildResult), ExportError> {
    prepare_in(input, &std::env::temp_dir())
}

/// `prepare` under a caller-chosen root: the temp dir in production, a
/// directory the test owns when it has to prove what was (not) written.
fn prepare_in(
    input: &ExportInput<'_>,
    root: &Path,
) -> Result<(PathBuf, BuildResult), ExportError> {
    // Every host-supplied name is checked before the directory exists, so
    // a refused engine or path writes nothing at all.
    if !crate::compile::ENGINES.contains(&input.engine) {
        return Err(ExportError::Engine(input.engine.to_string()));
    }
    for (name, _) in &input.assets {
        checked_name(name)?;
    }
    if let Some(bib_name) = bib_name(input) {
        checked_name(&bib_file(&bib_name))?;
    }
    let workdir = fresh_workdir(root)?;
    match stage(input, &workdir) {
        Ok(result) => Ok((workdir, result)),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&workdir);
            Err(error)
        }
    }
}

/// Fill the work dir and weave.
fn stage(input: &ExportInput<'_>, workdir: &Path) -> Result<BuildResult, ExportError> {
    for (name, bytes) in &input.assets {
        let path = workdir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                ExportError::Io(format!(
                    "could not create {}: {error}",
                    document::path_str(parent)
                ))
            })?;
        }
        std::fs::write(&path, bytes).map_err(|error| {
            ExportError::Io(format!(
                "could not write the asset {}: {error}",
                document::path_str(&path)
            ))
        })?;
    }
    let mut spec = input.spec.clone();
    if let Some(bib_name) = bib_name(input) {
        let source = input.bib.unwrap_or_default();
        // The same rule `--bib` uses: the file's keys are the citation
        // filter, and the file names the bibliography.
        spec.bib_keys = crate::table::bib_keys_of(source).into();
        spec.bib_name = bib_name;
        let path = workdir.join(bib_file(&spec.bib_name));
        std::fs::write(&path, document::platform_newlines(source).as_bytes()).map_err(
            |error| {
                ExportError::Io(format!(
                    "could not write the bibliography {}: {error}",
                    document::path_str(&path)
                ))
            },
        )?;
    }
    // A written asset is only found through the figure directory, so an
    // unset one has to point at the work dir; a caller that named one
    // knows where the pictures are.
    if spec.figure_dir.is_empty() {
        spec.figure_dir = document::path_str(workdir);
    }
    let result = document::build_document(input.md, input.toml, &spec)
        .map_err(|error| ExportError::Weave(error.to_string()))?;
    // The CLI's write: platform newlines, so the `.tex` byte-identical to
    // what `ikat build` would have produced from the same input.
    document::write_text(&workdir.join(MAIN_TEX), &result.tex)
        .map_err(|error| ExportError::Io(error.to_string()))?;
    Ok(result)
}

/// The bibliography name this build asks bibtex for, or `None` without a
/// `.bib`.
///
/// `BuildSpec::default()` ships the CLI's `refs-paper`; that is not a
/// choice a host made, so it is replaced by [`DEFAULT_BIB_NAME`] exactly
/// like an empty name would be. A name the caller set stays.
fn bib_name(input: &ExportInput<'_>) -> Option<String> {
    input.bib?;
    let name = input.spec.bib_name.trim();
    if name.is_empty() || name == BuildSpec::default().bib_name {
        return Some(DEFAULT_BIB_NAME.to_string());
    }
    Some(name.to_string())
}

fn bib_file(bib_name: &str) -> String {
    format!("{bib_name}.bib")
}

/// The one place a host-supplied path is trusted: it has to stay inside
/// the work dir.
///
/// `..` and an absolute path (a Unix root, a Windows drive or UNC prefix)
/// are refused by name, because a host bug would otherwise write
/// anywhere the process can. `tempfile` would not help here: the guard has
/// to be about the name, not about who made the directory.
fn checked_name(name: &str) -> Result<(), ExportError> {
    let refuse = |why: &str| {
        Err(ExportError::Asset(format!(
            "{why}: {}",
            crate::error::py_repr(name)
        )))
    };
    if name.trim().is_empty() {
        return refuse("empty path");
    }
    for component in Path::new(name).components() {
        match component {
            Component::ParentDir => return refuse("path may not contain \"..\""),
            Component::RootDir | Component::Prefix(_) => return refuse("path may not be absolute"),
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    Ok(())
}

/// A fresh work dir under `root` (the process's temp dir in production).
///
/// No `tempfile` crate, so uniqueness comes from the pid, the clock and a
/// per-process counter, and `create_dir` (not `create_dir_all`) is the
/// atomic take: two builds never get the same directory, and a stale one
/// from a recycled pid costs another attempt instead of a shared log.
fn fresh_workdir(root: &Path) -> Result<PathBuf, ExportError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..32 {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_micros())
            .unwrap_or(0);
        let candidate = root.join(format!(
            "ikat-export-{}-{stamp}-{serial}",
            std::process::id()
        ));
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(ExportError::Io(format!(
                    "could not create a work dir under {}: {error}",
                    document::path_str(root)
                )))
            }
        }
    }
    Err(ExportError::Io(format!(
        "could not create a unique work dir under {} (32 attempts)",
        document::path_str(root)
    )))
}

/// The engine log a failed compile leaves behind: `main.log` for pdflatex,
/// `main-tectonic.log` for tectonic, `main-texres-stdout.log` for texres
/// (all named by `compile.rs`), else any `.log` it wrote.
fn engine_log(workdir: &Path) -> Option<PathBuf> {
    let preferred = workdir.join("main.log");
    if preferred.is_file() {
        return Some(preferred);
    }
    let mut logs: Vec<PathBuf> = std::fs::read_dir(workdir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file() && path.extension().is_some_and(|ext| ext == "log")
        })
        .collect();
    logs.sort();
    logs.into_iter().next()
}

/// The tail of the engine's log, as the error carries it.
fn log_tail(workdir: &Path) -> String {
    let Some(path) = engine_log(workdir) else {
        return String::new();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(LOG_TAIL_LINES);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory the test owns as the build root: unique per test, so two
    /// of them never look at each other's work dirs, and small enough that
    /// listing it stays instant — the system temp dir has thousands of
    /// entries and one `stat` per entry costs seconds on Windows.
    fn root(tag: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_micros())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "ikat-export-test-{tag}-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// What a build left under a test root: empty means it cleaned up.
    fn leftovers(root: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(root)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default()
    }

    fn spec() -> BuildSpec {
        let mut spec = BuildSpec::default();
        spec.diagrams.clear();
        spec.table_captions.clear();
        // `IEEEtran.bst` ships in a separate TeX Live package, so the
        // end-to-end test must not depend on it: the spec asks for plain.
        spec.bib_style = "plain".to_string();
        spec
    }

    fn input<'a>(md: &'a str, bib: Option<&'a str>) -> ExportInput<'a> {
        ExportInput {
            md,
            toml: "",
            spec: spec(),
            bib,
            assets: Vec::new(),
            engine: "pdflatex",
            ensure_packages: false,
        }
    }

    const BIB: &str = "@article{doe2026,\n  author = {Doe, Jane},\n  title = {A Paper},\n  \
                       journal = {Journal of Tests},\n  year = {2026}\n}\n";

    // ── asset paths ──────────────────────────────────────────────

    #[test]
    fn unsafe_asset_paths_are_refused_and_nothing_is_written() {
        let dir = root("unsafe-assets");
        for bad in [
            "../escape.txt",
            "figures/../../escape.txt",
            "/etc/escape.txt",
            "\\\\server\\share\\escape.txt",
            "C:/escape.txt",
            "",
        ] {
            let mut with_assets = input("# T\n\nBody.\n", None);
            with_assets.assets = vec![
                (bad.to_string(), b"x".to_vec()),
                ("probe.txt".to_string(), b"y".to_vec()),
            ];
            let error = prepare_in(&with_assets, &dir).unwrap_err();
            match &error {
                ExportError::Asset(message) => assert!(
                    message.contains(&crate::error::py_repr(bad)),
                    "the error must quote the refused name {bad:?}, got: {message}"
                ),
                other => panic!("{bad:?} should be an asset error, got {other:?}"),
            }
            // The check runs before the work dir exists, so the harmless
            // second asset never reached disk either.
            assert!(
                leftovers(&dir).is_empty(),
                "{bad:?} wrote something before it was refused"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_asset_paths_keep_their_subdirectories() {
        let dir = root("safe-assets");
        let mut with_assets = input("# T\n\nBody.\n", None);
        with_assets.assets = vec![
            ("figures/plot.pdf".to_string(), b"%PDF-1\n".to_vec()),
            ("plain.txt".to_string(), b"ok\n".to_vec()),
        ];
        let (workdir, _) = prepare_in(&with_assets, &dir).unwrap();
        assert_eq!(
            std::fs::read(workdir.join("figures/plot.pdf")).unwrap(),
            b"%PDF-1\n"
        );
        assert_eq!(std::fs::read(workdir.join("plain.txt")).unwrap(), b"ok\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── the bibliography ─────────────────────────────────────────

    #[test]
    fn bib_text_is_staged_under_refs_and_named_in_the_tex() {
        let dir = root("bib");
        let (workdir, result) = prepare_in(
            &input(
                "# T\n\n## 1. Intro\n\nSee [`doe2026`] for the argument.\n",
                Some(BIB),
            ),
            &dir,
        )
        .unwrap();
        let staged = std::fs::read_to_string(workdir.join("refs.bib")).unwrap();
        assert!(staged.contains("@article{doe2026"), "got: {staged}");
        assert!(
            result.tex.contains("\\bibliography{refs}"),
            "the weave must name the staged file, got:\n{}",
            result.tex
        );
        assert!(
            result.tex.contains("\\cite{doe2026}"),
            "got:\n{}",
            result.tex
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_explicit_bib_name_wins() {
        let dir = root("bib-name");
        let mut with_bib = input("# T\n\n## 1. Intro\n\nSee [`doe2026`].\n", Some(BIB));
        with_bib.spec.bib_name = "mynotes".to_string();
        let (workdir, result) = prepare_in(&with_bib, &dir).unwrap();
        assert!(workdir.join("mynotes.bib").is_file());
        assert!(result.tex.contains("\\bibliography{mynotes}"));
        assert!(!workdir.join("refs.bib").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bib_name_that_would_escape_is_refused() {
        let dir = root("bib-escape");
        let mut with_bib = input("# T\n\nBody.\n", Some(BIB));
        with_bib.spec.bib_name = "../escape".to_string();
        let error = prepare_in(&with_bib, &dir).unwrap_err();
        assert!(matches!(error, ExportError::Asset(_)), "got {error:?}");
        assert!(leftovers(&dir).is_empty(), "a refused name reached disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── the work dir ─────────────────────────────────────────────

    #[test]
    fn a_weave_failure_cleans_up_and_names_the_cause() {
        let dir = root("weave");
        // The bib's keys are the citation filter, so this key is dangling.
        let error = prepare_in(&input("# T\n\nSee [`nope`].\n", Some(BIB)), &dir).unwrap_err();
        match &error {
            ExportError::Weave(message) => assert!(
                message.contains("dangling citation key"),
                "got: {message}"
            ),
            other => panic!("expected a weave error, got {other:?}"),
        }
        assert!(error.to_string().starts_with("weave failed: "));
        // No engine ran, so nothing in the work dir is worth keeping.
        assert!(leftovers(&dir).is_empty(), "the work dir was kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_engine_is_refused_before_anything_is_written() {
        let dir = root("engine");
        let mut with_engine = input("# T\n\nBody.\n", None);
        with_engine.engine = "xelatex";
        with_engine.assets = vec![("probe.txt".to_string(), b"y".to_vec())];
        let error = prepare_in(&with_engine, &dir).unwrap_err();
        assert!(matches!(&error, ExportError::Engine(name) if name == "xelatex"), "got {error:?}");
        // The list is the engines this build accepts, so the assertion is on
        // the message shape and on the TeX list that never moves.
        assert!(
            error.to_string().starts_with("unknown engine 'xelatex' (pdflatex|tectonic|texres"),
            "got: {error}"
        );
        #[cfg(not(feature = "typst"))]
        assert_eq!(error.to_string(), "unknown engine 'xelatex' (pdflatex|tectonic|texres)");
        assert!(leftovers(&dir).is_empty(), "a refused engine reached disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `typst` is an engine only when the feature is built; without it the
    /// name is refused by the same check, before anything is written.
    #[cfg(not(feature = "typst"))]
    #[test]
    fn the_typst_engine_is_unknown_without_the_feature() {
        let dir = root("typst-off");
        let mut with_engine = input("# T\n\nBody.\n", None);
        with_engine.engine = "typst";
        with_engine.assets = vec![("probe.txt".to_string(), b"y".to_vec())];
        let error = prepare_in(&with_engine, &dir).unwrap_err();
        assert!(matches!(&error, ExportError::Engine(name) if name == "typst"), "got {error:?}");
        assert!(leftovers(&dir).is_empty(), "a refused engine reached disk");
        let _ = std::fs::remove_dir_all(&dir);
        // The public entry refuses it too, with the same error.
        let mut direct = input("# T\n\nBody.\n", None);
        direct.engine = "typst";
        assert!(matches!(
            markdown_to_pdf(direct).unwrap_err(),
            ExportError::Engine(_)
        ));
    }

    /// The compile-failure rule, on a real failure: a missing engine
    /// binary keeps the work dir and names it, so a host can read it or
    /// delete it. `texres` is rarely installed; skip where it is.
    #[test]
    fn a_failed_compile_keeps_the_work_dir_and_names_it() {
        if std::env::var_os("TEXRES_EXE").is_some() || crate::compile::which("texres").is_some() {
            eprintln!("skipping: texres is installed, its compile would succeed");
            return;
        }
        let mut with_engine = input("# T\n\nBody.\n", None);
        with_engine.engine = "texres";
        let error = markdown_to_pdf(with_engine).unwrap_err();
        let (message, workdir, log_tail) = match &error {
            ExportError::Compile {
                message,
                workdir,
                log_tail,
            } => (message.clone(), workdir.clone(), log_tail.clone()),
            other => panic!("a missing engine binary is a compile error, got {other:?}"),
        };
        assert!(message.contains("texres engine needs"), "got: {message}");
        assert!(workdir.is_dir(), "{} was removed", workdir.display());
        assert!(workdir.join(MAIN_TEX).is_file());
        assert!(log_tail.is_empty(), "no engine ran, got: {log_tail}");
        assert!(
            error.to_string().contains(&document::path_str(&workdir)),
            "the message must name the kept dir, got: {error}"
        );
        let _ = std::fs::remove_dir_all(&workdir);
    }

    #[test]
    fn a_compile_error_carries_the_log_tail() {
        let dir = root("log-tail");
        let lines: Vec<String> = (1..=100).map(|i| format!("log line {i}")).collect();
        std::fs::write(dir.join("main.log"), lines.join("\n")).unwrap();
        let tail = log_tail(&dir);
        let got: Vec<&str> = tail.lines().collect();
        assert_eq!(got.len(), LOG_TAIL_LINES);
        assert_eq!(got[0], "log line 61", "the tail is the end of the log");
        assert_eq!(got[LOG_TAIL_LINES - 1], "log line 100");
        // The text a host sees names the kept dir and quotes the tail.
        let error = ExportError::Compile {
            message: "pdflatex failed".to_string(),
            workdir: dir.clone(),
            log_tail: tail,
        };
        let text = error.to_string();
        assert!(text.starts_with("compile failed: pdflatex failed"), "got: {text}");
        assert!(text.contains("log line 100"), "got: {text}");
        assert!(text.contains(&document::path_str(&dir)), "got: {text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_successful_compile_removes_its_work_dir() {
        if crate::compile::which("pdflatex").is_none() {
            eprintln!("skipping: pdflatex is not on PATH");
            return;
        }
        let dir = root("cleanup");
        let md = "# T\n\n## 1. Intro\n\nOne paragraph.\n";
        let (workdir, result) = prepare_in(&input(md, None), &dir).unwrap();
        let out = finish(&input(md, None), workdir, result).unwrap();
        assert!(out.pdf.starts_with(b"%PDF-"), "not a PDF");
        assert!(leftovers(&dir).is_empty(), "the work dir was kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── end to end ───────────────────────────────────────────────

    #[test]
    fn a_tiny_manuscript_compiles_to_pdf_bytes() {
        if crate::compile::which("pdflatex").is_none() {
            eprintln!("skipping: pdflatex is not on PATH");
            return;
        }
        // Title, a paragraph with one citation, one display equation.
        let md = "# Host API\n\n## 1. Intro\n\nA paragraph citing [`doe2026`].\n\n\
                  $$E = mc^2$$\n";
        let out = markdown_to_pdf(input(md, Some(BIB))).unwrap();
        assert!(
            out.pdf.starts_with(b"%PDF-"),
            "not a PDF: {:?}",
            String::from_utf8_lossy(&out.pdf[..out.pdf.len().min(16)])
        );
        assert!(
            out.source.contains("\\bibliography{refs}") && out.source.contains("\\cite{doe2026}"),
            "the source must carry the citation, got:\n{}",
            out.source
        );
        assert!(
            out.pdf.len() > 1000,
            "suspiciously small PDF: {} bytes",
            out.pdf.len()
        );
    }

    // ── the typst engine (B2 of PLAN-BACKEND.md) ────────────────

    /// The point of the feature: PDF bytes with no TeX, no work dir and no
    /// binary outside this process.
    #[cfg(feature = "typst")]
    #[test]
    fn the_typst_engine_builds_in_memory_with_no_work_dir() {
        let dir = root("typst-e2e");
        let mut with_engine = input(
            "# Host API\n\n## Abstract\nShort.\n\n## 1. Intro\n\n\
             A paragraph citing [`doe2026`] with **bold** and $x^2$.\n\n\
             $$\\sum_{i=1}^{n} i$$\n\n| A | B |\n|---|---|\n| 1 | 2 |\n",
            Some(BIB),
        );
        with_engine.engine = "typst";
        with_engine.spec.table_captions = vec!["A table.".to_string()];
        let out = markdown_to_pdf(with_engine).unwrap();
        assert!(out.pdf.starts_with(b"%PDF-"), "not a PDF");
        // The returned source is Typst, not LaTeX, and it carries what the
        // manuscript said.
        assert!(out.source.contains("#bibliography(\"refs.bib\")"), "{}", out.source);
        assert!(out.source.contains("@doe2026"), "{}", out.source);
        assert!(!out.source.contains("\\documentclass"), "{}", out.source);
        // Nothing was staged on disk — there is no work dir to look at.
        assert!(leftovers(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The named errors cross the export boundary as weave errors, so a host
    /// sees them the same way it sees a dangling citation key.
    #[cfg(feature = "typst")]
    #[test]
    fn a_diagram_stops_a_typst_build() {
        let mut with_engine = input(
            "# Host API\n\n## 1. Intro\n\n```mermaid\ngraph TD\nA --> B\n```\n",
            None,
        );
        with_engine.engine = "typst";
        let error = markdown_to_pdf(with_engine).unwrap_err();
        assert!(error.to_string().starts_with("weave failed: "), "got: {error}");
        assert!(
            error.to_string().contains("mermaid diagrams are not supported"),
            "got: {error}"
        );
        assert!(error.to_string().contains("line 5"), "got: {error}");
    }
}
