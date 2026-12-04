//! Auto-layout (M7.1): measure floats, suggest `span`/`pos`.
//!
//! The doctrine, stated up front so nobody mistakes this for a
//! pagination simulator: ikat knows content sizes but NOT text flow
//! (only LaTeX knows where a paragraph breaks), so this module
//! classifies floats by measured size and recommends the placement
//! the showcase paper proved by hand — it never simulates pages.
//! LaTeX still places everything; `ikat layout` only proposes the
//! constraints, and `--apply` (Python side) rewrites fence attrs.
//!
//! Measurement sources, per kind:
//!
//! - diagrams: the emitted TikZ itself. `flowchart_to_tikz` (which
//!   also dispatches sequence/state) returns coordinates in TikZ cm,
//!   so a coordinate scan of its output is a true content box — no
//!   re-parsing, no emitter churn, golden-safe by construction. A
//!   fixed text margin covers labels outside node centers.
//! - plots: preset JSON (`kind: bar|line`) measures pgfplots default
//!   axis geometry (constants below — `width=240pt`, `height=207pt`,
//!   plus title and axis labels; the emitters set no explicit dims).
//!   A `below` legend adds one row. Estimates, documented as such.
//!   External plot PDFs (the `spec.plots` registry shape) keep hand
//!   attrs — same rule as pictures.
//! - tables: row count times `\small` row height; width from the
//!   widest cell per column times a per-character estimate. X-column
//!   wrapping means wide prose cells overestimate — conservative on
//!   purpose (a column table that fits loosely still fits).
//! - pictures (precompiled PDFs): unmeasurable — kept as-is.
//!
//! Policy (defaults in `[layout]`): short tables and plots pin with
//! `force` ([H] prints exactly at the paragraph), short diagrams sit
//! with `here` (fail-soft: `[h]` promotes to `[ht]` when the column
//! remainder is short), tall diagrams take a dedicated `page`.
//! Non-lead content taller than `page_frac` of the text height is
//! pre-empted to `page` before any other test; the section lead is
//! exempt and gets `lead_bonus_cm` extra budget instead (section
//! starts land near fresh columns). Wide content that cannot fit a
//! column even at `min_width` goes `wide`+`top`. `width=` shrinks
//! for column overflow only, never for height (coordinates scale,
//! text does not — shrinking tall content crowds labels), floored
//! by the crowding floor measured from placed node labels and
//! capped at 15% over the fit (flagged when capped). A `wide`
//! float declared after `late_wide_lines` prose lines earns a
//! move-the-fence note (page-top floats declared late strand
//! trailing pages) — advisory, the engine never reorders. A `wide`
//! float taller than the page-top budget (`top_frac` of the text
//! height) takes a dedicated `page` instead of `top`: `[t]` cannot
//! legally hold it, so it (and the queue behind it) would pile at
//! the document end. The third and later `wide` floats since a
//! section heading earn a spread-the-fences note for the same
//! queue reason.

use crate::config::{LayoutPolicy, Pos, Span};
use crate::doc::{fence_attr_str, parse_attrs, BuildSpec};
use crate::error::Error;
use serde::{Deserialize, Serialize};

/// Margin around measured TikZ coordinates (cm): the `layout::node_box`
/// halves (1.7 x, 0.45 y — the project's conservative text model)
/// plus edge-label air above. Coordinates mark node centers; text
/// sticks out past them, and the 2.4pt overfull on the showcase
/// sequence at width=0.60 proved 0.6 too tight.
pub(crate) const TIKZ_MARGIN_X: f64 = 1.7;
pub(crate) const TIKZ_MARGIN_Y: f64 = 0.8;

/// pgfplots' default height/width aspect (207pt/240pt): a plot fills
/// the width it is given, and its height follows from that.
const PLOT_ASPECT: f64 = 207.0 / 240.0;
/// Extra height when the legend sits below the axis (one row).
const LEGEND_BELOW_CM: f64 = 0.8;

/// `\small` table row pitch and header allowance (cm).
const TABLE_ROW_CM: f64 = 0.55;
const TABLE_HEAD_CM: f64 = 0.7;
/// Per-character width estimate for `\small` table cells (cm).
const TABLE_CHAR_CM: f64 = 0.11;
/// Table chrome (rules, padding) allowance (cm).
const TABLE_CHROME_CM: f64 = 0.6;

/// One suggestion, JSON-serializable for the Python side. `index`
/// is the fence ordinal within its kind (mermaid fence #, table #,
/// plot key for plots) — the unit `apply` rewrites. `width` is a
/// fraction, omitted (`None`) at natural size.
#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub index: usize,
    pub kind: String,
    pub key: String,
    pub line: usize,
    pub est_w_cm: f64,
    pub est_h_cm: f64,
    pub span: String,
    pub pos: String,
    pub width: Option<f64>,
    pub action: String,
    pub reason: String,
}

