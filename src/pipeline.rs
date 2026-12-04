//! Fragment pipeline (stage R1 of `docs/PORT-TO-RUST.md`): Markdown
//! fences → floated LaTeX elements, and the **one** attribute parser
//! both the fragment path (`weave_fragment`) and the document path
//! (`convert`) use.
//!
//! An `Element` is one floatable unit (diagram, plot, table). Its
//! column span resolves from three levels, weakest first:
//!
//! 1. `ikat.toml [spans]` default for the element kind
//!    (`diagram = "wide"`, `plot/table = "column"`);
//! 2. per-element override on the fence info line,
//!    e.g. ```` ```mermaid {span=column} ````;
//! 3. explicit `span=` argument at the call site.
//!
//! `figure` spans one column, `figure*` spans both — the same
//! vocabulary the paper build already uses, configurable instead of
//! hardcoded.
//!
//! Every rule here was pinned byte-for-byte by the R0 oracle
//! (`tests/fixtures/port/pipeline_*.txt`), so the module reproduces
//! two Python quirks on purpose; both are called out where they live.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::config::{CaptionPos, Config, Pos, Span, CAPTIONPOS_NAMES, POS_NAMES};
use crate::error::{col_of, py_repr};

/// One floatable element: the unit `weave_fragment` returns.
///
/// `span`/`pos` are the RESOLVED values (call-site ← fence ← toml),
/// `width`/`captionpos` the raw attribute strings. Attribute names
/// are public API (`el.captionpos`, `el.width`), so the field names
/// are part of the contract.
#[cfg_attr(feature = "python", pyo3::pyclass(eq, get_all, skip_from_py_object, module = "_core"))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    pub kind: String,
    pub body_tex: String,
    pub caption: String,
    pub label: String,
    /// `"column"` | `"wide"` — resolved, so always set by the weaver.
    pub span: Option<String>,
    /// `top|bottom|both|page|here|force|barrier` — resolved.
    pub pos: Option<String>,
    /// Fraction of the span width, or a TeX length.
    pub width: Option<String>,
    /// `top|bottom`, or `None` for the kind's convention.
    pub captionpos: Option<String>,
    /// Free-form per-element data (unused today; kept so the struct
    /// stays source-compatible with the Python dataclass it replaces).
    pub extra: HashMap<String, String>,
}

// ────────────────────────────────────────────────────────────────
// fence extraction
// ────────────────────────────────────────────────────────────────

/// Python's `_FENCE_RE`: ````` ```lang{info}\n body ``` ````, body
/// DOTALL and non-greedy.
fn fence_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?s)```(\w+)([^\n]*)\n(.*?)```").expect("fence regex")
    })
}

/// Python's `_ATTR_RE`: the first `{...}` on the info line.
fn attr_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\{([^}]*)\}").expect("attr regex"))
}

/// All fenced blocks: `(language, `{attr}` string, body)`.
///
/// This is the fragment rule, not the document path's `md::blocks`
/// (which applies the weaver's prepass: quote lines dropped, `~~~`
/// read as prose). Fragments accept a fence wherever it appears and
/// keep the body byte-exact, including its trailing newline.
pub fn extract_fences(md: &str) -> Vec<(String, String, String)> {
    fence_re()
        .captures_iter(md)
        .map(|c| {
            let attr = attr_re()
                .captures(&c[2])
                .map(|a| a[1].to_string())
                .unwrap_or_default();
            (c[1].to_string(), attr, c[3].to_string())
        })
        .collect()
}

// ────────────────────────────────────────────────────────────────
// the one attribute parser
// ────────────────────────────────────────────────────────────────

/// Where an attribute string comes from. Both paths parse the same
/// keys with the same rules; the mode only decides the two policies
/// the R0 oracle pins, which cannot be merged without changing
/// output:
///
/// - **`Fragment`** (fence info lines: ```` ```mermaid {span=wide} ````)
///   resolves a key by substring, so `pos` also matches inside
///   `captionpos` — `{captionpos=top}` yields `pos=top` — and unknown
///   keys are ignored. Errors are bare (`span must be column|wide,
///   got 'full'`) with Python's quoting, because that surface is
///   Python's.
/// - **`Document`** (`convert`, `%% table {...}`, plot attrs) splits
///   the string into `k=v` tokens: keys match exactly, unknown keys
///   and non-`k=v` tokens are errors. Errors carry the caller's
///   context (`mermaid fence #0: …`), the source line, the echo and
///   the caret column.
///
/// Check order differs with the mode and is likewise pinned: the
/// fragment path reads `span`, `pos`, `width`, `captionpos` in that
/// order regardless of where they appear, so `{width=3
/// captionpos=middle}` reports the `pos` error first (the quirk
/// above); the document path reports the first offending token in
/// source order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrSource {
    Fragment,
    Document,
}

/// Per-element float options from a `{k=v ...}` attribute string
/// (fence info lines, `%% table {...}` comments, plot registry).
/// Unknown keys and bad values are errors on the document path —
/// strict subset doctrine — and ignored on the fragment path (see
/// [`AttrSource`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ElemAttrs {
    pub span: Option<Span>,
    pub pos: Option<Pos>,
    pub width: Option<String>,
    pub captionpos: Option<CaptionPos>,
}

