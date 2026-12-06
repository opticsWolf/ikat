//! Pipe tables → `tabularx`, and `.bib` utilities.
//! Byte-parity with the paper build's table stage is the contract.

use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

use crate::config::{FloatNeeds, Pos, Span};
use crate::ir::latex::inline;

fn sep_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^:?-{2,}:?$").unwrap())
}

fn field_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?m)^\s*([A-Za-z]+)\s*=").unwrap())
}

fn key_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"@\w+\{([^,\s]+)\s*,").unwrap())
}

pub fn split_row(line: &str) -> Vec<String> {
    line.trim().trim_matches('|').split('|').map(|c| c.trim().to_string()).collect()
}

pub fn is_sep(line: &str) -> bool {
    let cells = split_row(line);
    !cells.is_empty() && cells.iter().all(|c| sep_re().is_match(c))
}

/// Table fit ladder. The widest *unbreakable token* in the table
/// decides the rung — prose labels wrap in X columns, but numeric
/// cells (`-0.234**(0.096)`) cannot break and print on top of each
/// other when wider than their column share (econ-tax's 13-column
/// tables overlapped at 27pt). One step at a time, smallest first:
///
/// 1. the single `\columnwidth`, at `Fit` (`\small`), then
///    `Compact` (`\footnotesize`), then `Tiny` (`\scriptsize` — the
///    PLOS-original density for dense regression tables);
/// 2. wider spans *across text columns* (`table*`), again `Fit` ->
///    `Compact` -> `Tiny` at each span: a 3-column template spends
///    two columns when two suffice;
/// 3. a dedicated landscape page (`pdflscape`'s `landscape`
///    environment, `pos=[p]`), where the text height is the width
///    and the page still reads correctly in a PDF viewer;
/// 4. only then a table too long for one page, split across
///    page-sized floats with the header repeated.
///
/// Steps 1-2 wrap and shrink upright: rotating a table that fits the
/// column, or the text width, at one size smaller was the old
/// ladder's headline bug. `width=` scales the chosen span (a
/// fraction of it; absolute lengths pass through).
/// The ladder only runs when `compact` (the `[tables]
/// compact_tables` knob) is set or `auto_adapt` sees a cell that
/// overflows its column at any size — otherwise every table takes
/// the `Fit` path, byte-identical to the pre-ladder output.
/// `\small` digit/paren pitch (Computer Modern digits are 0.5em;
/// 9pt `\small` -> ~4.5pt = 0.16cm). Conservative for prose
/// (lowercase averages less) — the ladder must not miss real
/// numeric overflow, and prose overestimates only compact early.
const TABLE_TOKEN_CM: f64 = 0.16;
/// Rounding/hyphen slack on the width ladder: the ruler measures
/// glyph averages, and the last fragment of a hyphenated token
/// carries its hyphen. 3\% is enough to reject the marginal
/// `kurobako/mahf-coco` case (6pt overfull at ootnotesize in an
/// 8.9cm column) without demoting tables that clear their share.
const WIDTH_SAFETY: f64 = 1.03;
/// Height-model rulers (0.13.6). The width ladder must be
/// conservative (a *missed* overflow prints on top of the next
/// column), but height has a LaTeX-side backstop: over-estimating
/// only shrinks a table a level too far. These are the measured
/// lmodern averages for prose at \small (lowercase ≈ 0.45em,
/// space ≈ 0.33em), i.e. ~0.145cm and ~0.117cm on a 9pt table.
const HEIGHT_TOKEN_CM: f64 = 0.145;
const HEIGHT_SPACE_CM: f64 = 0.117;
const FOOT_FACTOR: f64 = 0.89;
const SCRIPT_FACTOR: f64 = 0.78;
/// Emitted cell padding per level: the `\tabcolsep` source and the
/// same width in cm for the width ruler. The two MUST agree — a
/// ruler looser than the emission prints cells on top of each other
/// (that is the whole point of the ruler). One notch above the
/// previous 6/3/2pt: tables breathe without turning airy.
const PAD_TEX: [&str; 3] = ["7pt", "4pt", "3pt"];
const PAD_CM: [f64; 3] = [0.25, 0.15, 0.12];
/// Padding for a table nothing can hold (see `table_block`).
const SQUEEZE_PAD_TEX: &str = "1pt";
/// Vertical breathing room: `\arraystretch` opens the rows (LaTeX's
/// 1.0 is cramped) and `\extrarowheight` — an `array` length, and
/// `tabularx` loads `array` — lifts the glyphs off the `\hline`
/// rules. Small on purpose: a dense regression table stays compact,
/// just not cramped.
pub(crate) const ARRAY_STRETCH: f64 = 1.12;
const ROW_AIR_TEX: &str = "1pt";
const ROW_AIR_CM: f64 = 0.04;
/// Air between a caption and the rule it faces: below a top caption,
/// above a bottom one. The caption sits inside the float's
/// `minipage`, so the class's own `\abovecaptionskip` /
/// `\belowcaptionskip` cannot be trusted for the gap: `article` puts
/// 10pt *above* the caption and 0pt below it, which sets a top
/// caption straight on the `\hline` (measured 0pt of air in the
/// showcase), while IEEEtran reverses the two for tables. Zero both
/// inside the box and place the gap here, on the side that faces the
/// table, and every class lands within a point of the others.
const CAPTION_GAP_TEX: &str = "\\vspace{0.75\\baselineskip}";
/// Chunk-split margin: the wrapped-line model averages a row, but
/// one long word pushes a row a line over, and an under-estimated
/// chunk is not a cosmetic miss — LaTeX prints `Float too large
/// for page` and the float page overruns. Splitting 12% under the
/// page keeps a repeated header's worth of slack per float.
const CHUNK_SAFETY: f64 = 0.88;

/// Compaction level for a table: the `\small` step, then two smaller
/// steps that stay upright. Shared with autolayout's reason notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableLevel {
    Fit,
    Compact,
    Tiny,
}

const LEVELS: [TableLevel; 3] = [TableLevel::Fit, TableLevel::Compact, TableLevel::Tiny];

impl TableLevel {
    fn idx(self) -> usize {
        match self {
            TableLevel::Fit => 0,
            TableLevel::Compact => 1,
            TableLevel::Tiny => 2,
        }
    }

    /// Emitted `\tabcolsep` in cm (the width ruler's padding).
    pub(crate) fn pad_cm(self) -> f64 {
        PAD_CM[self.idx()]
    }

    fn pad_tex(self) -> &'static str {
        PAD_TEX[self.idx()]
    }

    /// The size switch this level emits.
    pub(crate) fn size_tex(self) -> &'static str {
        match self {
            TableLevel::Fit => "\\small",
            TableLevel::Compact => "\\footnotesize",
            TableLevel::Tiny => "\\scriptsize",
        }
    }

    /// Glyph scale relative to `\small` (height-estimator input).
    fn scale(self) -> f64 {
        match self {
            TableLevel::Fit => 1.0,
            TableLevel::Compact => FOOT_FACTOR,
            TableLevel::Tiny => SCRIPT_FACTOR,
        }
    }

    /// Row pitch (cm) — the class's real `\baselineskip` at this
    /// size: a 10pt article/IEEEtran gives `\small` 9pt -> 11pt
    /// (0.387cm), `\footnotesize` 8pt -> 9.5pt (0.334cm),
    /// `\scriptsize` 7pt -> 8pt (0.282cm). `\arraystretch` and
    /// `\extrarowheight` are added on top by `est_height_cm`, so the
    /// breathing room this module emits is the room it budgets.
    fn pitch_cm(self) -> f64 {
        match self {
            TableLevel::Fit => 0.387,
            TableLevel::Compact => 0.334,
            TableLevel::Tiny => 0.282,
        }
    }
}

/// Does the widest unbreakable token clear one column's share of
/// `span_cm` at `level` (padding and the level's shrink included)?
pub(crate) fn width_fits(worst_cm: f64, span_cm: f64, ncols: usize, level: TableLevel) -> bool {
    let share = span_cm / ncols.max(1) as f64;
    let need = match level {
        TableLevel::Fit => worst_cm,
        _ => worst_cm * level.scale() * WIDTH_SAFETY,
    };
    need <= share - 2.0 * level.pad_cm()
}

/// Widest upright level for one span: `Fit` when the table sets at
/// `\small`, else the next step down; `None` when even
/// `\scriptsize` cannot hold the widest token (the caller then tries
/// a wider span, a landscape page, and finally a split).
pub(crate) fn portrait_level(span_cm: f64, ncols: usize, worst_cm: f64) -> Option<TableLevel> {
    LEVELS.into_iter().find(|l| width_fits(worst_cm, span_cm, ncols, *l))
}

/// Glyph weight for the width ruler, in `\small` ems (the unit
/// `TABLE_TOKEN_CM` prices). **Digits are a full 0.5em** — a ruler
/// that discounts them prints digit-heavy regression cells on top of
/// the next column: an 11-character `-0.12345678` in a landscape
/// share measured 2.16pt overfull at `ootnotesize` while the old
/// 0.85 weight claimed it fit. Numeric punctuation really is narrow
/// (`-`/`.`/`(`/`)` are 0.28-0.33em, `*` 0.39em), so it keeps a 0.7
/// weight; every other glyph is one em.
fn glyph_weight(c: char) -> f64 {
    match c {
        '0'..='9' => 1.0,
        '.' | ',' | '+' | '-' | '*' | '(' | ')' | '%' | '/' | ':' => 0.7,
        _ => 1.0,
    }
}

/// Effective token length for tables: `label_len` folding for math
/// (`$..$` -> one glyph) and escapes (`\X` -> one glyph), priced by
/// `glyph_weight`. Digit-heavy regression cells are measured at
/// their real 0.5em advance; prose keeps full weight.
/// (No hyphenation discount: IEEEtran sets `\hyphenpenalty=750`,
/// so plain words effectively never break in X columns — every
/// whitespace-delimited run binds, exactly as measured.) Diagrams
/// keep `label_len`.
pub(crate) fn table_token_len(tok: &str) -> f64 {
    let mut eff = 0.0;
    let mut cs = tok.chars();
    while let Some(c) = cs.next() {
        if c == '$' {
            eff += 1.0;
            for d in cs.by_ref() {
                if d == '$' {
                    break;
                }
            }
        } else if c == '\\' {
            eff += 1.0;
            cs.next();
        } else {
            eff += glyph_weight(c);
        }
    }
    eff
}

/// Longest unbreakable *segment* of a token: TeX breaks prose
/// compounds at explicit hyphens and dashes
/// (`Noise/multi-parent/island-framing`, `Levenberg–Marquardt`),
/// so measuring the whole run over-reports
/// the crowding floor
/// and compacts a table that sets fine. Numeric runs stay whole (a
/// leading sign is not a breakpoint), which keeps the regression-table
/// protection the ladder was built for.
pub(crate) fn longest_segment(tok: &str) -> f64 {
    let chars: Vec<char> = tok.chars().collect();
    let mut worst: f64 = 0.0;
    let mut cur = String::new();
    for (i, c) in chars.iter().enumerate() {
        let breakable = matches!(*c, '-' | '\u{2013}' | '\u{2014}')
            && i > 0
            && chars[i - 1].is_alphanumeric()
            && chars.get(i + 1).map(|n| n.is_alphanumeric()).unwrap_or(false)
            && chars[..i].iter().any(|p| p.is_alphabetic());
        if breakable {
            // TeX keeps the hyphen on the first line's fragment.
            cur.push(*c);
            worst = worst.max(table_token_len(&cur));
            cur.clear();
            continue;
        }
        cur.push(*c);
    }
    worst.max(table_token_len(&cur))
}

/// Scale from `mathwidth`'s 10pt design size to a table's `\small`
/// (9pt): every ruler here is `\small` cm — `TableLevel::scale()`
/// carries the smaller steps — so math measures come down with it.
const MATH_SCALE: f64 = 0.9;

