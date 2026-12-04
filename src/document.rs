//! Host document layer (stage R3): the filesystem work `document.py`
//! used to own.
//!
//! Path resolution for `build_from_paths`, the local-figure policy
//! (`stat`, format check, PDF page count), and the `[template]` file
//! reads live here; `doc.rs` still does the pure weave. The Python
//! names survive as PyO3 delegations with the same signatures and
//! return types.
//!
//! Errors carry the Python exception they should become: `Io` (an
//! `OSError`, or `FileNotFoundError`), `Value` (a `ValueError`, already
//! rendered with `file:line:` attribution where the caller had paths),
//! `Compile` (the `CompileError` class) and `Skill` (a `KeyError`).

use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use regex::bytes::Regex as BytesRegex;
use regex::Regex;

use crate::model::{BuildResult, BuildSpec, LocalFigure};

/// A host-layer failure, tagged with the Python exception it maps to.
#[derive(Debug, Clone)]
pub enum HostError {
    /// A file could not be read or written.
    Io { not_found: bool, message: String },
    /// A `ValueError` whose final text is already built.
    Value(String),
    /// A `CompileError` from `src/compile.rs`.
    Compile(String),
    /// An unknown skill name (a `KeyError` on the Python side).
    Skill(String),
}

impl HostError {
    /// An I/O error in Python's wording: `[Errno N] text: 'path'`.
    pub fn io(error: &io::Error, path: &Path) -> Self {
        let (code, text) = match error.kind() {
            io::ErrorKind::NotFound => (2, "No such file or directory".to_string()),
            io::ErrorKind::PermissionDenied => (13, "Permission denied".to_string()),
            _ => {
                let code = error.raw_os_error().unwrap_or(5);
                let text = error.to_string();
                let text = text.split(" (os error").next().unwrap_or(&text).to_string();
                (code, text)
            }
        };
        Self::Io {
            not_found: error.kind() == io::ErrorKind::NotFound,
            message: format!(
                "[Errno {code}] {text}: {}",
                crate::error::py_repr(&path_str(path))
            ),
        }
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::Value(message.into())
    }

    pub fn is_not_found(&self) -> bool {
        matches!(
            self,
            Self::Io {
                not_found: true,
                ..
            }
        )
    }

    /// Which Python exception class this failure is (stage R6):
    /// the mapping lives in `error::ErrorKind`, not at each call site.
    pub fn kind(&self) -> crate::error::ErrorKind {
        use crate::error::ErrorKind;
        match self {
            Self::Io { not_found: true, .. } => ErrorKind::NotFound,
            Self::Io { .. } => ErrorKind::Io,
            Self::Value(_) => ErrorKind::Data,
            Self::Compile(_) => ErrorKind::Compile,
            Self::Skill(_) => ErrorKind::Skill,
        }
    }
}

