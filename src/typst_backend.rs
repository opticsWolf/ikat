//! The Typst backend (stage B2 of `docs/PLAN-BACKEND.md` §5): a second,
//! in-process PDF backend behind the `typst` feature, for documents the
//! LaTeX-calibrated layout engine does not have to measure.
//!
//! Two halves, deliberately independent:
//!
//! * [`ir_to_typst`] is a pure walk over `ir::Node`, the same IR the LaTeX
//!   emitter consumes, so the two backends can never disagree about what a
//!   document *is*. It renders one single-column template and refuses,
//!   with a named error carrying the manuscript line, everything the
//!   template cannot honour: mermaid diagrams, plots, `{span}`/`{pos}`
//!   float policy, math MiTeX cannot convert.
//! * [`typst_to_pdf`] compiles that source in memory against a minimal
//!   `World`: the fonts bundled by `typst-assets`, the caller's files as
//!   the whole file system, no network and no packages.
//!
//! Why a second backend at all, and why it is off by default, is the plan's
//! question, not this module's; the measurements that decide it live in
//! `docs/PLAN-BACKEND.md`. What matters here is the contract the spike was
//! written to test: nothing is dropped silently. Every construct this
//! backend cannot set is an error at its manuscript line, because a PDF that
//! almost renders is worse than a build that stops (the same rule that
//! rejected `rtex`).
//!
//! The subset is small on purpose. No template classes, no auto-layout, no
//! `span`/`pos` float policy, no bibliography inside the document (Typst
//! reads the same `.bib` with Hayagriva, so `@key` and `#bibliography` do
//! exactly what bibtex did), and math through MiTeX rather than a
//! hand-written converter.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use typst::diag::{FileError, FileResult};
use typst::ecow::EcoString;
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, Source, VirtualPath};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt};

use crate::doc::parse_attrs;
use crate::error::Error;
use crate::ir::inline::{parse, CiteItem, Span};
use crate::ir::{Block, Node};
use crate::model::BuildSpec;

/// The main source's virtual name. Only the extension matters to Typst; the
/// name never reaches a file system.
const MAIN_TYP: &str = "main.typ";

/// Characters Typst would read as markup. Escaping any of them with a
/// backslash is the language's own rule (`lexer.rs`: an escape is a
/// backslash plus one non-whitespace character, yielding it literally), so
/// the set is the structural one and nothing else: `.` stays a plain dot
/// (`...` going to an ellipsis is the same typographic choice LaTeX makes)
/// and `'`/`"` stay straight quotes, which both engines turn into curly ones.
const MARKUP: &[char] = &[
    '\\', '#', '$', '[', ']', '*', '_', '`', '<', '>', '@', '~', '/', '-', '+', '=', ':',
];

// ────────────────────────────────────────────────────────────────
// IR → Typst source
// ────────────────────────────────────────────────────────────────