/// A `$...$` span is not one token (I-04). TeX breaks inline math
/// after a top-level relation or binary operator — and *nowhere else*:
/// math glue (`\,`, `\;`, `\quad`) is not a breakpoint, which the
/// review fixture proves by printing
/// `4.1\,\mu\text{mol}\,\text{min}^{-1}\text{mg}^{-1}` on one line and
/// 10.8pt over its `\small` column. So the unbreakable unit of a math
/// cell is the run between two relations, measured as one: the
/// audit's `$v_{\text{max}} = 4.1\,\mu\text{mol}\,\text{min}^{-1}
/// \text{mg}^{-1}$` read 6.9cm of source characters and measures
/// 3.1cm here (TeX's own line was ~2.9cm).
/// Inside a script, a fraction or a `\left..\right` group nothing
/// breaks either (those set as boxes).
fn math_atoms(expr: &str) -> Vec<String> {
    let cs: Vec<char> = expr.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    // Brace depth, and `\left..\right` / environment nesting (TeX
    // breaks neither).
    let mut depth: i32 = 0;
    let mut inner: i32 = 0;
    let flush = |out: &mut Vec<String>, cur: &mut String| {
        let t = cur.trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
        cur.clear();
    };
    let mut i = 0usize;
    while i < cs.len() {
        let c = cs[i];
        if c == '\\' {
            let start = i;
            i += 1;
            if i < cs.len() && cs[i].is_alphabetic() {
                while i < cs.len() && cs[i].is_alphabetic() {
                    i += 1;
                }
            } else if i < cs.len() {
                i += 1; // control symbol: `\,`, `\:`, `\;`, `\ `
            }
            let cmd: String = cs[start..i].iter().collect();
            match cmd.as_str() {
                "\\left" | "\\begin" => inner += 1,
                "\\right" | "\\end" => inner = (inner - 1).max(0),
                _ => {}
            }
            let top = depth == 0 && inner == 0;
            cur.push_str(&cmd);
            if top && math_operator_w(&cmd) {
                // TeX breaks *after* a relation/binary, which stays
                // on the line above.
                flush(&mut out, &mut cur);
            }
            continue;
        }
        match c {
            '{' => {
                depth += 1;
                cur.push(c);
            }
            '}' => {
                depth = (depth - 1).max(0);
                cur.push(c);
            }
            _ => {
                cur.push(c);
                if depth == 0 && inner == 0 && matches!(c, '=' | '<' | '>' | '+' | '-') {
                    while i + 1 < cs.len() && cs[i + 1] == ' ' {
                        i += 1;
                    }
                    flush(&mut out, &mut cur);
                }
            }
        }
        i += 1;
    }
    flush(&mut out, &mut cur);
    out
}

/// Relations and binaries TeX breaks after (in math mode).
fn math_operator_w(cmd: &str) -> bool {
    matches!(
        cmd,
        "\\pm" | "\\mp"
            | "\\times"
            | "\\cdot"
            | "\\div"
            | "\\ast"
            | "\\star"
            | "\\circ"
            | "\\le"
            | "\\leq"
            | "\\ge"
            | "\\geq"
            | "\\ne"
            | "\\neq"
            | "\\approx"
            | "\\sim"
            | "\\simeq"
            | "\\cong"
            | "\\equiv"
            | "\\propto"
            | "\\to"
            | "\\rightarrow"
            | "\\leftarrow"
            | "\\Rightarrow"
            | "\\mapsto"
            | "\\in"
            | "\\notin"
            | "\\subset"
            | "\\subseteq"
            | "\\supset"
            | "\\cup"
            | "\\cap"
            | "\\otimes"
            | "\\oplus"
            | "\\land"
            | "\\lor"
            | "\\wedge"
            | "\\vee"
    )
}

/// Widest unbreakable atom of one math expression, in `\small` cm
/// (the `mathwidth` model, scaled from its 10pt design size).
fn math_worst_cm(expr: &str) -> f64 {
    math_atoms(expr)
        .iter()
        .map(|a| crate::mathwidth::display_math_width_cm(a))
        .fold(0.0, f64::max)
        * MATH_SCALE
}

/// Widest unbreakable unit of one cell, in `\small` cm: prose runs
/// keep the whitespace/`longest_segment` ruler, `$...$` spans are
/// measured from their rendered math (I-04) instead of their source
/// characters.
pub(crate) fn cell_worst_cm(cell: &str) -> f64 {
    let mut worst: f64 = 0.0;
    let mut text = String::new();
    let mut cs = cell.chars();
    let text_worst = |s: &str| {
        s.split_whitespace()
            .map(longest_segment)
            .reduce(f64::max)
            .unwrap_or(0.0)
            * TABLE_TOKEN_CM
    };
    while let Some(c) = cs.next() {
        match c {
            '\\' => {
                // `\$` is a literal dollar, not a math delimiter.
                text.push(c);
                if let Some(n) = cs.next() {
                    text.push(n);
                }
            }
            '$' => {
                worst = worst.max(text_worst(&text));
                text.clear();
                let mut expr = String::new();
                while let Some(d) = cs.next() {
                    if d == '\\' {
                        expr.push(d);
                        if let Some(n) = cs.next() {
                            expr.push(n);
                        }
                        continue;
                    }
                    if d == '$' {
                        break;
                    }
                    expr.push(d);
                }
                worst = worst.max(math_worst_cm(&expr));
            }
            _ => text.push(c),
        }
    }
    worst.max(text_worst(&text))
}

/// The header row is set `\textbf`: Computer Modern bold extended
/// runs ~14% wider than the regular face (measured: a bold
/// `Thicknesses` at `\scriptsize` overran a column the regular ruler
/// cleared by 2pt).
const BOLD_FACTOR: f64 = 1.15;

/// `\small` cm at or below which a column is a short id/number
/// column: it sets at its natural width (`l`/`c`) and the X columns
/// take the rest of the span. A one-digit column as wide as a prose
/// column is the I-07 waste.
const SHORT_COL_CM: f64 = 1.1;
/// …and no cell in it may exceed this, or `l` overflows its natural
/// width and the ruler bought nothing.
const SHORT_MAX_CM: f64 = 1.6;
/// Floor under an X column's weight: a nearly empty prose column
/// still wraps, so it never gets a sliver.
const MIN_WEIGHT_CM: f64 = 0.6;
/// Safety on that floor. At the equal share the ruler's average-char
/// price never needs headroom (one narrow column cannot be narrower
/// than `span/ncols`); a *weighted* column can, and the ruler prices
/// a wide-letter word low — bold `Attribute` is 1.74cm in the
/// showcase example where the ruler says 1.66, which printed 2.1pt
/// overfull at a 0.73 weight. 15% buys that back.
const WEIGHT_SAFETY: f64 = 1.15;

/// Natural one-line width of a cell in `\small` cm: prose words on the
/// `TABLE_TOKEN_CM` ruler with one space between them, `$...$` spans
/// from the rendered expression (`mathwidth`, scaled to `\small`).
fn cell_width_cm(cell: &str) -> f64 {
    let mut total: f64 = 0.0;
    let mut text = String::new();
    let mut cs = cell.chars();
    let text_w = |s: &str| {
        let mut w = 0.0;
        let mut n = 0;
        for tok in s.split_whitespace() {
            if n > 0 {
                w += HEIGHT_SPACE_CM;
            }
            w += table_token_len(tok) * TABLE_TOKEN_CM;
            n += 1;
        }
        w
    };
    while let Some(c) = cs.next() {
        match c {
            '\\' => {
                text.push(c);
                if let Some(n) = cs.next() {
                    text.push(n);
                }
            }
            '$' => {
                total += text_w(&text);
                text.clear();
                let mut expr = String::new();
                while let Some(d) = cs.next() {
                    if d == '\\' {
                        expr.push(d);
                        if let Some(n) = cs.next() {
                            expr.push(n);
                        }
                        continue;
                    }
                    if d == '$' {
                        break;
                    }
                    expr.push(d);
                }
                total += crate::mathwidth::display_math_width_cm(&expr) * MATH_SCALE;
            }
            _ => text.push(c),
        }
    }
    total + text_w(&text)
}

/// Per column: (p90 cell width, widest cell) in `\small` cm. p90 —
/// not the maximum — decides the weight: one outlier cell must not
/// set a column's share (it wraps; the rest of the column is the
/// width the reader reads). The header row measures bold, like every
/// other ruler here.
fn column_widths(rows: &[Vec<String>], ncols: usize) -> Vec<(f64, f64)> {
    (0..ncols)
        .map(|c| {
            let mut w: Vec<f64> = rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.get(c).map(|s| cell_width_cm(s) * row_weight(i)))
                .collect();
            if w.is_empty() {
                return (0.0, 0.0);
            }
            w.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let widest = *w.last().unwrap();
            let i = ((w.len() as f64 * 0.9).ceil() as usize).clamp(1, w.len()) - 1;
            (w[i], widest)
        })
        .collect()
}

/// Is this column a short number/id column? `c` for numeric content
/// (numbers read centered under a header), `l` for short words.
fn fixed_col_kind(rows: &[Vec<String>], c: usize, p90: f64, widest: f64) -> Option<char> {
    if p90 > SHORT_COL_CM || widest > SHORT_MAX_CM {
        return None;
    }
    // Data rows decide numeric-ness (`#` over `1`/`2` is a number
    // column with a label above it, and LaTeX centers it).
    let cells: Vec<&String> = rows.iter().skip(1).filter_map(|r| r.get(c)).filter(|s| !s.trim().is_empty()).collect();
    let numeric = !cells.is_empty()
        && cells.iter().all(|s| {
            s.chars()
                .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | ',' | '%' | '+' | '-' | '/' | ' ' | '\u{2212}'))
        });
    Some(if numeric { 'c' } else { 'l' })
}

/// The `tabularx` column spec from the cells ikat is about to emit
/// (I-07): ragged-right X columns (`\raggedright\arraybackslash`, so
/// words are not stretched across a narrow column), X weights from
/// the p90 cell width (`\hsize` weights summing to the X count), and
/// `l`/`c` for short id/number columns.
///
/// A weight is a *preference*: no column may end up narrower than its
/// own unbreakable unit (the I-04 ruler), or the spec would trade a
/// wide column's air for an overflowing narrow one. Columns pinned at
/// that floor drop out of the share and the rest divide the rest;
/// when the floors alone overrun the span the cells cannot fit there
/// at all and the plain ratio stands (a zero weight would be a broken
/// preamble, not a tight table).
///
/// `array` provides `>{}` and `\arraybackslash`; `tabularx` loads it
/// (`\RequirePackage{array}`), so the spec is available wherever a
/// table is emitted and no head needs the package added.
fn content_spec(rows: &[Vec<String>], ncols: usize, span_cm: f64, level: TableLevel) -> String {
    let scale = level.scale();
    let pad2 = 2.0 * level.pad_cm();
    let widths = column_widths(rows, ncols);
    let worst: Vec<f64> = (0..ncols)
        .map(|c| {
            rows.iter()
                .enumerate()
                .filter_map(|(i, r)| r.get(c).map(|s| cell_worst_cm(s) * row_weight(i)))
                .fold(0.0, f64::max)
        })
        .collect();
    // Every measure is `\small` cm; the level scales the glyphs.
    let p90: Vec<f64> = widths.iter().map(|(p, _)| p * scale).collect();
    let widest: Vec<f64> = widths.iter().map(|(_, w)| w * scale).collect();
    let bare: Vec<f64> = worst.iter().map(|w| w * scale).collect();
    let mut fixed: Vec<Option<char>> = (0..ncols)
        .map(|c| fixed_col_kind(rows, c, p90[c], widest[c]))
        .collect();
    let mut n_x = fixed.iter().filter(|f| f.is_none()).count();
    let mut avail = span_cm
        - (0..ncols)
            .filter(|c| fixed[*c].is_some())
            .map(|c| widest[c] + pad2)
            .sum::<f64>();
    // Short columns that starve the X ones (or leave none at all) are
    // not short columns; the plain width wins.
    if n_x == 0 || avail < n_x as f64 * (MIN_WEIGHT_CM + pad2) {
        fixed = vec![None; ncols];
        n_x = ncols;
        avail = span_cm;
    }
    // Preferred share (p90, but at least the column's own floor).
    let need: Vec<f64> = (0..ncols)
        .map(|c| (bare[c] * WEIGHT_SAFETY + pad2).max(MIN_WEIGHT_CM))
        .collect();
    let target: Vec<f64> = (0..ncols)
        .map(|c| if fixed[c].is_some() { 0.0 } else { p90[c].max(need[c]) })
        .collect();
    let mut share = vec![0.0f64; ncols];
    let run: Vec<usize> = (0..ncols).filter(|c| fixed[*c].is_none()).collect();
    let sum_t: f64 = run.iter().map(|c| target[*c]).sum();
    let sum_need: f64 = run.iter().map(|c| need[*c]).sum();
    if sum_need >= avail || sum_t <= 0.0 {
        // No allocation clears every floor: the cells overflow this
        // span whatever the spec says (the ladder, not the spec, is
        // what has to widen the table). Split equally — the plain
        // all-`X` geometry — so the spec can never be narrower than
        // the table that fits today.
        for c in &run {
            share[*c] = avail / n_x as f64;
        }
    } else {
        let mut rest = run.clone();
        let mut budget = avail;
        while !rest.is_empty() {
            let sum_t: f64 = rest.iter().map(|c| target[*c]).sum();
            let pinned: Vec<usize> = rest
                .iter()
                .copied()
                .filter(|c| sum_t > 0.0 && budget * target[*c] / sum_t < need[*c] - 1e-9)
                .collect();
            if pinned.is_empty() {
                for c in &rest {
                    share[*c] = budget * target[*c] / sum_t;
                }
                break;
            }
            for c in &pinned {
                share[*c] = need[*c];
                budget -= need[*c];
            }
            rest.retain(|c| !pinned.contains(c));
        }
    }
    // Weights are relative to the equal share, so they sum to the X
    // count (`n\hsize` is what tabularx expects).
    let mut weight: Vec<f64> = (0..ncols)
        .map(|c| {
            if fixed[c].is_some() || avail <= 0.0 {
                0.0
            } else {
                (n_x as f64 * share[c] / avail * 100.0).round() / 100.0
            }
        })
        .collect();
    // The weights must sum to the X count exactly: the rounding
    // remainder rides on the widest X column.
    let widest_x = (0..ncols)
        .filter(|c| fixed[*c].is_none())
        .max_by(|a, b| target[*a].partial_cmp(&target[*b]).unwrap_or(std::cmp::Ordering::Equal));
    if let Some(c) = widest_x {
        let rest: f64 = weight.iter().enumerate().filter(|(i, _)| *i != c).map(|(_, w)| *w).sum();
        weight[c] = ((n_x as f64 - rest) * 100.0).round() / 100.0;
    }
    let mut out = String::new();
    for c in 0..ncols {
        match fixed[c] {
            Some(ch) => out.push(ch),
            None => {
                out.push_str(">{\\raggedright\\arraybackslash");
                if (weight[c] - 1.0).abs() > 0.005 {
                    out.push_str(&format!("\\hsize={:.2}\\hsize", weight[c]));
                }
                out.push_str("}X");
            }
        }
    }
    out
}