/// Quoting style of the offending value. The fragment API renders
/// Python's `repr` (its messages are Python's, pinned by the
/// oracle); the document API renders Rust's `Debug`, which is what
/// its messages always said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quote {
    Python,
    Debug,
}

fn quote(value: &str, style: Quote) -> String {
    match style {
        Quote::Python => py_repr(value),
        Quote::Debug => format!("{value:?}"),
    }
}

/// One rejected attribute: a structured error, so the rules and the
/// message table live here once and each caller renders it in its own
/// mode (bare / with context + line + echo + caret).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttrError {
    /// Wrong value for a key with a fixed vocabulary.
    Choice { key: &'static str, allowed: &'static str, value: String, col: Option<usize> },
    /// A number-shaped `width=` outside (0, 2].
    WidthFraction { value: String, col: Option<usize> },
    /// A `width=` that is neither a fraction nor a TeX length.
    WidthLength { value: String, col: Option<usize> },
    /// Document path only: `bogus=1`.
    Unknown { key: String, col: Option<usize> },
    /// Document path only: a token without `=`.
    BadToken { token: String, col: Option<usize> },
}

impl AttrError {
    /// 1-based caret column of the offending token, when known.
    pub fn col(&self) -> Option<usize> {
        match self {
            AttrError::Choice { col, .. }
            | AttrError::WidthFraction { col, .. }
            | AttrError::WidthLength { col, .. }
            | AttrError::Unknown { col, .. }
            | AttrError::BadToken { col, .. } => *col,
        }
    }

    /// The one message table. `style` picks the value quoting the
    /// caller's output was pinned with; everything else is shared.
    pub fn message(&self, style: Quote) -> String {
        match self {
            AttrError::Choice { key, allowed, value, .. } => {
                format!("{key} must be {allowed}, got {}", quote(value, style))
            }
            AttrError::WidthFraction { value, .. } => format!(
                "width fraction must be in (0, 2], got {}",
                quote(value, style)
            ),
            AttrError::WidthLength { value, .. } => format!(
                "width must be a fraction or TeX length, got {}",
                quote(value, style)
            ),
            AttrError::Unknown { key, .. } => format!(
                "unknown attribute {} (span|pos|width|captionpos)",
                quote(key, style)
            ),
            AttrError::BadToken { token, .. } => {
                format!("bad attribute {} (want k=v)", quote(token, style))
            }
        }
    }
}

/// One `key=value` the lexer found, in the order the mode wants it
/// checked. `text` is the key as written (unknown keys report it),
/// `value` the payload; `col` is the 1-based char column of `key`.
struct Candidate<'a> {
    key: CandidateKey,
    text: &'a str,
    value: &'a str,
    col: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandidateKey {
    Span,
    Pos,
    Width,
    CaptionPos,
    Inline,
    Unknown,
    BadToken,
}

/// Fragment lexer: the four known keys, in check order, each resolved
/// by substring search (the `pos`-inside-`captionpos` quirk).
fn fragment_candidates(attr: &str) -> Vec<Candidate<'_>> {
    const KEYS: [(&str, CandidateKey); 4] = [
        ("span", CandidateKey::Span),
        ("pos", CandidateKey::Pos),
        ("width", CandidateKey::Width),
        ("captionpos", CandidateKey::CaptionPos),
    ];
    let mut out = Vec::new();
    for (name, key) in KEYS {
        if let Some((value, col)) = find_assignment(attr, name) {
            out.push(Candidate { key, text: name, value, col });
        }
    }
    out
}

/// One attribute name → its key. The single list of names every
/// reader shares: the strict document/fragment parsers below, and
/// `parse_loose_attrs` for caller-owned plot attrs.
fn candidate_key(name: &str) -> CandidateKey {
    match name {
        "span" => CandidateKey::Span,
        "pos" => CandidateKey::Pos,
        "width" => CandidateKey::Width,
        "captionpos" => CandidateKey::CaptionPos,
        _ => CandidateKey::Unknown,
    }
}

/// Document lexer: whitespace tokens in source order.
fn document_candidates(attr: &str) -> Vec<Candidate<'_>> {
    let mut out = Vec::new();
    for tok in attr.split_whitespace() {
        // `attr.find(tok)` (first occurrence) is the caret column the
        // document path has always reported; kept as-is.
        let col = Some(col_of(attr, attr.find(tok).unwrap_or(0)));
        if tok == "{inline}" || tok == "inline" {
            out.push(Candidate { key: CandidateKey::Inline, text: tok, value: "", col });
            continue;
        }
        match tok.split_once('=') {
            Some((k, v)) => {
                let key = candidate_key(k);
                out.push(Candidate { key, text: k, value: v, col });
            }
            None => out.push(Candidate {
                key: CandidateKey::BadToken,
                text: tok,
                value: "",
                col,
            }),
        }
    }
    out
}