/// Render a lowered manuscript as one Typst document.
///
/// The walk is the LaTeX emitter's, arm for arm: the same block order, the
/// same inline pipeline (`ir::inline::parse` then a renderer for `Span`), the
/// same table-caption rule (`spec.table_captions`, one entry per table in
/// block order, an automatic `Table N` when the list is short), the same
/// footnote rule (`[^label]` against `notes::read_fn`) and the same
/// bibliography gate (keys are cited → a `#bibliography` line).
///
/// Errors are the other half of the contract: a [`Block::Diagram`], a
/// non-empty `spec.plots` (which would otherwise vanish, since plots are
/// spliced in by `document::build_document` and never reach the IR), a
/// `{span}`/`{pos}`/`{width}` table directive, and any math MiTeX cannot
/// convert all stop the build with the manuscript line.
pub fn ir_to_typst(nodes: &[Node], spec: &BuildSpec) -> Result<String, Error> {
    // Plots are not IR nodes: `document::build_document` splices them into
    // the LaTeX body. A Typst build never sees them, so the refusal has to
    // happen here or the figures would disappear without a word.
    if let Some((key, _)) = spec.plots.first() {
        return Err(Error::data(
            format!(
                "typst backend: plot '{key}' is not supported ({} registered); \
                 pgfplots has no Typst equivalent in this spike",
                spec.plots.len()
            ),
            String::new(),
        ));
    }
    let keys = if spec.bib_keys.is_empty() { None } else { Some(&*spec.bib_keys) };
    let mut out: Vec<String> = Vec::new();
    let mut title = String::new();
    let mut para: Vec<String> = Vec::new();
    let mut para_line = 0usize;
    let mut table_idx = 0usize;
    let mut pending_table = None;
    let mut cited = false;
    let mut fig_idx = 0usize;

    // `flush!` mirrors `emit_latex`'s `flush`: a paragraph is one text run,
    // its lines joined by a space and parsed once.
    macro_rules! flush {
        () => {
            if !para.is_empty() {
                let (m, hit) = inline_markup(&para.join(" "), keys, para_line)?;
                cited |= hit;
                out.push(m);
                para.clear();
            }
        };
    }

    for node in nodes {
        let line = node.line;
        match &node.block {
            Block::Diagram { info, .. } => {
                return Err(Error::new(
                    "typst backend: mermaid diagrams are not supported (TikZ output has no \
                     Typst equivalent in this spike); remove the fence or build with a TeX engine"
                        .to_string(),
                    line,
                    info.clone(),
                ));
            }
            Block::Code { info, body } => {
                flush!();
                out.push(raw_block(info, body));
            }
            Block::TableAttrs(attrs) => {
                // Placement is what the single-column auto-float template
                // cannot honour: `span` (two-column classes), `pos` (float
                // policy) and `width` (a fraction of a TeX measure) have no
                // meaning here, so they are refused rather than ignored.
                // `captionpos` is not refused — `figure.caption` takes it —
                // and is applied to the next table.
                let (parsed, _) = parse_attrs(attrs, &format!("table #{table_idx}"), line)?;
                if parsed.span.is_some() || parsed.pos.is_some() || parsed.width.is_some() {
                    return Err(Error::new(
                        "typst backend: {span}/{pos}/{width} table placement is not supported \
                         (the template is one column with auto float placement)"
                            .to_string(),
                        line,
                        attrs.clone(),
                    ));
                }
                if parsed.captionpos.is_some() {
                    pending_table = Some(parsed);
                }
            }
            Block::Table { rows } => {
                flush!();
                let caption = if table_idx >= spec.table_captions.len() {
                    crate::notes::push(format!(
                        "table #{table_idx} rendered with automatic caption 'Table {}' (compat)",
                        table_idx + 1
                    ));
                    None
                } else {
                    Some(spec.table_captions[table_idx].as_str())
                };
                let top = pending_table
                    .take()
                    .and_then(|a| a.captionpos)
                    .map(|c| matches!(c, crate::config::CaptionPos::Top))
                    // Tables caption above by default, which is what the
                    // LaTeX path does (`captionpos` unset → top) and what a
                    // reader of a table expects.
                    .unwrap_or(true);
                let (block, hit) = table_block(rows, caption, top, keys, line)?;
                cited |= hit;
                out.push(block);
                table_idx += 1;
            }
            Block::Appendix => {
                flush!();
                // The LaTeX emitter writes `\appendix` plus the appendix's
                // fixed section, and `\appendix` letters everything after it.
                // Typst has no `\appendix`, so the heading is written here —
                // unnumbered, because "A Appendix" says it twice — and the
                // lettered numbering is armed for any heading that follows
                // (a top-level `#set` is in force until the end of the
                // document). The fixed LaTeX title ("Claim-to-decision map")
                // stays LaTeX's: it names that paper's appendix, not this
                // template's.
                out.push(
                    "#pagebreak(weak: true)\n\
                     #heading(numbering: none, supplement: [Appendix])[Appendix]\n\
                     #set heading(numbering: \"A\", supplement: [Appendix])"
                        .to_string(),
                );
            }
            Block::Abstract => {
                flush!();
                // The LaTeX path opens an `abstract` environment that the
                // next heading closes. Typst has no such environment: an
                // unnumbered heading carries the same structure, and the
                // indented body follows it.
                out.push("#heading(numbering: none)[Abstract]".to_string());
            }
            Block::Heading { level: 2, text } => {
                flush!();
                let head = strip_section_number(text);
                let (m, hit) = inline_markup(&head, keys, line)?;
                cited |= hit;
                out.push(format!("= {m}"));
            }
            Block::Heading { level: 3, text } => {
                flush!();
                let head = strip_section_number(text);
                let (m, hit) = inline_markup(&head, keys, line)?;
                cited |= hit;
                out.push(format!("== {m}"));
            }
            Block::Heading { level, .. } => unreachable!("ir: heading level {level}"),
            Block::Title(t) => {
                let (m, hit) = inline_markup(t, keys, line)?;
                cited |= hit;
                title = m;
            }
            Block::Figure { alt, path, page, target } => {
                flush!();
                fig_idx += 1;
                let (cap, hit) = if alt.trim().is_empty() {
                    (format!("Figure {fig_idx}"), false)
                } else {
                    inline_markup(alt, keys, line)?
                };
                cited |= hit;
                // The manuscript's own target is the name a host passes in
                // `typst_to_pdf`'s file list; `path` is where the host's
                // verdict resolved it on disk, which an in-memory compile
                // never looks at.
                let name = if target.trim().is_empty() { path } else { target };
                let img = if *page > 0 {
                    format!("image({}, page: {page})", typst_str(name))
                } else {
                    format!("image({})", typst_str(name))
                };
                out.push(format!("#figure({img}, caption: [{cap}])"));
            }
            Block::Paragraph { lines } => {
                // A `Figure` between two paragraph runs splits them, and
                // blank lines end a block, so consecutive `Paragraph` nodes
                // always flush first (the LaTeX emitter's rule).
                flush!();
                para_line = line;
                para.extend(lines.iter().cloned());
            }
            Block::DisplayMath(t) => {
                flush!();
                let math = display_math(t, line)?;
                out.push(format!("$ {math} $"));
            }
        }
    }
    flush!();

    // The title arrives after the preamble was written — `Block::Title` can
    // sit anywhere in the walk — so the front matter is assembled at the end
    // rather than guessed at the start.
    let mut doc = String::new();
    doc.push_str(&format!(
        "#set document(title: {}, author: {})\n",
        typst_str(&title),
        typst_str(&author(spec))
    ));
    doc.push_str(&preamble(spec)?);
    if !title.is_empty() {
        doc.push_str(&front_matter(&title, spec));
    }
    for block in &out {
        doc.push('\n');
        doc.push_str(block);
        doc.push('\n');
    }
    if cited && !spec.bib_name.trim().is_empty() {
        doc.push('\n');
        doc.push_str(&format!("#bibliography({})\n", typst_str(&bib_file(&spec.bib_name))));
    }
    Ok(crate::document::platform_newlines(&doc).into_owned())
}

/// The one template: a single-column letter page in a serif family with a
/// matching math font, justified, numbered headings `1` / `1.1`.
///
/// Kept as text rather than a `world`-loaded file so the source a host gets
/// back from `export::markdown_to_pdf` is the whole document, preamble and
/// all — the same thing the LaTeX path hands back as `.tex`.
fn preamble(spec: &BuildSpec) -> Result<String, Error> {
    // A template class, a skeleton and a literal preamble are LaTeX
    // artefacts; a document that asked for them is not a simple document, so
    // the spike says so instead of pretending the choice had no effect.
    if !spec.skeleton.trim().is_empty() {
        return Err(Error::data(
            "typst backend: a document skeleton is not supported (it is LaTeX)",
            String::new(),
        ));
    }
    if !spec.preamble_override.trim().is_empty() || !spec.preamble_append.is_empty() {
        return Err(Error::data(
            "typst backend: a preamble override/append is not supported (it is LaTeX)",
            String::new(),
        ));
    }
    Ok("\
#set page(paper: \"us-letter\", margin: (x: 1in, y: 0.9in), numbering: \"1\")
#set text(font: \"Libertinus Serif\", size: 10pt, lang: \"en\", region: \"us\")
#set par(justify: true, leading: 0.6em)
#set heading(numbering: \"1.1\")
#show heading: set text(size: 12pt)
#set math.equation(numbering: none)
"
    .to_string())
}

/// Title block: bold centred title over the author line.
fn front_matter(title: &str, spec: &BuildSpec) -> String {
    let thanks = spec.title_thanks.trim();
    let mut s = format!(
        "\n#align(center)[\n  #text(17pt, weight: \"bold\")[{title}]\n  #v(0.4em)\n  #text(11pt)[{}]\n",
        author(spec)
    );
    if !thanks.is_empty() {
        s.push_str(&format!("  #v(0.2em)\n  #text(8pt)[{thanks}]\n"));
    }
    s.push_str("]\n#v(0.8em)\n");
    s
}