/// Every table ikat sizes takes the content-derived spec; an explicit
/// `table_specs` entry always wins (I-07).
///
/// "Sizes" is any table whose column spec ikat writes — i.e. every
/// table in the document that no `table_specs` entry claims. The spec
/// is still exactly as wide as the span (tabularx fills it), only the
/// split between the columns and their justification change, which is
/// what I-07 is about: an equal all-`X` spec spends a prose column's
/// room on a one-digit column and stretches the gaps it leaves.
fn uses_content_spec(spec: Option<&str>) -> bool {
    spec.is_none()
}

/// Ruler weight of row `i`: the header (row 0) is bold.
fn row_weight(i: usize) -> f64 {
    if i == 0 {
        BOLD_FACTOR
    } else {
        1.0
    }
}

pub(crate) fn worst_token_cm(rows: &[Vec<String>]) -> f64 {
    rows.iter()
        .enumerate()
        .flat_map(|(i, r)| r.iter().map(move |c| (i, c)))
        .map(|(i, c)| cell_worst_cm(c) * row_weight(i))
        .reduce(f64::max)
        .unwrap_or(0.0)
}

/// Split marker: survives `inline()` (`esc_text` would destroy a
/// literal `\newline`, emphasis/math slicing could split a plain
/// space) and is replaced with the real break after rendering. A
/// leak would fail loudly in TeX rather than print silently.
const STACK_MARK: &str = "\x00STACK\x00";

/// Estimate/SE split (M7.6): a cell ending in a digit-bearing
/// parenthesized group (`0.080***(0.015)`) stacks like the PLOS
/// originals — estimate above, error below — halving the longest
/// token. Returns the stacked cell with `STACK_MARK` at the break
/// (`inline()` runs after; the mark becomes `\newline`). Only
/// the trailing group splits; stars stay with the estimate, empty
/// heads and digit-free notes (`value (high)`) stay single-line.
pub(crate) fn split_est_se(cell: &str) -> Option<String> {
    let core = cell.trim_end_matches('*');
    let stars = &cell[core.len()..];
    let open = core.rfind('(')?;
    let (head, paren) = (&core[..open], &core[open..]);
    if !paren.ends_with(')') || head.trim().is_empty() {
        return None;
    }
    if !paren.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    // The group must be *numeric*: `(SQL:2011, BCDM)` is prose in
    // parentheses, and stacking it would inject a line break into a
    // sentence (`Bitemporal foundations (SQL:2011, BCDM)`).
    let inner = paren.trim_start_matches('(').trim_end_matches(')');
    if !inner
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '%' | '*' | '+' | '-' | ' '))
    {
        return None;
    }
    Some(format!("{head}{stars}{STACK_MARK}{paren}"))
}

/// Stacked worst token: splittable cells measure per line (the
/// break halves them); other cells measure whole as before.
pub(crate) fn worst_stacked_cm(rows: &[Vec<String>]) -> f64 {
    rows.iter()
        .enumerate()
        .flat_map(|(i, r)| r.iter().map(move |c| (i, c)))
        .map(|(i, c)| {
            row_weight(i)
                * match split_est_se(c) {
                    Some(stacked) => stacked
                        .split(STACK_MARK)
                        .map(cell_worst_cm)
                        .reduce(f64::max)
                        .unwrap_or(0.0),
                    None => cell_worst_cm(c),
                }
        })
        .reduce(f64::max)
        .unwrap_or(0.0)
}

/// Estimated wrapped line count for one row at a given column width
/// (`avail_cm` usable, padding already removed) on `level`.
///
/// Prose wraps in X columns, so the width ladder's unbreakable-token
/// test says nothing about height: a 24-row prose table has no long
/// token at all and still outgrows the page. This is the missing
/// vertical measure: the same 0.16cm/char ruler, scaled per level,
/// plus one word space per gap.
/// It is an *average* row, so it can be a line short on text with one
/// long word (measured: a `Float too large for page` on a 90-row
/// split at the full page budget). The level choice keeps LaTeX's own
/// shrink as the backstop; the chunk splitter, where an under-estimate
/// overruns a float page, runs with `CHUNK_SAFETY`.
fn row_lines(cells: &[String], avail_cm: f64, level: TableLevel) -> f64 {
    let scale = level.scale();
    let avail = (avail_cm * (1.0 / scale)).max(0.3);
    let mut worst: f64 = 1.0;
    for c in cells {
        let mut w = 0.0;
        let mut toks = 0.0;
        for tok in c.split_whitespace() {
            if tok.is_empty() {
                continue;
            }
            if toks > 0.0 {
                w += HEIGHT_SPACE_CM; // inter-word space
            }
            // Stack cells break deliberately: count each shard.
            w += table_token_len(tok) * HEIGHT_TOKEN_CM;
            toks += 1.0;
        }
        let lines = (w / avail).ceil().max(1.0);
        if lines > worst {
            worst = lines;
        }
    }
    worst
}

/// The geometry and knobs one table is fitted against: the class's
/// column / text width / text height in cm, the column count (wider
/// spans step through it), and the `[tables]` policy. One struct so
/// the weaver and the auto-layout advisor cannot disagree about what
/// "the column" means.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TableFit {
    pub col_cm: f64,
    pub text_cm: f64,
    pub textheight_cm: f64,
    pub columns: u8,
    /// `\arraystretch` the emitter writes; the height model scales
    /// with it (a roomier table is a taller table).
    pub arraystretch: f64,
    /// A dedicated landscape page is allowed (`[tables] landscape`).
    pub landscape: bool,
    /// Step through multi-column spans before the full text width
    /// (`[tables] span_steps`); off jumps column -> text width.
    pub span_steps: bool,
}

impl Default for TableFit {
    fn default() -> Self {
        Self {
            col_cm: 8.9,
            text_cm: 17.8,
            textheight_cm: 23.0,
            columns: 2,
            arraystretch: ARRAY_STRETCH,
            landscape: true,
            span_steps: true,
        }
    }
}

impl TableFit {
    /// Gap between two text columns in cm (0 in a one-column class).
    fn columnsep_cm(&self) -> f64 {
        let n = self.columns.max(1) as f64;
        if n < 2.0 {
            return 0.0;
        }
        ((self.text_cm - n * self.col_cm) / (n - 1.0)).max(0.0)
    }

    /// Width in cm of a span across `k` text columns.
    pub(crate) fn span_cm(&self, k: u8) -> f64 {
        let n = self.columns.max(1);
        let k = k.max(1).min(n);
        if k >= n {
            self.text_cm.max(self.col_cm)
        } else {
            k as f64 * self.col_cm + (k - 1) as f64 * self.columnsep_cm()
        }
    }

    /// The LaTeX length of that same span, so the emitted table is
    /// exactly as wide as the text columns it covers: `\columnwidth`,
    /// `\dimexpr2\columnwidth+\columnsep\relax`, `\textwidth`.
    pub(crate) fn span_tex(&self, k: u8) -> String {
        let n = self.columns.max(1);
        let k = k.max(1).min(n);
        if k == 1 {
            "\\columnwidth".to_string()
        } else if k >= n {
            "\\textwidth".to_string()
        } else {
            let gap = if k > 2 {
                format!("+{}\\columnsep", k - 1)
            } else {
                "+\\columnsep".to_string()
            };
            format!("\\dimexpr{k}\\columnwidth{gap}\\relax")
        }
    }

    /// Spans the ladder steps through, narrowest first.
    fn span_steps(&self, min_cols: u8) -> Vec<u8> {
        let n = self.columns.max(1);
        let lo = min_cols.max(1).min(n);
        let mut v: Vec<u8> = (lo..=n).collect();
        if !self.span_steps && v.len() > 2 {
            // No intermediate span: the column, then the full width.
            v = vec![lo, n];
        }
        v
    }

    /// Usable width of a landscape page in cm: the rotated page's
    /// long measure, i.e. `\linewidth` inside the environment.
    fn landscape_width_cm(&self) -> f64 {
        self.textheight_cm.max(1.0)
    }

    /// Usable height of a landscape page in cm (the rotated text
    /// width).
    fn landscape_height_cm(&self) -> f64 {
        self.text_cm.max(1.0)
    }
}

/// One rung of the ladder: how many text columns the float spans,
/// whether it takes a dedicated landscape page, and which font level
/// it sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TableShape {
    pub span_cols: u8,
    pub landscape: bool,
    pub level: TableLevel,
}

impl TableShape {
    pub(crate) fn span_cm(&self, fit: &TableFit) -> f64 {
        if self.landscape {
            fit.landscape_width_cm()
        } else {
            fit.span_cm(self.span_cols)
        }
    }

    /// Height budget this rung may use: the in-flow budget for a
    /// pinnable single column (`[H]`), the full page for anything
    /// wider or on a landscape page of its own.
    fn budget_cm(&self, in_flow_cm: f64, page_cm: f64) -> f64 {
        if self.landscape || self.span_cols > 1 {
            page_cm
        } else {
            in_flow_cm
        }
    }
}

/// Estimated float height in cm for `rows` at `span_cm`/`ncols` on
/// `level`: wrapped lines at the level's pitch, times
/// `\arraystretch`, plus `\extrarowheight` per row and a fixed
/// overhead (rules, header spacing, caption). Under-estimating
/// strands a half-empty column, so the breathing room counts.
fn est_height_cm(
    rows: &[Vec<String>],
    span_cm: f64,
    ncols: usize,
    level: TableLevel,
    stretch: f64,
) -> f64 {
    let avail = span_cm / ncols.max(1) as f64 - 2.0 * level.pad_cm();
    let lines: f64 = rows.iter().map(|r| row_lines(r, avail, level)).sum();
    lines * level.pitch_cm() * stretch.max(1.0) + rows.len() as f64 * ROW_AIR_CM + 1.0
}

/// First level whose width AND height fit this span, if any.
fn fit_at(
    rows: &[Vec<String>],
    worst_cm: f64,
    span_cm: f64,
    ncols: usize,
    budget_cm: f64,
    stretch: f64,
) -> Option<TableLevel> {
    LEVELS.into_iter().find(|l| {
        width_fits(worst_cm, span_cm, ncols, *l)
            && est_height_cm(rows, span_cm, ncols, *l, stretch) <= budget_cm
    })
}

/// Smallest shape that holds `rows` whole, one step at a time:
/// upright spans narrow to wide, then the landscape page.
fn choose_shape(
    fit: &TableFit,
    ncols: usize,
    worst_cm: f64,
    rows: &[Vec<String>],
    in_flow_cm: f64,
    page_cm: f64,
    min_cols: u8,
) -> Option<TableShape> {
    for k in fit.span_steps(min_cols) {
        let shape = TableShape { span_cols: k, landscape: false, level: TableLevel::Fit };
        let budget = shape.budget_cm(in_flow_cm, page_cm);
        if let Some(level) = fit_at(rows, worst_cm, fit.span_cm(k), ncols, budget, fit.arraystretch) {
            return Some(TableShape { level, ..shape });
        }
    }
    if !fit.landscape {
        return None;
    }
    let level = fit_at(
        rows,
        worst_cm,
        fit.landscape_width_cm(),
        ncols,
        fit.landscape_height_cm(),
        fit.arraystretch,
    )?;
    Some(TableShape { span_cols: fit.columns.max(1), landscape: true, level })
}