/// Loose reader for caller-owned plot attrs (`BuildSpec.plot_attrs`):
/// `span`/`pos`/`width` from a `{k=v …}` fragment, unknown keys
/// ignored, missing keys left at `"default"`/`None`.
///
/// This shares the attribute-name table with the strict parsers (one
/// vocabulary) but not their verdicts: these strings are data the
/// caller passes through to the plot emitter, so a key the weaver does
/// not own (`legend=…`) or a width the emitter validates later must
/// not turn into an auto-layout error. Folding the strict rules in
/// here would change `suggest` output for such attrs.
pub fn parse_loose_attrs(attr: &str) -> (String, String, Option<f64>) {
    let mut span = "default".to_string();
    let mut pos = "default".to_string();
    let mut width: Option<f64> = None;
    for tok in attr.split_whitespace() {
        let cleaned = tok.trim_matches(|c| c == ',' || c == '{' || c == '}');
        if let Some((k, v)) = cleaned.split_once('=') {
            match candidate_key(k) {
                CandidateKey::Span => span = v.to_string(),
                CandidateKey::Pos => pos = v.to_string(),
                CandidateKey::Width => width = v.parse::<f64>().ok(),
                _ => {}
            }
        }
    }
    (span, pos, width)
}

/// Parse a `{k=v ...}` attribute string (braces already stripped).
/// Returns the options and whether `inline` was requested.
///
/// One lexer per mode feeds ONE rule loop: the value vocabularies, the
/// width rule and the message table below are shared, so the two
/// paths can no longer drift apart.
pub fn parse_attrs(attr: &str, src: AttrSource) -> Result<(ElemAttrs, bool), AttrError> {
    let candidates = match src {
        AttrSource::Fragment => fragment_candidates(attr),
        AttrSource::Document => document_candidates(attr),
    };
    let mut out = ElemAttrs::default();
    let mut inline = false;
    for c in candidates {
        match c.key {
            CandidateKey::Inline => inline = true,
            CandidateKey::BadToken => {
                return Err(AttrError::BadToken { token: c.text.to_string(), col: c.col })
            }
            CandidateKey::Unknown => {
                return Err(AttrError::Unknown { key: c.text.to_string(), col: c.col })
            }
            CandidateKey::Span => {
                out.span = Some(match c.value {
                    "column" => Span::Column,
                    "wide" => Span::Wide,
                    _ => {
                        return Err(AttrError::Choice {
                            key: "span",
                            allowed: "column|wide",
                            value: c.value.to_string(),
                            col: c.col,
                        })
                    }
                })
            }
            CandidateKey::Pos => {
                out.pos = Some(Pos::parse(c.value).map_err(|_| AttrError::Choice {
                    key: "pos",
                    allowed: POS_NAMES,
                    value: c.value.to_string(),
                    col: c.col,
                })?)
            }
            CandidateKey::Width => {
                check_width(c.value).map_err(|bad| match bad {
                    WidthRule::Fraction => AttrError::WidthFraction {
                        value: c.value.to_string(),
                        col: c.col,
                    },
                    WidthRule::Length => AttrError::WidthLength {
                        value: c.value.to_string(),
                        col: c.col,
                    },
                })?;
                out.width = Some(c.value.to_string())
            }
            CandidateKey::CaptionPos => {
                out.captionpos = Some(CaptionPos::parse(c.value).map_err(|_| {
                    AttrError::Choice {
                        key: "captionpos",
                        allowed: CAPTIONPOS_NAMES,
                        value: c.value.to_string(),
                        col: c.col,
                    }
                })?)
            }
        }
    }
    Ok((out, inline))
}

/// `key\s*=\s*([^\s}]+)` searched anywhere in `attr` — the fragment
/// path's rule, quirk included: `pos` matches inside `captionpos`.
fn find_assignment<'a>(attr: &'a str, key: &str) -> Option<(&'a str, Option<usize>)> {
    let mut from = 0usize;
    while from < attr.len() {
        let off = attr[from..].find(key)?;
        let kstart = from + off;
        if let Some((vstart, vend)) = assignment_after(attr, kstart + key.len()) {
            return Some((&attr[vstart..vend], Some(col_of(attr, kstart))));
        }
        from = kstart + 1;
    }
    None
}

/// `\s*=\s*` from `start`, then the value up to the next whitespace
/// or `}`. `None` when `=` does not follow.
fn assignment_after(attr: &str, start: usize) -> Option<(usize, usize)> {
    let mut i = start;
    while i < attr.len() {
        let c = attr[i..].chars().next()?;
        if !c.is_whitespace() {
            break;
        }
        i += c.len_utf8();
    }
    if attr[i..].bytes().next() != Some(b'=') {
        return None;
    }
    i += 1;
    while i < attr.len() {
        let c = attr[i..].chars().next()?;
        if !c.is_whitespace() {
            break;
        }
        i += c.len_utf8();
    }
    let vstart = i;
    while i < attr.len() {
        let c = attr[i..].chars().next()?;
        if c.is_whitespace() || c == '}' {
            break;
        }
        i += c.len_utf8();
    }
    if i == vstart {
        None
    } else {
        Some((vstart, i))
    }
}