/// Scan `(x, y)` numeric coordinate pairs out of TikZ source and
/// return the content box. Non-numeric parens (node ids like `(A)`,
/// `(axis cs:…)` prefixes) are skipped — only `(` immediately
/// followed by a number parses.
pub(crate) fn tikz_bbox(tikz: &str) -> Option<(f64, f64, f64, f64)> {
    let b = tikz.as_bytes();
    let mut i = 0usize;
    let mut pts: Vec<(f64, f64)> = Vec::new();
    while i < b.len() {
        if b[i] == b'(' {
            if let Some((x, j)) = scan_num(b, i + 1) {
                let k = skip_ws(b, j);
                if k < b.len() && b[k] == b',' {
                    if let Some((y, l)) = scan_num(b, k + 1) {
                        let m = skip_ws(b, l);
                        if m < b.len() && b[m] == b')' {
                            pts.push((x, y));
                            i = m + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    if pts.is_empty() {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) =
        (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    Some((x0, y0, x1, y1))
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    i
}

/// `[-]d[.d]` at `b[i..]` -> (value, first index past it).
fn scan_num(b: &[u8], i: usize) -> Option<(f64, usize)> {
    let mut j = skip_ws(b, i);
    let start = j;
    if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
        j += 1;
    }
    let mut digits = 0usize;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
        digits += 1;
    }
    if j < b.len() && b[j] == b'.' {
        j += 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    std::str::from_utf8(&b[start..j]).ok()?.parse::<f64>().ok().map(|v| (v, j))
}

/// Placed node labels from TikZ source: `(center-x, center-y,
/// longest label line in chars, box half-height)`. Parses ONLY
/// `\node (ID) at (x,y)` lines (emitted by `emit::tikz_node`) — edge
/// labels (`\node[midway`) and composite box labels (`\node[anchor=`)
/// are full-width-safe by construction and must not constrain the
/// shrink floor. Label length counts `\X` escapes as one char and
/// splits `\\` line breaks (approximation, ±20% — a floor, not a
/// fit); the half-height is the same `layout::node_half_h` the
/// emitters placed the node with, so a two-line node is measured two
/// lines tall.
pub(crate) fn node_labels(tikz: &str) -> Vec<(f64, f64, usize, f64)> {
    let mut nodes = Vec::new();
    for line in tikz.lines() {
        let t = line.trim_start();
        let rest = match t.strip_prefix("\\node (") {
            Some(r) => r,
            None => continue,
        };
        let (id, rest) = match rest.split_once(')') {
            Some(p) => p,
            None => continue,
        };
        if id.contains(' ') || id.is_empty() {
            continue;
        }
        let rest = match rest.strip_prefix(" at (") {
            Some(r) => r,
            None => continue,
        };
        let b = rest.as_bytes();
        let (x, j) = match scan_num(b, 0) {
            Some(p) => p,
            None => continue,
        };
        let k = skip_ws(b, j);
        if k >= b.len() || b[k] != b',' {
            continue;
        }
        let (y, l) = match scan_num(b, k + 1) {
            Some(p) => p,
            None => continue,
        };
        let m = skip_ws(b, l);
        if m >= b.len() || b[m] != b')' {
            continue;
        }
        let tail = &rest[m + 1..];
        let braced = match tail.find('{') {
            Some(i) => &tail[i..],
            None => continue,
        };
        let label = match balanced_braces(braced) {
            Some(s) => s,
            None => continue,
        };
        nodes.push((
            x,
            y,
            label_len(&label),
            crate::layout::node_half_h(&label),
        ));
    }
    nodes
}

/// First balanced `{...}` group (without the outer braces).
fn balanced_braces(s: &str) -> Option<String> {
    let mut depth = 0usize;
    let mut start = None;
    for (i, c) in s.char_indices() {
        if c == '{' {
            if depth == 0 {
                start = Some(i + 1);
            }
            depth += 1;
        } else if c == '}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return start.map(|a| s[a..i].to_string());
            }
        }
    }
    None
}

/// Longest `\\`-separated line, `\X` escapes collapsed to one char.
pub(crate) fn label_len(label: &str) -> usize {
    let plain = label
        .replace("\\textbackslash{}", "x")
        .replace("\\textasciitilde{}", "x")
        .replace("\\textasciicircum{}", "x")
        .replace("\\checkmark{}", "x");
    plain
        .split("\\\\")
        .map(|seg| {
            let mut n = 0usize;
            let mut chars = seg.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    // `\X` escape: one glyph-ish.
                    chars.next();
                    n += 1;
                } else if c == '$' {
                    for d in chars.by_ref() {
                        if d == '$' {
                            break;
                        }
                    }
                    n += 1;
                } else {
                    n += 1;
                }
            }
            n
        })
        .max()
        .unwrap_or(0)
}

/// Per-character width for node labels (cm). Calibrated on the
/// showcase sequence: 0.52-width boxes touch, 0.57 clears.
pub(crate) const NODE_CHAR_CM: f64 = 0.21;

/// Crowding floor: the narrowest `width=` that keeps same-rank node
/// labels apart. Pairwise over placed nodes: two labels need
/// `(lenA+lenB)/2` chars side by side, so `w >= need/dx`. Only
/// same-rank pairs (`|dy| < 1.0`, rows are 1.1cm+ apart) count;
/// vertical stacks never collide. Takes `node_labels` tuples (the
/// half-height of the fourth field is not part of the width floor).
pub(crate) fn crowd_floor(nodes: &[(f64, f64, usize, f64)]) -> f64 {
    let mut f = 0.0;
    for i in 0..nodes.len() {
        for j in (i + 1)..nodes.len() {
            let dx = (nodes[i].0 - nodes[j].0).abs();
            let dy = (nodes[i].1 - nodes[j].1).abs();
            if dx < 0.5 || dx > 6.0 || dy >= 1.0 {
                continue;
            }
            let need = (nodes[i].2 + nodes[j].2) as f64 / 2.0 * NODE_CHAR_CM / dx;
            if need > f {
                f = need;
            }
        }
    }
    (f * 100.0).ceil() / 100.0
}

/// Natural (unscaled) content size of one inline diagram fence, plus
/// the crowding floor (0.0 when nothing constrains it).
pub(crate) fn measure_diagram(src: &str, base: usize) -> Result<(f64, f64, f64), Error> {
    let tikz = crate::mermaid::flowchart_to_tikz(src, base)?;
    measure_tikz(&tikz)
        .ok_or_else(|| Error::new("diagram has no measurable coordinates", base, String::new()))
}

/// Natural (unscaled) content size of already-emitted TikZ plus the
/// crowding floor. The weave-time auto-adapt path measures the body
/// it just generated (no re-parse) and feeds `suggest_for` directly;
/// the advisor keeps using `measure_diagram` (same math, one home).
///
/// Width is label-aware: a wide label at either end sticks out past
/// its own center, so the placed boxes set the span whenever they
/// beat the coordinate span plus the fixed margins. Since
/// `TIKZ_MARGIN_X` is exactly the floor `layout::box_half_w` applies,
/// clean diagrams measure byte-identically and a rank the collision
/// pass widened is measured at its real size (the auto-adapt width
/// then shrinks to fit it instead of clipping the labels).
///
/// Height is line-aware the same way: a multi-line node reaches
/// further from its center than `TIKZ_MARGIN_Y`, so the placed boxes
/// set the height too — the same `layout::node_half_h` the emitter
/// reserved room with.
pub(crate) fn measure_tikz(tikz: &str) -> Option<(f64, f64, f64)> {
    let (x0, y0, x1, y1) = tikz_bbox(tikz)?;
    let nodes = node_labels(tikz);
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut top = f64::NEG_INFINITY;
    let mut bottom = f64::INFINITY;
    for (x, y, len, half_h) in &nodes {
        let hw = crate::layout::box_half_w(*len as f64 * NODE_CHAR_CM);
        lo = lo.min(x - hw);
        hi = hi.max(x + hw);
        top = top.max(y + half_h);
        bottom = bottom.min(y - half_h);
    }
    let w = if nodes.is_empty() {
        x1 - x0 + 2.0 * TIKZ_MARGIN_X
    } else {
        (hi - lo).max(x1 - x0 + 2.0 * TIKZ_MARGIN_X)
    };
    let h = if nodes.is_empty() {
        y1 - y0 + 2.0 * TIKZ_MARGIN_Y
    } else {
        (top - bottom).max(y1 - y0 + 2.0 * TIKZ_MARGIN_Y)
    };
    Some((w.max(1.0), h.max(1.0), crowd_floor(&nodes)))
}

/// Natural content size of one plot preset: the width it is given
/// (`avail_cm`) times pgfplots' aspect, plus everything the preset
/// stacks outside the axis box — the under-axis legend row, the source
/// note (counted in wrapped lines) and the rotated x tick labels,
/// which hang below the axis by their own diagonal.
///
/// A filled plot has no fixed natural width any more: the emitter sets
/// `width=\linewidth`, so the axis *is* the space it lands in and
/// there is nothing to shrink. The aspect (0.87) is measured on the
/// emitters' own output; the extra rows come from the same estimates
/// `plot.rs` uses for its collision model.
pub(crate) fn measure_plot(preset_src: &str, avail_cm: f64) -> (f64, f64) {
    let preset = serde_json::from_str::<serde_json::Value>(preset_src).ok();
    let field = |k: &str| preset.as_ref().and_then(|v| v.get(k));
    // `auto` may still fall back to the under-axis row: count it.
    let below = field("legend")
        .and_then(|l| l.as_str())
        .map(|s| s == "below")
        .unwrap_or(true);
    let note_cm = field("footnote")
        .and_then(|f| f.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| {
            // `ootnotesize` in an 8.9cm plot fits ~78 glyphs a line.
            let lines = (s.chars().count() as f64 / 78.0).ceil().max(1.0);
            0.40 * lines + 0.12
        })
        .unwrap_or(0.0);
    // Rotated 45° x tick labels: the diagonal past the axis box.
    let tick_cm = field("group_labels")
        .and_then(|g| g.as_array())
        .map(|a| {
            let longest = a
                .iter()
                .filter_map(|l| l.as_str())
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(0);
            ((longest as f64 * 0.20 + 0.42) * std::f64::consts::FRAC_1_SQRT_2 - 0.90).max(0.0)
        })
        .unwrap_or(0.0);
    let h = PLOT_ASPECT * avail_cm
        + if below { LEGEND_BELOW_CM } else { 0.0 }
        + note_cm
        + tick_cm;
    (avail_cm, h)
}

/// Natural content size of one pipe table: rows times row pitch,
/// width from the widest cell per column.
pub(crate) fn measure_table(rows: &[String]) -> (f64, f64) {
    let data: Vec<Vec<String>> = rows
        .iter()
        .filter(|r| !crate::table::is_sep(r))
        .map(|r| crate::table::split_row(r))
        .collect();
    // Header row counts even when it is the only row.
    let n = data.len().max(1) as f64;
    let ncols = data.iter().map(|r| r.len()).max().unwrap_or(1);
    let mut w = TABLE_CHROME_CM;
    for c in 0..ncols {
        let widest = data.iter().filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(0);
        w += widest as f64 * TABLE_CHAR_CM;
    }
    (w, TABLE_HEAD_CM + n * TABLE_ROW_CM)
}

/// Fit width for content `w1` in a `span_w` column: exact ratio with
/// 2% estimator headroom, rounded to 2dp. Deliberately NOT floored
/// onto a grid — flooring cost the 0.03 that crowds sequence node
/// labels (proven by probe: 0.50 touches, 0.53 clears).
fn fit_width(span_w: f64, w1: f64) -> f64 {
    ((0.98 * span_w / w1 * 100.0).round()) / 100.0
}

/// A diagram declared `wide` (kind default or fence attr) takes the
/// text width once it is this much wider than one column (I-03): the
/// span was asked for, a shade over the column is not worth leaving
/// it. Diagrams that genuinely fit a column keep it.
const WIDE_SPAN_RATIO: f64 = 1.15;

/// Width and scaled height of a diagram that takes the full text
/// width: fit to `textwidth_cm` (no `width=` when it already fits),
/// and the resulting height with the caption allowance.
fn wide_fit(p: &LayoutPolicy, w1: f64, h1: f64, cap: f64) -> (Option<f64>, f64) {
    let ww = fit_width(p.textwidth_cm, w1).min(1.0);
    let width = if ww < 0.995 { Some(ww) } else { None };
    (width, h1 * ww + cap)
}

fn fmt2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Policy core: natural content size plus current attrs in,
/// recommended `(span, pos, width)` plus reason out.
///
/// `declared_wide` says whether the element's effective span — before
/// adaptation — is `wide` (the `[spans]` kind default or a fence
/// attribute). A wide span does not exist in a one-column document
/// (`\textwidth == \columnwidth`), so `p.columns` gates every `wide`
/// answer here.
#[allow(clippy::too_many_arguments)]
pub(crate) fn suggest_for(
    p: &LayoutPolicy,
    kind: &str,
    w1: f64,
    h1: f64,
    cur_span: &str,
    cur_pos: &str,
    lead: bool,
    floor: f64,
    declared_wide: bool,
) -> (String, String, Option<f64>, String) {
    let geo = p.geometry();
    let col = geo.column_cm;
    let has_wide = geo.has_wide();
    let cap = p.caption_cm;
    // Page-top budget: content + caption taller than this cannot
    // take a `[t]` top (topfraction/dbltopfraction) — LaTeX refuses
    // the float and defers it (and its queue) toward the end.
    let top_max = p.top_frac * geo.textheight_cm;
    if kind == "table" {
        let span = if has_wide && w1 > p.wide_ratio * col { "wide" } else { "column" };
        let tall = h1 + cap;
        if span == "wide" && tall > top_max {
            return (
                "wide".to_string(),
                "page".to_string(),
                None,
                format!(
                    "table est {w1:.1}cm wide, {tall:.1}cm tall: overflows the {col}cm column and exceeds the {top_max:.1}cm page-top budget -> dedicated page ([t] cannot hold it, the queue would strand at the document end)"
                ),
            );
        }
        if span == "column" && tall > geo.textheight_cm {
            return (
                "column".to_string(),
                "page".to_string(),
                None,
                format!(
                    "table est {tall:.1}cm tall: taller than the {:.1}cm text height, [H] would blast through the page bottom -> dedicated page",
                    geo.textheight_cm
                ),
            );
        }
        let pos = if span == "wide" { "top" } else { "force" };
        let reason = format!(
            "table est {w1:.1}cm wide: {} -> {span}+{pos}",
            if span == "wide" {
                format!("overflows the {col}cm column, floats top")
            } else {
                "[H] pins it to its paragraph".to_string()
            }
        );
        return (span.to_string(), pos.to_string(), None, reason);
    }
    if kind == "picture" {
        return (
            cur_span.to_string(),
            cur_pos.to_string(),
            None,
            "external graphic: size unknown, hand attrs stand".to_string(),
        );
    }
    // Diagrams and plots: fit width for the column first.
    if kind == "plot" {
        // Data graphics pin to their paragraph ([H] prints exactly
        // where declared) and fill it: the emitters set
        // `width=\linewidth`, so the axis *is* the column and there is
        // no width to suggest — a `width=` attr would only shrink a
        // plot that already fits (`0.98` headroom included, that is a
        // 2% loss of text size for nothing). Height still predicts the
        // placement, so the reason keeps it.
        let h = h1 + cap;
        let reason = format!(
            "plot fills the {col:.1}cm column (width=\\linewidth), est {h:.1}cm tall with caption: pins [H]"
        );
        return ("column".to_string(), "force".to_string(), None, reason);
    }
    // Diagrams: `width=` shrinks for COLUMN OVERFLOW only, never for
    // height — `transform shape` scales node text with the
    // coordinates, but a shrunken diagram is still a small diagram.
    // Height is decided by `pos`: the section lead sits `here` at
    // natural size (fresh-column odds, fail-soft `[h]` promotion); a
    // non-lead taller than budget takes a dedicated `page`.
    let budget = p.here_max_cm + if lead { p.lead_bonus_cm } else { 0.0 };
    // Wide rule (I-03): a diagram the document declares `wide` takes
    // the text width as soon as it is meaningfully wider than one
    // column. Shrinking it into a single column wastes the span it was
    // given and crowds its node text; `figure*` is what the fence and
    // `[spans] diagram` asked for.
    if has_wide && declared_wide && w1 > WIDE_SPAN_RATIO * col {
        let (width, tall) = wide_fit(p, w1, h1, cap);
        if tall > top_max {
            return (
                "wide".to_string(),
                "page".to_string(),
                width,
                format!(
                    "diagram est {w1:.1}cm is wider than the {col:.1}cm column and the document gives diagrams the text width: {tall:.1}cm exceeds the {top_max:.1}cm page-top budget -> wide+page"
                ),
            );
        }
        return (
            "wide".to_string(),
            "top".to_string(),
            width,
            format!(
                "diagram est {w1:.1}cm is wider than the {col:.1}cm column and the document gives diagrams the text width -> wide+top"
            ),
        );
    }
    // Tall pre-empt: content taller than `page_frac` of the text height
    // takes a dedicated page even before shrinking is tried — shrinking
    // buys column fit, never in-flow fit. Section leads are exempt
    // (fresh-column odds, decided by `budget` below).
    if !lead && h1 + cap > p.page_frac * geo.textheight_cm {
        let lim = p.page_frac * geo.textheight_cm;
        return (
            "column".to_string(),
            "page".to_string(),
            None,
            format!(
                "tall diagram: est {:.1}cm exceeds the page pre-empt ({:.1}cm = {:.0}% of the text height) -> dedicated page",
                h1 + cap,
                lim,
                p.page_frac * 100.0,
            ),
        );
    }
    if w1 <= col {
        // Fits the column: never shrink. In-flow when lead or short.
        if lead || h1 + cap <= budget {
            let why = if lead { "section lead sits at natural size" } else { "short enough to sit" };
            return (
                "column".to_string(),
                "here".to_string(),
                None,
                format!("est {w1:.1}x{h1:.1}cm fits the column: {why} -> here"),
            );
        }
        return (
            "column".to_string(),
            "page".to_string(),
            None,
            format!(
                "tall diagram: est {h1:.1}cm content exceeds the {budget:.1}cm in-flow budget -> dedicated page"
            ),
        );
    }
    // Width overflow: the crowding floor binds first (labels apart),
    // the est-fit caps it — the margin model overestimates true
    // width ~10%, so 15% over the fit stays truly fitting. When the
    // floor exceeds the cap, fit wins and the reason says so.
    let fit = fit_width(col, w1).min(1.0);
    let mut w = fit.max(floor).min(1.0);
    let mut flag = String::new();
    if w > 1.15 * fit {
        w = ((1.15 * fit).max(p.min_width) * 100.0).round() / 100.0;
        flag = format!("label floor {floor:.2} capped at fit headroom: crowding risk remains");
    }
    w = w.max(p.min_width);
    if !has_wide && w > fit {
        // One column, and no wider float to escape to: the fit wins
        // over the legibility floor. A shrunken diagram is readable
        // text-scaled; an overfull box past the column is not.
        w = fit;
        flag = format!("one-column document: shrunk to {w:.2} to fit (no wide span to fall back on)");
    }
    let width = if w < 0.995 { Some(w) } else { None };
    let h = h1 * w + cap;
    // Escape hatch: content that cannot fit a column at all goes
    // wide instead of overflowing a page float — `page` when too
    // tall for a top (same budget as tables), `top` otherwise.
    if has_wide && w1 * p.min_width > col {
        let (width, tall) = wide_fit(p, w1, h1, cap);
        if tall > top_max {
            return (
                "wide".to_string(),
                "page".to_string(),
                width,
                format!("content est {w1:.1}cm overflows a {col}cm column at any readable width and {tall:.1}cm exceeds the {top_max:.1}cm page-top budget -> dedicated page"),
            );
        }
        return (
            "wide".to_string(),
            "top".to_string(),
            width,
            format!("content est {w1:.1}cm overflows a {col}cm column at any readable width -> wide+top"),
        );
    }
    if lead || h <= budget {
        let mut notes = Vec::new();
        if lead {
            notes.push("section lead".to_string());
        }
        if floor > fit {
            notes.push(format!("floor {floor:.2} keeps node labels apart"));
        }
        if !flag.is_empty() {
            notes.push(flag);
        }
        let tail = if notes.is_empty() { String::new() } else { format!("; {}", notes.join("; ")) };
        return (
            "column".to_string(),
            "here".to_string(),
            width,
            format!("shrunk to fit the column (est {h:.1}cm with caption{tail}) -> here"),
        );
    }
    (
        "column".to_string(),
        "page".to_string(),
        width,
        format!("tall diagram: est {h:.1}cm shrunk still exceeds the {budget:.1}cm budget -> dedicated page"),
    )
}

fn span_str(s: &Span) -> &'static str {
    match s {
        Span::Column => "column",
        Span::Wide => "wide",
    }
}

pub(crate) fn pos_str(p: &Pos) -> &'static str {
    match p {
        Pos::Top => "top",
        Pos::Bottom => "bottom",
        Pos::Both => "both",
        Pos::Page => "page",
        Pos::Here => "here",
        Pos::Force => "force",
        Pos::Barrier => "barrier",
    }
}