/// Shape for a table that no page can hold whole: the widest upright
/// span whose cells clear at `\scriptsize`, else the landscape page,
/// else the full text width.
fn split_shape(fit: &TableFit, ncols: usize, worst_cm: f64) -> TableShape {
    for k in (1..=fit.columns.max(1)).rev() {
        if width_fits(worst_cm, fit.span_cm(k), ncols, TableLevel::Tiny) {
            return TableShape { span_cols: k, landscape: false, level: TableLevel::Tiny };
        }
    }
    if fit.landscape && width_fits(worst_cm, fit.landscape_width_cm(), ncols, TableLevel::Tiny) {
        return TableShape { span_cols: fit.columns.max(1), landscape: true, level: TableLevel::Tiny };
    }
    TableShape { span_cols: fit.columns.max(1), landscape: fit.landscape, level: TableLevel::Tiny }
}

/// Single decision point for the ladder, shared by the weaver and
/// the auto-layout notes (same inputs, same gate — suggestions and
/// output cannot disagree).
pub(crate) fn decide_table(
    fit: &TableFit,
    wide: bool,
    ncols: usize,
    data: Vec<Vec<String>>,
    compact: bool,
    in_flow_cm: f64,
    page_cm: f64,
    auto_adapt: bool,
) -> TablePlan {
    plan_table(fit, wide, ncols, data, compact, in_flow_cm, page_cm, auto_adapt)
}

/// A table's emitted shape: span, orientation, level, rows, and the
/// row counts of each float when the table had to be split.
pub(crate) struct TablePlan {
    pub shape: TableShape,
    pub data: Vec<Vec<String>>,
    /// The float cannot be pinned in flow (`[H]`/`[h]`): a wider
    /// span or a landscape page needs its own float placement.
    pub tall: bool,
    /// `None` = one float; `Some(counts)` = that many floats, header
    /// row repeated, captions marked `(continued)`.
    pub chunks: Option<Vec<usize>>,
    pub note: Option<String>,
}

impl TablePlan {
    /// Number of text columns the emitted float covers.
    pub fn span_cols(&self) -> u8 {
        self.shape.span_cols
    }

    pub fn level(&self) -> TableLevel {
        self.shape.level
    }
}

/// The whole ladder: width (widest unbreakable token vs the column
/// share) and height (wrapped lines vs the page budget) together, so
/// no rung can approve a table the next one breaks. Order — the
/// column at three sizes, wider spans at three sizes, a landscape
/// page at three sizes, and a split across page-sized floats only
/// when nothing holds it whole.
/// `in_flow_cm` is what a pinned single-column float may use
/// (`here_max_cm`); `page_cm` is a full page (a float may take one).
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_table(
    fit: &TableFit,
    wide: bool,
    ncols: usize,
    mut data: Vec<Vec<String>>,
    compact: bool,
    in_flow_cm: f64,
    page_cm: f64,
    auto_adapt: bool,
) -> TablePlan {
    let declared_cols = if wide { fit.columns.max(1) } else { 1 };
    let declared = TableShape {
        span_cols: declared_cols,
        landscape: false,
        level: TableLevel::Fit,
    };
    let simple = |data: Vec<Vec<String>>| TablePlan {
        shape: declared,
        data,
        tall: false,
        chunks: None,
        note: None,
    };
    let vertical = auto_adapt && page_cm > 0.0;
    // Width trigger: `compact_tables` stays the explicit knock, but
    // auto-adapt runs the same ladder when a cell token genuinely
    // overflows the declared span at every size (`\hbox too wide`,
    // print-on-print). A `Fit` verdict means no change, so fitted
    // documents keep their shape.
    let ladder = compact
        || (auto_adapt
            && portrait_level(fit.span_cm(declared_cols), ncols, worst_token_cm(&data)).is_none());
    if !ladder && !vertical {
        return simple(data);
    }
    let raw_worst = worst_token_cm(&data);
    let page = page_cm.max(1.0);
    let in_flow = in_flow_cm.max(1.0);
    let min_cols = if wide { 2.min(fit.columns.max(1)) } else { 1 };
    // Stacking attempt (M7.6): estimate/SE cells break over two
    // lines like the PLOS originals, halving the longest token. Only
    // when the table does not already set whole at full size in its
    // declared span — a fitting `135 (86)` must stay on one line.
    let fits_as_is = choose_shape(fit, ncols, raw_worst, &data, in_flow, page, min_cols)
        .map(|s| !s.landscape && s.span_cols == min_cols && s.level == TableLevel::Fit)
        .unwrap_or(false);
    if !fits_as_is {
        let stacked: Vec<Vec<String>> = data
            .iter()
            .map(|r| r.iter().map(|c| split_est_se(c).unwrap_or_else(|| c.clone())).collect())
            .collect();
        if stacked != data {
            data = stacked;
        }
    }
    let worst = worst_stacked_cm(&data);
    if let Some(shape) = choose_shape(fit, ncols, worst, &data, in_flow, page, min_cols) {
        let promoted = !wide && shape.span_cols > 1;
        let landscape = shape.landscape;
        let note = if landscape {
            Some(format!(
                "table needs {worst:.1}cm per column: no upright span holds it, set on a landscape page ({:.1}cm wide) at {}",
                fit.landscape_width_cm(),
                shape.level.size_tex()
            ))
        } else if promoted {
            Some(format!(
                "table cell wider than the {:.1}cm column at any size; spans {} of {} text columns ({:.1}cm) at {}",
                fit.col_cm,
                shape.span_cols,
                fit.columns.max(1),
                fit.span_cm(shape.span_cols),
                shape.level.size_tex()
            ))
        } else if shape.level != TableLevel::Fit {
            Some(format!(
                "table set {} ({} padding) to fit the {:.1}cm span",
                shape.level.size_tex(),
                shape.level.pad_tex(),
                fit.span_cm(shape.span_cols)
            ))
        } else if raw_worst > worst {
            Some(format!(
                "table stacked estimate/SE cells (worst {raw_worst:.1}cm -> {worst:.1}cm): fits upright at full size"
            ))
        } else {
            None
        };
        let tall = !wide && (shape.span_cols > 1 || landscape);
        return TablePlan { shape, data, tall, chunks: None, note };
    }
    // No page holds it whole: split across page-sized floats, header
    // repeated. Shape = the widest span the cells clear, so wide
    // tables split on landscape pages and narrow ones in place.
    let shape = split_shape(fit, ncols, worst);
    let span = shape.span_cm(fit);
    let budget = (shape.budget_cm(in_flow, page).min(page) * CHUNK_SAFETY).max(2.0);
    let avail = span / ncols.max(1) as f64 - 2.0 * shape.level.pad_cm();
    let mut chunks = Vec::new();
    let mut n_rows = 0usize;
    let mut cur_lines = 0.0;
    for row in data.iter().skip(1) {
        let l = row_lines(row, avail, shape.level);
        let air = (n_rows + 1) as f64 * ROW_AIR_CM;
        if n_rows > 0 && (cur_lines + l) * shape.level.pitch_cm() * fit.arraystretch + air + 1.0 > budget {
            chunks.push(n_rows);
            n_rows = 0;
            cur_lines = 0.0;
        }
        n_rows += 1;
        cur_lines += l;
    }
    if n_rows > 0 {
        chunks.push(n_rows);
    }
    let n = chunks.len().max(1);
    let est = est_height_cm(&data, span, ncols, shape.level, fit.arraystretch);
    let level_tex = shape.level.size_tex();
    // The note names the shape that is emitted, never a rung the
    // ladder did not take (I-05): a landscape page here is a
    // landscape page in the TeX, and "landscape pages are off" only
    // when `[tables] landscape = false` left it out.
    let note = if n > 1 {
        format!(
            "table estimated {est:.1}cm tall at {span:.1}cm width: exceeds the {budget:.1}cm-safe page budget even at {level_tex}, split across {n} floats with repeated header"
        )
    } else if shape.landscape {
        // Width fits the rotated page, height does not: the float
        // still takes that page, at the densest level.
        format!(
            "table needs {worst:.1}cm per column: no upright span holds it and it is taller than a landscape page takes whole, set on a landscape page ({:.1}cm wide) at {level_tex}",
            fit.landscape_width_cm()
        )
    } else if !fit.landscape {
        format!(
            "table needs {worst:.1}cm per column at {:.1}cm of span: no upright span holds it and landscape pages are off ([tables] landscape = false), emitted at {level_tex}",
            shape.span_cm(fit)
        )
    } else {
        format!(
            "table needs {worst:.1}cm per column at {:.1}cm of span: no page holds it at any size, emitted over-wide at {level_tex}",
            shape.span_cm(fit)
        )
    };
    TablePlan {
        shape,
        data,
        tall: true,
        chunks: if n > 1 { Some(chunks) } else { None },
        note: Some(note),
    }
}