/// Which half of the width rule rejected a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WidthRule {
    Fraction,
    Length,
}

/// `[0-9.]*[0-9]`: Python's test for "this is a fraction", and the
/// one `figure_env` uses to decide whether to inject `[scale=…]`.
fn looks_like_fraction(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_digit() || c == '.')
        && s.ends_with(|c: char| c.is_ascii_digit())
}

/// `[0-9.]+(cm|mm|in|pt|pc|bp|dd|cc|sp|em|ex)` or `\command`.
fn is_tex_length(s: &str) -> bool {
    const UNITS: [&str; 11] = [
        "cm", "mm", "in", "pt", "pc", "bp", "dd", "cc", "sp", "em", "ex",
    ];
    if s.starts_with('\\') {
        return true;
    }
    UNITS.iter().any(|u| {
        s.strip_suffix(u)
            .map(|head| !head.is_empty() && head.chars().all(|c| c.is_ascii_digit() || c == '.'))
            .unwrap_or(false)
    })
}

/// The width rule, shared by both paths: a fraction of the span width
/// in (0, 2], or a TeX length.
fn check_width(s: &str) -> Result<(), WidthRule> {
    if looks_like_fraction(s) {
        return match s.parse::<f64>() {
            Ok(v) if v > 0.0 && v <= 2.0 => Ok(()),
            // Unparsable digit runs ("1.2.3") land here; the document
            // path's older rule accepted them, the fragment path's
            // never did, and the message is the stricter one.
            _ => Err(WidthRule::Fraction),
        };
    }
    if is_tex_length(s) {
        Ok(())
    } else {
        Err(WidthRule::Length)
    }
}

// ────────────────────────────────────────────────────────────────
// span / pos resolution
// ────────────────────────────────────────────────────────────────

/// The `span_<kind> -> figure|figure*` view of `ikat.toml`, i.e. the
/// dict `ikat.parse_config` hands the Python layer.
pub fn config_spans(src: &str) -> Result<HashMap<String, String>, String> {
    let cfg = Config::from_toml(src)?;
    let mut m = HashMap::new();
    m.insert("class".to_string(), cfg.document.class.clone());
    m.insert("class_options".to_string(), cfg.document.class_options.join(","));
    m.insert("columns".to_string(), cfg.document.columns.to_string());
    m.insert("margins".to_string(), cfg.document.margins.clone());
    m.insert(
        "template_preamble_file".to_string(),
        cfg.template.preamble_file.clone(),
    );
    m.insert(
        "template_preamble_append".to_string(),
        cfg.template.preamble_append.join("\n"),
    );
    m.insert(
        "template_abstract_before_maketitle".to_string(),
        cfg.template.abstract_before_maketitle.to_string(),
    );
    m.insert(
        "float_pos_default".to_string(),
        format!("{:?}", cfg.floats.pos_default).to_lowercase(),
    );
    m.insert("float_topfraction".to_string(), cfg.floats.topfraction.to_string());
    m.insert(
        "float_bottomfraction".to_string(),
        cfg.floats.bottomfraction.to_string(),
    );
    m.insert("float_textfraction".to_string(), cfg.floats.textfraction.to_string());
    m.insert(
        "float_floatpagefraction".to_string(),
        cfg.floats.floatpagefraction.to_string(),
    );
    m.insert("float_topnumber".to_string(), cfg.floats.topnumber.to_string());
    m.insert("float_bottomnumber".to_string(), cfg.floats.bottomnumber.to_string());
    m.insert(
        "float_barrier_sections".to_string(),
        cfg.floats.barrier_sections.to_string(),
    );
    m.insert(
        "typography_keep_with_next".to_string(),
        cfg.typography.keep_with_next.to_string(),
    );
    m.insert("typography_min_lines".to_string(), cfg.typography.min_lines.to_string());
    m.insert("template_skeleton".to_string(), cfg.template.skeleton.clone());
    for kind in ["diagram", "plot", "table", "picture", "default"] {
        let span = cfg.spans.for_kind(kind);
        m.insert(format!("span_{kind}"), span.latex_env().to_string());
        m.insert(format!("width_{kind}"), span.latex_width().to_string());
    }
    Ok(m)
}

/// Final span name (`"column"` / `"wide"`) for one element: the local
/// attribute wins, else the `span_<kind>` default, else `span_default`.
///
/// Takes the `config_spans` dict rather than a `Spans` so the cascade
/// stays exactly the Python signature's (the oracle exercises dicts
/// with missing keys).
pub fn resolve_span(kind: &str, local: Option<&str>, spans: &HashMap<String, String>) -> String {
    if let Some(l) = local {
        if l == "column" || l == "wide" {
            return l.to_string();
        }
    }
    let env = spans
        .get(&format!("span_{kind}"))
        .or_else(|| spans.get("span_default"))
        .map(|s| s.as_str())
        .unwrap_or("figure");
    if env == "figure*" {
        "wide".to_string()
    } else {
        "column".to_string()
    }
}