/// The author line: the full name list when the host gave one, else the
/// legacy scalar (the same precedence `doc.rs` uses for the front matter).
fn author(spec: &BuildSpec) -> String {
    if spec.authors.is_empty() {
        escape_markup(&spec.author)
    } else {
        escape_markup(&spec.authors.join(", "))
    }
}

/// A fenced code block as a Typst raw block.
///
/// The info line is the raw Markdown one (```` ```rust ```` or
/// ```` ```mermaid {attrs} ````), so only its first word is a language.
fn raw_block(info: &str, body: &str) -> String {
    let lang = info.trim_start_matches('`').trim();
    let lang = lang.split_whitespace().next().unwrap_or("");
    if lang.is_empty() {
        format!("#raw({}, block: true)", typst_str(body))
    } else {
        format!("#raw({}, block: true, lang: {})", typst_str(body), typst_str(lang))
    }
}

/// A pipe table as a `#table`, in a `#figure` when it has a caption.
///
/// Header row first, the rest in source order; alignment comes from the
/// delimiter row's colons, exactly as the Markdown means it. `top` puts the
/// caption above the table, which the LaTeX path's `{captionpos=top}` also
/// does — via a scoped `set` rule, because `figure.caption` is a show rule
/// property and the scope has to end at the figure.
fn table_block(
    rows: &[String],
    caption: Option<&str>,
    top: bool,
    keys: Option<&HashSet<String>>,
    line: usize,
) -> Result<(String, bool), Error> {
    let mut cited = false;
    let delim = rows.iter().position(|r| crate::table::is_sep(r));
    let cells: Vec<Vec<String>> = rows
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != delim)
        .map(|(_, r)| crate::table::split_row(r))
        .collect();
    let Some(first) = cells.first() else {
        return Err(Error::new(
            "typst backend: table has no rows".to_string(),
            line,
            String::new(),
        ));
    };
    let ncols = cells.iter().map(Vec::len).max().unwrap_or(first.len());
    let align: Vec<&str> = match delim {
        Some(i) => crate::table::split_row(&rows[i]).iter().map(|c| align_of(c)).collect(),
        None => Vec::new(),
    };
    let mut body = String::from("table(\n");
    body.push_str(&format!("  columns: {ncols},\n"));
    if !align.is_empty() {
        let list: Vec<&str> = (0..ncols)
            .map(|c| align.get(c).copied().unwrap_or("auto"))
            .collect();
        body.push_str(&format!("  align: ({}),\n", list.join(", ")));
    }
    // `stroke: none` plus explicit `table.hline()`s is the booktabs look the
    // LaTeX path gets from `\toprule`/`\midrule`/`\bottomrule`.
    body.push_str("  stroke: none,\n  table.hline(),\n");
    for (r, row) in cells.iter().enumerate() {
        let mut cells_out: Vec<String> = Vec::with_capacity(ncols);
        for c in 0..ncols {
            let (m, hit) = match row.get(c) {
                Some(cell) if !cell.is_empty() => inline_markup(cell, keys, line)?,
                _ => (String::new(), false),
            };
            cited |= hit;
            cells_out.push(format!("[{m}]"));
        }
        if r == 0 {
            // The header is a `table.header` so it repeats on a page break;
            // the rule under it comes from the following `table.hline()`.
            body.push_str(&format!("  table.header(repeat: true, {}),\n", cells_out.join(", ")));
            body.push_str("  table.hline(),\n");
        } else {
            body.push_str(&format!("  {},\n", cells_out.join(", ")));
        }
    }
    body.push_str("  table.hline(),\n)");
    Ok(match caption {
        None => (format!("#{body}\n"), cited),
        Some(caption) => {
            let (cap, hit) = inline_markup(caption, keys, line)?;
            cited |= hit;
            // `figure(caption: ..)` needs the table as a code expression, so
            // the `table(…)` above is spliced in without its `#`.
            let fig = format!("#figure(\n  {body},\n  caption: [{cap}],\n)\n");
            if top {
                (
                    format!("#[#show figure.caption: set figure.caption(position: top)\n{fig}]"),
                    cited,
                )
            } else {
                (fig, cited)
            }
        }
    })
}

/// Markdown delimiter row → Typst column alignment.
fn align_of(cell: &str) -> &'static str {
    let l = cell.starts_with(':');
    let r = cell.ends_with(':');
    match (l, r) {
        (true, true) => "center",
        (false, true) => "right",
        _ => "left",
    }
}

// ────────────────────────────────────────────────────────────────
// inline spans → Typst markup
// ────────────────────────────────────────────────────────────────

/// One text run: parse to spans, render to Typst markup.
///
/// Returns the markup and whether the run cited anything (the caller needs
/// that for the bibliography line, exactly as `doc.rs` tracks it).
fn inline_markup(
    text: &str,
    keys: Option<&HashSet<String>>,
    line: usize,
) -> Result<(String, bool), Error> {
    let spans = parse(text, keys, line)?;
    let mut cited = false;
    let body = render_spans(&spans, Mode::Text, line, &mut cited)?;
    Ok((guard_enum_marker(body), cited))
}

/// Keep a leading `1.` a number, not a Typst numbered list.
///
/// `escape_markup` handles every markup *character*, but Typst's enum
/// marker is digits plus `.` at the start of a line, and `.` must stay
/// unescaped everywhere else. Every run this module emits starts a line
/// (a paragraph, a heading after `= `, a cell or caption inside `[...]`,
/// where markup mode starts afresh), so the marker is checked here once:
/// `1. Generate ...` set as a list item was the review's finding on the
/// simple fixture, where the LaTeX path prints the text as written.
fn guard_enum_marker(body: String) -> String {
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && body.as_bytes().get(digits) == Some(&b'.') {
        format!("{}\\{}", &body[..digits], &body[digits..])
    } else {
        body
    }
}

/// Which escaper a `Text` run under this span gets. Same three-way split as
/// `ir::latex`: prose is markup, code is raw, math is already math.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Text,
    Code,
    Math,
}