/// Walk the manuscript exactly the way `convert()` pairs fences
/// with registry entries (mermaid fence #N ↔ `diagrams[N]`, table #N
/// ↔ `table_captions[N]`, plots from `spec.plots`), measure each
/// float, and suggest `span`/`pos`/`width`. Strict-subset and
/// registry errors propagate with lines — a manuscript that cannot
/// weave cannot be measured either.
pub fn suggest_layout(
    md_text: &str,
    toml_src: &str,
    spec: &BuildSpec,
) -> Result<Vec<Suggestion>, Error> {
    use crate::md::{blocks, MdKind};
    // Advisor shares `blocks()` (compat tallies): start clean and
    // discard at the end — suggestions carry no notes channel.
    crate::notes::clear();
    let cfg = crate::config::Config::from_toml(toml_src)
        .map_err(|e| Error::new(e, 1, String::new()))?;
    let p = &cfg.layout;
    let mut out: Vec<Suggestion> = Vec::new();
    let mut pending_table: Option<(crate::doc::ElemAttrs, usize)> = None;
    let mut diagram_idx = 0usize;
    let mut table_idx = 0usize;
    // Diagrams since the last `##` section: the first one is the
    // section lead (fresh-column odds, inflow bonus in policy).
    let mut section_diagrams = 0usize;
    // Total body prose (tail rule input) and the remainder ahead of
    // each float: a `wide`+`top` with almost no text left has no
    // downstream tops — dedicated page instead of end pile / eject.
    let total_prose: usize = blocks(md_text)?
        .iter()
        .filter_map(|b| match &b.kind {
            MdKind::Para(para) => Some(para.iter().filter(|l| !l.trim().is_empty()).count()),
            _ => None,
        })
        .sum();
    let mut seen_prose = 0usize;
    // Non-empty prose lines since the last float or section start:
    // a `wide` float declared after a wall of prose strands pages.
    let mut prose_lines = 0usize;
    // `wide` floats declared since the last `##` heading: page tops
    // queue behind each other, so the third and later in one stretch
    // earn a spread-the-fences note (same strand mechanism as late
    // declaration, cumulative instead of positional).
    let mut wides = 0usize;
    for b in blocks(md_text)? {
        let line = b.line;
        match b.kind {
            MdKind::H2(_) => {
                section_diagrams = 0;
                prose_lines = 0;
                wides = 0;
            }
            MdKind::Para(para) => {
                let n = para.iter().filter(|l| !l.trim().is_empty()).count();
                prose_lines += n;
                seen_prose += n;
            }
            MdKind::Fence { info: s, body: fence_body } => {
                if !s.contains("mermaid") {
                    continue;
                }
                if diagram_idx >= spec.diagrams.len() {
                    return Err(Error::new(
                        format!("mermaid fence #{diagram_idx} has no registry entry"),
                        line,
                        s.clone(),
                    ));
                }
                let entry = &spec.diagrams[diagram_idx];
                let (attrs, inline_flag) = crate::doc::parse_attrs(
                    fence_attr_str(&s),
                    &format!("mermaid fence #{diagram_idx}"),
                    line,
                )?;
                let mode = if inline_flag || s.contains("{inline}") { "inline" } else { entry.mode.as_str() };
                let kind = if mode == "inline" { "diagram" } else { "picture" };
                let cur_span = attrs.span.map(|x| span_str(&x).to_string()).unwrap_or_else(|| "default".to_string());
                let cur_pos = attrs.pos.map(|x| pos_str(&x).to_string()).unwrap_or_else(|| "default".to_string());
                let natural: Option<(f64, f64, f64)> = if kind == "diagram" {
                    Some(measure_diagram(&fence_body, line + 1).map_err(|e| Error {
                        msg: format!("mermaid fence #{diagram_idx}: {}", e.msg),
                        ..e
                    })?)
                } else {
                    None
                };
                let (w1, h1, floor) = natural.unwrap_or((0.0, 0.0, 0.0));
                let lead = section_diagrams == 0;
                section_diagrams += 1;
                // The span the fence asks for, before adaptation: a
                // fence attr wins, else the `[spans]` kind default. A
                // diagram declared `wide` keeps its span unless it
                // fits a column anyway (I-03).
                let declared_wide = cur_span == "wide"
                    || (cur_span == "default" && cfg.spans.for_kind(kind) == Span::Wide);
                let (mut span, mut pos, width, mut reason) = if kind == "picture" {
                    suggest_for(p, "picture", w1, h1, &cur_span, &cur_pos, false, 0.0, false)
                } else {
                    suggest_for(p, "diagram", w1, h1, &cur_span, &cur_pos, lead, floor, declared_wide)
                };
                tail_page(p, &mut span, &mut pos, &mut reason, total_prose, seen_prose);
                reason.push_str(&late_note(p, &span, prose_lines));
                reason.push_str(&queue_note(&span, &mut wides));
                prose_lines = 0;
                let same_width = match (attrs.width.as_deref(), width) {
                    (None, None) => true,
                    (Some(a), Some(w)) => a.parse::<f64>().map(|v| (v - w).abs() < 0.005).unwrap_or(false),
                    _ => false,
                };
                let action = if cur_span == span && cur_pos == pos && same_width { "keep" } else { "change" };
                out.push(Suggestion {
                    index: diagram_idx,
                    kind: kind.to_string(),
                    key: entry.key.clone(),
                    line,
                    est_w_cm: fmt2(w1),
                    est_h_cm: fmt2(h1),
                    span,
                    pos,
                    width,
                    action: action.to_string(),
                    reason,
                });
                diagram_idx += 1;
            }
            MdKind::Directive(a) => {
                let (attrs, _) = parse_attrs(&a, &format!("table #{table_idx}"), line)?;
                if attrs.span.is_some() || attrs.pos.is_some() || attrs.width.is_some() || attrs.captionpos.is_some() {
                    pending_table = Some((attrs, line));
                }
            }
            MdKind::Table(rows) => {
                // Compat (0.13.3): the weaver auto-captions uncaptioned
                // tables, so the advisor measures them all — caption
                // text never enters the geometry.
                let (tattrs, dline) = pending_table.take().map(|(a, l)| (a, l)).unwrap_or((crate::doc::ElemAttrs::default(), line));
                let (w1, h1) = measure_table(&rows);
                let cur_span = tattrs.span.map(|s| span_str(&s).to_string()).unwrap_or_else(|| "default".to_string());
                let cur_pos = tattrs.pos.map(|s| pos_str(&s).to_string()).unwrap_or_else(|| "default".to_string());
                let (mut span, mut pos, width, mut reason) = suggest_for(p, "table", w1, h1, &cur_span, &cur_pos, false, 0.0, false);
                // The fit ladder via the shared decision: same inputs,
                // same gate as the weaver, so the suggestion and the
                // output agree before and after `--apply`. `stacked`
                // reports whether estimate/SE stacking changed the
                // worst token (the PLOS-original trick).
                {
                    use crate::table::{
                        decide_table, is_sep, split_row, worst_stacked_cm, worst_token_cm, TableFit,
                        TableLevel,
                    };
                    let data: Vec<Vec<String>> = rows
                        .iter()
                        .filter(|r| !is_sep(r))
                        .map(|r| split_row(r))
                        .collect();
                    let ncols = data.iter().map(|r| r.len()).max().unwrap_or(1);
                    let raw_worst = worst_token_cm(&data);
                    let cur_wide = span == "wide";
                    let on = cfg.tables.compact_tables;
                    // Same geometry the weaver builds (`Config::geometry`,
                    // i.e. the document's own page after I-02), so a
                    // suggestion never names a span the output will not
                    // take.
                    let geo = cfg.geometry();
                    let fit = TableFit {
                        col_cm: geo.column_cm,
                        text_cm: geo.textwidth_cm,
                        textheight_cm: geo.textheight_cm,
                        columns: geo.columns,
                        arraystretch: cfg.tables.arraystretch,
                        landscape: cfg.tables.landscape,
                        span_steps: cfg.tables.span_steps,
                    };
                    let page = (p.textheight_cm - 1.0).max(1.0);
                    // The weaver's own decision: same knob, same
                    // `auto_adapt`, same geometry. A `plan` here is the
                    // TeX that comes out, so the reason can never name a
                    // rung the build does not take (I-05).
                    let plan = decide_table(
                        &fit,
                        cur_wide,
                        ncols,
                        data.clone(),
                        on,
                        p.here_max_cm,
                        page,
                        p.auto_adapt,
                    );
                    // Advisory twin with `compact_tables` forced on:
                    // names the opt-in *only* when it would change
                    // something.
                    let adv = decide_table(&fit, cur_wide, ncols, data, true, p.here_max_cm, page, p.auto_adapt);
                    let stacked = worst_stacked_cm(&plan.data) < raw_worst;
                    let worst = worst_stacked_cm(&plan.data);
                    let share = plan.shape.span_cm(&fit) / ncols as f64;
                    let stack_note = if stacked { ", stacked estimate/SE cells" } else { "" };
                    if plan.shape.landscape {
                        // A table no upright span holds: a real
                        // landscape page, never a rotated float.
                        span = if cfg.document.columns > 1 { "wide" } else { "column" }.to_string();
                        pos = "page".to_string();
                        reason.push_str(&format!(
                            "; no upright span holds it (worst token {worst:.2}cm vs {:.2}cm column share{stack_note}): weaver sets it {} on a landscape page ({:.1}cm wide)",
                            p.column_cm / ncols as f64,
                            plan.level().size_tex(),
                            p.textheight_cm
                        ));
                    } else if plan.span_cols() > 1 {
                        span = "wide".to_string();
                        if pos == "force" || pos == "here" {
                            pos = "top".to_string();
                            reason.push_str("; in-flow pin illegal on wide floats: floats top");
                        }
                        reason.push_str(&format!(
                            "; the column cannot hold it (worst token {worst:.2}cm vs {:.2}cm column share{stack_note}): weaver spans {} of {} text columns at {}",
                            p.column_cm / ncols as f64,
                            plan.span_cols(),
                            cfg.document.columns.max(1),
                            plan.level().size_tex()
                        ));
                    } else {
                        match plan.level() {
                            TableLevel::Fit => {
                                if stacked {
                                    reason.push_str(&format!(
                                        "; stacked estimate/SE cells (worst {raw_worst:.2}cm -> {worst:.2}cm): fits upright at full size"
                                    ));
                                }
                            }
                            TableLevel::Compact => reason.push_str(&format!(
                                "; upright is tight (worst token {worst:.2}cm vs {share:.2}cm share{stack_note}): weaver sets footnotesize"
                            )),
                            TableLevel::Tiny => reason.push_str(&format!(
                                "; upright is very tight (worst token {worst:.2}cm vs {share:.2}cm share{stack_note}): weaver sets scriptsize (PLOS-original density)"
                            )),
                        }
                    }
                    // A table the ladder had to promote cannot keep an
                    // in-flow pin: `[H]` only holds a column float.
                    if plan.tall && (pos == "force" || pos == "here") {
                        pos = "top".to_string();
                        reason.push_str(&format!(
                            "; too tall to pin in-flow ({:.1}cm budget): floats top",
                            p.here_max_cm
                        ));
                    }
                    // Knob off and it would change something: name the
                    // opt-in. When the build already takes that rung
                    // without it (`auto_adapt` saw the same need), the
                    // suggestion is silent — it used to advertise a
                    // landscape page the build had already taken (I-05).
                    let knob_matters = adv.shape != plan.shape || adv.chunks != plan.chunks;
                    if !on && knob_matters {
                        let adv_kind = if adv.shape.landscape {
                            "take a landscape page".to_string()
                        } else if adv.span_cols() > 1 {
                            format!("span {} of {} text columns", adv.span_cols(), cfg.document.columns.max(1))
                        } else {
                            match adv.level() {
                                TableLevel::Fit => "keep the span".to_string(),
                                TableLevel::Compact | TableLevel::Tiny => {
                                    format!("set {} upright", adv.level().size_tex())
                                }
                            }
                        };
                        reason.push_str(&format!(
                            "; set [tables] compact_tables = true to {adv_kind} automatically"
                        ));
                    }
                }
                tail_page(p, &mut span, &mut pos, &mut reason, total_prose, seen_prose);
                reason.push_str(&late_note(p, &span, prose_lines));
                reason.push_str(&queue_note(&span, &mut wides));
                prose_lines = 0;
                let action = if cur_span == span && cur_pos == pos { "keep" } else { "change" };
                out.push(Suggestion {
                    index: table_idx,
                    kind: "table".to_string(),
                    key: format!("table-{table_idx}"),
                    line: dline,
                    est_w_cm: fmt2(w1),
                    est_h_cm: fmt2(h1),
                    span,
                    pos,
                    width,
                    action: action.to_string(),
                    reason,
                });
                table_idx += 1;
            }
            _ => {}
        }
    }
    // Plots ride the caller's hook (`plot_insert_before`), not md
    // fences: measured here, applied by the caller via `plot_attrs`.
    // The registry second element decides the kind: preset JSON
    // (`kind: bar|line`) measures like a diagram; anything else is
    // an external PDF (the showcase shape) and keeps hand attrs.
    for (key, preset_src) in &spec.plots {
        let is_preset = serde_json::from_str::<serde_json::Value>(preset_src)
            .ok()
            .and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(|s| s.to_string()))
            .map(|k| k == "bar" || k == "line")
            .unwrap_or(false);
        let kind = if is_preset { "plot" } else { "picture" };
        let (w1, h1) = if is_preset {
            measure_plot(preset_src, p.column_cm)
        } else {
            (0.0, 0.0)
        };
        let cur = spec.plot_attrs.get(key).map(|s| s.as_str()).unwrap_or("");
        let (cur_span, cur_pos, cur_width) = crate::pipeline::parse_loose_attrs(cur);
        let (span, pos, width, reason) = if is_preset {
            suggest_for(p, "plot", w1, h1, &cur_span, &cur_pos, false, 0.0, false)
        } else {
            // External plot PDF: same keep-rule as pictures, but the
            // caller applies it through `plot_attrs`, not fences.
            (
                cur_span.clone(),
                cur_pos.clone(),
                cur_width,
                "external plot PDF: size unknown, caller-owned plot_attrs stand".to_string(),
            )
        };
        let same_width = match (cur_width, width) {
            (None, None) => true,
            (Some(a), Some(w)) => (a - w).abs() < 0.005,
            _ => false,
        };
        let action = if cur_span == span && cur_pos == pos && same_width { "keep" } else { "change" };
        out.push(Suggestion {
            index: out.len(),
            kind: kind.to_string(),
            key: key.clone(),
            line: 0,
            est_w_cm: fmt2(w1),
            est_h_cm: fmt2(h1),
            span,
            pos,
            width,
            action: action.to_string(),
            reason,
        });
    }
    crate::notes::clear();
    Ok(out)
}