impl From<crate::compile::CompileError> for HostError {
    fn from(error: crate::compile::CompileError) -> Self {
        Self::Compile(error.0)
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { message, .. } => f.write_str(message),
            Self::Value(message) | Self::Compile(message) | Self::Skill(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for HostError {}

/// `str(Path(p))`: native separators, `.` components dropped, duplicate
/// separators collapsed, `.` for the empty path. Python's path classes
/// normalise on construction; Rust's keep the bytes they were given, so
/// any message that names a path goes through here.
pub fn path_str(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let mut out = String::new();
    let mut rest: &str = &raw;
    if cfg!(windows) {
        // Keep a drive prefix ("C:") or a UNC root ("\\\\server") verbatim.
        if raw.len() >= 2 && raw.as_bytes()[1] == b':' {
            out.push_str(&raw[..2]);
            rest = &raw[2..];
        } else if raw.starts_with("\\\\") {
            out.push_str("\\\\");
            rest = raw.trim_start_matches('\\');
        }
    }
    let absolute = rest.starts_with('/') || rest.starts_with('\\');
    let parts: Vec<&str> = rest
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() {
        return if out.is_empty() {
            ".".to_string()
        } else {
            format!("{out}{sep}")
        };
    }
    if absolute && !out.ends_with(sep) {
        out.push(sep);
    }
    out.push_str(&parts.join(&sep.to_string()));
    out
}

/// Absolute, lexically normalised path (`Path.resolve()`, strict=False).
pub fn absolute(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        out
    }
}

/// `Path.read_text(encoding="utf-8")`: bytes, strict UTF-8, universal
/// newlines (`\r\n` and `\r` become `\n`), and one leading U+FEFF
/// dropped (N-3: PowerShell's `Get-Content | …` and some editors write
/// one, which the unicode gate would otherwise reject).
pub fn read_text(path: &Path) -> Result<String, HostError> {
    let bytes = std::fs::read(path).map_err(|e| HostError::io(&e, path))?;
    let text = String::from_utf8(bytes).map_err(|_| {
        HostError::Value(format!(
            "'utf-8' codec can't decode file {}",
            crate::error::py_repr(&path_str(path))
        ))
    })?;
    let text = crate::unicode::strip_bom(text.as_str());
    if text.contains('\r') {
        Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Ok(text.to_string())
    }
}

/// `as_posix()`: forward slashes, whatever the platform.
pub fn as_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// `Path.write_text(text, encoding="utf-8")`: UTF-8 bytes, and (on
/// Windows) `\n` translated to the platform separator — what every
/// Python caller of this path wrote, and what makes `ikat build`'s
/// `.tex` byte-identical to `examples/ikat-paper/build.py`'s.
pub fn write_text(path: &Path, text: &str) -> Result<(), HostError> {
    std::fs::write(path, platform_newlines(text).as_bytes()).map_err(|e| HostError::io(&e, path))
}

/// The bytes `Path.write_text` would write for `text`: `\n` becomes the
/// platform separator (`\r\n` on Windows). Callers that keep their own
/// error text write these bytes with `std::fs::write` themselves.
pub fn platform_newlines(text: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) && text.contains('\n') {
        std::borrow::Cow::Owned(text.replace('\n', "\r\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// What `subprocess.run(..., text=True)` hands Python: universal
/// newlines, so `\r\n` and a lone `\r` both arrive as `\n`.
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("static pattern"))
}

fn img_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r#"!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)"#)
}

fn frag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(?i)#page=(\d+)$")
}

fn remote_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"(?i)^(https?://|mailto:|data:|#)")
}

fn page_re() -> &'static BytesRegex {
    static RE: OnceLock<BytesRegex> = OnceLock::new();
    RE.get_or_init(|| BytesRegex::new(r"(?-u)/Type\s*/Page([^sA-Za-z]|$)").expect("static pattern"))
}

fn pages_re() -> &'static BytesRegex {
    static RE: OnceLock<BytesRegex> = OnceLock::new();
    RE.get_or_init(|| BytesRegex::new(r"(?-u)/Type\s*/Pages([^A-Za-z]|$)").expect("static pattern"))
}

fn stream_re() -> &'static BytesRegex {
    static RE: OnceLock<BytesRegex> = OnceLock::new();
    RE.get_or_init(|| BytesRegex::new(r"(?s-u)stream\r?\n(.*?)endstream").expect("static pattern"))
}