/// Final pos name for one element: the local attribute wins when it is
/// a known position, else `float_pos_default`, else `top`.
pub fn resolve_pos(
    _kind: &str,
    local: Option<&str>,
    floats: Option<&HashMap<String, String>>,
) -> String {
    if let Some(l) = local {
        if Pos::parse(l).is_ok() {
            return l.to_string();
        }
    }
    floats
        .and_then(|f| f.get("float_pos_default"))
        .cloned()
        .unwrap_or_else(|| "top".to_string())
}

fn span_name(s: Span) -> &'static str {
    match s {
        Span::Column => "column",
        Span::Wide => "wide",
    }
}

fn captionpos_name(c: CaptionPos) -> &'static str {
    match c {
        CaptionPos::Top => "top",
        CaptionPos::Bottom => "bottom",
    }
}

// ────────────────────────────────────────────────────────────────
// the float wrapper
// ────────────────────────────────────────────────────────────────

fn width_to_tex(width: Option<&str>, span_w: &str) -> String {
    match width {
        None => span_w.to_string(),
        Some(f) if looks_like_fraction(f) => format!("{f}{span_w}"),
        Some(abs) => abs.to_string(),
    }
}

/// Wrap a TikZ/figure body in a float of the right width and place.
///
/// `figure*` (wide) refuses `here`/`force` — the combination is not a
/// LaTeX option, it is an error with the fix attached. `barrier`
/// prefixes `\FloatBarrier`. Captions sit below unless
/// `captionpos="top"` (tables conventionally above).
pub fn figure_env(
    body_tex: &str,
    caption: &str,
    label: &str,
    span: &str,
    pos: &str,
    width: Option<&str>,
    captionpos: Option<&str>,
) -> Result<String, String> {
    let env = if span == "wide" { "figure*" } else { "figure" };
    if span == "wide" && (pos == "here" || pos == "force") {
        return Err(format!("figure*: pos {pos} is illegal on full-width floats"));
    }
    let span_w = if span == "wide" {
        "\\textwidth"
    } else {
        "\\columnwidth"
    };
    let w = width_to_tex(width, span_w);
    let width_opt = format!("[width={w}]");
    let body = if body_tex.trim_start().starts_with("\\begin{tikzpicture}") {
        match width {
            Some(f)
                if looks_like_fraction(f) && !body_tex.contains("[scale=") =>
            {
                // I-01b: `transform shape` scales node shapes and their
                // text with the coordinates, so a shrunk diagram never
                // overflows its span (see `doc::figure_block`).
                if body_tex.contains("\\begin{tikzpicture}[") {
                    body_tex.replacen(
                        "\\begin{tikzpicture}[",
                        &format!("\\begin{{tikzpicture}}[scale={f},transform shape,"),
                        1,
                    )
                } else {
                    body_tex.replacen(
                        "\\begin{tikzpicture}",
                        &format!("\\begin{{tikzpicture}}[scale={f},transform shape]"),
                        1,
                    )
                }
            }
            _ => body_tex.to_string(),
        }
    } else {
        // External graphic: scale it.
        format!("\\includegraphics{width_opt}{{{body_tex}}}")
    };
    let spec = Pos::parse(pos).map(|p| p.latex_spec()).unwrap_or("[t]");
    let cap = format!("\\caption{{{caption}}}\n\\label{{{label}}}");
    let inner = if captionpos.unwrap_or("bottom") == "bottom" {
        format!("{body}\n{cap}")
    } else {
        format!("{cap}\n{body}")
    };
    let prefix = if pos == "barrier" { "\\FloatBarrier\n" } else { "" };
    Ok([
        format!("{prefix}\\begin{{{env}}}{spec}"),
        "\\centering".to_string(),
        inner,
        format!("\\end{{{env}}}"),
    ]
    .join("\n"))
}

// ────────────────────────────────────────────────────────────────
// the weaver
// ────────────────────────────────────────────────────────────────

