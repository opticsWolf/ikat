//! Inline spans: the stage between a Markdown text run and a backend's
//! inline output (stage B1b of `docs/PLAN-BACKEND.md` §5).
//!
//! `parse` does everything the old string pass did that can fail or be
//! tallied — the unicode gate, the image and `<sub>`/`<sup>` compat
//! rewrites, the citation scan with its dangling-key check, code spans,
//! and the `$…$` math fold — and returns spans. `ir::latex` renders
//! them; the two together are byte-identical to `esc::inline`, which
//! stays in `esc.rs` as the oracle for `ir::parity`.
//!
//! The pipeline is not re-invented here, it is *re-shaped*: the string
//! pass stashed rendered LaTeX behind `\x00N\x00` placeholders, and this
//! module stashes atoms behind [`MARK`]. Everything the reference does is
//! kept verbatim — the order of the passes, which pass may look through
//! which (a code span may not see inside a stashed citation; a bold span
//! may), the lazy `**`/`*` pairing on the *escaped* text, the caret
//! column of a dangling key. That is what the differential test pins.
//!
//! What the spans deliberately do not carry:
//!
//! * `†`, `µ`, `₂`, `✓` and the rest of the mapped Unicode stay inside
//!   `Text`: they are characters the *LaTeX* renderer has to spell out
//!   (`esc_text`), and every other backend already has the glyph.
//! * `<sub>`/`<sup>` become `Math`, not a `Sub` variant: the reference
//!   rewrites the tags to `$_{…}$` *before* the citation and code passes,
//!   so from there on the content is math for the rest of the stage — a
//!   separate variant would have to re-implement the math pass.
//! * A `[…]` group that is not a citation stays `Text`, however tempting
//!   a `Bracket` variant is. The reference leaves the group as literal
//!   text and escapes it in place, and `]` is part of the subscript
//!   grammar (`]ₙ` → `$_{n}$`): cutting the run at the bracket changes
//!   the escaping. A span boundary may only sit where a reference
//!   placeholder sat, and this one did not.
//! * Footnote *references* stay a LaTeX post-pass in `doc.rs`
//!   (`render_footnotes`): the reference matches them on the *escaped*
//!   text (`[\textasciicircum{}label]`) after citations, code spans and
//!   math are stashed, so `[^a]` inside a code span really does become a
//!   footnote there; that is a property of rendered LaTeX, not of the
//!   source text. Footnote *bodies* are parsed here like any other text.

use std::collections::HashSet;

use crate::error::Error;
use crate::esc::{cite_inner_re, cite_re, code_re};
use crate::unicode::{fold_math, map_greek_math, msg_for_math};

/// Stand-in for a resolved atom inside the working string, so the
/// reference regexes can scan a token stream. A private-use character is
/// safe: `unicode::check` rejects it, so a manuscript can never contain
/// one by the time a pass runs — and no pattern below treats it as a
/// backtick, a bracket, a `$`, a `*` or a newline, which is exactly the
/// opacity the `\x00N\x00` placeholders had.
const MARK: char = '\u{e000}';

/// One inline item. Every variant is something a backend can render
/// without knowing LaTeX.
#[derive(Debug, PartialEq, Clone)]
pub enum Span {
    /// Source text with no inline structure left: unescaped, raw.
    Text(String),
    /// `` `code` `` content, raw. Nested spans appear when the
    /// reference stashed a citation inside a backticked run (the
    /// citation pass runs first), so the content is a span list.
    Code(Vec<Span>),
    /// `$…$` content after the fold and the Greek map: already math
    /// syntax, set verbatim (no escaping) by every backend.
    Math(Vec<Span>),
    /// `**…**`.
    Strong(Vec<Span>),
    /// `*…*`.
    Emph(Vec<Span>),
    /// `[… `key` …]`: a citation group, one item per `;`-separated part.
    Cite(Vec<CiteItem>),
}

/// One `;`-separated part of a citation group.
#[derive(Debug, PartialEq, Clone)]
pub enum CiteItem {
    /// `Author: `key`` — the author prefix is inline text, parsed like
    /// any other (it may hold emphasis, math, code).
    Key { author: Option<Vec<Span>>, key: String },
    /// A part with no backticked key: prose inside the group.
    Plain(Vec<Span>),
}