/// `Path.suffix.lower()`: the last `.ext`, empty for no dot and for
/// dotfiles.
fn suffix_lower(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(i) if i > 0 => name[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// The `convert …` hints for formats pdflatex cannot embed.
fn convert_hint(ext: &str) -> &'static str {
    match ext {
        ".gif" => "convert GIF to PNG and re-run",
        ".svg" => "convert SVG to PDF and re-run",
        ".tif" => "convert to PNG and re-run",
        ".tiff" => "convert to PNG and re-run",
        ".bmp" => "convert to PNG and re-run",
        _ => "unsupported format for pdflatex",
    }
}

fn inflate(blob: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(blob)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

/// Conservative PDF page count: page dicts in raw objects plus
/// zlib-inflated streams (modern PDFs compress them), with exactly-one
/// catalog root as a sanity gate.
///
/// `None` means "not evidently a single- or multi-page PDF" — callers
/// treat unknown as unembeddable and never guess at content.
pub fn pdf_page_count(path: &Path) -> Option<usize> {
    let data = std::fs::read(path).ok()?;
    if !data.starts_with(b"%PDF") {
        return None;
    }
    let pages = pages_re().find_iter(&data).count();
    let mut n = page_re().find_iter(&data).count();
    if n == 1 && pages == 1 {
        return Some(1);
    }
    for capture in stream_re().captures_iter(&data) {
        let blob = capture.get(1).map(|m| m.as_bytes()).unwrap_or_default();
        let trimmed: &[u8] = {
            let mut end = blob.len();
            while end > 0 && (blob[end - 1] == b'\r' || blob[end - 1] == b'\n') {
                end -= 1;
            }
            &blob[..end]
        };
        for candidate in [blob, trimmed] {
            if let Some(decoded) = inflate(candidate) {
                n += page_re().find_iter(&decoded).count();
                break;
            }
        }
    }
    if n >= 1 && pages == 1 {
        return Some(n);
    }
    None
}

/// Local-figure policy (0.13.4): per `![alt](target)` target —
/// remote/data/mailto untouched (alt-text path); local candidates
/// resolved against `base`, verified (existence + PDF/PNG/JPG), PDF
/// page-counted; `#page=N` fragments are explicit intent and embed with
/// the page option.
pub fn resolve_local_figures(md_text: &str, base: &Path) -> Vec<LocalFigure> {
    let mut out: Vec<LocalFigure> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for capture in img_re().captures_iter(md_text) {
        let target = capture.get(2).map(|m| m.as_str()).unwrap_or_default();
        if seen.contains(target) || remote_re().is_match(target) {
            continue;
        }
        seen.insert(target.to_string());
        let frag = frag_re().captures(target);
        let page = frag
            .as_ref()
            .and_then(|c| c.get(1))
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        let name = match frag.as_ref().and_then(|c| c.get(0)) {
            Some(whole) => &target[..whole.start()],
            None => target,
        };
        let path = base.join(name);
        if !path.is_file() {
            out.push(LocalFigure {
                target: target.to_string(),
                path: as_posix(&path),
                page: 0,
                embed: false,
                note: format!(
                    "'{target}' not found (searched {}); rendered as alt-text",
                    as_posix(base)
                ),
            });
            continue;
        }
        let ext = suffix_lower(&path);
        if !matches!(ext.as_str(), ".pdf" | ".png" | ".jpg" | ".jpeg") {
            out.push(LocalFigure {
                target: target.to_string(),
                path: as_posix(&path),
                page: 0,
                embed: false,
                note: format!(
                    "'{target}' not embedded: pdflatex needs PDF/PNG/JPG ({})",
                    convert_hint(&ext)
                ),
            });
            continue;
        }
        if ext == ".pdf" && page == 0 {
            match pdf_page_count(&path) {
                None => {
                    out.push(LocalFigure {
                        target: target.to_string(),
                        path: as_posix(&path),
                        page: 0,
                        embed: false,
                        note: format!(
                            "'{target}' page count unverifiable; not embedded \
                             (register it explicitly to include)"
                        ),
                    });
                    continue;
                }
                Some(n) if n > 1 => {
                    out.push(LocalFigure {
                        target: target.to_string(),
                        path: as_posix(&path),
                        page: 0,
                        embed: false,
                        note: format!(
                            "'{target}' has {n} pages; not embedded \
                             (add #page=N to select, or register a single-page graphic)"
                        ),
                    });
                    continue;
                }
                Some(_) => {}
            }
        }
        out.push(LocalFigure {
            target: target.to_string(),
            path: as_posix(&path),
            page,
            embed: true,
            note: String::new(),
        });
    }
    out
}

/// Inject host-verified local figures (pre-filled bridge entries win;
/// auto-resolution covers the rest).
pub fn with_local_figures(spec: &BuildSpec, md_text: &str, base: &Path) -> BuildSpec {
    let existing: std::collections::HashSet<&str> = spec
        .local_figures
        .iter()
        .map(|f| f.target.as_str())
        .collect();
    let fresh: Vec<LocalFigure> = resolve_local_figures(md_text, base)
        .into_iter()
        .filter(|figure| !existing.contains(figure.target.as_str()))
        .collect();
    if fresh.is_empty() {
        return spec.clone();
    }
    let mut out = spec.clone();
    out.local_figures.extend(fresh);
    out
}

/// Resolve `[template]` keys: read `preamble_file` relative to the toml
/// directory, split `preamble_append` lines.
pub fn read_template(toml_dir: &Path, toml_src: &str) -> Result<(String, Vec<String>), HostError> {
    let cfg = crate::pipeline::config_spans(toml_src).map_err(HostError::Value)?;
    let rel = cfg
        .get("template_preamble_file")
        .cloned()
        .unwrap_or_default();
    let override_text = if rel.is_empty() {
        String::new()
    } else {
        read_text(&toml_dir.join(&rel))?
    };
    let raw = cfg
        .get("template_preamble_append")
        .cloned()
        .unwrap_or_default();
    let append: Vec<String> = if raw.is_empty() {
        Vec::new()
    } else {
        raw.lines().map(|l| l.to_string()).collect()
    };
    Ok((override_text, append))
}

/// Resolve `[template] skeleton` relative to the toml directory.
pub fn read_skeleton(toml_dir: &Path, toml_src: &str) -> Result<String, HostError> {
    let rel = crate::pipeline::config_spans(toml_src)
        .map_err(HostError::Value)?
        .get("template_skeleton")
        .cloned()
        .unwrap_or_default();
    if rel.is_empty() {
        Ok(String::new())
    } else {
        read_text(&toml_dir.join(&rel))
    }
}

/// Full document build for the string API: local figures resolved
/// against `spec.figure_dir` (or the working directory) before the
/// weave.
pub fn build_document(
    md_text: &str,
    toml_src: &str,
    spec: &BuildSpec,
) -> Result<BuildResult, HostError> {
    let base = if spec.figure_dir.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(&spec.figure_dir)
    };
    let spec = with_local_figures(spec, md_text, &absolute(&base));
    crate::doc::build_document(md_text, toml_src, &spec)
        .map_err(|e| HostError::Value(e.to_string()))
}

/// Path-based build: reads md + toml, resolves `[template]` files
/// relative to the toml, and weaves. `spec.preamble_*` already set take
/// precedence over toml values.
///
/// This is a public Rust entry point: the native binary (stage R4)
/// calls it directly, and `ikat.document.build_from_paths` is its PyO3
/// name.
pub fn build_paths(
    md_path: &Path,
    toml_path: &Path,
    spec: &BuildSpec,
) -> Result<BuildResult, HostError> {
    let toml_src = read_text(toml_path)?;
    let toml_dir = toml_path.parent().unwrap_or_else(|| Path::new(""));
    let (override_text, append) = read_template(toml_dir, &toml_src)?;
    let skeleton = read_skeleton(toml_dir, &toml_src)?;
    if !skeleton.is_empty() && (!override_text.is_empty() || !spec.preamble_override.is_empty()) {
        return Err(HostError::Value(
            "[template] skeleton is mutually exclusive with preamble_file".to_string(),
        ));
    }
    // Head attribution for template/skeleton errors: the actual file the
    // head text was read from. Inline spec strings stay md-attributed
    // (no file to point at).
    let inline_head = !spec.preamble_override.is_empty() || !spec.skeleton.is_empty();
    let mut spec = spec.clone();
    if spec.preamble_override.is_empty() {
        spec.preamble_override = override_text;
    }
    spec.preamble_append.extend(append);
    if spec.skeleton.is_empty() {
        spec.skeleton = skeleton;
    }
    let md_text = read_text(md_path)?;
    let base = if spec.figure_dir.is_empty() {
        md_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        PathBuf::from(&spec.figure_dir)
    };
    let spec = with_local_figures(&spec, &md_text, &absolute(&base));
    let head_path = if inline_head {
        None
    } else {
        let cfg = crate::pipeline::config_spans(&toml_src).map_err(HostError::Value)?;
        let rel = cfg
            .get("template_preamble_file")
            .filter(|value| !value.is_empty())
            .or_else(|| {
                cfg.get("template_skeleton")
                    .filter(|value| !value.is_empty())
            });
        rel.map(|rel| toml_dir.join(rel))
    };
    match crate::doc::build_document(&md_text, &toml_src, &spec) {
        Ok(result) => Ok(result),
        Err(error) => Err(HostError::Value(crate::error::with_file(
            &path_str(md_path),
            head_path.as_deref().map(path_str).as_deref(),
            &error.to_string(),
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_str_normalises_like_python() {
        assert_eq!(path_str(Path::new("./doc.md")), "doc.md");
        assert_eq!(path_str(Path::new("doc.md")), "doc.md");
        assert_eq!(path_str(Path::new("")), ".");
        if cfg!(windows) {
            assert_eq!(
                path_str(Path::new("examples/ikat-paper")),
                r"examples\ikat-paper"
            );
            assert_eq!(path_str(Path::new("C:/a//b/")), r"C:\a\b");
        } else {
            assert_eq!(path_str(Path::new("a//b/")), "a/b");
        }
    }

    #[test]
    fn suffix_matches_python() {
        assert_eq!(suffix_lower(Path::new("a.PNG")), ".png");
        assert_eq!(suffix_lower(Path::new("a")), "");
        assert_eq!(suffix_lower(Path::new(".hidden")), "");
        assert_eq!(suffix_lower(Path::new("a.tar.gz")), ".gz");
    }

    #[test]
    fn remote_targets_stay_alt_text() {
        let md = "![a](https://x/y.png)\n![b](nope.png)\n";
        let figures = resolve_local_figures(md, Path::new("."));
        assert_eq!(figures.len(), 1, "{figures:?}");
        assert_eq!(figures[0].target, "nope.png");
        assert!(figures[0].note.contains("not found"));
    }

    #[test]
    fn page_count_reads_an_uncompressed_pdf() {
        // One catalog + one page object: the raw count decides.
        let dir = std::env::temp_dir().join("ikat-document-pagecount");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("one.pdf");
        std::fs::write(
            &path,
            b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
              2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
              3 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n%%EOF",
        )
        .unwrap();
        assert_eq!(pdf_page_count(&path), Some(1));
        std::fs::write(dir.join("garbage.pdf"), b"not a pdf at all").unwrap();
        assert_eq!(pdf_page_count(&dir.join("garbage.pdf")), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn inflates_a_compressed_page_stream() {
        use std::io::Write;
        let body = b"<< /Type /Page /Parent 2 0 R >>";
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(body).unwrap();
        let compressed = encoder.finish().unwrap();
        let mut pdf = b"%PDF-1.4\n".to_vec();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [] /Count 1 >>\nendobj\n");
        pdf.extend_from_slice(b"4 0 obj\n<< /Length 0 >>\nstream\n");
        pdf.extend_from_slice(&compressed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n%%EOF");
        let dir = std::env::temp_dir().join("ikat-document-inflate");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("packed.pdf");
        std::fs::write(&path, &pdf).unwrap();
        assert_eq!(pdf_page_count(&path), Some(1));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_text_translates_universal_newlines() {
        let dir = std::env::temp_dir().join("ikat-document-readtext");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crlf.txt");
        std::fs::write(&path, b"a\r\nb\rc\n").unwrap();
        assert_eq!(read_text(&path).unwrap(), "a\nb\nc\n");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn write_text_uses_platform_newlines_like_python() {
        let dir = std::env::temp_dir().join("ikat-document-writetext");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.tex");
        write_text(&path, "a\nb\n").unwrap();
        let want: &[u8] = if cfg!(windows) { b"a\r\nb\r\n" } else { b"a\nb\n" };
        assert_eq!(std::fs::read(&path).unwrap(), want);
        let _ = std::fs::remove_file(&path);
        // subprocess text=True: CRLF and lone CR both arrive as LF
        assert_eq!(universal_newlines("x\r\ny\rz\n"), "x\ny\nz\n");
    }

    // ── the Python error classes (stage R6) ─────────────────────

    #[test]
    fn host_errors_keep_their_python_classes() {
        use crate::error::ErrorKind;
        let missing = HostError::io(
            &io::Error::new(io::ErrorKind::NotFound, "gone"),
            Path::new("x.md"),
        );
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        assert_eq!(missing.kind().name(), "FileNotFoundError");
        let denied = HostError::io(
            &io::Error::new(io::ErrorKind::PermissionDenied, "nope"),
            Path::new("x.md"),
        );
        assert_eq!(denied.kind(), ErrorKind::Io);
        assert_eq!(HostError::value("bad").kind(), ErrorKind::Data);
        assert_eq!(HostError::Compile("% log tail".into()).kind(), ErrorKind::Compile);
        assert_eq!(HostError::Skill("unknown skill 'x'".into()).kind(), ErrorKind::Skill);
    }
}