/// Convert every `mermaid` fence in `md` to a spanned TikZ element.
///
/// Captions/labels come from a `%% caption: …` / `%% label: …`
/// comment on the fence's first four lines; span/pos from the fence
/// attributes or the configured kind default.
pub fn weave_fragment(md: &str, toml_src: &str) -> Result<Vec<Element>, String> {
    let spans = config_spans(toml_src)?;
    let floats: HashMap<String, String> = spans
        .iter()
        .filter(|(k, _)| k.starts_with("float_"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut out: Vec<Element> = Vec::new();
    for (lang, attr, body) in extract_fences(md) {
        if lang != "mermaid" {
            continue;
        }
        let mut caption = String::new();
        let mut label = String::new();
        for line in body.lines().take(4) {
            let s = line.trim();
            if let Some(rest) = s.strip_prefix("%% caption:") {
                caption = rest.trim().to_string();
            } else if let Some(rest) = s.strip_prefix("%% label:") {
                label = rest.trim().to_string();
            }
        }
        // The diagram comes first: a mermaid error outranks an
        // attribute error (the Python order, pinned by the oracle
        // through `fence_to_tikz`'s prefixes).
        let tikz = crate::mermaid::flowchart_to_tikz(&body, 1).map_err(|e| e.to_string())?;
        let (attrs, _) = parse_attrs(&attr, AttrSource::Fragment)
            .map_err(|e| e.message(Quote::Python))?;
        let span = resolve_span(
            "diagram",
            attrs.span.map(span_name),
            &spans,
        );
        let pos = resolve_pos("diagram", attrs.pos.map(|p| crate::autolayout::pos_str(&p)), Some(&floats));
        out.push(Element {
            kind: "diagram".to_string(),
            body_tex: tikz,
            caption,
            label,
            span: Some(span),
            pos: Some(pos),
            width: attrs.width,
            captionpos: attrs.captionpos.map(captionpos_name).map(|s| s.to_string()),
            extra: HashMap::new(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn floats(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        spans(pairs)
    }

    // ── fence extraction (row 5) ────────────────────────────────

    #[test]
    fn extract_fences_returns_language_attr_and_body() {
        let md = "# T\n\n```mermaid {span=column}\ngraph TD\na-->b\n```\n\n```chart\n{\"k\": 1}\n```\n";
        let fences = extract_fences(md);
        assert_eq!(fences.len(), 2, "{fences:?}");
        assert_eq!(fences[0].0, "mermaid");
        assert_eq!(fences[0].1, "span=column");
        assert_eq!(fences[0].2, "graph TD\na-->b\n");
        assert_eq!(fences[1].0, "chart");
        assert_eq!(fences[1].1, "");
    }

    #[test]
    fn extract_fences_keeps_the_first_brace_block_only() {
        let fences = extract_fences("```mermaid {span=column} {pos=top}\ngraph TD\n```\n");
        assert_eq!(fences[0].1, "span=column", "{fences:?}");
    }

    #[test]
    fn extract_fences_ignores_unclosed_and_unlanguaged_fences() {
        let md = "```mermaid\ngraph TD\n";          // never closed
        assert!(extract_fences(md).is_empty());
        let md = "```\nplain\n```\n";               // no language word
        assert!(extract_fences(md).is_empty());
    }

    // ── the one attribute parser (row 1) ────────────────────────

    #[test]
    fn fragment_attrs_read_all_four_keys() {
        let (a, inline) =
            parse_attrs("span=column pos=here width=0.54 captionpos=top", AttrSource::Fragment)
                .unwrap();
        assert!(!inline);
        assert_eq!(a.span, Some(Span::Column));
        assert_eq!(a.pos, Some(Pos::Here));
        assert_eq!(a.width.as_deref(), Some("0.54"));
        assert_eq!(a.captionpos, Some(CaptionPos::Top));
    }

    #[test]
    fn fragment_attrs_match_pos_inside_captionpos() {
        // Pinned quirk (pipeline_attrs.txt): `pos=` is searched as a
        // substring, so `captionpos=top` also sets `pos`.
        let (a, _) = parse_attrs("captionpos=top", AttrSource::Fragment).unwrap();
        assert_eq!(a.pos, Some(Pos::Top));
        assert_eq!(a.captionpos, Some(CaptionPos::Top));
        // ... and the pos rule therefore outranks width and captionpos.
        let err = parse_attrs("width=3 captionpos=middle", AttrSource::Fragment).unwrap_err();
        assert_eq!(
            err.message(Quote::Python),
            "pos must be top|bottom|both|page|here|force|barrier, got 'middle'"
        );
    }

    #[test]
    fn fragment_attrs_report_span_first() {
        let err = parse_attrs(
            "span=full pos=middle width=3 captionpos=middle",
            AttrSource::Fragment,
        )
        .unwrap_err();
        assert_eq!(
            err.message(Quote::Python),
            "span must be column|wide, got 'full'"
        );
    }

    #[test]
    fn fragment_attrs_quote_like_python() {
        let err = parse_attrs("span=Wide", AttrSource::Fragment).unwrap_err();
        assert_eq!(err.message(Quote::Python), "span must be column|wide, got 'Wide'");
        let err = parse_attrs(r"width=0.5\linewidth", AttrSource::Fragment).unwrap_err();
        // Python repr doubles the backslash.
        assert_eq!(
            err.message(Quote::Python),
            "width must be a fraction or TeX length, got '0.5\\\\linewidth'"
        );
    }

    #[test]
    fn fragment_attrs_ignore_unknown_and_bare_tokens() {
        let (a, _) = parse_attrs("inline bogus=1 span=wide", AttrSource::Fragment).unwrap();
        assert_eq!(a.span, Some(Span::Wide));
        assert_eq!(a.pos, None);
    }

    #[test]
    fn width_rule_accepts_fractions_and_tex_lengths() {
        for ok in ["0.54", "1", "2", "0.5in", "12pt", r"\textwidth", r"\linewidth"] {
            assert!(check_width(ok).is_ok(), "{ok}");
        }
        for bad in ["3", "0", "abc", "12zz", r"0.5\linewidth", "1e3"] {
            assert!(check_width(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn width_rule_splits_fraction_from_length_errors() {
        assert_eq!(check_width("3"), Err(WidthRule::Fraction));
        assert_eq!(check_width("0"), Err(WidthRule::Fraction));
        assert_eq!(check_width("abc"), Err(WidthRule::Length));
        let err = parse_attrs("width=3", AttrSource::Fragment).unwrap_err();
        assert_eq!(
            err.message(Quote::Python),
            "width fraction must be in (0, 2], got '3'"
        );
    }

    #[test]
    fn document_attrs_match_keys_exactly() {
        // No quirk here: `captionpos=top` leaves `pos` unset, and an
        // unknown key or a bare token is an error instead of noise.
        let (a, _) = parse_attrs("captionpos=top", AttrSource::Document).unwrap();
        assert_eq!(a.pos, None);
        assert_eq!(a.captionpos, Some(CaptionPos::Top));
        assert_eq!(
            parse_attrs("bogus=1", AttrSource::Document).unwrap_err().message(Quote::Debug),
            "unknown attribute \"bogus\" (span|pos|width|captionpos)"
        );
        assert_eq!(
            parse_attrs("span", AttrSource::Document).unwrap_err().message(Quote::Debug),
            "bad attribute \"span\" (want k=v)"
        );
    }

    #[test]
    fn document_attrs_report_the_first_offending_token() {
        let err = parse_attrs("width=3 span=full", AttrSource::Document).unwrap_err();
        assert_eq!(
            err.message(Quote::Debug),
            "width fraction must be in (0, 2], got \"3\""
        );
    }

    #[test]
    fn document_attrs_keep_inline_and_caret() {
        let (_, inline) = parse_attrs("{inline}", AttrSource::Document).unwrap();
        assert!(inline);
        let err = parse_attrs("  span=wide bogus=1", AttrSource::Document).unwrap_err();
        assert_eq!(err.col(), Some(13), "{err:?}");
    }

    // ── span resolution (row 2) ─────────────────────────────────

    #[test]
    fn resolve_span_cascades_local_kind_default() {
        let s = spans(&[("span_diagram", "figure*"), ("span_plot", "figure")]);
        assert_eq!(resolve_span("diagram", None, &s), "wide");
        assert_eq!(resolve_span("plot", None, &s), "column");
        assert_eq!(resolve_span("table", None, &s), "column"); // no span_table
        assert_eq!(resolve_span("diagram", Some("column"), &s), "column");
        assert_eq!(resolve_span("plot", Some("wide"), &s), "wide");
        // Anything but column/wide is not an override.
        assert_eq!(resolve_span("plot", Some("bogus"), &s), "column");
    }

    #[test]
    fn resolve_span_falls_back_to_span_default_then_figure() {
        let s = spans(&[("span_default", "figure*")]);
        assert_eq!(resolve_span("diagram", None, &s), "wide");
        assert_eq!(resolve_span("unknown-kind", None, &s), "wide");
        assert_eq!(resolve_span("diagram", None, &spans(&[])), "column");
    }

    // ── pos resolution (row 3) ──────────────────────────────────

    #[test]
    fn resolve_pos_prefers_a_known_local_then_the_toml_default() {
        let f = floats(&[("float_pos_default", "bottom")]);
        assert_eq!(resolve_pos("diagram", Some("page"), Some(&f)), "page");
        assert_eq!(resolve_pos("diagram", None, Some(&f)), "bottom");
        assert_eq!(resolve_pos("diagram", Some("bogus"), Some(&f)), "bottom");
        assert_eq!(resolve_pos("diagram", None, None), "top");
        assert_eq!(resolve_pos("diagram", Some("bogus"), Some(&spans(&[]))), "top");
    }

    #[test]
    fn resolve_pos_passes_an_unvalidated_toml_value_through() {
        // The oracle pins this: a bad configured default is not this
        // function's error to raise.
        let f = floats(&[("float_pos_default", "middle")]);
        assert_eq!(resolve_pos("table", None, Some(&f)), "middle");
    }

    // ── the float wrapper (row 4) ───────────────────────────────

    const TIKZ: &str = "\\begin{tikzpicture}\n\\draw (0,0)--(1,1);\n\\end{tikzpicture}";

    #[test]
    fn figure_env_wraps_a_column_float() {
        let got = figure_env(TIKZ, "Cap.", "fig-a", "column", "top", None, None).unwrap();
        assert_eq!(
            got,
            "\\begin{figure}[t]\n\\centering\n\\begin{tikzpicture}\n\\draw (0,0)--(1,1);\n\\end{tikzpicture}\n\\caption{Cap.}\n\\label{fig-a}\n\\end{figure}"
        );
    }

    #[test]
    fn figure_env_wide_uses_textwidth_and_refuses_here() {
        let got = figure_env("figs/p.pdf", "C", "l", "wide", "page", None, None).unwrap();
        assert!(got.starts_with("\\begin{figure*}[p]\n\\centering\n"), "{got}");
        assert!(got.contains("\\includegraphics[width=\\textwidth]{figs/p.pdf}"), "{got}");
        let err = figure_env(TIKZ, "C", "l", "wide", "here", None, None).unwrap_err();
        assert_eq!(err, "figure*: pos here is illegal on full-width floats");
        assert!(figure_env(TIKZ, "C", "l", "wide", "force", None, None).is_err());
    }

    #[test]
    fn figure_env_barrier_prefixes_and_captionpos_moves_the_caption() {
        let got = figure_env("p.pdf", "C", "l", "wide", "barrier", Some("0.8"), Some("top")).unwrap();
        assert!(got.starts_with("\\FloatBarrier\n\\begin{figure*}[t]"), "{got}");
        assert!(got.contains("\\includegraphics[width=0.8\\textwidth]{p.pdf}"), "{got}");
        assert!(got.find("\\caption").unwrap() < got.find("\\includegraphics").unwrap());
        // Default caption position is bottom.
        let got = figure_env(TIKZ, "C", "l", "column", "top", None, None).unwrap();
        assert!(got.find("\\caption").unwrap() > got.find("\\end{tikzpicture}").unwrap());
    }

    #[test]
    fn figure_env_injects_tikz_scale_only_for_fractions() {
        // `transform shape` scales node boxes and text with the
        // coordinates (I-01b): a shrunk diagram does not overflow.
        let got = figure_env(TIKZ, "C", "l", "column", "top", Some("0.54"), None).unwrap();
        assert!(got.contains("\\begin{tikzpicture}[scale=0.54,transform shape]"), "{got}");
        let opts = "\\begin{tikzpicture}[>=Stealth]\n\\draw (0,0)--(1,1);\n\\end{tikzpicture}";
        let got = figure_env(opts, "C", "l", "column", "top", Some("0.5"), None).unwrap();
        assert!(got.contains("\\begin{tikzpicture}[scale=0.5,transform shape,>=Stealth]"), "{got}");
        // A TeX length is not a scale: the body is untouched.
        let got = figure_env(TIKZ, "C", "l", "column", "top", Some("12pt"), None).unwrap();
        assert!(!got.contains("scale="), "{got}");
    }

    #[test]
    fn figure_env_unknown_pos_falls_back_to_top() {
        let got = figure_env(TIKZ, "C", "l", "column", "bogus", None, None).unwrap();
        assert!(got.starts_with("\\begin{figure}[t]"), "{got}");
    }

    // ── the weaver (rows 1-5 end to end) ────────────────────────

    #[test]
    fn weave_fragment_resolves_span_from_the_kind_default() {
        let md = "```mermaid\ngraph TD\na[x]-->b[y]\n```\n";
        let els = weave_fragment(md, "").unwrap();
        assert_eq!(els.len(), 1);
        assert_eq!(els[0].kind, "diagram");
        assert_eq!(els[0].span.as_deref(), Some("wide"));
        assert_eq!(els[0].pos.as_deref(), Some("top"));
        assert!(els[0].body_tex.starts_with("\\begin{tikzpicture}"), "{:?}", els[0]);
        let els = weave_fragment(md, "[spans]\ndiagram = \"column\"\n").unwrap();
        assert_eq!(els[0].span.as_deref(), Some("column"));
    }

    #[test]
    fn weave_fragment_reads_caption_and_label_comments() {
        let md = "```mermaid\n%% caption: The cap.\n%% label: fig-x\ngraph TD\na[x]-->b[y]\n```\n";
        let els = weave_fragment(md, "").unwrap();
        assert_eq!(els[0].caption, "The cap.");
        assert_eq!(els[0].label, "fig-x");
    }

    #[test]
    fn weave_fragment_skips_other_languages_and_keeps_order() {
        let md = "```python\nprint(1)\n```\n\n```mermaid {span=column pos=both width=0.8}\ngraph TD\na[x]-->b[y]\n```\n";
        let els = weave_fragment(md, "").unwrap();
        assert_eq!(els.len(), 1);
        assert_eq!(els[0].span.as_deref(), Some("column"));
        assert_eq!(els[0].pos.as_deref(), Some("both"));
        assert_eq!(els[0].width.as_deref(), Some("0.8"));
    }

    #[test]
    fn weave_fragment_propagates_attribute_errors_bare() {
        let md = "```mermaid {span=full}\ngraph TD\na[x]-->b[y]\n```\n";
        let err = weave_fragment(md, "").unwrap_err();
        assert_eq!(err, "span must be column|wide, got 'full'");
    }

    #[test]
    fn weave_fragment_propagates_mermaid_errors_first() {
        let md = "```mermaid {span=full}\nbogus !!\n```\n";
        let err = weave_fragment(md, "").unwrap_err();
        assert!(err.contains("first line must be"), "{err}");
    }

    #[test]
    fn config_spans_uses_figure_env_names() {
        let m = config_spans("").unwrap();
        assert_eq!(m["span_diagram"], "figure*");
        assert_eq!(m["span_plot"], "figure");
        assert_eq!(m["float_pos_default"], "top");
        let m = config_spans("[spans]\ndiagram = \"column\"\n").unwrap();
        assert_eq!(m["span_diagram"], "figure");
    }
}