fn render_spans(
    spans: &[Span],
    mode: Mode,
    line: usize,
    cited: &mut bool,
) -> Result<String, Error> {
    let mut out = String::new();
    for span in spans {
        match span {
            Span::Text(t) => match mode {
                Mode::Text => out.push_str(&text_with_footnotes(t, line, cited)?),
                Mode::Code => out.push_str(&escape_markup(t)),
                Mode::Math => out.push_str(t),
            },
            Span::Code(v) => {
                let body = render_spans(v, Mode::Code, line, cited)?;
                out.push_str(&format!("#raw({})", typst_str(&unescape_markup(&body))));
            }
            Span::Math(v) => {
                let src = math_source(v);
                out.push('$');
                out.push_str(&convert_math(&src, line)?);
                out.push('$');
            }
            Span::Strong(v) => {
                let body = render_spans(v, mode, line, cited)?;
                out.push_str("*");
                out.push_str(&body);
                out.push('*');
            }
            Span::Emph(v) => {
                let body = render_spans(v, mode, line, cited)?;
                out.push('_');
                out.push_str(&body);
                out.push('_');
            }
            Span::Cite(items) => {
                *cited = true;
                let parts: Vec<String> = items
                    .iter()
                    .map(|item| cite_item(item, line, cited))
                    .collect::<Result<_, _>>()?;
                out.push_str(&parts.join(", "));
            }
        }
    }
    Ok(out)
}

fn cite_item(item: &CiteItem, line: usize, cited: &mut bool) -> Result<String, Error> {
    Ok(match item {
        CiteItem::Key { author, key } => {
            let key = label_of(key);
            match author {
                // The author prefix stays text (`Snodgrass @key`), which is
                // what `Snodgrass~\cite{key}` says in LaTeX.
                Some(a) => format!("{} @{key}", render_spans(a, Mode::Text, line, cited)?),
                None => format!("@{key}"),
            }
        }
        // A part with no backticked key is prose inside the group; the
        // LaTeX path joins the parts with ", " and so does this.
        CiteItem::Plain(v) => render_spans(v, Mode::Text, line, cited)?,
    })
}

/// A citation key as a Typst label: the characters a label may hold, and
/// nothing else, so a key cannot open a code block or a label early.
fn label_of(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for c in key.chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' || c == ':' || c == '.' {
            out.push(c);
        }
    }
    if out.is_empty() {
        "missing-key".to_string()
    } else {
        out
    }
}

/// Escape a literal text run for markup mode.
fn escape_markup(t: &str) -> String {
    let mut out = String::with_capacity(t.len() + 8);
    for c in t.chars() {
        if MARKUP.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Undo [`escape_markup`] for the raw-content path: `esc_code`-style content
/// is emitted verbatim inside `#raw(...)`, so the escapes must come off
/// again rather than print as backslashes.
fn unescape_markup(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some(&n) if MARKUP.contains(&n) => {
                    out.push(n);
                    chars.next();
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Prose with footnote references resolved: `[^label]` becomes
/// `#footnote[body]`, the body parsed from the definition the Markdown
/// pre-pass collected.
///
/// The LaTeX path matches the *escaped* form (`[\textasciicircum{}label]`)
/// because it runs after `esc::inline`; here the spans are still raw, so the
/// match is on `[^label]` itself and the label needs no unescaping. The
/// label rules are the reference's: non-empty, and no space, newline,
/// bracket or backslash. A reference without a definition stays literal and
/// is noted once, with the same wording.
fn text_with_footnotes(t: &str, line: usize, cited: &mut bool) -> Result<String, Error> {
    if !t.contains("[^") {
        return Ok(escape_markup(t));
    }
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find("[^") {
        let after = &rest[i + 2..];
        let Some(j) = after.find(']') else {
            break;
        };
        let label = &after[..j];
        let ok = !label.is_empty()
            && !label.contains([' ', '\n', '[', ']', '\\']);
        if !ok {
            // Not a footnote reference: keep the bracket and keep looking
            // after it, so `[^` cannot swallow the rest of the run.
            out.push_str(&escape_markup(&rest[..i + 2]));
            rest = &rest[i + 2..];
            continue;
        }
        out.push_str(&escape_markup(&rest[..i]));
        match crate::notes::read_fn(label) {
            Some(def) => {
                let body = render_spans(&parse(&def, None, line)?, Mode::Text, line, cited)?;
                crate::notes::record_footnote();
                out.push_str(&format!("#footnote[{body}]"));
            }
            None => {
                crate::notes::push(format!(
                    "line {line}: footnote [^{label}] has no definition (kept literal)"
                ));
                out.push_str(&escape_markup(&rest[i..i + 2 + j + 1]));
            }
        }
        rest = &after[j + 1..];
    }
    out.push_str(&escape_markup(rest));
    Ok(out)
}

/// The math source inside a `Span::Math`: every nested span's literal text,
/// concatenated. Parse stashed it verbatim, so `Text` *is* the source unless
/// a citation or a code span was resolved inside the math.
fn math_source(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        match span {
            Span::Text(t) => out.push_str(t),
            Span::Code(v) | Span::Math(v) | Span::Strong(v) | Span::Emph(v) => {
                out.push_str(&math_source(v))
            }
            Span::Cite(items) => {
                for item in items {
                    match item {
                        CiteItem::Key { key, .. } => out.push_str(&format!("\\cite{{{key}}}")),
                        CiteItem::Plain(v) => out.push_str(&math_source(v)),
                    }
                }
            }
        }
    }
    out
}

/// Display math: the same gates the LaTeX path runs, then the same converter
/// inline math uses. One `$$…$$` span per paragraph is the Markdown rule, so
/// a second delimiter is the reference's error, word for word.
fn display_math(t: &str, line: usize) -> Result<String, Error> {
    let folded = crate::unicode::fold_math(t);
    crate::unicode::check_math(&folded, line)?;
    let mapped = crate::unicode::map_greek_math(&folded);
    convert_math(&mapped, line)
}

/// LaTeX math → Typst math, through MiTeX.
///
/// MiTeX 0.2.4 covers the math a paper actually writes; what it cannot
/// resolve it leaves as LaTeX, which is the signal this function uses. A
/// backslash left in the output, or a converter error, is a named error with
/// the manuscript line — never a half-converted equation.
fn convert_math(latex: &str, line: usize) -> Result<String, Error> {
    let converted = mitex::convert_math(latex, None).map_err(|e| {
        Error::new(
            format!("typst backend: unsupported math ({e})"),
            line,
            latex.to_string(),
        )
    })?;
    // MiTeX escapes punctuation for a reason (`\(` is a literal parenthesis in
    // Typst math), so a backslash alone means nothing. A backslash followed by
    // a *letter* is a LaTeX control sequence, and one of those in the output is
    // a command MiTeX did not know — the one thing this backend may not let
    // through.
    let bytes = converted.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'\\' && bytes.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic()) {
            return Err(Error::new(
                "typst backend: unsupported math (a LaTeX command survived the Typst conversion)"
                    .to_string(),
                line,
                latex.to_string(),
            ));
        }
    }
    Ok(converted)
}

/// A Typst string literal.
fn typst_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `refs.bib`: the name `ExportInput` stages the bibliography under.
fn bib_file(name: &str) -> String {
    format!("{name}.bib")
}

// ────────────────────────────────────────────────────────────────
// compile
// ────────────────────────────────────────────────────────────────

/// Compile Typst source to PDF bytes, in memory.
///
/// `files` is the whole world after the main source: relative names
/// (`refs.bib`, `figures/plot.png`) mapped to bytes. There is no file system
/// and no package resolver, so a document cannot read anything the caller
/// did not hand over — a `@preview` import is an error by construction, not
/// by policy, and a compile is reproducible byte for byte.
///
/// The error is the compiler's own rendering of its diagnostics (the same
/// text the `typst` CLI prints), because the caller is the one place that can
/// name a manuscript line for it.
pub fn typst_to_pdf(source: &str, files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let (book, fonts) = fonts();
    let main_id = FileId::new(project_path(MAIN_TYP).expect("main.typ is a valid path"));
    let mut world_files: HashMap<FileId, Bytes> = HashMap::new();
    for (name, bytes) in files {
        let path = match project_path(name) {
            Ok(path) => path,
            Err(error) => return Err(format!("invalid file name {name:?}: {error}")),
        };
        world_files.insert(FileId::new(path), Bytes::new(bytes.clone()));
    }
    let main = Source::new(main_id, source.to_string());
    world_files.insert(main_id, Bytes::new(source.to_string()));
    let world = MemWorld {
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(book),
        fonts,
        files: world_files,
        main: main_id,
        source: main,
    };
    let document = typst::compile::<typst_layout::PagedDocument>(&world)
        .output
        .map_err(|errors| render_diagnostics(&world, &errors))?;
    typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
        .map_err(|errors| render_diagnostics(&world, &errors))
}

/// Compiler diagnostics as text: message, then the source line Typst points
/// at inside the Typst document (not the manuscript — the caller knows that
/// mapping and the line in `main.typ` is still the useful one for a spike).
fn render_diagnostics(world: &MemWorld, errors: &[typst::diag::SourceDiagnostic]) -> String {
    use typst::WorldExt;
    let mut out = String::new();
    for error in errors {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&error.message);
        if let Some(range) = world.range(error.span) {
            if let Some(line) = world.source.lines().byte_to_line(range.start) {
                out.push_str(&format!(" (main.typ:{})", line + 1));
            }
        }
    }
    out
}