/// Parse a text run to spans.
///
/// Performs every check `esc::inline` performs, with the same messages,
/// the same `line`, the same caret column and the same notes — the
/// unicode gate first, then the citation key check, then the math
/// segment gate, in the reference's order.
pub fn parse(
    text: &str,
    keys: Option<&HashSet<String>>,
    line: usize,
) -> Result<Vec<Span>, Error> {
    crate::unicode::check(text, line)?;
    // The compat pre-passes are shared with the oracle so the two cannot
    // disagree on them; their output is what every later error echoes.
    let text = crate::esc::inline_prepass(text);
    parse_stages(&text, keys).map_err(|(msg, key)| {
        // Caret on the key's backticked occurrence (char columns — the
        // echo may hold multibyte text), exactly as `esc::inline` does.
        let mut e = Error::new(msg, line, text.clone());
        let pat = format!("`{key}`");
        if let Some(b) = text.find(&pat) {
            e.col = Some(text[..b].chars().count() + 1);
        }
        e
    })
}

/// The citation-to-emphasis half of the pipeline, on one string.
///
/// Takes and returns the reference's internal error pair (message, token
/// the caller puts the caret on) so the recursion in `cite_group` keeps
/// the same shape as `esc::inline_inner`.
fn parse_stages(text: &str, keys: Option<&HashSet<String>>) -> Result<Vec<Span>, (String, String)> {
    let mut elems = cite_pass(text, keys)?;
    elems = code_pass(elems);
    elems = math_pass(elems)?;
    Ok(emphasis(elems))
}

/// A working stream: literal characters and resolved atoms.
#[derive(Debug, Clone)]
enum Elem {
    Ch(char),
    Atom(Span),
}

/// Bracket groups (citations) — the reference's first pass.
///
/// A group without a backtick is not a citation: the reference hands it
/// back as literal text and every later pass scans it again, so it stays
/// literal here too.
fn cite_pass(text: &str, keys: Option<&HashSet<String>>) -> Result<Vec<Elem>, (String, String)> {
    let mut out: Vec<Elem> = Vec::with_capacity(text.len());
    let mut last = 0usize;
    for m in cite_re().find_iter(text) {
        push_chars(&mut out, &text[last..m.start()]);
        let whole = m.as_str();
        let inner = &whole[1..whole.len() - 1];
        match cite_group(inner, keys)? {
            Some(items) => out.push(Elem::Atom(Span::Cite(items))),
            None => push_chars(&mut out, whole),
        }
        last = m.end();
    }
    push_chars(&mut out, &text[last..]);
    Ok(out)
}

/// One citation group: `None` when the group holds no backtick (the
/// reference's "not a citation" path).
fn cite_group(
    inner: &str,
    keys: Option<&HashSet<String>>,
) -> Result<Option<Vec<CiteItem>>, (String, String)> {
    if !inner.contains('`') {
        return Ok(None);
    }
    let mut items = Vec::new();
    for part in inner.split(';').map(str::trim) {
        let Some(mm) = cite_inner_re().captures(part) else {
            items.push(CiteItem::Plain(parse_stages(part, keys)?));
            continue;
        };
        let key = &mm[2];
        if let Some(set) = keys {
            if !set.contains(key) {
                return Err((format!("dangling citation key `{key}`"), key.to_string()));
            }
        }
        let author = match mm.get(1) {
            Some(a) if !a.as_str().is_empty() => Some(parse_stages(a.as_str(), keys)?),
            _ => None,
        };
        items.push(CiteItem::Key { author, key: key.to_string() });
    }
    Ok(Some(items))
}

/// Code spans — the reference's second pass.
fn code_pass(elems: Vec<Elem>) -> Vec<Elem> {
    if !has_char(&elems, '`') {
        return elems;
    }
    let s = mark_string(&elems);
    let bounds = elem_bounds(&elems);
    let mut out: Vec<Elem> = Vec::with_capacity(elems.len());
    let mut last = 0usize;
    for cap in code_re().captures_iter(&s) {
        let whole = cap.get(0).unwrap();
        let (a, b) = (elem_at(&bounds, whole.start()), elem_at(&bounds, whole.end()));
        out.extend(elems[last..a].iter().cloned());
        // `a` is the opening backtick, `b` the element after the closing
        // one: the content is what sits between them.
        out.push(Elem::Atom(Span::Code(spans(&elems[a + 1..b - 1]))));
        last = b;
    }
    out.extend(elems[last..].iter().cloned());
    out
}

