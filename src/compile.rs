//! Host compiler driver (stage R3): every process ikat starts lives here.
//!
//! `python/ikat/compile.py` and `texenv.py` owned this until R3: the
//! pdflatex / bibtex ladder, the 600/120/900 s timeouts, `shutil.which`
//! and four `subprocess.run` calls. The Python names survive as PyO3
//! delegations; this module is the only place that resolves an
//! executable through `PATH` + `PATHEXT` or spawns a child.
//!
//! Windows note: `tlmgr` and `latexmk` ship as `.bat` wrappers, and
//! `CreateProcess` cannot launch a bare `tlmgr` (WinError 2) — the
//! probe below returns the resolved path, which is what `Command`
//! needs, exactly like `shutil.which` did for Python.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A compile failure; the Python wrapper turns this into `CompileError`
/// (a `RuntimeError` subclass) with the message unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError(pub String);

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CompileError {}

impl CompileError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

/// `pdflatex` pass timeout (one pass; the ladder runs up to three).
pub const RUN_TIMEOUT_SECS: u64 = 600;
/// `kpsewhich` probe timeout.
pub const PROBE_TIMEOUT_SECS: u64 = 120;
/// `tlmgr install` timeout.
pub const INSTALL_TIMEOUT_SECS: u64 = 900;

/// `tlmgr is unavailable or failed` advice; the tail of every ensure
/// report that could not fix itself.
pub const MANUAL_HINT: &str = "tlmgr is unavailable or failed. Options: install the package from \
a TeX Live archive (unpack systems/texlive/tlnet/archive/<pkg>.tar.xz, \
copy its tex/ tree into the texmf-local tree, run mktexlsr); \
or on Windows use MiKTeX Portable, which auto-installs missing \
packages at compile time.";

/// Resolve a program name the way `shutil.which` did: an explicit path
/// is used as-is, a bare name is searched along `PATH`, and on Windows
/// each directory is retried with every `PATHEXT` suffix so `.bat`
/// wrappers (`tlmgr.bat`, `latexmk.bat`) are found.
pub fn which(exe: &str) -> Option<PathBuf> {
    let direct = Path::new(exe);
    let has_separator = exe.contains('/') || exe.contains('\\');
    if has_separator || direct.is_absolute() {
        return if direct.is_file() {
            Some(direct.to_path_buf())
        } else {
            None
        };
    }
    let path = std::env::var_os("PATH")?;
    let suffix = Path::new(exe).extension().is_some();
    let exts = pathext();
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
        if suffix {
            continue;
        }
        for ext in &exts {
            let candidate = dir.join(format!("{exe}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// `PATHEXT` suffixes, lowercased, or nothing off Windows.
fn pathext() -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let raw = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    let mut out: Vec<String> = raw
        .split(';')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if out.is_empty() {
        out = vec![".com".into(), ".exe".into(), ".bat".into(), ".cmd".into()];
    }
    out
}

/// One finished child: captured streams, exit code, timeout flag.
struct Captured {
    stdout: String,
    stderr: String,
    code: Option<i32>,
    timed_out: bool,
}

fn read_all<R: Read + Send + 'static>(mut reader: R) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        buf
    })
}

/// Spawn, capture both streams, and kill the child at `timeout`.
///
/// A reader thread per stream keeps a chatty engine from filling the
/// pipe and deadlocking while the parent polls for exit.
fn capture(
    program: &Path,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: Duration,
) -> std::io::Result<Captured> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child: Child = cmd.spawn()?;
    let out = read_all(child.stdout.take().expect("piped stdout"));
    let err = read_all(child.stderr.take().expect("piped stderr"));
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break Some(status),
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    let stdout = String::from_utf8_lossy(&out.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
    Ok(Captured {
        stdout,
        stderr,
        code: status.and_then(|s| s.code()),
        timed_out,
    })
}

/// Last `n` chars of a Python-style `stdout + stderr` tail.
fn tail(text: &str, n: usize) -> String {
    let count = text.chars().count();
    if count <= n {
        return text.to_string();
    }
    text.chars().skip(count - n).collect()
}