/// A caller-supplied name as a `FileId` inside the project root.
///
/// Typst's paths are `/`-separated and root-relative, so a Windows name is
/// normalized in the same place the lookup happens.
fn project_path(name: &str) -> Result<typst::syntax::RootedPath, typst::syntax::PathError> {
    let normalized = name.replace('\\', "/");
    Ok(typst::syntax::RootedPath::new(
        typst::syntax::VirtualRoot::Project,
        VirtualPath::new(normalized)?,
    ))
}

/// The bundled fonts and their metadata, parsed once per process.
///
/// `typst-assets`' `fonts` feature carries the same faces the Typst CLI
/// ships (Libertinus Serif + New Computer Modern Math), so the backend needs
/// no font file in the repository and a `cargo build --features typst` is the
/// whole install. Parsing them is a one-off cost per process, and a `Font` is
/// immutable and shareable, so only the font *book* is rebuilt per compile; a
/// document that compiles twice in one process (the speed measurement does)
/// does not parse the files twice.
fn fonts() -> (FontBook, Vec<Font>) {
    static FONTS: OnceLock<Vec<Font>> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let mut fonts: Vec<Font> = Vec::new();
        for data in typst_assets::fonts() {
            let buffer = Bytes::new(data);
            let mut index = 0u32;
            while let Some(font) = Font::new(buffer.clone(), index) {
                fonts.push(font);
                index += 1;
            }
        }
        fonts
    });
    (FontBook::from_fonts(fonts.iter()), fonts.clone())
}

/// The whole file system a Typst compile may read.
struct MemWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    files: HashMap<FileId, Bytes>,
    main: FileId,
    source: Source,
}

impl typst::World for MemWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            return Ok(self.source.clone());
        }
        let bytes = self.file(id)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| FileError::InvalidUtf8)?;
        Ok(Source::new(id, text.to_owned()))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        // A package import asks for a `FileId` rooted in a package; there is
        // no registry in an in-memory world, and downloading one would make
        // the same input produce different bytes on different days.
        if matches!(id.root(), typst::syntax::VirtualRoot::Package(_)) {
            return Err(FileError::Other(Some(EcoString::from(
                "package imports are not available in the ikat typst backend",
            ))));
        }
        self.files
            .get(&id)
            .cloned()
            .ok_or_else(|| FileError::NotFound(id.vpath().get_without_slash().into()))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        // Hermetic on purpose: no clock, so the same source compiles to the
        // same bytes tomorrow. The date is the one this stage was measured on.
        Datetime::from_ymd(2026, 1, 1)
    }
}

