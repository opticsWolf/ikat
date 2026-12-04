//! Line-numbered build errors (Phase F / M4.1) and the Python error
//! classes they become (stage R6). Every fail-fast site returns
//! `Result<_, Error>` instead of `Result<_, String>`; the message
//! format is upgraded and the exception *classes* are decided once,
//! by [`ErrorKind`] — a data error is still `ValueError` carrying the
//! Display rendering, a failed TeX run is `CompileError` (a
//! `RuntimeError`) and an unknown skill name is `SkillNotFound` (a
//! `KeyError`), both created here with `create_exception!` and merely
//! re-exported by `python/ikat/`.
//!
//! `line` is 1-based in the relevant source (manuscript for
//! scanner errors, head file for template errors, snippet for
//! direct API calls, fence-body-relative resolved by the caller
//! for diagram statements). `line == 0` means "no manuscript
//! line": data errors (ragged JSON series, TOML value errors)
//! where the echo — the offending values — is the context. The
//! ` --> line N` part is omitted then, never rendered as `0`.
//! `col` is `None` until F.2 assigns carets; absence of a caret is
//! never a failure, only missing precision.

use std::fmt;

/// A build error with source context.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    /// Human message (unchanged vocabulary from the String era).
    pub msg: String,
    /// 1-based source line, or 0 when no manuscript line applies.
    pub line: usize,
    /// 1-based column of the offending token (F.2 fills this in).
    pub col: Option<usize>,
    /// Offending source text (statement / line / values).
    pub echo: String,
}

impl Error {
    pub fn new(msg: impl Into<String>, line: usize, echo: impl Into<String>) -> Self {
        Self { msg: msg.into(), line, col: None, echo: echo.into() }
    }

    /// Attach a 1-based caret column (F.2 fills these where the
    /// grammar knows the token span).
    pub fn with_col(mut self, col: Option<usize>) -> Self {
        self.col = col;
        self
    }

    /// Data error: no manuscript line (JSON/TOML values).
    pub fn data(msg: impl Into<String>, echo: impl Into<String>) -> Self {
        Self::new(msg, 0, echo)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Long echoes (data dumps) truncate — the head of the
        // offending text is what locates it.
        let echo: String = self.echo.chars().take(240).collect();
        let cut = self.echo.chars().count() > 240;
        if self.line == 0 {
            if echo.is_empty() {
                write!(f, "{}", self.msg)
            } else if cut {
                write!(f, "{}\n{}…", self.msg, echo)
            } else {
                write!(f, "{}\n{}", self.msg, echo)
            }
        } else {
            writeln!(f, "{}", self.msg)?;
            writeln!(f, " --> line {}", self.line)?;
            if let Some(c) = self.col {
                writeln!(f, "{}^", " ".repeat(c.saturating_sub(1)))?;
            }
            if cut {
                write!(f, "{}…", echo)
            } else {
                write!(f, "{}", echo)
            }
        }
    }
}

impl std::error::Error for Error {}

// ────────────────────────────────────────────────────────────────
// the Python error classes (stage R6)
// ────────────────────────────────────────────────────────────────

/// The six exception classes the Python surface raises, decided here.
///
/// Before R6 two of them lived in Python (`class CompileError(RuntimeError)`
/// in `python/ikat/compile.py`, `SkillNotFound(KeyError)` in
/// `python/ikat/skills/__init__.py`) and re-wrapped a Rust marker. Now
/// the class is a property of the Rust failure: `to_pyerr` is the only
/// place a `PyErr` is built, so a call site picks a kind and cannot
/// pick a different class by accident, and the Python modules only
/// re-export the objects.
///
/// `Pdfium` joined in stage P1 of the render plan: a missing or unusable
/// pdfium library is `PdfiumNotFound`, a `RuntimeError` whose message says
/// where the lookup looked and how to fetch the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Bad input or a violated rule: `ValueError`.
    Data,
    /// A failed TeX run: `CompileError`, a `RuntimeError`.
    Compile,
    /// An unknown skill name: `SkillNotFound`, a `KeyError`.
    Skill,
    /// A missing file: `FileNotFoundError`.
    NotFound,
    /// Any other host I/O failure: `OSError`.
    Io,
    /// pdfium missing or unusable: `PdfiumNotFound`, a `RuntimeError`.
    Pdfium,
}