/// Spread-the-fences note: the third and later `wide` floats since
/// the section heading queue behind each other on scarce page tops
/// and pile toward the document end. Counts through `wides` (the
/// caller resets it per section); advisory like `late_note`.
fn queue_note(span: &str, wides: &mut usize) -> String {
    if span == "wide" {
        *wides += 1;
        if *wides >= 3 {
            return format!(
                "; wide float #{wides} since the section heading — page tops queue behind each other: spread the fences across sections (move above section prose)"
            );
        }
    }
    String::new()
}

/// Tail-page override: a `wide`+`top` float with fewer than
/// `tail_lines` body prose lines remaining takes a dedicated page.
/// No downstream tops are left (it would pile at the document end),
/// and a still-pending float meeting `\FloatBarrier` ejects the
/// column — the placeins eject strands a half-empty column behind
/// it, the exact void this rule prevents. Float pages never strand
/// columns: text flows past them. Skipped in prose-free manuscripts
/// (B1 stubs), where there is no discussing text to stay near.
fn tail_page(p: &LayoutPolicy, span: &mut String, pos: &mut String, reason: &mut String, total_prose: usize, seen_prose: usize) {
    if span == "wide" && pos == "top" && total_prose > 0 {
        let remaining = total_prose.saturating_sub(seen_prose);
        if remaining < p.tail_lines {
            *pos = "page".to_string();
            reason.push_str(&format!(
                "; tail float ({remaining} prose lines remain in the body): no downstream tops left -> dedicated page stays adjacent instead of piling at the end"
            ));
        }
    }
}