/// Run one tool, raising the `_run` messages: a missing program and a
/// non-zero exit are both `CompileError`s naming the tool.
fn run(
    program: &Path,
    exe: &str,
    args: &[&str],
    cwd: Option<&Path>,
    timeout_secs: u64,
) -> Result<String, CompileError> {
    let captured = match capture(program, args, cwd, Duration::from_secs(timeout_secs)) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CompileError::new(format!(
                "{exe} not on PATH - install a TeX distribution \
                 (TinyTeX: https://yihui.org/tinytex) and run \
                 `ikat check --install` for the packages"
            )))
        }
        Err(e) => {
            return Err(CompileError::new(format!(
                "{exe} could not be started in {}: {e}",
                cwd.map(|p| p.display().to_string()).unwrap_or_default()
            )))
        }
    };
    if captured.timed_out {
        return Err(CompileError::new(format!(
            "{exe} timed out after {timeout_secs}s in {}",
            cwd.map(|p| p.display().to_string()).unwrap_or_default()
        )));
    }
    if captured.code != Some(0) {
        let raw = format!("{}{}", captured.stdout, captured.stderr);
        return Err(CompileError::new(format!(
            "{exe} failed in {}:\n{}",
            cwd.map(|p| p.display().to_string()).unwrap_or_default(),
            tail(&raw, 2000)
        )));
    }
    Ok(captured.stdout)
}

/// `Path(name).stem`, Python's rule (`.tex` has stem `.tex`, `a.tar.tex`
/// has stem `a.tar`).
pub fn py_stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let leading_dots = base.chars().take_while(|c| *c == '.').count();
    match base[leading_dots..].rfind('.') {
        Some(i) if leading_dots + i > 0 => base[..leading_dots + i].to_string(),
        _ => base.to_string(),
    }
}

/// Is there a `*.bib` next to the main file? (`Path.glob("*.bib")`.)
fn has_bib(workdir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(workdir) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().ends_with(".bib"))
}