impl ErrorKind {
    /// The Python class this kind becomes, for the docs and for the
    /// tests that pin the mapping.
    pub fn name(self) -> &'static str {
        match self {
            Self::Data => "ValueError",
            Self::Compile => "CompileError",
            Self::Skill => "SkillNotFound",
            Self::NotFound => "FileNotFoundError",
            Self::Io => "OSError",
            Self::Pdfium => "PdfiumNotFound",
        }
    }
}

// The class objects themselves: same bases the Python classes had
// (`RuntimeError`, `KeyError`), so `except`/`pytest.raises` clauses in
// user code and `tests/` keep catching them unchanged.
#[cfg(feature = "python")]
pyo3::create_exception!(_core, CompileError, pyo3::exceptions::PyRuntimeError);
#[cfg(feature = "python")]
pyo3::create_exception!(_core, SkillNotFound, pyo3::exceptions::PyKeyError);
/// A `RuntimeError` like `CompileError`, and separate from it: a missing
/// pdfium is fixable by fetching the library, a failed TeX run is not.
#[cfg(feature = "python")]
pyo3::create_exception!(_core, PdfiumNotFound, pyo3::exceptions::PyRuntimeError);

#[cfg(feature = "python")]
impl ErrorKind {
    /// The `PyErr` this kind becomes, message included.
    pub fn to_pyerr(self, message: impl Into<String>) -> pyo3::PyErr {
        let message = message.into();
        match self {
            Self::Data => pyo3::exceptions::PyValueError::new_err(message),
            Self::Compile => CompileError::new_err(message),
            Self::Skill => SkillNotFound::new_err(message),
            Self::NotFound => pyo3::exceptions::PyFileNotFoundError::new_err(message),
            Self::Io => pyo3::exceptions::PyOSError::new_err(message),
            Self::Pdfium => PdfiumNotFound::new_err(message),
        }
    }
}

/// 1-based character column of the byte index inside `line`
/// (caret arithmetic is in chars — echoes may hold multibyte
/// text, and byte columns would misplace the caret).
pub fn col_of(line: &str, byte_idx: usize) -> usize {
    line[..byte_idx.min(line.len())].chars().count() + 1
}

/// `format!` a message into an `Error` at one call site.
#[macro_export]
macro_rules! err {
    ($line:expr, $echo:expr, $($t:tt)*) => {
        $crate::error::Error::new(format!($($t)*), $line, $echo)
    };
}

/// Python's `repr()` for a string: the fragment API's messages are
/// Python's (`span must be column|wide, got 'full'`), and stage R1
/// pins them byte-for-byte in `tests/fixtures/port/`. Single quotes
/// unless the value carries one and no double quote; backslashes and
/// the delimiter are escaped, control characters become escapes.
pub fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's `repr()` for a list of strings: `['a', 'b']`. Compile
/// reports interpolate lists into their messages, so the boundary needs
/// the same rendering.
pub fn py_list(items: &[String]) -> String {
    let body: Vec<String> = items.iter().map(|item| py_repr(item)).collect();
    format!("[{}]", body.join(", "))
}

/// Error kinds whose lines are head-file-relative (the template or
/// skeleton text), not manuscript-relative. For these the head path
/// is the honest attribution; everything else gets the md path.
const HEAD_MSGS: [&str; 5] = ["template ", "[template]", "skeleton ", "titlesec", "documentclass"];

/// Split a Rust `Error` Display (`msg\n --> line N\n[caret]echo`) into
/// its parts: `(msg, line, echo)`. `None` when no line part applies.
fn split_line(text: &str) -> Option<(&str, &str, &str)> {
    let (msg, rest) = text.split_once('\n')?;
    if msg.is_empty() {
        return None;
    }
    let rest = rest.strip_prefix(" --> line ")?;
    let (digits, echo) = rest.split_once('\n')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((msg, digits, echo))
}