/// Move-the-fence note: a `wide` float declared after a wall of
/// prose strands a trailing page (page-top floats need a top at or
/// after their declaration). Advisory — the engine never reorders,
/// it only names the fix.
fn late_note(p: &LayoutPolicy, span: &str, prose_lines: usize) -> String {
    if span == "wide" && prose_lines > p.late_wide_lines {
        format!(
            "; declared {prose_lines} prose lines into the section — likely strands a trailing page: move the fence above the prose (right after the section heading)"
        )
    } else {
        String::new()
    }
}

/// JSON envelope for the Python side.
pub fn suggest_layout_json(md_text: &str, toml_src: &str, spec: &BuildSpec) -> Result<String, Error> {
    let suggs = suggest_layout(md_text, toml_src, spec)?;
    serde_json::to_string(&suggs).map_err(|e| Error::new(format!("layout json: {e}"), 1, String::new()))
}

// ────────────────────────────────────────────────────────────────
// report / apply (stage R1: the Markdown rewriting lives here)
// ────────────────────────────────────────────────────────────────

/// One suggestion as the host hands it back: `suggest`'s own JSON,
/// possibly hand-built. Missing scalars default so the documented
/// minimal shape (`kind`/`index`/`action`/`span`/`pos`/`width`) works
/// for `apply`.
#[derive(Debug, Clone, Deserialize)]
pub struct SuggestionIn {
    pub index: usize,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub line: usize,
    #[serde(default)]
    pub est_w_cm: f64,
    #[serde(default)]
    pub est_h_cm: f64,
    #[serde(default)]
    pub span: String,
    #[serde(default)]
    pub pos: String,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub reason: String,
}

fn suggestions_from_json(json: &str) -> Result<Vec<SuggestionIn>, Error> {
    serde_json::from_str(json).map_err(|e| {
        Error::data(format!("layout suggestions: {e}"), json.to_string())
    })
}

/// `width=0.80` suffix, or empty at natural size.
fn width_suffix(s: &SuggestionIn) -> String {
    match s.width {
        Some(w) => format!(" width={w:.2}"),
        None => String::new(),
    }
}

/// The new `{...}` payload for one fence: span, pos, width.
fn fence_attr_line(s: &SuggestionIn) -> String {
    format!("span={} pos={}{}", s.span, s.pos, width_suffix(s))
}

/// One human-readable line per suggestion (empty list → empty text).
pub fn layout_report(suggestions_json: &str) -> Result<String, Error> {
    let lines: Vec<String> = suggestions_from_json(suggestions_json)?
        .iter()
        .map(|s| {
            format!(
                "{} #{} ({}, line {}): est {:.1}x{:.1}cm -> {}+{}{} [{}]: {}",
                s.kind,
                s.index,
                s.key,
                s.line,
                s.est_w_cm,
                s.est_h_cm,
                s.span,
                s.pos,
                width_suffix(s),
                s.action,
                s.reason
            )
        })
        .collect();
    Ok(lines.join("\n"))
}

/// Preserve a `captionpos` token from the old attr string: it is a
/// caption convention, not a placement, so `apply` never drops it.
fn keep_captionpos(old_attrs: &str) -> String {
    for tok in old_attrs.split_whitespace() {
        if tok.starts_with("captionpos") {
            return format!(" {tok}");
        }
    }
    String::new()
}

/// Everything before the first `{` (the whole line when absent).
fn head_of(line: &str) -> &str {
    match line.find('{') {
        Some(a) => &line[..a],
        None => line,
    }
}

/// The attr payload of a brace block: first `{` to last `}`.
fn inner_of(line: &str) -> &str {
    match (line.find('{'), line.rfind('}')) {
        (Some(a), Some(b)) if a < b => &line[a + 1..b],
        _ => "",
    }
}

/// Replace the `{...}` attr block of a ```mermaid fence line.
fn rewrite_fence(line: &str, s: &SuggestionIn) -> String {
    let new_attrs = format!("{}{}", fence_attr_line(s), keep_captionpos(inner_of(line)));
    format!("{}{{{new_attrs}}}", head_of(line))
}

/// The attr payload for one table, keeping the directive's captionpos.
fn table_attrs(s: &SuggestionIn, directive_line: &str) -> String {
    let old = if directive_line.is_empty() {
        ""
    } else {
        inner_of(directive_line)
    };
    format!("{}{}", fence_attr_line(s), keep_captionpos(old))
}

/// Replace the attr block of an existing `%% table` directive.
fn rewrite_directive(line: &str, new_attrs: &str) -> String {
    format!("{}{{{new_attrs}}}", head_of(line))
}