/// `$…$` segments — the reference's third pass, including its gate.
fn math_pass(elems: Vec<Elem>) -> Result<Vec<Elem>, (String, String)> {
    if !has_char(&elems, '$') {
        return Ok(elems);
    }
    let s = mark_string(&elems);
    let bounds = elem_bounds(&elems);
    // Segment by segment, exactly as `protect_math` splits: every `$`
    // flips the mode, the delimiter itself drops.
    let mut segs: Vec<(bool, usize, usize)> = Vec::new();
    let mut math = false;
    let mut start = 0usize;
    for (i, c) in s.char_indices() {
        if c == '$' {
            segs.push((math, start, i));
            math = !math;
            start = i + 1;
        }
    }
    segs.push((math, start, s.len()));

    let mut out: Vec<Elem> = Vec::with_capacity(elems.len());
    for (is_math, from, to) in segs {
        let (a, b) = (elem_at(&bounds, from), elem_at(&bounds, to));
        if !is_math {
            out.extend(elems[a..b].iter().cloned());
            continue;
        }
        // Combining marks fold to their math accent first (`$ẑ$` →
        // `$\hat{z}$`), then Greek maps bare; anything without a base
        // atom fails with the accent hint. Same order as the reference,
        // so the message and the gate agree.
        let folded = fold_math(&s[from..to]);
        if let Some(c) = first_bad(&folded) {
            // The reference hands the whole stream back as the token, so
            // the caret never lands (it is not backticked text).
            return Err((msg_for_math(c, None), s.clone()));
        }
        let mapped = map_greek_math(&folded);
        let atoms: Vec<Span> = elems[a..b]
            .iter()
            .filter_map(|e| match e {
                Elem::Atom(s) => Some(s.clone()),
                Elem::Ch(_) => None,
            })
            .collect();
        out.push(Elem::Atom(Span::Math(spans(&split_marks(&mapped, atoms)))));
    }
    Ok(out)
}

/// Emphasis — the reference's fourth and fifth passes.
///
/// `**` then `*`, each on the result of the previous, leftmost and
/// non-overlapping, lazy, never across a newline. A delimiter pair is
/// replaced by an open/close marker, which is what the reference's
/// `\textbf{`/`}` substitution does, so a later pair may cross it and
/// still produce the same bytes.
fn emphasis(elems: Vec<Elem>) -> Vec<Span> {
    let toks: Vec<Tok> = elems
        .into_iter()
        .map(|e| match e {
            Elem::Ch(c) => Tok::Ch(c),
            Elem::Atom(s) => Tok::Atom(s),
        })
        .collect();
    let toks = delimit(toks, 2, true);
    let toks = delimit(toks, 1, false);
    nest(toks)
}

#[derive(Debug, Clone)]
enum Tok {
    Ch(char),
    Atom(Span),
    /// `\textbf{` (`true`) or `\textit{`.
    Open(bool),
    /// `}`.
    Close,
}

fn star_run(toks: &[Tok], at: usize, width: usize) -> bool {
    at + width <= toks.len() && (at..at + width).all(|k| matches!(toks[k], Tok::Ch('*')))
}

/// First position `j` past `from` where a run of `width` `*`s closes the
/// span whose content starts at `from`: the nearest one, with a
/// non-empty content that holds no newline (`.` stops at `\n`).
fn close_at(toks: &[Tok], width: usize, from: usize) -> Option<usize> {
    let mut j = from + 1;
    while j + width <= toks.len() {
        // The content is `from..j`; walking `j` upward checks each
        // element exactly once, as soon as it joins the content.
        if matches!(toks[j - 1], Tok::Ch('\n')) {
            return None;
        }
        if star_run(toks, j, width) {
            return Some(j);
        }
        j += 1;
    }
    None
}