/// Upgrade a Rust `Error` Display into `file:line: message` (+ echo).
///
/// Rust renders `{msg}\n --> line {N}\n{echo}`; the host is the only
/// layer that sees paths, so file attribution happens here: a
/// manuscript line becomes `md_path:N: msg` + echo, a template or
/// skeleton line becomes `head_path:N: msg` instead, and a line-less
/// error becomes `path: msg` (+ echo).
pub fn with_file(path: &str, head_path: Option<&str>, text: &str) -> String {
    match split_line(text) {
        None => format!("{path}: {text}"),
        Some((msg, line, echo)) => {
            let owner = match head_path {
                Some(head) if HEAD_MSGS.iter().any(|p| msg.starts_with(p)) => head,
                _ => path,
            };
            let tail = if echo.is_empty() {
                String::new()
            } else {
                format!("\n{echo}")
            };
            format!("{owner}:{line}: {msg}{tail}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_shows_msg_line_echo() {
        let e = Error::new("bad statement", 12, "loop x");
        let s = e.to_string();
        assert!(s.contains("bad statement"), "{s}");
        assert!(s.contains(" --> line 12"), "{s}");
        assert!(s.contains("loop x"), "{s}");
    }

    #[test]
    fn data_error_omits_line() {
        let e = Error::data("ragged values", "[1, 2]");
        let s = e.to_string();
        assert!(!s.contains("line 0"), "{s}");
        assert!(s.contains("ragged values") && s.contains("[1, 2]"), "{s}");
    }

    #[test]
    fn long_echo_truncates() {
        let e = Error::new("m", 1, "x".repeat(300));
        assert!(e.to_string().ends_with('…'));
    }

    #[test]
    fn py_repr_quotes_and_escapes() {
        assert_eq!(py_repr("full"), "'full'");
        assert_eq!(py_repr(r"0.5\linewidth"), r"'0.5\\linewidth'");
        assert_eq!(py_repr("it's"), "\"it's\"");
        assert_eq!(py_repr("a\tb"), r"'a\tb'");
    }

    // ── with_file attribution (row 10) ──────────────────────────

    #[test]
    fn with_file_prefixes_the_manuscript_path() {
        let text = Error::new("mermaid fence #0: unsupported statement `loop x`", 7, "loop x")
            .to_string();
        assert_eq!(
            with_file("doc.md", None, &text),
            "doc.md:7: mermaid fence #0: unsupported statement `loop x`\nloop x"
        );
    }

    #[test]
    fn with_file_sends_head_messages_to_the_head_file() {
        let text = Error::new("template loads titlesec under an IEEE class", 2, "\\usepackage{titlesec}")
            .to_string();
        let got = with_file("plain.md", Some("head.tex"), &text);
        assert!(got.starts_with("head.tex:2: "), "{got}");
        // Without a head path the manuscript keeps the attribution.
        assert!(with_file("plain.md", None, &text).starts_with("plain.md:2: "));
        // And a manuscript message ignores the head path.
        let text = Error::data("dangling citation key `nope`", "See [`nope`] here.");
        assert!(with_file("cite.md", Some("head.tex"), &text.to_string())
            .starts_with("cite.md: "));
    }

    #[test]
    fn with_file_keeps_a_line_less_error_as_path_colon_message() {
        let text = Error::data("preset legend: legend must be auto|below", "middle").to_string();
        assert_eq!(
            with_file("doc.md", Some("head.tex"), &text),
            "doc.md: preset legend: legend must be auto|below\nmiddle"
        );
    }

    #[test]
    fn with_file_leaves_a_non_line_header_alone() {
        // Only `msg\n --> line N\n` triggers the line part; anything
        // else is a path-prefixed message.
        assert_eq!(with_file("p.md", None, "plain message"), "p.md: plain message");
        assert_eq!(with_file("p.md", None, "\n --> line 2\nx"), "p.md: \n --> line 2\nx");
    }

    // ── the error kinds (stage R6) ──────────────────────────────

    #[test]
    fn every_kind_names_its_python_class() {
        use ErrorKind::*;
        assert_eq!(Data.name(), "ValueError");
        assert_eq!(Compile.name(), "CompileError");
        assert_eq!(Skill.name(), "SkillNotFound");
        assert_eq!(NotFound.name(), "FileNotFoundError");
        assert_eq!(Io.name(), "OSError");
        assert_eq!(Pdfium.name(), "PdfiumNotFound");
    }
}