/// The `\bibliography{a,b}` names a `.tex` declares, in source order
/// (empty when the document has no bibliography).
#[cfg_attr(not(feature = "cli"), allow(dead_code))]
fn bib_names(tex: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (idx, _) in tex.match_indices("\\bibliography{") {
        let start = idx + "\\bibliography{".len();
        let Some(end) = tex[start..].find('}') else {
            continue;
        };
        for name in tex[start..start + end].split(',') {
            let name = name.trim();
            if !name.is_empty() && !names.iter().any(|seen| seen == name) {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// Why bibtex will not resolve this build's citations, or `None` when
/// it will (N-2).
///
/// `--bib` used to only filter the keyset: the `.tex` kept naming
/// `refs-paper`, no `.bib` ever reached the outdir, bibtex was skipped
/// and every citation printed `[?]` with exit 0. `ikat build` asks this
/// before compiling and reports the answer as a note, so the silently
/// wrong PDF is at least announced. `main_tex` is resolved inside
/// `workdir`, which is the outdir the compile will run in.
///
/// Only `ikat build` reads it, so a build without the `cli` feature
/// (the wheel, the MCP server) has no caller for it.
#[cfg_attr(not(feature = "cli"), allow(dead_code))]
pub fn bib_note(workdir: &Path, main_tex: &str) -> Option<String> {
    let source = crate::document::read_text(&workdir.join(main_tex)).ok()?;
    let cites = ["\\cite{", "\\citep{", "\\citet{", "\\citep*{", "\\citet*{"]
        .iter()
        .any(|cmd| source.contains(cmd));
    if !cites {
        return None;
    }
    let names = bib_names(&source);
    if names.is_empty() {
        return Some(
            "the manuscript cites with \\cite but the .tex has no \\bibliography{}: \
             citations will print [?]"
                .to_string(),
        );
    }
    let missing: Vec<String> = names
        .iter()
        .filter(|name| !workdir.join(format!("{name}.bib")).is_file())
        .map(|name| format!("{name}.bib"))
        .collect();
    if !missing.is_empty() {
        return Some(format!(
            "bibtex has no {} in the output directory for \\bibliography{{{}}}: \
             citations will print [?] (pass --bib or copy the file next to the .tex)",
            missing.join(", "),
            names.join(",")
        ));
    }
    if which("bibtex").is_none() {
        return Some(format!(
            "bibtex is not on PATH, so the .bbl for \\bibliography{{{}}} is never built: \
             citations will print [?]",
            names.join(",")
        ));
    }
    None
}

/// Fail before the compile when bibtex's style file is not installed
/// (N-2 follow-up).
///
/// `\bibliographystyle{IEEEtran}` asks bibtex for `IEEEtran.bst`, which
/// TeX Live ships in the separate `ieeetran` package — a TinyTeX install
/// with the class and without the style then stops bibtex with
/// "I couldn't open style file", and the build that used to skip bibtex
/// would now fail with that raw transcript (or, before this stage, print
/// `[?]` and exit 0). Probing `S.bst` with kpsewhich turns it into one
/// sentence that names the file, the package and both fixes.
fn require_bib_style(workdir: &Path, main_tex: &str) -> Result<(), CompileError> {
    let Ok(source) = crate::document::read_text(&workdir.join(main_tex)) else {
        return Ok(());
    };
    let Some(style) = crate::texenv::bibliography_style(&source) else {
        return Ok(());
    };
    if !source.contains("\\bibliography{") {
        return Ok(());
    }
    let bst = format!("{style}.bst");
    // bibtex looks in the working directory first: a `.bst` the caller
    // staged next to the `.tex` (the showcase build does) counts.
    if workdir.join(&bst).is_file() {
        return Ok(());
    }
    let probed = probe(std::slice::from_ref(&bst));
    if probed.first().and_then(|(_, found)| *found) != Some(false) {
        return Ok(());
    }
    let package = crate::texenv::bib_style_tlmgr(&style);
    Err(CompileError::new(format!(
        "bibtex style {bst} is not installed (TeX Live package {}) - bibtex would stop \
         with \"I couldn't open style file {bst}\" and leave every citation [?]. \
         Install it with --ensure-packages (tlmgr install {package}), or name a style that ships \
         with TeX Live: --bib-style plain|abbrv|unsrt|alpha|ieeetr",
        crate::error::py_repr(&package)
    )))
}

/// The one PDF-exists check: three engines, one message.
fn require_pdf(path: PathBuf, main_tex: &str) -> Result<PathBuf, CompileError> {
    if path.exists() {
        Ok(path)
    } else {
        Err(CompileError::new(format!("no PDF produced for {main_tex}")))
    }
}

/// The engine names [`compile_pdf`] accepts, for callers that check a
/// name before they have anything to compile (`export.rs`).
pub const ENGINES: [&str; 3] = ["pdflatex", "tectonic", "texres"];

/// Compile `main_tex` inside `workdir`; return the PDF path.
///
/// `engine` is `pdflatex` (default), `tectonic` or `texres`. With
/// `ensure_packages`, probe the preamble first and `tlmgr install`
/// what is missing before the first pass.
pub fn compile_pdf(
    workdir: &Path,
    main_tex: &str,
    ensure_packages: bool,
    engine: &str,
) -> Result<PathBuf, CompileError> {
    match engine {
        "tectonic" => return compile_tectonic(workdir, main_tex),
        "texres" => return compile_texres(workdir, main_tex),
        "pdflatex" => {}
        other => {
            return Err(CompileError::new(format!(
                "unknown engine {} (pdflatex|tectonic|texres)",
                crate::error::py_repr(other)
            )))
        }
    }
    let Some(pdflatex) = which("pdflatex") else {
        return Err(CompileError::new(
            "pdflatex not on PATH - install a TeX distribution \
             (TinyTeX: https://yihui.org/tinytex), weave to .tex with \
             --no-pdf, or use engine='tectonic' or engine='texres' \
             with the respective binary on PATH",
        ));
    };
    if ensure_packages {
        let source = crate::document::read_text(&workdir.join(main_tex))
            .map_err(|e| CompileError::new(e.to_string()))?;
        let report = ensure(&source, true);
        if !report.ok {
            return Err(CompileError::new(format!(
                "missing TeX packages for {main_tex}: {} {} {}",
                crate::error::py_list(&report.missing),
                crate::error::py_list(&report.unprobed),
                report.hint
            )));
        }
    }
    let stem = py_stem(main_tex);
    // A style bibtex cannot load is a hard stop with an actionable
    // message, never a PDF whose every citation reads `[?]`.
    require_bib_style(workdir, main_tex)?;
    let pass = ["-halt-on-error", "-interaction=nonstopmode", main_tex];
    run(
        &pdflatex,
        "pdflatex",
        &pass,
        Some(workdir),
        RUN_TIMEOUT_SECS,
    )?;
    if has_bib(workdir) {
        if let Some(bibtex) = which("bibtex") {
            run(&bibtex, "bibtex", &[&stem], Some(workdir), RUN_TIMEOUT_SECS)?;
            run(
                &pdflatex,
                "pdflatex",
                &pass,
                Some(workdir),
                RUN_TIMEOUT_SECS,
            )?;
        }
    }
    run(
        &pdflatex,
        "pdflatex",
        &pass,
        Some(workdir),
        RUN_TIMEOUT_SECS,
    )?;
    require_pdf(workdir.join(format!("{stem}.pdf")), main_tex)
}

/// `TECTONIC_EXE`, else `tectonic` on PATH.
fn engine_binary(var: &str, name: &str) -> Option<PathBuf> {
    match std::env::var(var) {
        Ok(value) if !value.is_empty() => Some(PathBuf::from(value)),
        _ => which(name),
    }
}

fn compile_tectonic(workdir: &Path, main_tex: &str) -> Result<PathBuf, CompileError> {
    let exe = engine_binary("TECTONIC_EXE", "tectonic");
    let embedded = cfg!(all(feature = "tectonic", target_os = "linux"));
    if !embedded && exe.is_none() {
        return Err(CompileError::new(
            "tectonic engine needs the `tectonic` binary (TECTONIC_EXE or PATH) \
             or an ikat built with the `tectonic` cargo feature",
        ));
    }
    let source = crate::document::read_text(&workdir.join(main_tex))
        .map_err(|e| CompileError::new(e.to_string()))?;
    // XeTeX is UTF-8 native; the variant comes from `doc.rs`, which owns
    // the line that has to go. No host layer edits Rust output.
    let tex = crate::doc::tex_for_tectonic(&source);
    let stem = py_stem(main_tex);
    #[cfg(all(feature = "tectonic", target_os = "linux"))]
    {
        let pdf = workdir.join(format!("{stem}-tectonic.pdf"));
        let bytes = crate::tectonic::compile_tectonic(&tex).map_err(CompileError::new)?;
        std::fs::write(&pdf, bytes)
            .map_err(|e| CompileError::new(format!("{}: {e}", pdf.display())))?;
        return Ok(pdf);
    }
    #[cfg(not(all(feature = "tectonic", target_os = "linux")))]
    {
        let src = workdir.join(format!("{stem}-tectonic.tex"));
        // `src.write_text(tex)` in compile.py: platform newlines.
        std::fs::write(&src, crate::document::platform_newlines(&tex).as_bytes())
            .map_err(|e| CompileError::new(format!("{}: {e}", src.display())))?;
        // `--keep-logs`: tectonic otherwise swallows the XeTeX log and
        // undefined citations pass silently. The stdout transcript
        // lands beside it as a run record.
        let out = run(
            exe.as_deref().expect("checked above"),
            "tectonic",
            &["--keep-logs", &src.file_name().unwrap().to_string_lossy()],
            Some(workdir),
            RUN_TIMEOUT_SECS,
        )?;
        let log = workdir.join(format!("{stem}-tectonic-stdout.log"));
        write_log(&log, &out)?;
        require_pdf(workdir.join(format!("{stem}-tectonic.pdf")), main_tex)
    }
}

fn compile_texres(workdir: &Path, main_tex: &str) -> Result<PathBuf, CompileError> {
    let Some(exe) = engine_binary("TEXRES_EXE", "texres") else {
        return Err(CompileError::new(
            "texres engine needs the texres binary (TEXRES_EXE or PATH) - \
             releases: https://github.com/leoliu0/texres",
        ));
    };
    let out = run(&exe, "texres", &[main_tex], Some(workdir), RUN_TIMEOUT_SECS)?;
    let stem = py_stem(main_tex);
    let log = workdir.join(format!("{stem}-texres-stdout.log"));
    write_log(&log, &out)?;
    require_pdf(workdir.join(format!("{stem}.pdf")), main_tex)
}

/// A run transcript, written the way compile.py did: the process text
/// with universal newlines (`text=True`), then `Path.write_text`.
fn write_log(log: &Path, out: &str) -> Result<(), CompileError> {
    let text = crate::document::universal_newlines(out);
    std::fs::write(log, crate::document::platform_newlines(&text).as_bytes())
        .map_err(|e| CompileError::new(format!("{}: {e}", log.display())))
}

// ── texenv: probe installed packages, install what is missing ────────

/// `(probe file, tlmgr package)` pairs a `.tex` source requires.
pub fn needs(tex: &str) -> Vec<(String, String)> {
    let class = crate::texenv::document_class(tex);
    let mut req =
        crate::texenv::package_needs(&crate::texenv::used_packages(tex), class.as_deref());
    // `\bibliographystyle{S}` is bibtex's own input: `S.bst` has to be
    // installed too, and a class does not bring its style with it
    // (IEEEtran.cls ships, IEEEtran.bst often does not). Only required
    // when a `\bibliography{}` will actually run bibtex.
    if tex.contains("\\bibliography{") {
        if let Some(style) = crate::texenv::bibliography_style(tex) {
            let pair = (
                format!("{style}.bst"),
                crate::texenv::bib_style_tlmgr(&style),
            );
            if !req.contains(&pair) {
                req.push(pair);
            }
        }
    }
    for line in crate::doc::tex_extra_packages(tex) {
        // "\usepackage{float}" -> ("float.sty", "float")
        let name = line
            .split_once('{')
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(name, _)| name.to_string())
            .unwrap_or_default();
        let pair = (format!("{name}.sty"), name);
        if !req.contains(&pair) {
            req.push(pair);
        }
    }
    req
}

/// Map each file to `Some(true/false)` via `kpsewhich`; `None` when not
/// probed (no kpsewhich). One subprocess for the whole list: kpsewhich
/// prints a path per file it finds, so anything not echoed back is
/// missing.
pub fn probe(files: &[String]) -> Vec<(String, Option<bool>)> {
    let Some(kpsewhich) = which("kpsewhich") else {
        return files.iter().map(|f| (f.clone(), None)).collect();
    };
    let args: Vec<&str> = files.iter().map(|f| f.as_str()).collect();
    let captured = match capture(
        &kpsewhich,
        &args,
        None,
        Duration::from_secs(PROBE_TIMEOUT_SECS),
    ) {
        Ok(c) if !c.timed_out => c,
        _ => return files.iter().map(|f| (f.clone(), None)).collect(),
    };
    let found: std::collections::HashSet<String> = captured
        .stdout
        .lines()
        .map(|line| {
            let base = line.rsplit('/').next().unwrap_or(line);
            base.rsplit('\\').next().unwrap_or(base).to_string()
        })
        .collect();
    files
        .iter()
        .map(|f| (f.clone(), Some(found.contains(f))))
        .collect()
}

/// One check/ensure report: what is needed, missing, or unprobable.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub needs: Vec<(String, String)>,
    pub missing: Vec<String>,
    pub unprobed: Vec<String>,
    pub ok: bool,
    pub installed_now: Vec<String>,
    pub hint: String,
}

pub fn check(tex: &str) -> Report {
    let needs = needs(tex);
    let files: Vec<String> = needs.iter().map(|(f, _)| f.clone()).collect();
    let probed = probe(&files);
    let verdict = |file: &str| -> Option<bool> {
        probed
            .iter()
            .find(|(name, _)| name == file)
            .and_then(|(_, value)| *value)
    };
    let missing: Vec<String> = needs
        .iter()
        .filter(|(f, _)| verdict(f) == Some(false))
        .map(|(f, _)| f.clone())
        .collect();
    let unprobed: Vec<String> = needs
        .iter()
        .filter(|(f, _)| verdict(f).is_none())
        .map(|(f, _)| f.clone())
        .collect();
    Report {
        ok: missing.is_empty() && unprobed.is_empty(),
        needs,
        missing,
        unprobed,
        installed_now: Vec::new(),
        hint: String::new(),
    }
}

/// Probe, and `tlmgr install` what is missing.
///
/// Never raises for missing packages (returns `ok: false` + `hint`);
/// a missing `tlmgr` is a hint too, not a failure.
pub fn ensure(tex: &str, install: bool) -> Report {
    let mut rep = check(tex);
    rep.installed_now = Vec::new();
    if rep.missing.is_empty() || !install {
        rep.hint = if rep.ok {
            String::new()
        } else {
            MANUAL_HINT.to_string()
        };
        return rep;
    }
    let Some(tlmgr) = which("tlmgr") else {
        rep.hint = format!("tlmgr not on PATH. {MANUAL_HINT}");
        return rep;
    };
    let mut pkgs: Vec<String> = rep
        .needs
        .iter()
        .filter(|(f, _)| rep.missing.contains(f))
        .map(|(_, pkg)| pkg.clone())
        .collect();
    pkgs.sort();
    pkgs.dedup();
    let mut args = vec!["install".to_string()];
    args.extend(pkgs);
    let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
    let captured = capture(
        &tlmgr,
        &args,
        None,
        Duration::from_secs(INSTALL_TIMEOUT_SECS),
    );
    let succeeded = matches!(&captured, Ok(c) if !c.timed_out && c.code == Some(0));
    if succeeded {
        let was_missing: Vec<String> = rep.missing.clone();
        rep = check(tex);
        rep.installed_now = {
            let mut now: Vec<String> = was_missing
                .into_iter()
                .filter(|f| !rep.missing.contains(f))
                .collect();
            now.sort();
            now
        };
        rep.hint = if rep.ok {
            String::new()
        } else {
            MANUAL_HINT.to_string()
        };
    } else {
        let raw = match captured {
            Ok(c) => format!("{}{}", c.stdout, c.stderr),
            Err(e) => e.to_string(),
        };
        rep.hint = format!("tlmgr failed: {} {MANUAL_HINT}", tail(&raw, 800));
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stem_matches_python_for_the_awkward_names() {
        assert_eq!(py_stem("doc.tex"), "doc");
        assert_eq!(py_stem("a.tar.tex"), "a.tar");
        assert_eq!(py_stem(".tex"), ".tex");
        assert_eq!(py_stem("noext"), "noext");
        assert_eq!(py_stem("dir/doc.tex"), "doc");
    }

    #[test]
    fn which_resolves_an_explicit_path_and_misses_a_bare_name() {
        let exe = std::env::current_exe().expect("test binary path");
        let explicit = exe.to_string_lossy().into_owned();
        assert_eq!(which(&explicit), Some(exe));
        assert!(which("ikat-definitely-not-on-path").is_none());
    }

    #[test]
    fn needs_adds_the_extra_package_pairs_once() {
        let req = needs("\\usepackage{tikz,pgfplots}\\n\\begin{document}\\end{document}\\n");
        assert!(req.contains(&("tikz.sty".to_string(), "pgf".to_string())));
        assert!(req.contains(&("pgfplots.sty".to_string(), "pgfplots".to_string())));
        let rot = needs("\\begin{sidewaystable}\\end{sidewaystable}\\n");
        assert_eq!(rot.iter().filter(|(f, _)| f == "rotating.sty").count(), 1);
    }

    #[test]
    fn probe_without_kpsewhich_reports_unprobed() {
        // Only meaningful where the tool is absent; otherwise the probe
        // answers from the real TeX tree and never returns None.
        if which("kpsewhich").is_some() {
            return;
        }
        let probed = probe(&["article.cls".to_string()]);
        assert_eq!(probed, vec![("article.cls".to_string(), None)]);
    }

    #[test]
    fn unknown_engine_names_the_options() {
        let err = compile_pdf(Path::new("."), "t.tex", false, "luatex").unwrap_err();
        assert_eq!(err.0, "unknown engine 'luatex' (pdflatex|tectonic|texres)");
    }

    #[test]
    fn bib_names_reads_the_declaration() {
        assert_eq!(
            bib_names("\\bibliography{refs}\n"),
            vec!["refs".to_string()]
        );
        assert_eq!(
            bib_names("\\bibliography{a, b}\n\\bibliography{c}\n"),
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
        assert!(bib_names("\\begin{document}x\\end{document}\n").is_empty());
    }

    #[test]
    fn bib_note_names_the_missing_bibliography() {
        // N-2: the build used to exit 0 with every citation `[?]`.
        let dir = std::env::temp_dir().join(format!("ikat-bib-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("sandbox");
        let tex = dir.join("d.tex");
        // No \cite at all: nothing to warn about.
        std::fs::write(&tex, "\\documentclass{article}\n\\begin{document}x\\end{document}\n")
            .unwrap();
        assert_eq!(bib_note(&dir, "d.tex"), None);
        // A cite with no \bibliography{}: the .tex cannot resolve it.
        std::fs::write(
            &tex,
            "\\documentclass{article}\n\\begin{document}see \\cite{k}\\end{document}\n",
        )
        .unwrap();
        let note = bib_note(&dir, "d.tex").expect("a note");
        assert!(note.contains("no \\bibliography{}"), "{note}");
        // A cite and a declaration, but no .bib next to the .tex.
        std::fs::write(
            &tex,
            "\\documentclass{article}\n\\begin{document}see \\cite{k}\n\
             \\bibliography{refs}\\end{document}\n",
        )
        .unwrap();
        let note = bib_note(&dir, "d.tex").expect("a note");
        assert!(note.contains("no refs.bib"), "{note}");
        assert!(note.contains("--bib"), "{note}");
        // Staged: bibtex can run (only the tool itself can still be
        // missing, which is the next note).
        std::fs::write(dir.join("refs.bib"), "@article{k, title={A}}\n").unwrap();
        let note = bib_note(&dir, "d.tex");
        if which("bibtex").is_some() {
            assert_eq!(note, None);
        } else {
            assert!(note.expect("a note").contains("bibtex is not on PATH"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bibliography_style_is_part_of_the_package_needs() {
        // `ikat check` and `--ensure-packages` have to see bibtex's own
        // input, not only the preamble.
        let tex = "\\documentclass{article}\n\\bibliographystyle{IEEEtran}\n\
                   \\bibliography{refs}\n";
        let req = needs(tex);
        assert!(
            req.contains(&("IEEEtran.bst".to_string(), "ieeetran".to_string())),
            "{req:?}"
        );
        // No `\bibliography{}` means bibtex never runs: nothing to probe.
        let no_bib = "\\documentclass{article}\n\\bibliographystyle{IEEEtran}\n";
        assert!(!needs(no_bib)
            .iter()
            .any(|(file, _)| file.ends_with(".bst")));
    }

    #[test]
    fn a_missing_bst_style_stops_the_compile_with_the_fix() {
        if which("kpsewhich").is_none() {
            return; // nothing can tell installed from missing
        }
        let dir = std::env::temp_dir().join(format!("ikat-bst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("sandbox");
        let tex = dir.join("d.tex");
        std::fs::write(
            &tex,
            "\\documentclass{article}\n\\bibliographystyle{ikat-no-such-style}\n\
             \\bibliography{refs}\n",
        )
        .unwrap();
        let err = require_bib_style(&dir, "d.tex").unwrap_err();
        let message = err.to_string();
        assert!(message.contains("ikat-no-such-style.bst"), "{message}");
        assert!(message.contains("ikat-no-such-style"), "{message}");
        assert!(message.contains("--ensure-packages"), "{message}");
        assert!(message.contains("--bib-style"), "{message}");
        // A style staged next to the `.tex` is what bibtex reads first.
        std::fs::write(dir.join("ikat-no-such-style.bst"), "% local\n").unwrap();
        assert_eq!(require_bib_style(&dir, "d.tex").ok(), Some(()));
        // No `\bibliography{}` (or no style): nothing to check.
        std::fs::write(&tex, "\\documentclass{article}\n\\bibliography{refs}\n").unwrap();
        assert_eq!(require_bib_style(&dir, "d.tex").ok(), Some(()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