/// Rewrite fence attrs for `change` suggestions: mermaid fences by
/// ordinal, tables by ordinal via their pending `%% table` directive
/// (inserted when missing). Returns `(new_md, n_changed)`. Plots ride
/// the caller's hook, not md fences, so plot suggestions are
/// report-only.
pub fn apply_layout(md_text: &str, suggestions_json: &str) -> Result<(String, usize), Error> {
    use std::collections::HashMap;

    let suggestions = suggestions_from_json(suggestions_json)?;
    let mut by_kind: HashMap<&str, HashMap<usize, &SuggestionIn>> = HashMap::new();
    for s in &suggestions {
        if s.action == "change" && (s.kind == "diagram" || s.kind == "table") {
            by_kind.entry(s.kind.as_str()).or_default().insert(s.index, s);
        }
    }
    if by_kind.is_empty() {
        return Ok((md_text.to_string(), 0));
    }
    let lookup = |kind: &str, index: usize| -> Option<&SuggestionIn> {
        by_kind.get(kind).and_then(|m| m.get(&index)).copied()
    };

    let lines: Vec<&str> = md_text.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut n_changed = 0usize;
    let mut mermaid_seen = 0usize;
    let mut table_seen = 0usize;
    let mut pending_directive: Option<usize> = None;
    let mut i = 0usize;
    while i < lines.len() {
        let ln = lines[i];
        let stripped = ln.trim();
        if stripped.starts_with("```mermaid") {
            let mut line = ln.to_string();
            if let Some(s) = lookup("diagram", mermaid_seen) {
                line = rewrite_fence(ln, s);
                n_changed += 1;
            }
            mermaid_seen += 1;
            out.push(line);
            i += 1;
            continue;
        }
        if stripped.starts_with("%% table") {
            pending_directive = Some(out.len());
            out.push(ln.to_string());
            i += 1;
            continue;
        }
        if stripped.starts_with('|') {
            // Table block start: the previous out-line is not a row.
            let prev_is_row = out
                .last()
                .map(|l| l.trim().starts_with('|'))
                .unwrap_or(false);
            if !prev_is_row {
                // Attach or insert this table's directive.
                let s = lookup("table", table_seen);
                table_seen += 1;
                match s {
                    None => pending_directive = None,
                    Some(s) => {
                        let new_attrs = table_attrs(
                            s,
                            pending_directive
                                .map(|p| out[p].as_str())
                                .unwrap_or(""),
                        );
                        match pending_directive {
                            Some(p) => {
                                let old = out[p].clone();
                                out[p] = rewrite_directive(&old, &new_attrs);
                            }
                            None => out.push(format!("%% table {{{new_attrs}}}")),
                        }
                        n_changed += 1;
                        pending_directive = None;
                    }
                }
            }
            out.push(ln.to_string());
            i += 1;
            continue;
        }
        out.push(ln.to_string());
        i += 1;
    }
    Ok((out.join("\n"), n_changed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pol() -> LayoutPolicy {
        LayoutPolicy {
            textheight_cm: 23.0,
            column_cm: 8.9,
            textwidth_cm: 17.8,
            columns: 2,
            caption_cm: 1.0,
            here_max_cm: 7.0,
            page_frac: 0.6,
            min_width: 0.4,
            wide_ratio: 1.25,
            lead_bonus_cm: 1.0,
            late_wide_lines: 15,
            top_frac: 0.7,
            tail_lines: 10,
            auto_adapt: true,
        }
    }

    /// `suggest_for` with the two-column IEEE policy and no declared
    /// wide span (the shape most tests pin).
    fn sug(
        kind: &str,
        w1: f64,
        h1: f64,
        span: &str,
        pos: &str,
        lead: bool,
        floor: f64,
    ) -> (String, String, Option<f64>, String) {
        suggest_for(&pol(), kind, w1, h1, span, pos, lead, floor, false)
    }

    /// One-column document: `\textwidth == \columnwidth`, no wide span.
    fn one_col() -> LayoutPolicy {
        LayoutPolicy {
            column_cm: 12.65,
            textwidth_cm: 12.65,
            textheight_cm: 19.03,
            columns: 1,
            ..pol()
        }
    }

    #[test]
    fn scanner_reads_node_coords_not_ids() {
        let tikz = "\\node (A) at (0.0,0.0) {x};\n\\draw[->] (0.0,0.0) -- (4.2,-2.4) {};\n";
        let b = tikz_bbox(tikz).unwrap();
        assert_eq!(b, (0.0, -2.4, 4.2, 0.0), "got {b:?}");
    }

    #[test]
    fn scanner_skips_axis_cs_and_empty() {
        let tikz = "\\begin{axis}\n\\addplot coordinates {(axis cs:1,2)};\n\\end{axis}\n";
        assert!(tikz_bbox(tikz).is_none(), "data coords are not TikZ cm");
        assert!(tikz_bbox("no coords here").is_none());
    }

    #[test]
    fn diagram_measure_matches_known_grid() {
        // Fork on the 4.2 rank grid: siblings share a rank (side by
        // side), the chain drops one rank. Ranks are stacked on their
        // real box heights now, so two one-line rows are 1.3cm apart
        // (2 * 0.45 + MIN_GAP), plus the y margins.
        let src = "graph TD\na[x]-->b[y]\na-->c[z]";
        let (w, h, _) = measure_diagram(src, 1).unwrap();
        assert!((w - (4.2 + 2.0 * TIKZ_MARGIN_X)).abs() < 0.05, "w={w}");
        let pitch = 2.0 * crate::layout::NODE_HALF_H + crate::layout::MIN_GAP_CM;
        assert!((h - (pitch + 2.0 * TIKZ_MARGIN_Y)).abs() < 0.05, "h={h} pitch={pitch}");
    }

    #[test]
    fn table_measure_pins_numbers() {
        let rows = vec![
            "| A | B |".to_string(),
            "|--|--|".to_string(),
            "| `x_y` | 3 |".to_string(),
        ];
        let (w, h) = measure_table(&rows);
        // Raw cells keep backticks: col0 widest is "`x_y`" (5 chars),
        // col1 widest is 1 char -> (5+1)*0.11+0.6.
        assert!((w - (6.0 * TABLE_CHAR_CM + TABLE_CHROME_CM)).abs() < 1e-9, "w={w}");
        // header + one data row.
        assert!((h - (TABLE_HEAD_CM + 2.0 * TABLE_ROW_CM)).abs() < 1e-9, "h={h}");
    }

    #[test]
    fn short_table_pins_force() {
        let (span, pos, width, _) = sug("table", 6.0, 4.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "force"), "short table pins");
        assert!(width.is_none());
    }

    #[test]
    fn late_wide_table_names_the_fix() {
        // Pure policy knows nothing of prose: the note is walk state.
        assert_eq!(late_note(&pol(), "wide", 20), "; declared 20 prose lines into the section — likely strands a trailing page: move the fence above the prose (right after the section heading)");
        assert!(late_note(&pol(), "wide", 3).is_empty());
        assert!(late_note(&pol(), "column", 20).is_empty());
    }

    #[test]
    fn wide_table_floats_top() {
        let (span, pos, _, reason) = sug("table", 13.8, 5.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "top"));
        assert!(reason.contains("13.8"), "numbers in reason: {reason}");
    }

    #[test]
    fn tall_wide_table_takes_page_not_top() {
        // 24 rows ≈ 13.9cm + caption: fits the 16.1cm top budget.
        let (span, pos, _, _) = sug("table", 14.0, 13.9, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "top"));
        // 41 rows ≈ 23.2cm + caption: [t] cannot hold it — [t]
        // would strand it (and its queue) at the document end.
        let (span, pos, _, reason) = sug("table", 14.0, 23.2, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "page"));
        assert!(reason.contains("page-top budget"), "names the trap: {reason}");
    }

    #[test]
    fn overtall_column_table_takes_page_not_force() {
        // Taller than the text height: [H] would blast through.
        let (span, pos, _, reason) = sug("table", 6.0, 24.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "page"));
        assert!(reason.contains("[H]"), "names the breakage: {reason}");
        // A normal tall-but-fitting column table still pins.
        let (span, pos, _, _) = sug("table", 6.0, 12.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "force"));
    }

    #[test]
    fn lead_wide_tall_diagram_escapes_to_page() {
        // Lead 30cm-wide, 28cm-tall diagram: pre-empt skips leads,
        // the width escape shrinks to 0.58 but 17.2cm still exceeds
        // the top budget — dedicated page, not an unholdable top.
        let (span, pos, _, reason) =
            sug("diagram", 30.0, 28.0, "default", "default", true, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "page"));
        assert!(reason.contains("page-top budget"), "named: {reason}");
    }

    #[test]
    fn tail_page_overrides_top_only_near_body_end() {
        let mut span = "wide".to_string();
        let mut pos = "top".to_string();
        let mut reason = String::from("overflows, floats top");
        // 9 of 100 prose lines seen: plenty of tops ahead, untouched.
        tail_page(&pol(), &mut span, &mut pos, &mut reason, 100, 9);
        assert_eq!(pos.as_str(), "top");
        // 95 of 100 seen: no downstream tops left -> page.
        tail_page(&pol(), &mut span, &mut pos, &mut reason, 100, 95);
        assert_eq!(pos.as_str(), "page");
        assert!(reason.contains("tail float"), "named: {reason}");
        // Column floats never eject: untouched at the tail.
        let mut span = "column".to_string();
        let mut pos = "force".to_string();
        let mut reason = String::new();
        tail_page(&pol(), &mut span, &mut pos, &mut reason, 100, 99);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "force"));
        // Prose-free manuscripts (B1 stubs): no adjacency to
        // protect, pins stay exact.
        let mut span = "wide".to_string();
        let mut pos = "top".to_string();
        let mut reason = String::new();
        tail_page(&pol(), &mut span, &mut pos, &mut reason, 0, 0);
        assert_eq!(pos.as_str(), "top");
    }

    #[test]
    fn table_reason_describes_the_page_the_weaver_takes() {
        // I-05: `auto_adapt` alone reaches the landscape rung, so the
        // reason must name it — and must not sell `compact_tables` for
        // a rung the build takes without the knob.
        let head: Vec<String> = std::iter::once("L".to_string())
            .chain((1..=12).map(|i| format!("({i})")))
            .collect();
        let row: Vec<String> = std::iter::once("v".to_string())
            .chain(std::iter::repeat_n("-0.12345678".to_string(), 12))
            .collect();
        let md = format!(
            "# T\n\n## 1. Intro\n\n| {} |\n|{}|\n| {} |\n\nProse after the table.\n",
            head.join(" | "),
            vec!["---"; 13].join("|"),
            row.join(" | ")
        );
        let toml_src = "[document]\ncolumns = 1\n\n[layout]\nauto_adapt = true\n";
        let suggs = suggest_layout(&md, toml_src, &BuildSpec::default()).unwrap();
        let t = suggs.iter().find(|s| s.kind == "table").expect("table suggestion");
        assert!(t.reason.contains("on a landscape page"), "{}", t.reason);
        assert!(!t.reason.contains("landscape pages are off"), "{}", t.reason);
        assert!(!t.reason.contains("compact_tables"), "{}", t.reason);
        // The same table with the ladder switched off keeps its
        // declared shape, and only then does the knob matter.
        let off = "[document]\ncolumns = 1\n\n[layout]\nauto_adapt = false\n";
        let suggs = suggest_layout(&md, off, &BuildSpec::default()).unwrap();
        let t = suggs.iter().find(|s| s.kind == "table").expect("table suggestion");
        assert!(!t.reason.contains("on a landscape page"), "{}", t.reason);
        assert!(t.reason.contains("compact_tables = true"), "{}", t.reason);
    }

    #[test]
    fn queue_note_fires_on_third_wide() {
        let mut wides = 0usize;
        assert!(queue_note("column", &mut wides).is_empty());
        assert_eq!(wides, 0, "non-wide does not count");
        assert!(queue_note("wide", &mut wides).is_empty());
        assert!(queue_note("wide", &mut wides).is_empty());
        let third = queue_note("wide", &mut wides);
        assert!(third.contains("#3"), "counts: {third}");
        assert!(third.contains("spread the fences"), "names the fix: {third}");
    }

    #[test]
    fn tall_diagram_takes_page() {
        let (span, pos, width, _) = sug("diagram", 5.0, 16.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "page"));
        assert!(width.is_none(), "natural width fits the column");
    }

    #[test]
    fn short_diagram_shrinks_to_here() {
        // 17cm-wide pipeline: exact fit with headroom, height fits.
        let (span, pos, width, _) = sug("diagram", 17.0, 5.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "here"));
        assert_eq!(width, Some(0.51), "0.98*8.9/17 to 2dp");
    }

    #[test]
    fn plot_pins_force_and_fills_the_column() {
        // The emitters fill the given width, so a plot has no width to
        // suggest: `force` + no `width=` attr (`width=` would shrink a
        // plot that already fits).
        let (col, _, _) = (8.9, 0.0, 0.0);
        let (w1, h1) = measure_plot(&plot_preset(), col);
        assert!((w1 - col).abs() < 1e-9, "fills the column, got {w1}");
        assert!(h1 > 0.8 * col && h1 < col, "aspect height, got {h1}");
        let (span, pos, width, reason) = sug("plot", w1, h1, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "force"));
        assert!(width.is_none(), "nothing to shrink: {reason}");
        assert!(reason.contains("width=\\linewidth"), "named: {reason}");
    }

    #[test]
    fn plot_height_counts_the_below_legend_the_note_and_rotated_ticks() {
        let (_, bare) = measure_plot(&plot_preset(), 8.9);
        // One note line plus its gap.
        let (_, noted) = measure_plot(
            &serde_json::json!({"kind": "bar", "footnote": "source", "legend": "top-right"})
                .to_string(),
            8.9,
        );
        assert!((noted - (bare + 0.52)).abs() < 1e-9, "bare {bare}, noted {noted}");
        // Horizon labels cost a row; the default `auto` legend counts
        // the under-axis row because it may fall back there.
        let (_, both) = measure_plot(
            &serde_json::json!({
                "kind": "bar", "footnote": "source",
                "group_labels": ["scale 1 (640c/1520e)"],
            })
            .to_string(),
            8.9,
        );
        assert!(both > noted + LEGEND_BELOW_CM, "rotated ticks add depth: {both}");
    }

    /// A bare preset with a pinned legend, so the height arithmetic is
    /// exact (an absent/`auto` legend counts the under-axis row).
    fn plot_preset() -> String {
        serde_json::json!({
            "kind": "bar", "title": "t", "ylabel": "y", "legend": "top-right",
        })
        .to_string()
    }

    #[test]
    fn picture_keeps_hand_attrs() {
        let (span, pos, width, reason) = sug("picture", 0.0, 0.0, "wide", "top", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "top"));
        assert!(width.is_none());
        assert!(reason.contains("unknown"), "got: {reason}");
    }

    #[test]
    fn node_labels_parse_placed_only() {
        let tikz = "  \\node (A) at (0.0,0.0) [box] {Caller};\n  \\node (B) at (3.5,0.0) [box] {TeX engine};\n  \\draw[->] (0.0,0.0) -- (3.5,0.0) \\node[midway,above] {go};\n";
        let nodes = node_labels(tikz);
        assert_eq!(nodes.len(), 2, "edge label excluded, got {nodes:?}");
        assert_eq!((nodes[0].0, nodes[0].1, nodes[0].2), (0.0, 0.0, 6));
        assert_eq!((nodes[1].0, nodes[1].1, nodes[1].2), (3.5, 0.0, 10));
        // One line: the historical half-height, unchanged.
        assert!((nodes[0].3 - crate::layout::NODE_HALF_H).abs() < 1e-9);
    }

    #[test]
    fn crowd_floor_math() {
        // (9+10)/2 chars * 0.21 / 3.5 = 0.57: the showcase pair.
        let f = crowd_floor(&[(0.0, 0.0, 9, 0.45), (3.5, 0.0, 10, 0.45)]);
        assert!((f - 0.57).abs() < 0.015, "f={f}");
        // Vertical stacks never collide.
        assert_eq!(crowd_floor(&[(0.0, 0.0, 20, 0.45), (0.0, -2.4, 20, 0.45)]), 0.0);
        // Far ranks excluded.
        assert_eq!(crowd_floor(&[(0.0, 0.0, 30, 0.45), (8.4, 0.0, 30, 0.45)]), 0.0);
    }

    #[test]
    fn floor_binds_over_fit() {
        // 17cm content, fit 0.51, floor 0.57: floor wins under the cap.
        let (span, pos, width, reason) =
            sug("diagram", 17.0, 5.0, "default", "default", false, 0.57);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "here"));
        assert_eq!(width, Some(0.57), "floor binds: {reason}");
        assert!(reason.contains("floor 0.57"), "named: {reason}");
    }

    #[test]
    fn floor_capped_with_warning() {
        // Floor 0.90 exceeds 1.15x fit (0.59): fit wins, flagged.
        let (_, _, width, reason) =
            sug("diagram", 17.0, 5.0, "default", "default", false, 0.90);
        assert_eq!(width, Some(0.59), "capped: {reason}");
        assert!(reason.contains("crowding risk remains"), "flagged: {reason}");
    }

    #[test]
    fn oversize_diagram_escapes_wide() {
        let (span, pos, _, _) = sug("diagram", 30.0, 4.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "top"));
    }

    #[test]
    fn declared_wide_diagram_takes_the_text_width() {
        // I-03: 12cm of content in a 8.9cm column, and the document
        // declares diagrams `wide` -> figure*, not a shrink into one
        // column (12 < 1.15 * 8.9 = 10.2 was the old behaviour).
        let (span, pos, width, reason) = suggest_for(
            &pol(), "diagram", 12.0, 4.0, "wide", "default", false, 0.0, true,
        );
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "top"), "{reason}");
        assert!(width.is_none(), "12cm fits the 17.8cm text width: {width:?}");
        assert!(reason.contains("gives diagrams the text width"), "{reason}");
        // 22.9cm still overflows the text width: the wide float scales
        // to 0.98 * 17.8 / 22.9 = 0.76 and reports it.
        let (span, pos, width, _) = suggest_for(
            &pol(), "diagram", 22.9, 6.0, "wide", "default", false, 0.0, true,
        );
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "top"));
        assert_eq!(width, Some(0.76), "fit to the text width");
    }

    #[test]
    fn declared_wide_keeps_a_diagram_that_fits_one_column() {
        // 8cm fits the column: the declared span never widens a float
        // that sets fine where it is.
        let (span, pos, width, _) = suggest_for(
            &pol(), "diagram", 8.0, 4.0, "wide", "default", false, 0.0, true,
        );
        assert_eq!((span.as_str(), pos.as_str()), ("column", "here"));
        assert!(width.is_none());
        // 10cm is over the column but inside the 1.15x slop: shrink
        // (the slop keeps diagrams that trim to fit upright).
        let (span, pos, width, _) = suggest_for(
            &pol(), "diagram", 10.0, 4.0, "wide", "default", false, 0.0, true,
        );
        assert_eq!((span.as_str(), pos.as_str()), ("column", "here"));
        assert_eq!(width, Some(0.87), "0.98 * 8.9 / 10");
        // The same 12cm without a declared wide span still shrinks.
        let (span, _, width, _) = sug("diagram", 12.0, 4.0, "default", "default", false, 0.0);
        assert_eq!(span.as_str(), "column");
        assert_eq!(width, Some(0.73));
    }

    #[test]
    fn declared_wide_tall_diagram_takes_a_wide_page() {
        // 28cm tall scaled to 0.76 is 21.3cm: no page top holds it, so
        // the wide float takes a dedicated page instead of a column
        // page at natural size.
        let (span, pos, width, reason) = suggest_for(
            &pol(), "diagram", 22.9, 28.0, "wide", "default", false, 0.0, true,
        );
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "page"), "{reason}");
        assert_eq!(width, Some(0.76));
        assert!(reason.contains("page-top budget"), "{reason}");
    }

    #[test]
    fn one_column_never_goes_wide() {
        // I-02: `\textwidth == \columnwidth` — a `figure*` would span
        // the same measure, and `article` only takes it at a page top.
        let (span, pos, width, reason) = suggest_for(
            &one_col(), "diagram", 17.0, 5.0, "wide", "default", false, 0.0, true,
        );
        assert_eq!((span.as_str(), pos.as_str()), ("column", "here"), "{reason}");
        assert_eq!(width, Some(0.73), "0.98 * 12.65 / 17");
        // Tables likewise: the wide ladder rung does not exist.
        let (span, pos, _, _) = suggest_for(
            &one_col(), "table", 13.1, 3.5, "default", "default", false, 0.0, false,
        );
        assert_eq!((span.as_str(), pos.as_str()), ("column", "force"));
        // And no escape hatch: content wider than any readable width
        // still shrinks to the one column instead of overflowing it.
        let (span, _, width, _) = suggest_for(
            &one_col(), "diagram", 40.0, 5.0, "default", "default", false, 0.0, false,
        );
        assert_eq!(span.as_str(), "column");
        assert_eq!(width, Some(0.31), "fit wins over min_width=0.4");
    }

    #[test]
    fn page_tall_preempts_before_shrink() {
        // 30cm wide AND 20cm tall: the wide escape would float it top,
        // but page-tall content takes a dedicated page before shrinking.
        let (span, pos, width, reason) =
            sug("diagram", 30.0, 20.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "page"));
        assert!(width.is_none(), "pre-empt keeps natural size: {width:?}");
        assert!(reason.contains("pre-empt"), "named: {reason}");
        // Section leads stay exempt (fresh-column odds decide below).
        let (_, pos_lead, _, _) =
            sug("diagram", 5.4, 13.0, "default", "default", true, 0.0);
        assert_eq!(pos_lead.as_str(), "here");
    }

    #[test]
    fn section_lead_gets_inflow_bonus() {
        // 13cm content: non-lead trips the tall pre-empt (14 > 13.8)
        // and shrinks past the floor; the lead fits on the bonus.
        let (_, pos_lead, w_lead, _) = sug("diagram", 5.4, 13.0, "default", "default", true, 0.0);
        let (_, pos_plain, w_plain, _) = sug("diagram", 5.4, 13.0, "default", "default", false, 0.0);
        assert_eq!(pos_lead.as_str(), "here", "lead stays in-flow");
        assert!(w_lead.is_none(), "lead never shrinks for height: {w_lead:?}");
        assert_eq!(pos_plain.as_str(), "page", "non-lead exiled");
        assert!(w_plain.is_none(), "page floats keep natural size: {w_plain:?}");

        // Narrow + short non-lead: in-flow, natural.
        let (span, pos, width, _) = sug("diagram", 5.0, 3.0, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "here"));
        assert!(width.is_none());
    }

    #[test]
    fn wide_ratio_forgives_slight_overflow() {
        // 9.5cm est in an 8.9cm column: wraps fine, stays column.
        let (span, pos, _, _) = sug("table", 9.5, 3.5, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("column", "force"));
        // 13.1cm est is clearly wider: earns the full width.
        let (span, pos, _, _) = sug("table", 13.1, 3.5, "default", "default", false, 0.0);
        assert_eq!((span.as_str(), pos.as_str()), ("wide", "top"));
    }

    #[test]
    fn wide_labels_widen_the_measurement() {
        // The collision pass spreads a wide rank past the layered
        // 4.2cm pitch, so the measured width has to follow the label
        // boxes, not just the coordinates, or the shrunk float would
        // clip the very labels the pass made room for.
        let wide = "graph TD\na[quarterly revenue by region and channel]-->d[merge]\nb[quarterly margin by segment and quarter]-->d";
        let plain = "graph TD\na[x]-->d[y]\nb[z]-->d";
        let (w, h, _) = measure_diagram(wide, 1).unwrap();
        let (plain_w, _, _) = measure_diagram(plain, 1).unwrap();
        assert!(w > plain_w + 8.0, "wider rank measured: {w} vs {plain_w}");
        assert!(h > 0.0, "height still measured: {h}");
        // A clean graph keeps the historical estimate to the byte.
        assert!((plain_w - (4.2 + 2.0 * TIKZ_MARGIN_X)).abs() < 1e-9, "plain: {plain_w}");
    }

    // ── stage R1: report / apply (the Markdown rewriting) ────────

    /// A full suggestion, as `suggest_layout` emits it.
    fn sugg(kind: &str, index: usize, span: &str, pos: &str, width: Option<f64>) -> String {
        let w = match width {
            Some(v) => v.to_string(),
            None => "null".to_string(),
        };
        format!(
            r#"{{"index": {index}, "kind": "{kind}", "key": "k{index}", "line": {},
                 "est_w_cm": 8.24, "est_h_cm": 12.0, "span": "{span}", "pos": "{pos}",
                 "width": {w}, "action": "change", "reason": "est 8.2x12.0cm"}}"#,
            3 + index
        )
    }

    #[test]
    fn report_is_one_line_per_suggestion() {
        let json = format!(
            "[{}, {}]",
            sugg("diagram", 0, "column", "here", None),
            sugg("table", 1, "wide", "top", Some(0.8))
        );
        let got = layout_report(&json).unwrap();
        assert_eq!(got.lines().count(), 2, "{got}");
        assert_eq!(
            got.lines().next().unwrap(),
            "diagram #0 (k0, line 3): est 8.2x12.0cm -> column+here [change]: est 8.2x12.0cm"
        );
        assert!(got.lines().nth(1).unwrap().contains("wide+top width=0.80"), "{got}");
    }

    #[test]
    fn report_of_nothing_is_empty() {
        assert_eq!(layout_report("[]").unwrap(), "");
    }

    #[test]
    fn apply_rewrites_a_fence_and_keeps_captionpos() {
        let md = "# T\n\n```mermaid {span=column pos=here captionpos=top}\ngraph TD\na[x]-->b[y]\n```\n";
        let (new_md, n) = apply_layout(md, &format!("[{}]", sugg("diagram", 0, "wide", "page", None)))
            .unwrap();
        assert_eq!(n, 1);
        assert!(new_md.contains("```mermaid {span=wide pos=page captionpos=top}"), "{new_md}");
    }

    #[test]
    fn apply_inserts_a_missing_table_directive() {
        let md = "# T\n\n| A | B |\n|--|--|\n| 1 | 2 |\n";
        let (new_md, n) = apply_layout(md, &format!("[{}]", sugg("table", 0, "column", "force", None)))
            .unwrap();
        assert_eq!(n, 1);
        assert!(new_md.contains("%% table {span=column pos=force}\n| A | B |"), "{new_md}");
    }

    #[test]
    fn apply_rewrites_an_existing_directive_and_keeps_captionpos() {
        let md = "# T\n\n%% table {span=column pos=force captionpos=bottom}\n| A | B |\n|--|--|\n| 1 | 2 |\n";
        let (new_md, n) =
            apply_layout(md, &format!("[{}]", sugg("table", 0, "wide", "top", Some(0.8)))).unwrap();
        assert_eq!(n, 1);
        assert!(new_md.contains("%% table {span=wide pos=top width=0.80 captionpos=bottom}"), "{new_md}");
        assert_eq!(new_md.lines().filter(|l| l.starts_with("%% table")).count(), 1);
    }

    #[test]
    fn apply_touches_only_the_first_of_two_tables() {
        let md = "# T\n\n%% table {span=column pos=force}\n| A | B |\n|--|--|\n| 1 | 2 |\n\n| C | D |\n|--|--|\n| 3 | 4 |\n";
        let (new_md, n) = apply_layout(md, &format!("[{}]", sugg("table", 0, "wide", "page", None)))
            .unwrap();
        assert_eq!(n, 1);
        assert!(new_md.contains("%% table {span=wide pos=page}"), "{new_md}");
        // The second table stays bare: no second directive appears.
        assert_eq!(new_md.matches("%% table").count(), 1, "{new_md}");
    }

    #[test]
    fn apply_is_report_only_for_plots_and_noop_for_keeps() {
        let md = "# T\n\n```mermaid\ngraph TD\na[x]\n```\n";
        let plot = sugg("plot", 0, "wide", "page", None);
        let (new_md, n) = apply_layout(md, &format!("[{plot}]")).unwrap();
        assert_eq!((new_md.as_str(), n), (md, 0));
        let keep = sugg("diagram", 0, "wide", "page", None).replace("\"change\"", "\"keep\"");
        let (new_md, n) = apply_layout(md, &format!("[{keep}]")).unwrap();
        assert_eq!((new_md.as_str(), n), (md, 0));
    }
}