fn delimit(toks: Vec<Tok>, width: usize, strong: bool) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::with_capacity(toks.len());
    let mut i = 0usize;
    while i < toks.len() {
        if star_run(&toks, i, width) {
            if let Some(j) = close_at(&toks, width, i + width) {
                out.push(Tok::Open(strong));
                out.extend(toks[i + width..j].iter().cloned());
                out.push(Tok::Close);
                i = j + width;
                continue;
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

/// Fold the marker stream into span lists.
fn nest(toks: Vec<Tok>) -> Vec<Span> {
    let mut frames: Vec<(bool, Vec<Span>)> = vec![(true, Vec::new())];
    let mut text = String::new();
    for t in toks {
        match t {
            Tok::Ch(c) => text.push(c),
            Tok::Atom(s) => {
                flush(&mut frames, &mut text);
                frames.last_mut().unwrap().1.push(s);
            }
            Tok::Open(strong) => {
                flush(&mut frames, &mut text);
                frames.push((strong, Vec::new()));
            }
            // Balance survives both passes (a pair is inserted around an
            // untouched slice, and only the `*` delimiters are dropped),
            // so the root frame is never popped.
            Tok::Close => {
                flush(&mut frames, &mut text);
                if frames.len() > 1 {
                    close_frame(&mut frames);
                }
            }
        }
    }
    flush(&mut frames, &mut text);
    // Same invariant at the end: no frame is left open.
    while frames.len() > 1 {
        close_frame(&mut frames);
    }
    frames.pop().unwrap().1
}

fn close_frame(frames: &mut Vec<(bool, Vec<Span>)>) {
    let (strong, v) = frames.pop().unwrap();
    let span = if strong { Span::Strong(v) } else { Span::Emph(v) };
    frames.last_mut().unwrap().1.push(span);
}

fn flush(frames: &mut Vec<(bool, Vec<Span>)>, text: &mut String) {
    if !text.is_empty() {
        let t = std::mem::take(text);
        frames.last_mut().unwrap().1.push(Span::Text(t));
    }
}

/// The working string: one [`MARK`] per atom.
fn mark_string(elems: &[Elem]) -> String {
    let mut s = String::with_capacity(elems.len());
    for e in elems {
        match e {
            Elem::Ch(c) => s.push(*c),
            Elem::Atom(_) => s.push(MARK),
        }
    }
    s
}

/// Byte offset in `mark_string(elems)` where each element starts, plus
/// the end offset: `len + 1` entries.
fn elem_bounds(elems: &[Elem]) -> Vec<usize> {
    let mut v = Vec::with_capacity(elems.len() + 1);
    let mut o = 0usize;
    for e in elems {
        v.push(o);
        o += match e {
            Elem::Ch(c) => c.len_utf8(),
            Elem::Atom(_) => MARK.len_utf8(),
        };
    }
    v.push(o);
    v
}

/// Element holding byte offset `at`. Match boundaries always fall on an
/// element start, so the answer is unambiguous.
fn elem_at(bounds: &[usize], at: usize) -> usize {
    bounds.partition_point(|&b| b <= at).saturating_sub(1)
}

fn has_char(elems: &[Elem], want: char) -> bool {
    elems.iter().any(|e| matches!(e, Elem::Ch(c) if *c == want))
}

fn push_chars(out: &mut Vec<Elem>, s: &str) {
    for c in s.chars() {
        out.push(Elem::Ch(c));
    }
}

/// Elements to spans: runs of literal characters become `Text`.
fn spans(elems: &[Elem]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(elems.len());
    let mut buf = String::new();
    for e in elems {
        match e {
            Elem::Ch(c) => buf.push(*c),
            Elem::Atom(s) => {
                if !buf.is_empty() {
                    out.push(Span::Text(std::mem::take(&mut buf)));
                }
                out.push(s.clone());
            }
        }
    }
    if !buf.is_empty() {
        out.push(Span::Text(buf));
    }
    out
}

/// Re-read a working string, taking one atom per [`MARK`], in order.
fn split_marks(text: &str, atoms: Vec<Span>) -> Vec<Elem> {
    let mut atoms = atoms.into_iter();
    let mut out: Vec<Elem> = Vec::with_capacity(text.len());
    for c in text.chars() {
        if c == MARK {
            match atoms.next() {
                Some(a) => out.push(Elem::Atom(a)),
                None => out.push(Elem::Ch(c)),
            }
        } else {
            out.push(Elem::Ch(c));
        }
    }
    out
}

/// First character the gate rejects, skipping the markers (they are
/// private-use and would otherwise fail their own pass).
fn first_bad(s: &str) -> Option<char> {
    s.chars().find(|c| *c != MARK && !crate::unicode::is_allowed(*c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Vec<Span> {
        crate::notes::clear();
        parse(text, None, 1).unwrap()
    }

    fn lit(s: &str) -> Span {
        Span::Text(s.to_string())
    }

    #[test]
    fn plain_text_is_one_run() {
        assert_eq!(p("fork at v"), vec![lit("fork at v")]);
    }

    #[test]
    fn code_and_math_are_atoms() {
        assert_eq!(
            p("`a_b` and $x$"),
            vec![
                Span::Code(vec![lit("a_b")]),
                lit(" and "),
                Span::Math(vec![lit("x")]),
            ]
        );
    }

    #[test]
    fn citation_group_and_author_prefix() {
        let keys: HashSet<String> = ["k1".into(), "k2".into()].into();
        crate::notes::clear();
        let spans = parse("[Snodgrass: `k1`; `k2`; prose]", Some(&keys), 1).unwrap();
        assert_eq!(
            spans,
            vec![Span::Cite(vec![
                CiteItem::Key { author: Some(vec![lit("Snodgrass")]), key: "k1".into() },
                CiteItem::Key { author: None, key: "k2".into() },
                CiteItem::Plain(vec![lit("prose")]),
            ])]
        );
    }

    #[test]
    fn dangling_key_carries_the_caret_column() {
        let keys: HashSet<String> = ["a".into()].into();
        crate::notes::clear();
        let e = parse("see [`nope`] here", Some(&keys), 4).unwrap_err();
        assert_eq!(e.msg, "dangling citation key `nope`");
        assert_eq!(e.line, 4);
        assert_eq!(e.col, Some(6));
    }

    #[test]
    fn emphasis_is_nested_and_skips_math() {
        assert_eq!(
            p("**bold $x^2$ *sub***"),
            vec![Span::Strong(vec![
                lit("bold "),
                Span::Math(vec![lit("x^2")]),
                lit(" "),
                Span::Emph(vec![lit("sub")]),
            ])]
        );
    }

    #[test]
    fn unmatched_star_stays_text() {
        assert_eq!(p("2 * 3"), vec![lit("2 * 3")]);
        // Two stars is a pair, however unhappy the emphasis looks: the
        // reference regexes pair left to right and do not judge.
        assert_eq!(
            p("2 * 3 and *open"),
            vec![lit("2 "), Span::Emph(vec![lit(" 3 and ")]), lit("open")]
        );
    }

    #[test]
    fn a_group_that_is_not_a_citation_stays_text() {
        // Escaped in place, because `]` is a base character for the
        // subscript grammar: `[…]` cannot become a span boundary.
        assert_eq!(p("[not a cite]"), vec![lit("[not a cite]")]);
        assert_eq!(p("1]ₙ"), vec![lit("1]ₙ")]);
    }

    #[test]
    fn sub_and_sup_tags_become_math() {
        assert_eq!(
            p("H<sub>2</sub>O and 5<sup>3</sup>"),
            vec![
                lit("H"),
                Span::Math(vec![lit("_{2}")]),
                lit("O and 5"),
                Span::Math(vec![lit("^{3}")]),
            ]
        );
    }

    #[test]
    fn image_renders_as_its_alt_text() {
        crate::notes::clear();
        assert_eq!(p("before ![alt](a.png) after"), vec![lit("before alt after")]);
        let mut notes = Vec::new();
        crate::notes::drain_into(&mut notes);
        assert!(notes.iter().any(|n| n.contains("1 rendered as alt-text")), "{notes:?}");
    }

    #[test]
    fn the_marker_character_cannot_reach_the_pipeline() {
        // A private-use character is not in the pdflatex subset, so the
        // gate rejects it before it can be mistaken for an atom.
        crate::notes::clear();
        assert!(parse("a \u{e000} b", None, 2).is_err());
    }
}