/// Strip a leading `N. ` or `N.M ` section marker, the same rule the LaTeX
/// emitter applies (classes number their own sections; Typst does too).
fn strip_section_number(head: &str) -> String {
    crate::doc::strip_section_number(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn markup(s: &str) -> String {
        inline_markup(s, None, 1).unwrap().0
    }

    #[test]
    fn a_leading_number_with_a_dot_is_not_a_list_item() {
        crate::notes::clear();
        assert_eq!(markup("1. Generate the input."), "1\\. Generate the input.");
        assert_eq!(markup("12. Twelve"), "12\\. Twelve");
        // Only the line start is a marker; a dot later on is prose.
        assert_eq!(markup("Step 1. then 2."), "Step 1. then 2.");
        assert_eq!(markup("3.5 percent"), "3\\.5 percent");
    }

    fn spec() -> BuildSpec {
        let mut spec = BuildSpec::default();
        spec.diagrams.clear();
        spec.table_captions.clear();
        spec.bib_style = "plain".to_string();
        spec.bib_name = String::new();
        spec
    }

    fn typst_of(md: &str) -> String {
        crate::notes::clear();
        let nodes = crate::ir::lower(md, &spec()).unwrap();
        // The source is written with the platform's newlines (the LaTeX path
        // does the same); the assertions are about content, not about `\r`.
        ir_to_typst(&nodes, &spec()).unwrap().replace("\r\n", "\n")
    }

    // ── escaping ────────────────────────────────────────────────

    #[test]
    fn typst_special_characters_are_escaped_in_text() {
        crate::notes::clear();
        // Every character Typst would read as markup takes a backslash; the
        // text still reads the same once Typst parses it. (`^` and `_` are
        // special only in math, which is a `Math` span and never a `Text`.)
        assert_eq!(
            markup("a # b $x$ c * d _ e ` f [ g ] h < i > j @ k ~ l"),
            "a \\# b $x $ c \\* d \\_ e \\` f \\[ g \\] h \\< i \\> j \\@ k \\~ l"
        );
        assert_eq!(markup("50% & more"), "50% & more");
        assert_eq!(markup("back\\slash"), "back\\\\slash");
        assert_eq!(markup("a / b - c + d = e : f"), "a \\/ b \\- c \\+ d \\= e \\: f");
        // Round trip: the escapes come off again for raw content.
        assert_eq!(unescape_markup(&escape_markup("x\\y#z")), "x\\y#z");
    }

    #[test]
    fn a_typst_string_literal_quotes_its_escapes() {
        assert_eq!(typst_str(r#"a "b" \c"#), r#""a \"b\" \\c""#);
        assert_eq!(typst_str("x\ty\nz"), r#""x\ty\nz""#);
    }

    // ── spans ───────────────────────────────────────────────────

    #[test]
    fn every_span_kind_renders() {
        let keys: HashSet<String> = ["k1".into()].into();
        crate::notes::clear();
        let (out, cited) = inline_markup(
            "plain **bold** *ital* `code_span` $x^2$ [Snodgrass: `k1`]",
            Some(&keys),
            1,
        )
        .unwrap();
        assert_eq!(
            out,
            "plain *bold* _ital_ #raw(\"code_span\") $x ^(2 )$ Snodgrass @k1"
        );
        assert!(cited, "a citation group must set the cited flag");
    }

    #[test]
    fn a_citation_without_a_key_is_prose() {
        let keys: HashSet<String> = ["k1".into()].into();
        crate::notes::clear();
        let (out, cited) = inline_markup("[`k1`; see also]", Some(&keys), 1).unwrap();
        assert_eq!(out, "@k1, see also");
        assert!(cited);
    }

    #[test]
    fn math_goes_through_the_converter() {
        // MiTeX normalizes to its own Typst-math spelling: spaces between
        // atoms are ignored in math mode, and `^`/`_` take a group.
        assert_eq!(markup("$\\alpha + \\beta$"), "$alpha  +  beta $");
        assert_eq!(markup("$x^2_1$"), "$x ^(2 )_(1 )$");
    }

    #[test]
    fn unsupported_math_is_a_named_error_with_its_line() {
        crate::notes::clear();
        // `\notacommand` has no MiTeX definition, so it survives as LaTeX.
        let error = inline_markup("$\\notacommand{x}$", None, 7).unwrap_err();
        assert!(error.msg.starts_with("typst backend: unsupported math"), "{}", error.msg);
        assert_eq!(error.line, 7);
    }

    #[test]
    fn a_footnote_reference_becomes_a_footnote() {
        crate::notes::clear();
        crate::notes::set_fn("a".to_string(), "the note body".to_string());
        assert_eq!(markup("text[^a] more"), "text#footnote[the note body] more");
    }

    #[test]
    fn an_undefined_footnote_stays_literal_and_is_noted() {
        crate::notes::clear();
        assert_eq!(markup("text[^nope] more"), "text\\[^nope\\] more");
        let mut notes = Vec::new();
        crate::notes::drain_into(&mut notes);
        assert_eq!(
            notes,
            vec!["line 1: footnote [^nope] has no definition (kept literal)".to_string()]
        );
    }

    // ── blocks ──────────────────────────────────────────────────

    #[test]
    fn a_document_walks_title_abstract_heading_and_body() {
        let out = typst_of(
            "# Of Blocks\n\n## Abstract\nAn abstract.\n\n## 1. Intro\n\nBody text.\n\n### 1.1 Detail\n\nMore.\n",
        );
        assert!(out.contains("#set document(title: \"Of Blocks\""), "{out}");
        assert!(out.contains("#heading(numbering: none)[Abstract]"), "{out}");
        // Section numbers are the class's job, so they are stripped.
        assert!(out.contains("= Intro"), "{out}");
        assert!(out.contains("== Detail"), "{out}");
        assert!(out.contains("Body text."), "{out}");
    }

    #[test]
    fn a_table_renders_with_alignment_and_its_caption() {
        crate::notes::clear();
        let mut s = spec();
        s.table_captions = vec!["Run times.".to_string()];
        let md = "# T\n\n## 1. A\n\n| Method | n | Time $s$ |\n|:---|---:|:---:|\n| merge | 10 | 1.2 |\n";
        let nodes = crate::ir::lower(md, &s).unwrap();
        let out = ir_to_typst(&nodes, &s).unwrap().replace("\r\n", "\n");
        assert!(out.contains("table(\n  columns: 3"), "{out}");
        assert!(out.contains("align: (left, right, center)"), "{out}");
        assert!(out.contains("caption: [Run times.]"), "{out}");
        assert!(out.contains("[Method]"), "{out}");
    }

    #[test]
    fn a_captionless_table_takes_the_automatic_caption_note() {
        crate::notes::clear();
        let md = "# T\n\n## 1. A\n\n| A |\n|---|\n| 1 |\n";
        let out = typst_of(md);
        assert!(!out.contains("#figure("), "{out}");
        let mut notes = Vec::new();
        crate::notes::drain_into(&mut notes);
        assert!(
            notes.iter().any(|n| n.contains("table #0 rendered with automatic caption")),
            "{notes:?}"
        );
    }

    #[test]
    fn a_code_fence_becomes_a_raw_block() {
        let out = typst_of("# T\n\n## 1. A\n\n```rust\nlet x = 1;\n```\n");
        assert!(out.contains("#raw(\"let x = 1;\", block: true, lang: \"rust\")"), "{out}");
    }

    #[test]
    fn display_math_is_converted_and_set_as_block_math() {
        let out = typst_of("# T\n\n## 1. A\n\n$$\\frac{a}{b}$$\n");
        assert!(out.contains("$ frac(a ,b ) $"), "{out}");
    }

    #[test]
    fn the_bibliography_is_named_when_a_key_is_cited() {
        crate::notes::clear();
        let mut s = spec();
        s.bib_name = "refs".to_string();
        let keys: HashSet<String> = ["k1".into()].into();
        s.bib_keys = keys.clone().into();
        let md = "# T\n\n## 1. A\n\nSee [`k1`].\n";
        let nodes = crate::ir::lower(md, &s).unwrap();
        let out = ir_to_typst(&nodes, &s).unwrap();
        assert!(out.contains("@k1"), "{out}");
        assert!(out.contains("#bibliography(\"refs.bib\")"), "{out}");
    }

    // ── named errors ────────────────────────────────────────────

    #[test]
    fn a_diagram_is_refused_with_its_line() {
        let md = "# T\n\n## 1. A\n\n```mermaid\ngraph TD\nA --> B\n```\n";
        crate::notes::clear();
        let nodes = crate::ir::lower(md, &spec()).unwrap();
        let error = ir_to_typst(&nodes, &spec()).unwrap_err();
        assert!(error.msg.contains("mermaid diagrams are not supported"), "{}", error.msg);
        assert_eq!(error.line, 5);
    }

    #[test]
    fn plots_are_refused() {
        let mut s = spec();
        s.plots = vec![("k".to_string(), "A plot.".to_string())];
        crate::notes::clear();
        let nodes = crate::ir::lower("# T\n\n## 1. A\n\nBody.\n", &s).unwrap();
        let error = ir_to_typst(&nodes, &s).unwrap_err();
        assert!(error.msg.contains("plot 'k' is not supported"), "{}", error.msg);
    }

    #[test]
    fn a_placement_directive_is_refused_with_its_line() {
        let md = "# T\n\n## 1. A\n\n%% table {span=wide}\n\n| A |\n|---|\n| 1 |\n";
        crate::notes::clear();
        let nodes = crate::ir::lower(md, &spec()).unwrap();
        let error = ir_to_typst(&nodes, &spec()).unwrap_err();
        assert!(error.msg.contains("table placement is not supported"), "{}", error.msg);
        assert_eq!(error.line, 5);
    }

    #[test]
    fn a_caption_position_is_honoured_not_refused() {
        let md = "# T\n\n## 1. A\n\n%% table {captionpos=top}\n\n| A |\n|---|\n| 1 |\n";
        crate::notes::clear();
        let mut s = spec();
        s.table_captions = vec!["Top caption.".to_string()];
        let nodes = crate::ir::lower(md, &s).unwrap();
        let out = ir_to_typst(&nodes, &s).unwrap();
        assert!(out.contains("figure.caption(position: top)"), "{out}");
    }

    // ── compile ─────────────────────────────────────────────────

    #[test]
    fn a_package_import_is_an_error() {
        let src = "#import \"@preview/nonexistent:0.1.0\": *\n= T\n";
        let error = typst_to_pdf(src, &[]).unwrap_err();
        assert!(
            error.contains("package imports are not available"),
            "got: {error}"
        );
    }

    // ── the fixture and the measurements ────────────────────────

    /// `tests/fixtures/backend/simple/`: the manuscript the spike is
    /// measured on. No diagrams, no plots, no template class — one of each
    /// thing the Typst subset claims to support, and nothing else.
    const FIXTURE: &str = "tests/fixtures/backend/simple";

    fn fixture() -> (String, String, BuildSpec, String) {
        let dir = std::path::Path::new(FIXTURE);
        let md = std::fs::read_to_string(dir.join("simple.md")).unwrap();
        let toml = std::fs::read_to_string(dir.join("ikat.toml")).unwrap_or_default();
        let spec_text = std::fs::read_to_string(dir.join("spec.json")).unwrap();
        let spec: BuildSpec = serde_json::from_str(&spec_text).unwrap();
        let bib = std::fs::read_to_string(dir.join("refs.bib")).unwrap();
        (md, toml, spec, bib)
    }

    fn export_input<'a>(
        md: &'a str,
        toml: &'a str,
        bib: &'a str,
        spec: &BuildSpec,
        engine: &'a str,
    ) -> crate::export::ExportInput<'a> {
        let mut spec = spec.clone();
        spec.bib_keys = crate::table::bib_keys_of(bib).into();
        spec.bib_name = "refs".to_string();
        crate::export::ExportInput {
            md,
            toml,
            spec,
            bib: Some(bib),
            assets: Vec::new(),
            engine,
            ensure_packages: false,
        }
    }

    /// The end-to-end claim for the fixture: the Typst engine builds it, and
    /// the source it returns is Typst with the citation and the footnote in
    /// it.
    #[test]
    fn the_simple_fixture_builds_with_the_typst_engine() {
        let (md, toml, spec, bib) = fixture();
        let out = crate::export::markdown_to_pdf(export_input(&md, &toml, &bib, &spec, "typst"))
            .expect("the fixture is inside the typst subset");
        assert!(out.pdf.starts_with(b"%PDF-"), "not a PDF");
        assert!(out.pdf.len() > 5_000, "suspiciously small: {}", out.pdf.len());
        assert!(out.source.contains("@hoare1962"), "{}", out.source);
        assert!(out.source.contains("@taillard2019"), "{}", out.source);
        assert!(out.source.contains("#footnote["), "{}", out.source);
        assert!(out.source.contains("#bibliography(\"refs.bib\")"), "{}", out.source);
        assert!(out.source.contains("#figure("), "{}", out.source);
        assert!(out.source.contains("= Protocol"), "{}", out.source);
        assert!(out.source.contains("== Input models"), "{}", out.source);
        assert!(out.source.contains("numbering: \"A\""), "{}", out.source);
    }

    /// The same manuscript through the reference backend, so the quality
    /// comparison has both PDFs. Writes them where `IKAT_SPIKE_OUT` points
    /// (nothing is written into the repository) and skips without pdflatex.
    #[test]
    fn the_simple_fixture_builds_with_both_backends() {
        let (md, toml, spec, bib) = fixture();
        let typst_out = crate::export::markdown_to_pdf(export_input(&md, &toml, &bib, &spec, "typst"))
            .expect("typst build");
        let out_dir = std::env::var_os("IKAT_SPIKE_OUT").map(std::path::PathBuf::from);
        if let Some(dir) = &out_dir {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("simple-typst.pdf"), &typst_out.pdf).unwrap();
            std::fs::write(dir.join("simple-typst.typ"), &typst_out.source).unwrap();
        }
        if crate::compile::which("pdflatex").is_none() {
            eprintln!("skipping the LaTeX half: pdflatex is not on PATH");
            return;
        }
        let tex_out = crate::export::markdown_to_pdf(export_input(&md, &toml, &bib, &spec, "pdflatex"))
            .expect("pdflatex build");
        assert!(tex_out.pdf.starts_with(b"%PDF-"), "not a PDF");
        if let Some(dir) = &out_dir {
            std::fs::write(dir.join("simple-latex.pdf"), &tex_out.pdf).unwrap();
            std::fs::write(dir.join("simple-latex.tex"), &tex_out.source).unwrap();
        }
    }

    /// The speed question: median wall time of an in-memory compile of the
    /// fixture, against the same manuscript through pdflatex.
    ///
    /// The font files are parsed once per process, so the loop starts after a
    /// warm-up compile — the number reported is a second document, not the
    /// first one in a fresh process. `--nocapture` shows the table.
    #[test]
    fn the_compile_speed_of_the_fixture() {
        let (md, toml, spec, bib) = fixture();
        let input = export_input(&md, &toml, &bib, &spec, "typst");
        let _ = crate::export::markdown_to_pdf(input.clone()).expect("warm-up");

        let mut typst_times: Vec<u128> = Vec::new();
        for _ in 0..5 {
            let start = std::time::Instant::now();
            let out = crate::export::markdown_to_pdf(export_input(&md, &toml, &bib, &spec, "typst"))
                .expect("typst build");
            assert!(!out.pdf.is_empty());
            typst_times.push(start.elapsed().as_micros());
        }
        typst_times.sort_unstable();
        eprintln!(
            "typst (warm): median {} ms, all {:?} ms, {} pages-ish bytes",
            typst_times[2] as f64 / 1000.0,
            typst_times.iter().map(|t| *t as f64 / 1000.0).collect::<Vec<_>>(),
            0
        );

        if crate::compile::which("pdflatex").is_none() {
            eprintln!("skipping the pdflatex half: not on PATH");
            return;
        }
        let mut tex_times: Vec<u128> = Vec::new();
        for _ in 0..3 {
            let start = std::time::Instant::now();
            let out =
                crate::export::markdown_to_pdf(export_input(&md, &toml, &bib, &spec, "pdflatex"))
                    .expect("pdflatex build");
            assert!(!out.pdf.is_empty());
            tex_times.push(start.elapsed().as_micros());
        }
        tex_times.sort_unstable();
        eprintln!(
            "pdflatex: median of 3 {} ms, all {:?} ms",
            tex_times[1] as f64 / 1000.0,
            tex_times.iter().map(|t| *t as f64 / 1000.0).collect::<Vec<_>>()
        );
    }

    /// Coverage: every manuscript in the repository that the spike can be
    /// pointed at, and the named error that stopped it, if any.
    ///
    /// The list is the plan's: the port fixtures, the review fixture and the
    /// showcase paper. The port fixtures are oracle dumps rather than
    /// manuscripts, so most of them fail at the first thing the spike does
    /// not support — which is the point of the table.
    #[test]
    fn coverage_over_the_repository_manuscripts() {
        let mut paths: Vec<String> = Vec::new();
        for entry in std::fs::read_dir("tests/fixtures/port").unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".txt") {
                paths.push(format!("tests/fixtures/port/{name}"));
            }
        }
        paths.sort();
        paths.push("tests/fixtures/layout/review/review.md".to_string());
        paths.push("examples/ikat-paper/ikat-paper.md".to_string());
        assert_eq!(paths.len(), 13, "11 port fixtures + review + showcase: {paths:?}");

        let mut rows: Vec<(String, String)> = Vec::new();
        for path in &paths {
            let text = std::fs::read_to_string(path).unwrap();
            let mut spec = BuildSpec::default();
            spec.diagrams.clear();
            spec.table_captions.clear();
            crate::notes::clear();
            let result = crate::ir::lower(&text, &spec).and_then(|nodes| {
                let source = ir_to_typst(&nodes, &spec)?;
                typst_to_pdf(&source, &[]).map(|pdf| pdf.len()).map_err(|m| Error::data(m, String::new()))
            });
            let outcome = match result {
                Ok(len) => format!("ok ({len} bytes)"),
                Err(e) => {
                    let line = if e.line > 0 { format!(" @{}", e.line) } else { String::new() };
                    format!("{}{line}", e.msg)
                }
            };
            rows.push((path.clone(), outcome));
        }
        eprintln!("\n{:<48} | outcome", "manuscript");
        for (path, outcome) in &rows {
            eprintln!("{path:<48} | {outcome}");
        }
    }

    #[test]
    fn a_minimal_manuscript_compiles_to_pdf_bytes() {
        let md = "# Compile Me\n\n## Abstract\nShort.\n\n## 1. Intro\n\n\
                  A paragraph with **bold**, `code`, $x^2$ and a citation [`k1`].\n\n\
                  $$\\sum_{i=1}^{n} i$$\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        crate::notes::clear();
        let mut s = spec();
        s.table_captions = vec!["A table.".to_string()];
        let keys: HashSet<String> = ["k1".into()].into();
        s.bib_keys = keys.into();
        s.bib_name = "refs".to_string();
        let nodes = crate::ir::lower(md, &s).unwrap();
        let source = ir_to_typst(&nodes, &s).unwrap();
        let bib = b"@article{k1, author = {Doe, Jane}, title = {A}, journal = {J}, year = {2026}}\n";
        let pdf = typst_to_pdf(&source, &[("refs.bib".to_string(), bib.to_vec())]).unwrap();
        assert!(pdf.starts_with(b"%PDF-"), "not a PDF");
        assert!(pdf.len() > 1000, "suspiciously small PDF: {} bytes", pdf.len());
    }
}