/// Full `table` float. First row is bolded; `spec` overrides the
/// default all-`X` column string (e.g. the appendix `Xcl`).
/// `line` is the 1-based original line of the first row; rows are
/// consecutive original lines, so cell errors resolve per row.
///
/// Emitted shape: a `table`/`table*` float whose `tabularx` is
/// exactly as wide as the text columns the fit chose, wrapped in a
/// `minipage` of that same width so the caption wraps to the table
/// instead of setting it. A table no upright span can hold goes on a
/// dedicated landscape page (pdflscape: the page reads correctly in
/// a viewer) instead of a rotated float; only a table no page can
/// hold is split, header repeated.
pub fn table_block(
    rows: &[String],
    cap: &str,
    keys: Option<&HashSet<String>>,
    spec: Option<&str>,
    span: Span,
    pos: Pos,
    caption_top: bool,
    width: Option<&str>,
    fit: TableFit,
    compact: bool,
    here_max_cm: f64,
    auto_adapt: bool,
    notes: &mut Vec<String>,
    line: usize,
) -> Result<(String, FloatNeeds), crate::error::Error> {
    use crate::error::Error;
    let mut needs = FloatNeeds::none();
    let wide = matches!(span, Span::Wide);
    if wide && matches!(pos, Pos::Here | Pos::Force) {
        return Err(Error::new(
            "table*: pos here/force is illegal on full-width floats (use span=column)",
            line,
            rows.first().cloned().unwrap_or_default(),
        ));
    }
    let n = rows.iter().map(|r| split_row(r).len()).max().unwrap_or(0);
    // Row order survives (headers stay first): parallel line numbers
    // for per-row error carets.
    let raws: Vec<(usize, Vec<String>)> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !is_sep(r))
        .map(|(i, r)| (line + i, split_row(r)))
        .collect();
    let data: Vec<Vec<String>> = raws.iter().map(|(_, c)| c.clone()).collect();
    // Single decision point (shared with the advisor, same inputs):
    // the column, then wider spans, then a landscape page, then a
    // split. A pinned table (`[H]`/`[!H]`) only has the in-flow
    // budget; a floating one may take the whole page.
    let page_budget = (fit.textheight_cm - 1.0).max(1.0);
    let in_flow = if matches!(pos, Pos::Here | Pos::Force) {
        here_max_cm.max(1.0)
    } else {
        page_budget
    };
    let plan = plan_table(&fit, wide, n, data, compact, in_flow, page_budget, auto_adapt);
    let shape = plan.shape;
    let level = shape.level;
    let out = &plan.data;
    if let Some(note) = &plan.note {
        notes.push(format!("table (line {line}): {note}"));
    }
    // The column spec: an explicit `table_specs` entry wins; otherwise
    // the cells decide (I-07). A spec with no `X` cannot fill the span
    // the fit chose, and tabularx will set its natural width instead —
    // say so rather than leave a silently under-filled float.
    let column_spec: Option<String> = match spec {
        Some(s) => {
            if !s.contains('X') && !s.contains('x') {
                let span_desc = if shape.landscape {
                    "landscape page".to_string()
                } else {
                    fit.span_tex(shape.span_cols)
                };
                notes.push(format!(
                    "table (line {line}): explicit table_specs '{s}' has no X column: the table sets to its natural width, not the {span_desc} span"
                ));
            }
            Some(s.to_string())
        }
        None if uses_content_spec(spec) => {
            Some(content_spec(out, n, shape.span_cm(&fit), level))
        }
        None => None,
    };
    // A pin holds a single-column portrait float only: a promoted
    // span, a landscape page or a height promotion degrades to a
    // float (same fail-soft as `here` -> `ht`).
    let pos = if plan.tall && matches!(pos, Pos::Here | Pos::Force) {
        Pos::Top
    } else {
        pos
    };
    // Last-resort squeeze: when no span or page clears the widest
    // cell even at `\scriptsize` (the split/over-wide fallback), the
    // breathing-room padding would only push the overflow further
    // into the neighbouring column. Drop to a hairline instead.
    // Only the ladder reaches `Tiny`; an untouched (`Fit`) table keeps
    // its padding whatever the ruler says.
    let pad = if level != TableLevel::Tiny || width_fits(worst_stacked_cm(out), shape.span_cm(&fit), n, level) {
        level.pad_tex()
    } else {
        SQUEEZE_PAD_TEX
    };
    let landscape = shape.landscape;
    if landscape {
        needs.landscape = true;
    }
    let multi = shape.span_cols > 1 || landscape;
    if multi && fit.columns > 1 && matches!(pos, Pos::Bottom | Pos::Both) && !landscape {
        needs.dblfloat = true;
    }
    if matches!(pos, Pos::Force) && !multi {
        needs.float_h = true;
    }
    if matches!(pos, Pos::Barrier) {
        needs.barrier = true;
    }
    // A `table*` needs a two-column class; everywhere else the plain
    // float is the right box (and inside `landscape` the plain float
    // already spans the rotated page).
    let env = if multi && fit.columns > 1 { "table*" } else { "table" };
    let placement = if landscape {
        "[p]".to_string()
    } else {
        pos.latex_spec().to_string()
    };
    // The width the table is set to: the span the fit chose (inside
    // `landscape` that is the rotated page's long measure, i.e.
    // `\linewidth`). `width=` scales it (a fraction) or replaces it.
    let span_w = if landscape {
        "\\linewidth".to_string()
    } else {
        fit.span_tex(shape.span_cols)
    };
    let w = match width {
        None => span_w,
        Some(f) if f.parse::<f64>().map(|v| v > 0.0 && v <= 2.0).unwrap_or(false) => {
            if span_w.starts_with("\\dimexpr") {
                format!("\\dimexpr{f}*({span_w})\\relax")
            } else {
                format!("{f}{span_w}")
            }
        }
        Some(abs) => abs.to_string(),
    };
    let caption = |suffix: &str| format!("\\caption{{{cap}{suffix}}}");
    // Chunk plan: one float normally, N with the header repeated when
    // the table could not be made to fit a page at any size.
    let counts: Vec<usize> = plan.chunks.clone().unwrap_or_else(|| vec![raws.len()]);
    let mut blocks: Vec<String> = Vec::new();
    let mut cursor = 1usize; // row 0 is the header in split mode
    for (ci, count) in counts.iter().enumerate() {
        let idxs: Vec<usize> = if counts.len() == 1 {
            (0..raws.len()).collect()
        } else {
            let mut v = vec![0usize];
            v.extend(cursor..(cursor + count).min(raws.len()));
            cursor += count;
            v
        };
        let mut lines: Vec<String> = Vec::new();
        if matches!(pos, Pos::Barrier) {
            lines.push("\\FloatBarrier".to_string());
        }
        if landscape {
            lines.push("\\begin{landscape}".to_string());
            // Inside `landscape` the page's long measure is
            // `\linewidth` and `\textwidth` still holds the portrait
            // width, which is what a `table*` would size its body to.
            // Widen it for the group so the star float spans the
            // rotated page (lscape restores it at `\endlandscape`).
            lines.push("\\setlength{\\textwidth}{\\linewidth}".to_string());
        }
        lines.push(format!("\\begin{{{env}}}{placement}"));
        // A continuation keeps the table number (`\addtocounter`
        // -1) and says so in the caption.
        if ci > 0 {
            lines.push("\\addtocounter{table}{-1}".to_string());
        }
        // The minipage is the table's own width: the caption wraps to
        // it and can never set the table's width. `\centering` (outer)
        // centers the box when `width=` makes it narrower than the
        // float.
        lines.push("\\centering".to_string());
        lines.push(format!("\\begin{{minipage}}{{{w}}}"));
        // Caption spacing is ours, not the class's (see
        // `CAPTION_GAP_TEX`): both skips are zeroed inside the box —
        // a local `\setlength`, so the figure captions elsewhere are
        // untouched — and the gap goes on the side that faces the
        // table.
        lines.push("\\setlength{\\abovecaptionskip}{0pt}".to_string());
        lines.push("\\setlength{\\belowcaptionskip}{0pt}".to_string());
        let cont = if ci > 0 { " (continued)" } else { "" };
        if caption_top {
            lines.push(caption(cont));
            lines.push(CAPTION_GAP_TEX.to_string());
        }
        // One size step per level plus a small, fixed amount of
        // breathing room — `\arraystretch` opens the rows,
        // `\extrarowheight` lifts the glyphs off the `\hline` rules,
        // `\tabcolsep` keeps a touch of air between columns. Grouped
        // so a bottom caption keeps its own size.
        lines.push("{".to_string());
        lines.push(level.size_tex().to_string());
        lines.push(format!("\\renewcommand{{\\arraystretch}}{{{:.2}}}", fit.arraystretch.max(1.0)));
        lines.push(format!("\\setlength{{\\extrarowheight}}{{{ROW_AIR_TEX}}}"));
        lines.push(format!("\\setlength{{\\tabcolsep}}{{{pad}}}"));
        lines.push(format!(
            "\\begin{{tabularx}}{{{w}}}{{{}}}",
            column_spec.as_deref().unwrap_or(&"X".repeat(n))
        ));
        lines.push("\\hline".to_string());
        let mut first = true;
        for ri in &idxs {
            let (ln, _) = &raws[*ri];
            let mut cells = out[*ri].clone();
            cells.resize(n, String::new());
            let mut rendered = Vec::new();
            for c in &cells {
                // Stack cells carry the split mark through `inline()`
                // (a literal `\\newline` would not survive escaping)
                // and it becomes the real break afterwards.
                let mut cell = inline(c, keys, *ln)?;
                cell = cell.replace(STACK_MARK, "\\newline ");
                if first {
                    cell = format!("\\textbf{{{cell}}}");
                }
                rendered.push(cell);
            }
            lines.push(rendered.join(" & ") + " \\\\");
            if first {
                lines.push("\\hline".to_string());
                first = false;
            }
        }
        lines.push("\\hline".to_string());
        lines.push("\\end{tabularx}".to_string());
        lines.push("}".to_string());
        if !caption_top {
            lines.push(CAPTION_GAP_TEX.to_string());
            lines.push(caption(cont));
        }
        lines.push("\\end{minipage}".to_string());
        lines.push(format!("\\end{{{env}}}"));
        if landscape {
            lines.push("\\end{landscape}".to_string());
        }
        blocks.push(lines.join("\n"));
    }
    Ok((blocks.join("\n\n"), needs))
}

/// Every `@type{key,` entry key in a .bib source.
pub fn bib_keys_of(bib_src: &str) -> HashSet<String> {
    key_re().captures_iter(bib_src).map(|c| c[1].to_string()).collect()
}

/// Escape `_#%&` when not backslash-escaped (regex has no look-behind,
/// so this is a char scan).
fn escape_field_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_backslash = false;
    for c in s.chars() {
        if (c == '_' || c == '#' || c == '%' || c == '&') && !prev_backslash {
            out.push('\\');
        }
        prev_backslash = c == '\\' && !prev_backslash;
        out.push(c);
    }
    out
}

/// BibTeX-safe derivative: brace bare authors, escape specials outside
/// author/url/doi fields. Pure function over source text.
pub fn bib_safe(bib_src: &str) -> String {
    let author_re = Regex::new(r"^(\s*author\s*=\s*\{)(.*)(\},\s*)$").unwrap();
    let mut out = Vec::new();
    for raw in bib_src.lines() {
        let mut line = raw.to_string();
        if let Some(cap) = author_re.captures(raw) {
            if !cap[2].starts_with('{') {
                line = format!("{}{{{}}}{}", &cap[1], &cap[2], &cap[3]);
            }
        }
        if let Some(f) = field_re().captures(raw) {
            match f[1].to_lowercase().as_str() {
                "author" | "url" | "doi" => {}
                _ => line = escape_field_text(&line),
            }
        }
        out.push(line);
    }
    let mut s = out.join("\n");
    s.push('\n');
    return s;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block with the default 2-column geometry (8.9 / 17.8 / 23cm)
    /// and the `here_max_cm` the weaver passes (7.0).
    fn block(
        rows: &[String],
        cap: &str,
        span: Span,
        pos: Pos,
        width: Option<&str>,
        compact: bool,
        auto_adapt: bool,
    ) -> (String, FloatNeeds, Vec<String>) {
        block_fit(
            rows,
            cap,
            span,
            pos,
            width,
            TableFit::default(),
            compact,
            auto_adapt,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn block_fit(
        rows: &[String],
        cap: &str,
        span: Span,
        pos: Pos,
        width: Option<&str>,
        fit: TableFit,
        compact: bool,
        auto_adapt: bool,
    ) -> (String, FloatNeeds, Vec<String>) {
        let mut notes = Vec::new();
        let (got, needs) = table_block(
            rows,
            cap,
            None,
            None,
            span,
            pos,
            true,
            width,
            fit,
            compact,
            7.0,
            auto_adapt,
            &mut notes,
            4,
        )
        .unwrap();
        (got, needs, notes)
    }

    fn tall_rows(n: usize, text: &str) -> Vec<String> {
        let mut rows = vec!["| # | Claim | Verdict | Evidence |".to_string()];
        rows.push("|---|---|---|---|".to_string());
        for i in 0..n {
            rows.push(format!("| V{i} | {text} | Confirmed | D16 chunk {i} |"));
        }
        rows
    }

    /// One pipe row from cells (the separator cells count as cells).
    fn pipe_row(cells: &[String]) -> String {
        format!("| {} |", cells.join(" | "))
    }

    /// The `|---|...|` separator row for `n` columns.
    fn sep_row(n: usize) -> String {
        format!("|{}|", vec!["---"; n].join("|"))
    }

    /// `ncols` columns, every data cell `token`, `n` data rows.
    fn number_rows(ncols: usize, token: &str, n: usize) -> Vec<String> {
        let mut head = vec!["L".to_string()];
        head.extend((1..ncols).map(|i| format!("({i})")));
        let mut data = vec!["v".to_string()];
        data.extend((1..ncols).map(|_| token.to_string()));
        let mut rows = vec![pipe_row(&head), sep_row(ncols)];
        rows.extend((0..n).map(|_| pipe_row(&data)));
        rows
    }

    #[test]
    fn sep_detection() {
        assert!(is_sep("| --- | :---: | --: |"));
        assert!(!is_sep("| a | b |"));
    }

    #[test]
    fn block_shape() {
        let rows = ["| A | B |".to_string(), "|--|--|".to_string(), "| `x_y` | 3 |".to_string()];
        let (got, needs, _) = block(&rows, "Cap.", Span::Column, Pos::Top, None, false, false);
        assert!(got.contains("\\begin{table}[t]"));
        // I-07: ragged X columns derived from the cells; both columns
        // are short, so both keep an X and the span still fills.
        assert!(got.contains("\\begin{tabularx}{\\columnwidth}{>{\\raggedright\\arraybackslash"), "{got}");
        assert_eq!(got.matches("}X").count(), 2, "{got}");
        assert!(got.contains("\\textbf{A} & \\textbf{B} \\\\"));
        assert!(got.contains("\\texttt{x\\_y} & 3 \\\\"));
        assert_eq!(needs, FloatNeeds::none());
    }

    #[test]
    fn wide_barrier_table() {
        let rows = ["| A |".to_string()];
        let (got, needs, _) = block(&rows, "C.", Span::Wide, Pos::Barrier, Some("0.8"), false, false);
        assert!(got.contains("\\FloatBarrier\n\\begin{table*}[t]"));
        assert!(got.contains("\\begin{tabularx}{0.8\\textwidth}{>{\\raggedright\\arraybackslash}X}"));
        assert!(needs.barrier);
    }

    #[test]
    fn wide_force_table_is_an_error() {
        let rows = ["| A |".to_string()];
        assert!(table_block(
            &rows,
            "C.",
            None,
            None,
            Span::Wide,
            Pos::Force,
            true,
            None,
            TableFit::default(),
            false,
            7.0,
            false,
            &mut Vec::new(),
            4
        )
        .is_err());
    }

    #[test]
    fn appendix_spec() {
        let rows = ["| A | B | C |".to_string(), "| 1 | 2 | 3 |".to_string()];
        let mut notes = Vec::new();
        let (got, _) = table_block(
            &rows,
            "C.",
            None,
            Some("Xcl"),
            Span::Column,
            Pos::Top,
            true,
            None,
            TableFit::default(),
            false,
            7.0,
            false,
            &mut notes,
            4,
        )
        .unwrap();
        assert!(got.contains("{Xcl}"));
    }

    #[test]
    fn ladder_thresholds() {
        // 7 cols in 17.8cm: share 2.54, usable 2.04 at 7pt padding.
        assert_eq!(portrait_level(17.8, 7, 2.0), Some(TableLevel::Fit));
        // Long prose token still fits after one shrink step
        // (2.42*0.89*1.03 = 2.22 <= 2.54-0.30).
        assert_eq!(portrait_level(17.8, 7, 2.42), Some(TableLevel::Compact));
        // 13 cols in 17.8cm: share 1.37. A 1.0cm token clears
        // footnotesize (1.0*0.89*1.03 = 0.92 <= 1.37-0.30) but not
        // `\small`; 1.2cm needs the scriptsize step (1.2*0.78*1.03 =
        // 0.96 <= 1.37-0.24).
        assert_eq!(portrait_level(17.8, 13, 1.0), Some(TableLevel::Compact));
        assert_eq!(portrait_level(17.8, 13, 1.2), Some(TableLevel::Tiny));
        // A 2.6cm token cannot live in a 1.37cm share at any size:
        // the ladder hands it to the span/landscape rungs.
        assert_eq!(portrait_level(17.8, 13, 2.6), None);
    }

    #[test]
    fn est_se_split_rules() {
        // Stars stay with the estimate, break before the paren group.
        let s = split_est_se("0.080***(0.015)").unwrap();
        assert!(s.starts_with("0.080***"), "stars ride up: {s}");
        assert!(s.contains(STACK_MARK), "mark: {s}");
        assert!(s.ends_with("(0.015)"), "paren intact: {s}");
        // No parens, empty head, digit-free note: no split.
        assert!(split_est_se("Yes").is_none());
        assert!(split_est_se("(0.015)").is_none());
        assert!(split_est_se("value (high)").is_none());
        // Digit-free even with stars: still no split.
        assert!(split_est_se("est (se)**").is_none());
    }

    #[test]
    fn worst_token_ignores_wrappable_prose() {
        let rows = vec![vec!["government expenditure".to_string()], vec!["-0.234**(0.096)".to_string()]];
        // token binds: 6 digits at a full em, 9 punctuation glyphs at
        // 0.7 -> 12.9 eff chars, 12.9*0.16 = 2.064. (IEEEtran sets
        // `\hyphenpenalty=750`, so `government` (10) binds whole at
        // 1.6 — no hyphenation discount; the number row binds
        // harder.)
        assert!((worst_token_cm(&rows) - 2.064).abs() < 1e-9, "got {}", worst_token_cm(&rows));
        // Long single words bind: `globalization` (13) overflows a
        // 13-col share whole — measured, not discounted.
        let rows = vec![vec!["x".to_string()], vec!["globalization".to_string()]];
        assert!((worst_token_cm(&rows) - 13.0 * 0.16).abs() < 1e-9, "got {}", worst_token_cm(&rows));
        // Math measures from its rendered glyphs, not its source:
        // `$\rho$` is one glyph either way (0.1817cm at 10pt design
        // size, 9/10 of it at a table's `\small`).
        let rows = vec![vec![String::new()], vec!["$\\rho$".to_string()]];
        assert!((worst_token_cm(&rows) - 0.1817 * MATH_SCALE).abs() < 1e-9, "got {}", worst_token_cm(&rows));
    }

    /// A cell's prose ruler is unchanged by the math work of I-04: a
    /// table without `$` measures exactly as it did before, which is
    /// what keeps fitting tables byte-identical.
    #[test]
    fn math_measure_leaves_prose_cells_alone() {
        for cell in ["government expenditure", "-0.234**(0.096)", "island-framing", "n/a"] {
            let want = cell
                .split_whitespace()
                .map(longest_segment)
                .reduce(f64::max)
                .unwrap_or(0.0)
                * TABLE_TOKEN_CM;
            assert!((cell_worst_cm(cell) - want).abs() < 1e-12, "{cell}: {}", cell_worst_cm(cell));
        }
    }

    /// I-04: a math cell binds at its widest *atom*, not at its source
    /// character count. The audit's 6.9cm token is three ~1cm atoms.
    #[test]
    fn math_cell_binds_at_its_widest_atom() {
        let cell = "$v_{\\text{max}} = 4.1\\,\\mu\\text{mol}\\,\\text{min}^{-1}\\text{mg}^{-1}$";
        let cm = cell_worst_cm(cell);
        // The unbreakable run is what prints after the `=`: math glue
        // is not a breakpoint, so `4.1\,\mu\text{mol}\,\text{min}^{-1}
        // \text{mg}^{-1}` is one unit — 3.10cm here (TeX printed it
        // 10.8pt over a 2.55cm column at `\small`, i.e. ~2.9cm), never
        // the 6.9cm the source characters measure.
        assert!((cm - 3.101).abs() < 0.02, "math cell measured {cm:.3}cm");
        // TeX breaks after a relation, so the left-hand side is its own
        // atom and the glue-separated run is the next one.
        let atoms = math_atoms("v_{\\text{max}} = 4.1\\,\\mu\\text{mol}");
        assert_eq!(atoms, vec!["v_{\\text{max}} =", "4.1\\,\\mu\\text{mol}"], "{atoms:?}");
        // No top-level break inside a script, a fraction or a
        // `\left..\right` group: those set as boxes.
        assert_eq!(math_atoms("\\frac{a}{b}"), vec!["\\frac{a}{b}"]);
        assert_eq!(math_atoms("\\left( a = b \\right)"), vec!["\\left( a = b \\right)"]);
        assert_eq!(math_atoms("v_{\\text{max}}"), vec!["v_{\\text{max}}"]);
        // A `\$` is a literal dollar, not a math delimiter: the cell
        // keeps the prose ruler (`unit` binds at 4 chars).
        assert!((cell_worst_cm("\\$5 per unit") - 4.0 * TABLE_TOKEN_CM).abs() < 1e-12);
    }

    /// The fixture's math table holds a one-column document's text
    /// width at full size: no landscape page, no shrink (I-04).
    /// In a one-column class the declared column span is the text
    /// width, which is the page the table is emitted into.
    #[test]
    fn math_table_stays_upright_at_full_size() {
        let rows = [
            "| Method | Max. rate | Affinity | Limitation |".to_string(),
            "|---|---|---|---|".to_string(),
            "| Coupled | $v_{\\text{max}} = 4.1\\,\\mu\\text{mol}\\,\\text{min}^{-1}\\text{mg}^{-1}$ | $K_{\\text{M}} = 0.95\\,\\text{mmol}\\,\\text{L}^{-1}$ | Indirect readout, coupling enzyme must be in excess |".to_string(),
            "| Radiolabel | $v_{\\text{max}} = 0.8\\,\\mu\\text{mol}\\,\\text{min}^{-1}\\text{mg}^{-1}$ | $K_{\\text{M}} = 0.3\\,\\text{mmol}\\,\\text{L}^{-1}$ | Requires licensed isotope handling |".to_string(),
        ];
        // A one-column document's declared column span is its text
        // width (17.8cm in the default policy), which is the page the
        // table is emitted into — four columns of 4.45cm share hold
        // the 3.1cm math run at `\small`.
        let fit = TableFit { columns: 1, ..TableFit::default() };
        let (got, needs, notes) = block_fit(&rows, "C.", Span::Column, Pos::Top, None, fit, false, true);
        assert!(!got.contains("landscape"), "stays upright: {got}");
        assert!(!needs.landscape);
        assert!(got.contains("\\small"), "full size: {got}");
        assert!(!got.contains("continued"), "one float: {got}");
        assert!(notes.is_empty(), "no adaptation to report: {notes:?}");
    }

    #[test]
    fn header_row_measures_bold() {
        // The header is set `\textbf`: the same word binds wider there.
        let head = vec![vec!["Thicknesses".to_string()]];
        let body = vec![vec!["x".to_string()], vec!["Thicknesses".to_string()]];
        assert!((worst_token_cm(&head) - worst_token_cm(&body) * BOLD_FACTOR).abs() < 1e-9);
        assert!((worst_stacked_cm(&head) - worst_stacked_cm(&body) * BOLD_FACTOR).abs() < 1e-9);
    }

    #[test]
    fn fitting_table_does_not_stack() {
        // `135 (86)` in a wide 4-column table sets whole at full
        // size: stacking it over two lines would only cost height.
        let fit = TableFit { columns: 2, ..TableFit::default() };
        let data = vec![
            vec!["".into(), "A".into(), "B".into(), "p".into()],
            vec!["Female (N, %)".into(), "135 (86)".into(), "103 (71)".into(), ".001".into()],
        ];
        let plan = plan_table(&fit, true, 4, data, false, 20.0, 20.0, true);
        assert!(plan.data.iter().flatten().all(|c| !c.contains(STACK_MARK)), "{:?}", plan.data);
    }

    // ── padding: small, fixed breathing room ──────────────────────
    #[test]
    fn small_padding_values_are_emitted() {
        // A table that fits at full size still breathes: without
        // these three the rows are cramped against the rules and the
        // columns touch (LaTeX's `\arraystretch` default is 1.0).
        let rows = ["| A | B |".to_string(), "|--|--|".to_string(), "| 1 | 2 |".to_string()];
        let (got, _, _) = block(&rows, "Cap.", Span::Column, Pos::Top, None, false, false);
        assert!(
            got.contains("\\renewcommand{\\arraystretch}{1.12}"),
            "row air: {got}"
        );
        assert!(got.contains("\\setlength{\\extrarowheight}{1pt}"), "rule air: {got}");
        // One notch above the class default (6pt) at the top level,
        // and each denser level keeps a step of padding of its own.
        assert!(got.contains("\\setlength{\\tabcolsep}{7pt}"), "column air: {got}");
        // Each level keeps its own step: footnotesize 4pt, scriptsize
        // 3pt (one notch above the old 3pt/2pt, never cramped).
        let (tight, _, _) = block(
            &number_rows(7, "-0.123456789012", 1),
            "C.",
            Span::Wide,
            Pos::Top,
            None,
            true,
            false,
        );
        assert!(tight.contains("\\footnotesize"), "compact step: {tight}");
        assert!(tight.contains("\\setlength{\\tabcolsep}{4pt}"), "compact padding: {tight}");
        let (dense, _, _) = block(&number_rows(13, "-0.12345", 1), "C.", Span::Wide, Pos::Top, None, true, false);
        assert!(dense.contains("\\scriptsize"), "tiny step: {dense}");
        assert!(dense.contains("\\setlength{\\tabcolsep}{3pt}"), "dense padding: {dense}");
        // The padding is set before the environment opens (tabularx
        // reads `\tabcolsep` when it starts).
        let i = got.find("\\tabcolsep").unwrap();
        let j = got.find("\\begin{tabularx}").unwrap();
        assert!(i < j, "padding before the table: {got}");
    }

    #[test]
    fn compact_table_shrinks_font_and_padding() {
        // 7 cols of 14-char numeric tokens (2.30cm): too wide for
        // `\small` (2.30 > 2.54-0.50) but upright at footnotesize
        // (2.30*0.89*1.03 = 2.11 <= 2.54-0.30). No parens, so no
        // stacking — pure compaction.
        let rows7 = number_rows(7, "-0.123456789012", 1);
        let (got, needs, _) = block(&rows7, "C.", Span::Wide, Pos::Top, None, true, false);
        assert!(got.contains("\\begin{table*}[t]"), "stays upright: {got}");
        assert!(got.contains("\\footnotesize"), "compacts");
        assert!(got.contains("\\setlength{\\tabcolsep}{4pt}"), "4pt padding: {got}");
        assert!(!got.contains(STACK_MARK), "no split without parens");
        assert!(!got.contains("sideways") && !got.contains("landscape"), "never turns");
        assert_eq!(needs, FloatNeeds::none());
    }

    #[test]
    fn stacked_cells_fit_upright_at_full_size() {
        // The PLOS-original trick: `0.080***(0.015)` (15 raw chars,
        // 2.4cm) stacks estimate over error, longest line 9 chars
        // (1.44cm) — fits a 7-col share at full size.
        let rows = vec![
            "| L | -0.123456(0.1234) | -0.123456(0.1234) | -0.123456(0.1234) | -0.123456(0.1234) | -0.123456(0.1234) | -0.123456(0.1234) |".to_string(),
        ];
        let (got, _, _) = block(&rows, "C.", Span::Wide, Pos::Top, None, true, false);
        assert!(got.contains("\\begin{table*}[t]"), "stays upright");
        assert!(got.contains("\\small"), "full size kept");
        assert!(got.contains("\\newline "), "break emitted");
    }

    #[test]
    fn tiny_sets_scriptsize_upright() {
        // 13 cols of 1.18cm numeric tokens: only the scriptsize step
        // fits the share, and it still stays upright (no landscape
        // turn, no rotation).
        let rows = number_rows(13, "-0.12345", 1);
        let (got, needs, _) = block(&rows, "C.", Span::Wide, Pos::Top, None, true, false);
        assert!(got.contains("\\begin{table*}[t]"), "stays upright: {got}");
        assert!(got.contains("\\scriptsize"), "two steps down");
        assert!(got.contains("\\setlength{\\tabcolsep}{3pt}"), "3pt padding");
        assert!(!got.contains("sideways") && !got.contains("landscape"), "never turns: {got}");
        assert_eq!(needs, FloatNeeds::none());
    }

    // ── the ladder order: upright, then landscape, then split ────
    #[test]
    fn wide_table_that_fits_landscape_gets_a_landscape_page_not_a_rotated_float() {
        // 13 unbreakable columns need ~0.8cm per column at
        // scriptsize: no upright span (17.8cm / 13 = 1.37cm share)
        // holds them, but the landscape page (23cm) does — at a
        // readable size. The page must be a real `landscape`
        // environment (pdflscape), never a rotated `sidewaystable`.
        let (got, needs, notes) = block(&number_rows(13, "-0.12345678", 1), "W.", Span::Wide, Pos::Top, None, true, false);
        assert!(got.contains("\\begin{landscape}"), "landscape page: {got}");
        assert!(got.contains("\\end{landscape}"), "closed: {got}");
        assert!(got.contains("\\begin{table*}[p]"), "own page: {got}");
        assert!(!got.contains("sideways"), "not a rotated float: {got}");
        assert!(got.contains("\\begin{tabularx}{\\linewidth}"), "rotated page width: {got}");
        assert!(needs.landscape, "pdflscape needed");
        assert!(!needs.rotating, "rotating not needed");
        assert!(
            notes.iter().any(|n| n.contains("landscape page")),
            "reported: {notes:?}"
        );
        // The landscape page is the only rung that holds these cells
        // at all (the upright shares cannot, at any size); it sets
        // them at scriptsize and never rotates.
        assert!(got.contains("\\scriptsize"), "dense but upright: {got}");
        assert!(!got.contains("sideways"), "no rotation: {got}");
    }

    #[test]
    fn upright_at_a_smaller_span_beats_a_landscape_page() {
        // Same 13 columns, but a 3-column class: two text columns
        // (11.85cm of a 17.8cm text width) already hold the cells at
        // a smaller size, so the table spans two columns and stays
        // upright — landscape is never reached.
        let fit = TableFit { columns: 3, col_cm: 5.8, text_cm: 17.8, ..TableFit::default() };
        let (got, needs, notes) = block_fit(&number_rows(4, "-0.123456789012345", 1), "W.", Span::Column, Pos::Top, None, fit, true, false);
        assert!(got.contains("\\begin{table*}"), "spans columns: {got}");
        assert!(!got.contains("landscape"), "stays upright: {got}");
        assert!(got.contains("\\begin{tabularx}{\\dimexpr2\\columnwidth+\\columnsep\\relax}"), "two of three columns: {got}");
        assert!(!needs.landscape);
        assert!(
            notes.iter().any(|n| n.contains("2 of 3 text columns")),
            "reported: {notes:?}"
        );
    }

    #[test]
    fn narrow_table_stays_in_one_column() {
        // Two short columns in a 2-col template: the content need is
        // smaller than `\columnwidth`, so the float must not widen.
        let rows = ["| A | B |".to_string(), "|--|--|".to_string(), "| 1 | 2 |".to_string()];
        let (got, needs, _) = block(&rows, "Cap.", Span::Column, Pos::Force, None, false, true);
        assert!(got.contains("\\begin{table}[H]"), "column float: {got}");
        assert!(
            got.contains(
                "\\begin{tabularx}{\\columnwidth}{>{\\raggedright\\arraybackslash}X>{\\raggedright\\arraybackslash}X}"
            ),
            "within the column: {got}"
        );
        assert!(!got.contains("table*"), "no wider than needed: {got}");
        assert!(needs.float_h);
    }

    #[test]
    fn three_column_class_spends_two_columns_when_two_suffice() {
        // 3-col class (5.8cm columns), 3 numeric columns whose cells
        // fit one column at footnotesize but not at `\small`: the
        // narrowest span that holds them wins, and the emitted width
        // is that span — never the full 17.8cm.
        let fit = TableFit { columns: 3, col_cm: 5.8, text_cm: 17.8, ..TableFit::default() };
        let rows = number_rows(3, "-0.123456789012345", 1);
        let (got, _, notes) = block_fit(&rows, "C.", Span::Column, Pos::Top, None, fit, true, true);
        assert!(
            got.contains("\\begin{tabularx}{\\dimexpr2\\columnwidth+\\columnsep\\relax}"),
            "two of three columns: {got}"
        );
        assert!(
            notes.iter().any(|n| n.contains("2 of 3 text columns")),
            "reported: {notes:?}"
        );
        // A wider table takes all three, and the full-width span
        // renders as `\textwidth`.
        let wide_rows = number_rows(13, "-0.12345", 1);
        let (got, _, _) = block_fit(&wide_rows, "C.", Span::Column, Pos::Top, None, fit, true, true);
        assert!(got.contains("\\begin{tabularx}{\\textwidth}"), "full width: {got}");
        // With the step off, even the two-column table jumps to the
        // full text width (the pre-0.13.7 shape).
        let flat = TableFit { span_steps: false, ..fit };
        let (got, _, _) = block_fit(&rows, "C.", Span::Column, Pos::Top, None, flat, true, true);
        assert!(got.contains("\\begin{tabularx}{\\textwidth}"), "no intermediate span: {got}");
    }

    #[test]
    fn landscape_can_be_forbidden() {
        // `[tables] landscape = false`: a table no upright span holds
        // goes straight to the split (still never a rotated float).
        let fit = TableFit { landscape: false, ..TableFit::default() };
        let (got, needs, _) = block_fit(&number_rows(13, "-0.12345678", 120), "W.", Span::Wide, Pos::Top, None, fit, true, false);
        assert!(!got.contains("landscape"), "no landscape page: {got}");
        assert!(!needs.landscape);
        assert!(got.contains("(continued)"), "split instead: {got}");
        assert!(!got.contains("sideways"), "never rotated: {got}");
    }

    #[test]
    fn rotated_float_stays_gone_under_every_knob() {
        // Portfolio check: no knob combination may emit a
        // `sidewaystable` any more — that was the bug.
        for &compact in &[false, true] {
            for &auto in &[false, true] {
                for &span in &[Span::Column, Span::Wide] {
                    let (got, needs, _) = block(&number_rows(13, "-0.319(0.224)", 1), "C.", span, Pos::Top, None, compact, auto);
                    assert!(!got.contains("sideways"), "compact={compact} auto={auto}: {got}");
                    assert!(!needs.rotating);
                }
            }
        }
    }

    #[test]
    fn caption_wraps_to_the_table_width_and_never_widens_it() {
        // A long caption lives inside a minipage of the table's own
        // width: it wraps to the table instead of setting it. The
        // `tabularx` width is unchanged by the caption's length.
        let rows = ["| A | B |".to_string(), "|--|--|".to_string(), "| 1 | 2 |".to_string()];
        let long = "A caption that runs on and on, well past any single line of the table it \
                    describes, because it has to explain every column, every symbol, and every \
                    abbreviation in the reader's own words rather than in shorthand.";
        let (short, _, _) = block(&rows, "S.", Span::Column, Pos::Top, None, false, false);
        let (got, _, _) = block(&rows, long, Span::Column, Pos::Top, None, false, false);
        // Same table width either way.
        let w = |s: &str| {
            let i = s.find("\\begin{tabularx}{").unwrap() + "\\begin{tabularx}{".len();
            let j = s[i..].find('}').unwrap() + i;
            s[i..j].to_string()
        };
        assert_eq!(w(&short), w(&got), "caption must not set the width");
        assert_eq!(w(&got), "\\columnwidth");
        // The caption sits inside the minipage of that same width,
        // before the table body — so TeX wraps it at the table.
        let mini = got.find("\\begin{minipage}{\\columnwidth}").expect("caption box");
        let cap = got.find("\\caption{").expect("caption");
        let tab = got.find("\\begin{tabularx}").unwrap();
        assert!(mini < cap && cap < tab, "caption inside the box: {got}");
        assert!(got.contains("\\end{minipage}"), "box closed: {got}");
        // A `width=` fraction narrows box and table together.
        let (got, _, _) = block(&rows, long, Span::Column, Pos::Top, Some("0.7"), false, false);
        assert!(got.contains("\\begin{minipage}{0.7\\columnwidth}"), "{got}");
        assert!(got.contains("\\begin{tabularx}{0.7\\columnwidth}"), "{got}");
    }

    #[test]
    fn wide_barrier_landscape_keeps_the_barrier_inside() {
        let (got, needs, _) = block(&number_rows(13, "-0.12345678", 1), "C.", Span::Column, Pos::Barrier, None, true, false);
        assert!(got.contains("\\FloatBarrier"), "barrier kept");
        assert!(needs.barrier);
        assert!(got.contains("\\begin{landscape}"), "landscape page: {got}");
        assert!(got.contains("\\begin{table*}[p]"), "own page: {got}");
    }

    #[test]
    fn top_caption_gets_air_between_caption_and_rule() {
        // A top caption sits inside the float's minipage, where the
        // class's `\belowcaptionskip` (0pt in article) would leave it
        // on the first `\hline`. Both class skips are zeroed and the
        // gap is explicit, on the side that faces the table.
        let rows = ["| A | B |".to_string(), "|--|--|".to_string(), "| 1 | 2 |".to_string()];
        let (got, _, _) = block(&rows, "C.", Span::Column, Pos::Top, None, false, false);
        assert_eq!(got.matches("\\setlength{\\abovecaptionskip}{0pt}").count(), 1, "{got}");
        assert_eq!(got.matches("\\setlength{\\belowcaptionskip}{0pt}").count(), 1, "{got}");
        let cap = got.find("\\caption{").expect("caption");
        let gap = got.find("\\vspace{0.75\\baselineskip}").expect("caption gap");
        let tab = got.find("\\begin{tabularx}").expect("table");
        assert!(cap < gap && gap < tab, "gap between caption and rule: {got}");
        assert_eq!(got.matches("\\vspace{0.75\\baselineskip}").count(), 1, "{got}");
        // The skips are set before the caption, so `\@makecaption`
        // sees them; the gap follows the caption.
        let aboveskip = got.find("\\setlength{\\abovecaptionskip}{0pt}").unwrap();
        assert!(aboveskip < cap, "{got}");
        // A split table keeps one caption per chunk, each with its gap.
        let rows = tall_rows(
            120,
            "TMM is fast and accurate in loop, so growth costs a few thousand exact evaluations per island and every one of them is exact",
        );
        let (split, _, _) = block(&rows, "Big.", Span::Column, Pos::Top, None, false, true);
        let caps = split.matches("\\caption{").count();
        assert!(caps >= 2, "split into chunks: {caps}");
        assert_eq!(split.matches("\\vspace{0.75\\baselineskip}").count(), caps, "{split}");
    }

    #[test]
    fn bottom_caption_gets_air_above_it() {
        // With `captionpos=bottom` the gap faces upward: table, air,
        // caption — and nothing extra below the caption, so the
        // float's own `\textfloatsep` still governs the text gap.
        let rows = ["| A | B |".to_string(), "|--|--|".to_string(), "| 1 | 2 |".to_string()];
        let mut notes = Vec::new();
        let (got, _) = table_block(
            &rows, "C.", None, None, Span::Column, Pos::Top, false, None,
            TableFit::default(), false, 7.0, false, &mut notes, 4,
        )
        .unwrap();
        let tab = got.find("\\end{tabularx}").expect("table");
        let gap = got.find("\\vspace{0.75\\baselineskip}").expect("caption gap");
        let cap = got.find("\\caption{").expect("caption");
        assert!(tab < gap && gap < cap, "gap above the caption: {got}");
        assert_eq!(got.matches("\\vspace{0.75\\baselineskip}").count(), 1, "{got}");
        assert!(got.contains("\\setlength{\\belowcaptionskip}{0pt}"), "{got}");
    }

    #[test]
    fn landscape_note_matches_the_emitted_page() {
        // I-05: the note describes the float that is emitted. A
        // landscape page in the TeX must never be reported as
        // "landscape pages are off".
        let (got, needs, notes) = block(
            &number_rows(13, "-0.12345678", 1),
            "W.",
            Span::Wide,
            Pos::Top,
            None,
            true,
            false,
        );
        assert!(got.contains("\\begin{landscape}"), "{got}");
        assert!(needs.landscape);
        let note = notes.join("\n");
        assert!(note.contains("landscape page"), "{note}");
        assert!(!note.contains("landscape pages are off"), "{note}");
        // …and the wording appears exactly when the knob turned the
        // page off: the wide cells then split/no-page upright.
        let fit = TableFit { landscape: false, ..TableFit::default() };
        let (got, _, notes) = block_fit(
            &number_rows(13, "-0.12345678", 1),
            "W.",
            Span::Wide,
            Pos::Top,
            None,
            fit,
            true,
            false,
        );
        assert!(!got.contains("landscape"), "{got}");
        let note = notes.join("\n");
        assert!(note.contains("landscape pages are off"), "{note}");
    }

    // ── I-07: the column spec from the cells ────────────────────
    /// The fixture's table: a short `Method`/number column beside a
    /// wide prose one gets less room than the prose, every X column
    /// is ragged, and the weights add up to the X count.
    #[test]
    fn column_spec_weights_by_cell_width() {
        let rows: Vec<Vec<String>> = [
            "| # | Method | Affinity | Limitation |",
            "| 1 | Coupled | $K_{\\text{M}} = 0.95$ | Indirect readout, coupling enzyme must be in excess |",
            "| 2 | Radiolabel | $K_{\\text{M}} = 0.3$ | Requires licensed isotope handling |",
        ]
        .iter()
        .map(|r| split_row(r))
        .collect();
        let spec = content_spec(&rows, 4, 16.5, TableLevel::Fit);
        assert!(spec.starts_with('c'), "short numeric column sets centered: {spec}");
        assert_eq!(spec.matches("raggedright").count(), 3, "every X is ragged: {spec}");
        let weights: Vec<f64> = spec
            .match_indices("\\hsize=")
            .map(|(i, _)| {
                let rest = &spec[i + "\\hsize=".len()..];
                rest[..rest.find('\\').unwrap()].parse().unwrap()
            })
            .collect();
        assert_eq!(weights.len(), 3, "{spec}");
        let sum: f64 = weights.iter().sum();
        assert!((sum - 3.0).abs() < 1e-9, "weights sum to the X count: {weights:?}");
        // The prose column gets more than the three-cell `Method`.
        assert!(weights[2] > weights[1], "{weights:?}");
        assert!(spec.ends_with("}X"), "{spec}");
    }

    /// No weighted column may end up narrower than its own
    /// unbreakable unit: a weight is a preference, not a licence to
    /// overflow the narrow column on the way to a wide one.
    #[test]
    fn column_spec_never_starves_a_narrow_column() {
        let rows: Vec<Vec<String>> = [
            "| Method | Max. rate | Affinity | Limitation |",
            "| Fluorescent | $v_{\\text{max}} = 0.2\\,\\mu\\text{mol}\\,\\text{min}^{-1}\\text{mg}^{-1}$ | $K_{\\text{M}} = 0.01\\,\\text{mmol}\\,\\text{L}^{-1}$ | Chlorophyll quenching lowers sensitivity |",
        ]
        .iter()
        .map(|r| split_row(r))
        .collect();
        // 1-column `article` text width: the four narrow prose columns
        // fit, so the floors are what decides the weights.
        let span = 16.5;
        let spec = content_spec(&rows, 4, span, TableLevel::Fit);
        let weights: Vec<f64> = spec
            .match_indices("\\hsize=")
            .map(|(i, _)| {
                let rest = &spec[i + "\\hsize=".len()..];
                rest[..rest.find('\\').unwrap()].parse().unwrap()
            })
            .collect();
        let n_x = spec.matches('X').count();
        assert_eq!(weights.len(), n_x, "{spec}");
        // Every column's share clears that column's own unbreakable
        // unit plus its padding — including `Fluorescent`, 1.76cm at
        // `\small`, which the p90 ratio alone would have starved.
        let worst_of = |c: usize| {
            rows.iter()
                .enumerate()
                .filter_map(|(i, r)| r.get(c).map(|s| cell_worst_cm(s) * row_weight(i)))
                .fold(0.0f64, f64::max)
        };
        for (c, w) in weights.iter().enumerate() {
            let share = w * span / n_x as f64;
            let need = worst_of(c) + 2.0 * TableLevel::Fit.pad_cm();
            assert!(share >= need - 1e-9, "col {c}: {share}cm for {need}cm in {spec}");
        }
        assert!(weights[0] * span / n_x as f64 >= 1.76, "narrow prose column kept its width: {spec}");
    }

    /// When the floors cannot all be paid the table overflows whatever
    /// the spec says — then the spec must not make it worse: equal X
    /// columns (the plain geometry) plus whatever `l`/`c` the cells
    /// allow.
    #[test]
    fn overfull_table_keeps_the_equal_split() {
        // Three long words in a 3-column span far too narrow for them.
        let rows: Vec<Vec<String>> = [
            "| Throughput | Backpressure | Checkpointing |",
            "| Throughput | Backpressure | Checkpointing |",
        ]
        .iter()
        .map(|r| split_row(r))
        .collect();
        let spec = content_spec(&rows, 3, 3.9, TableLevel::Fit);
        // Weight 1.00 is the plain X share, so no `\hsize` is written.
        assert!(!spec.contains("hsize"), "equal split kept: {spec}");
        assert_eq!(spec.matches("raggedright").count(), 3, "{spec}");
    }

    /// The gate: a table that only passes through its declared shape
    /// keeps the plain all-`X` spec byte for byte (principle 1); the
    /// derived spec is what `compact_tables` (ikat sizing the table)
    /// buys.
    #[test]
    fn content_spec_is_the_default_for_every_table() {
        // I-07 (option B): the derived spec is the default, not the
        // `compact_tables` payload — a table the ladder never touched
        // gets it too.
        let rows = [
            "| Method | Affinity |".to_string(),
            "|---|---|".to_string(),
            "| Coupled | $K_{\\text{M}} = 0.95$ |".to_string(),
        ];
        let (plain, _, _) = block(&rows, "C.", Span::Column, Pos::Top, None, false, false);
        assert!(plain.contains("\\raggedright"), "derived by default: {plain}");
        assert!(!plain.contains("{\\columnwidth}{XX}"), "not the plain all-X spec: {plain}");
        let (knob, _, _) = block(&rows, "C.", Span::Column, Pos::Top, None, true, false);
        assert!(knob.contains("\\raggedright"), "same spec with the knob: {knob}");
    }

    /// An explicit `table_specs` entry wins over the derived spec; one
    /// with no X cannot fill the span and says so.
    #[test]
    fn explicit_spec_wins_and_warns_without_x() {
        let rows = ["| A | B |".to_string(), "| 1 | 2 |".to_string()];
        let mut notes = Vec::new();
        let (got, _) = table_block(
            &rows, "C.", None, Some("Xcl"), Span::Column, Pos::Top, true, None,
            TableFit::default(), false, 7.0, false, &mut notes, 4,
        )
        .unwrap();
        assert!(got.contains("{Xcl}"), "{got}");
        assert!(notes.is_empty(), "no warning for a filling spec: {notes:?}");
        let mut notes = Vec::new();
        let (got, _) = table_block(
            &rows, "C.", None, Some("ll"), Span::Column, Pos::Top, true, None,
            TableFit::default(), false, 7.0, false, &mut notes, 4,
        )
        .unwrap();
        assert!(got.contains("{ll}"), "{got}");
        assert!(
            notes.iter().any(|n| n.contains("has no X column") && n.contains("natural width")),
            "under-filled span is reported: {notes:?}"
        );
    }

    #[test]
    fn bib_roundtrip() {
        let src = "@article{k,\n  author = {A. B and C. D},\n  title = {x_y and R&D},\n  url = {http://e/x_y},\n}\n";
        let safe = bib_safe(src);
        assert!(safe.contains("author = {{A. B and C. D}},"));
        assert!(safe.contains("title = {x\\_y and R\\&D},"));
        assert!(safe.contains("url = {http://e/x_y},"));
        let keys = bib_keys_of(src);
        assert!(keys.contains("k"));
    }

    // ── vertical ladder ───────────────────────────────────────────
    #[test]
    fn tall_prose_table_promotes_wide_instead_of_overflowing() {
        // 12 prose rows in an 8.9cm column: no unbreakable token, so
        // the width ladder says nothing — but the wrapped height
        // outgrows the column, so the float promotes to `table*`.
        let rows = tall_rows(
            12,
            "TMM is fast and accurate in loop, which is why growth and selection both run on the exact model and every candidate is evaluated",
        );
        let (got, _, notes) = block(&rows, "Ledger.", Span::Column, Pos::Top, None, false, true);
        assert!(got.contains("\\begin{table*}[t]"), "promoted wide: {got}");
        assert!(!got.contains("\\scriptsize"), "wide fits at full size");
        assert!(!got.contains("continued"), "one float is enough");
        assert!(
            notes.iter().any(|n| n.contains("text columns")),
            "adaptation reported: {notes:?}"
        );
    }

    #[test]
    fn slightly_tall_table_shrinks_before_widening() {
        // Too tall in-column, fine once smaller: step down, stay put.
        let rows = tall_rows(
            14,
            "Needle insertion grows the stack one layer at a time and every candidate is evaluated exactly",
        );
        let (got, _, _) = block(&rows, "C.", Span::Column, Pos::Top, None, false, true);
        assert!(
            got.contains("\\begin{table}[t]") || got.contains("\\begin{table*}[t]"),
            "emits a float: {got}"
        );
        assert!(
            got.contains("\\footnotesize") || got.contains("\\scriptsize"),
            "steps down: {got}"
        );
    }

    #[test]
    fn overlong_table_splits_with_repeated_header() {
        // 120 rows cannot fit any page even at scriptsize: split into
        // page-sized floats, header repeated, table number continued.
        let rows = tall_rows(
            120,
            "TMM is fast and accurate in loop, so growth costs a few thousand exact evaluations per island and every one of them is exact",
        );
        let (got, _, notes) = block(&rows, "Big.", Span::Column, Pos::Top, None, false, true);
        assert!(got.matches("\\begin{table").count() >= 2, "split: {got}");
        assert!(got.contains("(continued)"), "continuation caption");
        assert!(got.contains("\\addtocounter{table}{-1}"), "same number");
        assert!(got.matches("\\textbf{\\#}").count() >= 2, "header repeats");
        assert!(
            notes.iter().any(|n| n.contains("split across")),
            "split reported: {notes:?}"
        );
    }

    #[test]
    fn auto_adapt_off_keeps_the_declared_shape() {
        // The kill switch restores the hand-only shape: declared
        // span, full size, one block, no note — padding only.
        let rows = tall_rows(24, "prose in a dense table that would otherwise be split or shrunk");
        let (got, _, notes) = block(&rows, "C.", Span::Column, Pos::Top, None, false, false);
        assert!(got.contains("\\begin{table}[t]"));
        assert!(got.contains("\\small"));
        assert!(!got.contains("continued") && !got.contains("table*"));
        assert!(notes.is_empty(), "silent when off: {notes:?}");
    }

    #[test]
    fn width_overflowing_cell_widens_under_auto_adapt() {
        // A 24-char unbreakable run cannot fit an 8.9cm/3 column at
        // any size: auto-adapt promotes instead of printing on top of
        // the next column (`stochastic/deterministic`).
        let rows = vec![
            "| Property | Answer | Witness |".to_string(),
            "|---|---|---|".to_string(),
            "| gradients | Derivative-free search | **C01** stochastic/deterministic taxonomy |".to_string(),
        ];
        let (got, _, notes) = block(&rows, "C.", Span::Column, Pos::Top, None, false, true);
        assert!(got.contains("\\begin{table*}"), "widened: {got}");
        assert!(
            notes.iter().any(|n| n.contains("wider than")),
            "reported: {notes:?}"
        );
    }

    #[test]
    fn hyphenated_compounds_break_at_the_dash() {
        // TeX breaks `Noise/multi-parent/island-framing` after each
        // hyphen, so the width floor is the longest fragment, not the
        // whole run — otherwise dense prose tables compact for nothing.
        assert!(longest_segment("island-framing") < table_token_len("island-framing") as f64);
        assert_eq!(longest_segment("framing"), 7.0);
        // Numeric runs keep their sign: no hyphen breakpoint there.
        assert_eq!(longest_segment("-0.319(0.224)"), table_token_len("-0.319(0.224)"));
    }
}
