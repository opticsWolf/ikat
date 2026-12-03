//! Data → pgfplots `tikzpicture`.
//!
//! Strategy note (see `docs/RESEARCH.md`): this module emits pgfplots
//! code directly instead of depending on the `pgfplots` crate or on
//! matplotlib. Rationale:
//!
//! - the paper range needed here is tiny (bar+whiskers, log-y, line
//!   plots with error bands, axis labels, source footnotes);
//! - direct emission gives byte-level control of IEEE-friendly output
//!   (no `~` in tick labels, `$\sim$` for approximations, exact
//!   `footnotesize` footnote style the paper already uses);
//! - figures compile in the document's own TeX run, so fonts always
//!   match — the whole point of dropping matplotlib.
//!
//! Layout doctrine (0.13.7): one width rule and one collision rule,
//! for every plot kind.
//!
//! - **Width.** The axis is sized by `width=` against the surrounding
//!   `\linewidth` (`PlotWidth`), never by a fixed dimension: inside a
//!   `figure` it fills the column, inside a `figure*` the text block.
//!   pgfplots' `width` covers the whole axis description, so the y
//!   label and the tick labels are reserved *inside* that width and
//!   the box takes whatever is left — no emitter-side glyph guess,
//!   and no `240pt` default leaving empty room beside the plot.
//! - **Collision.** Bars, whiskers, the legend box and the refline
//!   label are boxes; no two may intersect. The legend picks the
//!   first free corner at its own *measured* size (a one-row legend
//!   fits the top padding band, a two-row one usually does not), and
//!   the refline label takes the first free slot along its line: the
//!   ends above/below it, then a "shelf" lifted above whatever the
//!   text would cross. Estimates are centimetres converted through
//!   `COL_W_CM` (prints are columns; see the constants) and run
//!   generous — a too-wide box costs a slot, a too-narrow one costs
//!   the figure.
//!
//! Numeric formatting mirrors the paper's measured-data style:
//! plain decimal coordinates, no scientific notation (pgfplots would
//! reformat anyway on a log axis).

fn fmt_num(x: f64) -> String {
    if x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        // Trim float noise: 4 significant decimals, no trailing zeros.
        let s = format!("{x:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Axis-limit formatting: `fmt_num` rounds to 4 decimals, which turns
/// a small log-space floor into `0` — and `ymin=0` on a log axis with
/// `log origin=infty` drops every bar into the void. Keep the
/// exponent for anything a fixed-4 formatter would zero out.
fn fmt_coord(x: f64) -> String {
    if x.is_finite() && x != 0.0 && x.abs() < 1e-4 {
        format!("{x:e}")
    } else {
        fmt_num(x)
    }
}

fn esc_tick(s: &str) -> String {
    let s = s
        .replace('&', "\\&")
        .replace('%', "\\%")
        .replace('#', "\\#")
        .replace('_', "\\_");
    // Combining folds + precomposed extras (probe follow-up): the
    // gate allows them, so the tick emitter must render them.
    crate::unicode::transliterate_extra(&s).into_owned()
}

// ─── Width ────────────────────────────────────────────────────────

/// Narrowest plot the emitter accepts. Below this the labels crowd
/// the box into mush: an author decision, but still an error — a
/// silent clamp would ship an unreadable figure.
pub(crate) const MIN_W: f64 = 0.2;

/// Width of one plot as a fraction of the surrounding `\linewidth`.
/// `1.0` (`fill`, the default) means "as wide as the space you are
/// given, label room included" — see the module doctrine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlotWidth {
    frac: f64,
}

impl PlotWidth {
    /// Fill the available width (`width=\linewidth`).
    pub const FILL: PlotWidth = PlotWidth { frac: 1.0 };

    /// Validate a caller fraction (preset JSON, Python API).
    pub fn from_frac(frac: f64) -> Result<Self, crate::error::Error> {
        if frac.is_finite() && (MIN_W..=1.0).contains(&frac) {
            Ok(Self { frac })
        } else {
            Err(crate::error::Error::data(
                format!(
                    "plot width must be a fraction of \\linewidth in {MIN_W}..=1.0 (fill), got {frac}"
                ),
                format!("{frac}"),
            )
            .with_col(Some(1)))
        }
    }

    pub fn is_fill(&self) -> bool {
        self.frac > 0.999
    }

    /// Make room for something drawn *beside* the axis
    /// (`outside-right` legends): the axis gives up that much of the
    /// fill width, so the picture still ends at the given width.
    fn shrunk(&self, by: f64) -> Self {
        Self { frac: (self.frac - by).clamp(MIN_W, 1.0) }
    }

    /// The `width=` value, as a TeX dimension.
    pub fn tex(&self) -> String {
        if self.is_fill() {
            "\\linewidth".to_string()
        } else {
            format!("{}\\linewidth", fmt_num(self.frac))
        }
    }
}

// ─── Size model ───────────────────────────────────────────────────
//
// The emitter never sees rendered metrics, so the collision model
// works in centimetres converted through one reference column (the
// IEEE two-column width these figures print at). A wide float scales
// the whole picture, so the verdicts hold as fractions.

/// Reference printed width of one plot (cm) — an IEEEtran column.
const COL_W_CM: f64 = 8.6;
/// Inner axis box as a fraction of that column: `width=` hands ~20%
/// of the fill width to the y label and the tick labels.
const BOX_W_CM: f64 = 0.80 * COL_W_CM;
/// Inner box height: pgfplots' default height/width aspect (207/240),
/// less the title and the x tick labels.
const BOX_H_CM: f64 = 0.78 * (207.0 / 240.0) * COL_W_CM;
/// Data-range padding on both y sides. pgfplots' own default is 10%
/// of the range (measured: data 0.158--0.19 gave limits
/// 0.1548--0.1932), so writing it out explicitly reproduces the frame
/// the paper already prints while the collision model tests exactly
/// what is drawn.
const Y_PAD: f64 = 0.10;
/// Average glyph advance of `\footnotesize` text (cm). An 8pt Times
/// lowercase averages ~0.14cm; 0.16 keeps label boxes generous.
const FS_CHAR_CM: f64 = 0.16;
/// Tick labels are set at the document size, not the legend size: a
/// `\normalsize` glyph advance (cm) and one line's height. This is
/// what a `below` legend row has to clear, rotated 45°.
const TICK_CHAR_CM: f64 = 0.20;
const TICK_LINE_CM: f64 = 0.42;
/// Room `width=` already gives the y label and its tick labels (cm):
/// what a rotated x tick label can hang into before the picture grows.
const Y_LABEL_ROOM_CM: f64 = 0.9;
/// One legend row (cm): the sample image sets the height, not the
/// glyph — bar samples are taller than a text line.
const LEGEND_ROW_CM: f64 = 0.55;
/// Line sample + inner sep of one legend entry (cm).
const LEGEND_SAMPLE_CM: f64 = 0.85;
/// Air between a box and the axis edge (cm).
const BOX_PAD_CM: f64 = 0.12;
/// Inner sep of the drawn label plus a hair of air (cm).
const LABEL_PAD_CM: f64 = 0.10;
/// Height of one drawn label line (cm): `\footnotesize` baselineskip
/// plus the inner sep.
const LABEL_ROW_CM: f64 = 0.45;

/// A box in axis data coordinates (log-mapped for log-y: that is what
/// the eye compares).
type Rect = (f64, f64, f64, f64);

/// Axis geometry the collision model works in: the visual data range
/// plus the cm→axis-unit conversion through the reference column.
#[derive(Debug, Clone, Copy)]
struct Geom {
    vx0: f64,
    vx1: f64,
    vy0: f64,
    vy1: f64,
}

impl Geom {
    fn dx(&self) -> f64 {
        (self.vx1 - self.vx0).max(1e-9)
    }

    fn dy(&self) -> f64 {
        (self.vy1 - self.vy0).max(1e-9)
    }

    /// A horizontal centimetre estimate in axis units.
    fn w(&self, cm: f64) -> f64 {
        cm / BOX_W_CM * self.dx()
    }

    /// A vertical centimetre estimate in axis units.
    fn h(&self, cm: f64) -> f64 {
        cm / BOX_H_CM * self.dy()
    }

    fn mid_x(&self) -> f64 {
        0.5 * (self.vx0 + self.vx1)
    }

    /// Is the box drawn inside the axis (so nothing is clipped away)?
    fn holds(&self, r: Rect) -> bool {
        r.0 >= self.vx0 - 1e-9
            && r.2 <= self.vx1 + 1e-9
            && r.1 >= self.vy0 - 1e-9
            && r.3 <= self.vy1 + 1e-9
    }
}

/// Something drawn that a legend or a label must not cover: a line
/// segment or a filled rect, in visual axis coordinates.
#[derive(Debug, Clone, Copy)]
enum Obstacle {
    Seg(f64, f64, f64, f64),
    Bar(Rect),
}

impl Obstacle {
    fn hits(&self, r: Rect) -> bool {
        match *self {
            Obstacle::Seg(x1, y1, x2, y2) => seg_hits_rect(x1, y1, x2, y2, r),
            Obstacle::Bar(b) => rects_overlap(b, r),
        }
    }

    /// The obstacle's top over the x-span, if it reaches into it —
    /// the shelf a label has to clear.
    fn top_over(&self, x0: f64, x1: f64) -> Option<f64> {
        match *self {
            Obstacle::Seg(sx1, sy1, sx2, sy2) => {
                let (lo, hi) = (sx1.min(sx2), sx1.max(sx2));
                (lo < x1 && hi > x0).then(|| sy1.max(sy2))
            }
            Obstacle::Bar(b) => (b.0 < x1 && b.2 > x0).then_some(b.3),
        }
    }
}

// Segment geometry lives in `layout.rs` now (moved, not rewritten).
use crate::layout::{rects_overlap, seg_hits_rect};

// ─── Legend placement ─────────────────────────────────────────────

/// Legend placement keyword. `auto` (the default) tries the four
/// inside corners in `AUTO_ORDER` at the legend's *measured* size and
/// falls back to `below` when every corner is occupied. Corners never
/// touch axis labels (labels live outside the axis box); the `below`
/// row clears the x tick labels by construction — its drop comes from
/// the longest tick label, not from a fixed `0.18` (which landed
/// inside 45°-rotated labels). Anything outside the seven words is an
/// error: a misspelled position must fail here, not as a silent
/// default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegendPos {
    Auto,
    Below,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    OutsideRight,
}

/// Corner trial order for `Auto`: top row first (the classic spot
/// above the data), left before right, then the bottom row.
const AUTO_ORDER: [LegendPos; 4] = [
    LegendPos::TopLeft,
    LegendPos::TopRight,
    LegendPos::BottomRight,
    LegendPos::BottomLeft,
];

impl LegendPos {
    /// The keyword set, in message order: this is the one copy of the
    /// vocabulary the parser, the CLI `--legend` choices and the agent
    /// registry's JSON schemas all read (stage R5).
    pub const KEYWORDS: [&'static str; 7] = [
        "auto",
        "below",
        "top-left",
        "top-right",
        "bottom-left",
        "bottom-right",
        "outside-right",
    ];

    pub fn parse(s: &str) -> Result<Self, crate::error::Error> {
        match s {
            "auto" => Ok(Self::Auto),
            "below" => Ok(Self::Below),
            "top-left" => Ok(Self::TopLeft),
            "top-right" => Ok(Self::TopRight),
            "bottom-left" => Ok(Self::BottomLeft),
            "bottom-right" => Ok(Self::BottomRight),
            "outside-right" => Ok(Self::OutsideRight),
            _ => Err(crate::error::Error::data(
                format!("legend must be {}, got {s:?}", Self::KEYWORDS.join("|")),
                s.to_string(),
            ).with_col(Some(1))),
        }
    }

    /// Entries in one horizontal row? Only `below` forces it
    /// (`legend columns=-1`); corners stack, `outside-right` keeps
    /// pgfplots' vertical stack.
    fn horizontal(&self) -> bool {
        matches!(self, Self::Below)
    }

    /// The pgfplots legend line for this position. `Auto` has no line
    /// of its own — resolve it against the data first (the emitters do
    /// this through `pick_auto`). `below_frac` is the axis-height drop
    /// that clears the x tick labels (and the x label when there is
    /// one).
    pub fn latex(&self, below_frac: f64) -> String {
        match self {
            Self::Auto => unreachable!("LegendPos::Auto must be resolved with data before latex()"),
            Self::Below => format!(
                "legend style={{at={{(0.5,-{below_frac:.2})}},anchor=north,legend columns=-1,font=\\footnotesize}},"
            ),
            Self::TopLeft => "legend style={at={(0.02,0.98)},anchor=north west,font=\\footnotesize},".to_string(),
            Self::TopRight => "legend style={at={(0.98,0.98)},anchor=north east,font=\\footnotesize},".to_string(),
            Self::BottomLeft => "legend style={at={(0.02,0.02)},anchor=south west,font=\\footnotesize},".to_string(),
            Self::BottomRight => "legend style={at={(0.98,0.02)},anchor=south east,font=\\footnotesize},".to_string(),
            Self::OutsideRight => "legend pos=outer north east,".to_string(),
        }
    }
}

/// Estimated legend size (axis units) for `rows` entries whose widest
/// text is `max_chars` glyphs.
fn legend_size(geom: &Geom, rows: usize, max_chars: usize, horizontal: bool) -> (f64, f64) {
    let w_cm = max_chars as f64 * FS_CHAR_CM + LEGEND_SAMPLE_CM;
    let h_cm = if horizontal {
        LEGEND_ROW_CM
    } else {
        rows.max(1) as f64 * LEGEND_ROW_CM
    };
    // A legend wider than its axis is a data problem (very long
    // series names); clamp so the model stays testable instead of
    // going negative.
    (geom.w(w_cm).min(0.92 * geom.dx()), geom.h(h_cm))
}

/// Candidate legend box for one placement, on the visual axis ranges.
/// `None` when the position is not testable inside the axis
/// (`outside-right`, a degenerate range).
fn legend_box(
    geom: &Geom,
    pos: LegendPos,
    rows: usize,
    max_chars: usize,
    below_frac: f64,
) -> Option<Rect> {
    if !(geom.vx1 > geom.vx0) || !(geom.vy1 > geom.vy0) {
        return None;
    }
    let (w, h) = legend_size(geom, rows, max_chars, pos.horizontal());
    let (px, py) = (geom.w(BOX_PAD_CM), geom.h(BOX_PAD_CM));
    Some(match pos {
        LegendPos::TopLeft => (geom.vx0 + px, geom.vy1 - py - h, geom.vx0 + px + w, geom.vy1 - py),
        LegendPos::TopRight => (geom.vx1 - px - w, geom.vy1 - py - h, geom.vx1 - px, geom.vy1 - py),
        LegendPos::BottomLeft => (geom.vx0 + px, geom.vy0 + py, geom.vx0 + px + w, geom.vy0 + py + h),
        LegendPos::BottomRight => (geom.vx1 - px - w, geom.vy0 + py, geom.vx1 - px, geom.vy0 + py + h),
        LegendPos::Below => {
            let top = geom.vy0 - below_frac * geom.dy();
            (geom.mid_x() - w / 2.0, top - h, geom.mid_x() + w / 2.0, top)
        }
        LegendPos::OutsideRight | LegendPos::Auto => return None,
    })
}

/// First free corner in `AUTO_ORDER`, else `Below`. `extra` is the
/// already-placed refline label box: the legend gives way to the
/// label, never the other way round — the label has nowhere else to
/// go, the legend has four corners and a row underneath.
fn pick_auto(
    geom: &Geom,
    obstacles: &[Obstacle],
    extra: Option<Rect>,
    rows: usize,
    max_chars: usize,
    below_frac: f64,
) -> LegendPos {
    for corner in AUTO_ORDER {
        let Some(b) = legend_box(geom, corner, rows, max_chars, below_frac) else {
            return LegendPos::Below;
        };
        let hit = extra.is_some_and(|e| rects_overlap(b, e))
            || obstacles.iter().any(|o| o.hits(b));
        if !hit {
            return corner;
        }
    }
    LegendPos::Below
}

// ─── Refline label placement ──────────────────────────────────────

/// Where a refline label sits relative to its line. `Shelf*` lifts the
/// text above every bar the line crosses (the case that made
/// "zero-write fork" collide with the bars); `Above*`/`Below*` keep it
/// hugging the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LabelSlot {
    AboveEnd,
    AboveStart,
    ShelfEnd,
    ShelfStart,
    BelowEnd,
    BelowStart,
    AboveMid,
}

/// Preference order: hug the line at its right end (the classic spot),
/// then the left end, then the free air above the bars at either end,
/// then under the line, then the middle. Every candidate is a real box
/// test — the order only breaks ties.
const LABEL_ORDER: [LabelSlot; 7] = [
    LabelSlot::AboveEnd,
    LabelSlot::AboveStart,
    LabelSlot::ShelfEnd,
    LabelSlot::ShelfStart,
    LabelSlot::BelowEnd,
    LabelSlot::BelowStart,
    LabelSlot::AboveMid,
];

impl LabelSlot {
    /// TikZ node anchor for the slot (the corner that points at the
    /// line).
    fn anchor(&self) -> &'static str {
        match self {
            Self::AboveEnd | Self::ShelfEnd => "south east",
            Self::AboveStart | Self::ShelfStart => "south west",
            Self::BelowEnd => "north east",
            Self::BelowStart => "north west",
            Self::AboveMid => "south",
        }
    }
}

/// One placed label: the slot that took it, the `axis cs` point its
/// anchor sits on, and the box it occupies (visual units).
#[derive(Debug, Clone, Copy)]
struct LabelPlace {
    slot: LabelSlot,
    x: f64,
    y: f64,
    rect: Rect,
}

/// How much two boxes share (0.0 when disjoint) — the fallback's
/// measure when no slot is free.
fn overlap_area(a: Rect, b: Rect) -> f64 {
    let w = (a.2.min(b.2) - a.0.max(b.0)).max(0.0);
    let h = (a.3.min(b.3) - a.1.max(b.1)).max(0.0);
    w * h
}

/// Place the refline label: first free slot in `LABEL_ORDER`.
///
/// A slot is free when its box is drawn inside the axis and touches no
/// bar, whisker or legend. With `auto` legends that is always
/// satisfiable in practice, because the legend is resolved *after* the
/// label and treats it as one more obstacle. A caller-pinned corner
/// legend can still claim the same top band; the label then takes the
/// inside slot it overlaps least (never one that would be clipped),
/// and the reader still gets it. `line` is `(x0, x1, y)` in visual
/// units.
fn place_label(
    geom: &Geom,
    obstacles: &[Obstacle],
    legend: Option<Rect>,
    line: (f64, f64, f64),
    text_chars: usize,
) -> LabelPlace {
    let (x0, x1, y) = line;
    let (w, h) = (
        geom.w(text_chars as f64 * FS_CHAR_CM + LABEL_PAD_CM),
        geom.h(LABEL_ROW_CM),
    );
    let mid = 0.5 * (x0 + x1);
    let mut best: Option<(f64, LabelPlace)> = None;
    for slot in LABEL_ORDER {
        let (left, right, ax) = match slot {
            LabelSlot::AboveEnd | LabelSlot::BelowEnd | LabelSlot::ShelfEnd => (x1 - w, x1, x1),
            LabelSlot::AboveStart | LabelSlot::BelowStart | LabelSlot::ShelfStart => (x0, x0 + w, x0),
            LabelSlot::AboveMid => (mid - w / 2.0, mid + w / 2.0, mid),
        };
        let (ay, rect) = match slot {
            LabelSlot::AboveEnd | LabelSlot::AboveStart | LabelSlot::AboveMid => {
                (y, (left, y, right, y + h))
            }
            LabelSlot::BelowEnd | LabelSlot::BelowStart => (y, (left, y - h, right, y)),
            LabelSlot::ShelfEnd | LabelSlot::ShelfStart => {
                // Clear whatever the text would sit on: the tallest bar
                // or whisker inside its x-span, plus air.
                let shelf = obstacles
                    .iter()
                    .filter_map(|o| o.top_over(left, right))
                    .fold(y, f64::max)
                    + geom.h(LABEL_PAD_CM);
                (shelf, (left, shelf, right, shelf + h))
            }
        };
        let place = LabelPlace { slot, x: ax, y: ay, rect };
        if !geom.holds(rect) {
            // A clipped label is worse than a covered one: only a
            // last resort, never a candidate.
            continue;
        }
        let covered = obstacles
            .iter()
            .map(|o| match *o {
                Obstacle::Bar(b) => overlap_area(b, rect),
                Obstacle::Seg(..) => 0.0,
            })
            .sum::<f64>()
            + legend.map_or(0.0, |l| overlap_area(l, rect));
        if covered <= 0.0 {
            return place;
        }
        if best.is_none_or(|(a, _)| covered < a) {
            best = Some((covered, place));
        }
    }
    best.map(|(_, p)| p).unwrap_or(LabelPlace {
        slot: LabelSlot::AboveEnd,
        x: x1,
        y,
        rect: (x1 - w, y, x1, y + h),
    })
}

/// The refline label as a TikZ node at its placed anchor.
fn label_node(place: LabelPlace, log_y: bool, text: &str) -> String {
    format!(
        "  \\node[anchor={},font=\\footnotesize,inner sep=1pt] at (axis cs:{},{}) {{{text}}};\n",
        place.slot.anchor(),
        fmt_num(place.x),
        fmt_coord(unvis(place.y, log_y))
    )
}

/// Resolve the legend and the refline label together.
///
/// A *fixed* legend is placed first (it is the caller's decision) and
/// the label must dodge it; an `auto` legend is resolved after the
/// label, which it treats as one more obstacle. `line` is
/// `(x0, x1, y, chars)` in visual units.
#[allow(clippy::too_many_arguments)]
fn resolve_decorations(
    geom: &Geom,
    obstacles: &[Obstacle],
    line: Option<(f64, f64, f64, usize)>,
    legend: LegendPos,
    rows: usize,
    max_chars: usize,
    below_frac: f64,
) -> (LegendPos, Option<LabelPlace>) {
    let fixed = match legend {
        LegendPos::Auto => None,
        p => Some(p),
    };
    let label = line.map(|(x0, x1, y, chars)| {
        let legend_rect = fixed.and_then(|p| legend_box(geom, p, rows, max_chars, below_frac));
        place_label(geom, obstacles, legend_rect, (x0, x1, y), chars)
    });
    let legend = match fixed {
        Some(p) => p,
        None => pick_auto(geom, obstacles, label.map(|l| l.rect), rows, max_chars, below_frac),
    };
    (legend, label)
}

// ─── Value mapping ────────────────────────────────────────────────

/// Visual value of `y`: log10 on a log axis (what the eye compares),
/// the value itself otherwise. Non-positive values on a log axis map
/// to -inf and drop out of every test.
fn vis(y: f64, log_y: bool) -> f64 {
    if log_y {
        if y > 0.0 {
            y.log10()
        } else {
            f64::NEG_INFINITY
        }
    } else {
        y
    }
}

/// Inverse of `vis`: a computed visual coordinate back in data units.
fn unvis(y: f64, log_y: bool) -> f64 {
    if log_y {
        10f64.powf(y)
    } else {
        y
    }
}

/// Axis-height drop for the `below` legend row (axis fractions):
/// rotated 45° x tick labels fall by their own diagonal, the x label
/// adds a line when there is one, air on top.
fn below_frac(max_tick_chars: usize, rotated: bool, has_xlabel: bool) -> f64 {
    let mut drop = if rotated {
        // The 45° diagonal of the label box plus the tick gap.
        let diag = max_tick_chars as f64 * TICK_CHAR_CM + TICK_LINE_CM;
        diag * std::f64::consts::FRAC_1_SQRT_2 + 0.22
    } else {
        0.42
    };
    if has_xlabel {
        drop += 0.62;
    }
    (drop / BOX_H_CM).clamp(0.10, 0.6)
}

// ─── Bar chart ────────────────────────────────────────────────────

/// A bar chart's resolved collision model: the axis box the emitter
/// sets explicit limits for, the obstacles drawn in it, and where the
/// legend and the refline label ended up. Pure, so the tests assert
/// exactly what is drawn.
#[derive(Debug, Clone)]
struct BarLayout {
    geom: Geom,
    /// The boxes the model tested. The emitter itself only needs the
    /// resolved placements; the tests assert these directly, so what
    /// is checked is what is drawn.
    #[allow(dead_code)]
    obstacles: Vec<Obstacle>,
    legend: LegendPos,
    label: Option<LabelPlace>,
    below: f64,
}

/// Collision model for one bar chart. Bars fill their whole slot from
/// the axis floor to the whisker top, in log-mapped space for log-y
/// (that is what the eye sees); the slot rect overestimates the drawn
/// bar (0.32 wide) on purpose, so "free" really means empty.
#[allow(clippy::too_many_arguments)]
fn bar_layout(
    log_y: bool,
    n_groups: usize,
    mins: &[Vec<f64>],
    maxs: &[Vec<f64>],
    refline: Option<(f64, f64, f64, &str)>,
    legend: LegendPos,
    legend_rows: usize,
    max_legend_chars: usize,
    max_tick_chars: usize,
) -> BarLayout {
    let (mut lymin, mut lymax) = (f64::INFINITY, f64::NEG_INFINITY);
    for col in maxs.iter().chain(mins.iter()) {
        for v in col {
            let t = vis(*v, log_y);
            if t.is_finite() {
                lymin = lymin.min(t);
                lymax = lymax.max(t);
            }
        }
    }
    if let Some((_, _, y, _)) = &refline {
        let t = vis(*y, log_y);
        if t.is_finite() {
            lymin = lymin.min(t);
            lymax = lymax.max(t);
        }
    }
    if !lymin.is_finite() {
        // No positive data on a log axis (or empty): nothing testable.
        lymin = 0.0;
        lymax = 1.0;
    }
    let span = lymax - lymin;
    // Explicit limits, so the drawn axis *is* the tested box (pgfplots
    // would otherwise pad by its own rule and clip a shelf label). A
    // zero span (one group, or every bar equal) has nothing to pad:
    // `ymin == ymax` is an empty axis, so fall back to what pgfplots
    // itself does there — a decade either way on a log axis, +-20% of
    // the value on a linear one.
    let (vy0, mut vy1) = if span > 1e-9 {
        (lymin - Y_PAD * span, lymax + Y_PAD * span)
    } else if log_y {
        (lymin - 1.0, lymax + 1.0)
    } else {
        let half = 0.2 * lymax.abs().max(1.0);
        (lymin - half, lymax + half)
    };
    // A refline label lifted above the data needs one label row of air
    // over the tallest drawn top (the line included), or the shelf is
    // clipped away. The row is a fraction of the box height, so solve
    // the fixed point instead of iterating: dy = D / (1 - k).
    if refline.is_some() {
        let k = (LABEL_ROW_CM + 2.0 * LABEL_PAD_CM) / BOX_H_CM;
        vy1 = vy1.max(vy0 + (lymax - vy0) / (1.0 - k));
    }
    // `enlarge x limits=0.25` widens the x range by a quarter of the
    // data span on each side (relative to the enlarged range).
    let geom = Geom {
        vx0: 1.0 - 0.25 * (n_groups as f64 - 1.0),
        vx1: n_groups as f64 + 0.25 * (n_groups as f64 - 1.0),
        vy0,
        vy1,
    };
    let mut obstacles: Vec<Obstacle> = Vec::with_capacity(maxs.len() * n_groups + 1);
    for col in maxs {
        for (i, m) in col.iter().enumerate() {
            let top = vis(*m, log_y);
            if top.is_finite() {
                obstacles.push(Obstacle::Bar((i as f64 + 0.5, vy0, i as f64 + 1.5, top)));
            }
        }
    }
    if let Some((x0, x1, y, _)) = &refline {
        let t = vis(*y, log_y);
        if t.is_finite() {
            obstacles.push(Obstacle::Seg(*x0, t, *x1, t));
        }
    }
    let below = below_frac(max_tick_chars, true, false);
    let (legend, label) = resolve_decorations(
        &geom,
        &obstacles,
        refline.map(|(x0, x1, y, text)| (x0, x1, vis(y, log_y), text.chars().count())),
        legend,
        legend_rows,
        max_legend_chars,
        below,
    );
    BarLayout { geom, obstacles, legend, label, below }
}

/// Bar chart with min/max whiskers, matching the paper's trunk-vs-branch
/// figure: series drawn side by side, dashed reference line optional.
///
/// `refline` is `(x0, x1, y, label)` in axis coordinates.
#[allow(clippy::too_many_arguments)]
pub fn barchart(
    title: &str,
    ylabel: &str,
    log_y: bool,
    group_labels: &[String],
    series_names: &[String],
    values: &[Vec<f64>],
    mins: &[Vec<f64>],
    maxs: &[Vec<f64>],
    refline: Option<(f64, f64, f64, String)>,
    legend: LegendPos,
    width: PlotWidth,
) -> Result<String, crate::error::Error> {
    use crate::error::Error;
    // Unicode gate (probe #2): titles/labels reach pgfplots
    // verbatim — raw non-ASCII outside the table dies in TeX.
    for s in [title, ylabel]
        .into_iter()
        .chain(group_labels.iter().map(String::as_str))
        .chain(series_names.iter().map(String::as_str))
        .chain(refline.as_ref().map(|r| r.3.as_str()))
    {
        crate::unicode::check_data(s)?;
    }
    if group_labels.is_empty() || series_names.is_empty() {
        return Err(Error::data("barchart: no groups or no series", String::new()));
    }
    let (n_groups, n_series) = (group_labels.len(), series_names.len());
    for (tag, t) in [("values", values), ("mins", mins), ("maxs", maxs)] {
        if t.len() != n_series || t.iter().any(|col| col.len() != n_groups) {
            return Err(Error::data(
                format!("barchart: ragged {tag}"),
                format!(
                    "{tag} shapes {:?}, want {n_series}x{n_groups}",
                    t.iter().map(|c| c.len()).collect::<Vec<_>>()
                ),
            ));
        }
    }

    let layout = bar_layout(
        log_y,
        n_groups,
        mins,
        maxs,
        refline
            .as_ref()
            .map(|(x0, x1, y, text)| (*x0, *x1, *y, text.as_str())),
        legend,
        n_series,
        series_names.iter().map(|n| n.chars().count()).max().unwrap_or(0),
        group_labels.iter().map(|l| l.chars().count()).max().unwrap_or(0),
    );
    let (geom, leg) = (layout.geom, layout.legend);

    // Probe follow-up: the gate allows combining folds + ẑ here,
    // so every text path renders them (group ticks ride esc_tick).
    let xtra = crate::unicode::transliterate_extra;
    let mut out = String::new();
    out.push_str("\\begin{tikzpicture}\n\\begin{axis}[\n");
    // The rotated tick labels hang out past the axis box by their own
    // diagonal: give `width=` that room back (see `width_key`).
    let reserve = rot_label_reserve_cm(
        group_labels.iter().map(|l| l.chars().count()).max().unwrap_or(0),
        true,
    );
    out.push_str(&format!(
        "  {}, ymin={}, ymax={},\n",
        width_key(width, leg, reserve),
        fmt_coord(unvis(geom.vy0, log_y)),
        fmt_coord(unvis(geom.vy1, log_y))
    ));
    out.push_str(&format!("  title={{{}}},\n", xtra(title)));
    out.push_str(&format!("  ylabel={{{}}},\n", xtra(ylabel)));
    out.push_str("  ybar, bar width=0.32,\n  enlarge x limits=0.25, enlarge y limits=false,\n");
    if log_y {
        out.push_str("  ymode=log, log origin=infty,\n");
    }
    out.push_str("  xtick=data,\n  x tick label style={rotate=45,anchor=east},\n  xticklabels={");
    out.push_str(
        &group_labels
            .iter()
            .map(|l| format!("{{{}}}", esc_tick(l)))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("},\n  ");
    out.push_str(&leg.latex(layout.below));
    out.push_str("\n");
    out.push_str("  error bars/y dir=both, error bars/y explicit,\n]\n");

    for (s, name) in series_names.iter().enumerate() {
        out.push_str("  \\addplot+[error bars/.cd,y explicit] coordinates {\n");
        for i in 0..n_groups {
            let v = values[s][i];
            let lo = v - mins[s][i];
            let hi = maxs[s][i] - v;
            out.push_str(&format!(
                "    ({},{} ) +- ({},{} )\n",
                i + 1,
                fmt_num(v),
                fmt_num(lo.max(0.0)),
                fmt_num(hi.max(0.0))
            ));
        }
        out.push_str(&format!(
            "  }};\n  \\addlegendentry{{{}}}\n",
            crate::unicode::transliterate_extra(name)
        ));
    }
    // Legend entries are supplied by the caller layer (series names live
    // in Python, where the benchmark harness already names them).
    if let Some((x0, x1, y, text)) = &refline {
        out.push_str(&format!(
            "  \\draw[dashed] (axis cs:{},{}) -- (axis cs:{},{});\n",
            fmt_num(*x0),
            fmt_coord(*y),
            fmt_num(*x1),
            fmt_coord(*y)
        ));
        if let Some(place) = layout.label {
            out.push_str(&label_node(place, log_y, &esc_tick(text)));
        }
    }
    out.push_str("\\end{axis}\n\\end{tikzpicture}\n");
    Ok(out)
}

/// One `(name, ys, errs)` tuple per series: the three caller lists are
/// parallel by contract, so the length check lives here once (the PyO3
/// entry point and the agent registry's `lineplot_to_tikz` tool share
/// it, and so the error text).
pub fn lineplot_series<'a>(
    names: &'a [String],
    yss: Vec<Vec<f64>>,
    errs: Vec<Vec<f64>>,
) -> Result<Vec<(&'a str, Vec<f64>, Vec<f64>)>, crate::error::Error> {
    if names.len() != yss.len() || names.len() != errs.len() {
        return Err(crate::error::Error::data(
            "lineplot: names/yss/errs length mismatch",
            format!("names={} yss={} errs={}", names.len(), yss.len(), errs.len()),
        ));
    }
    Ok(names
        .iter()
        .zip(yss)
        .zip(errs)
        .map(|((n, y), e)| (n.as_str(), y, e))
        .collect())
}

/// Line plot with symmetric vertical error bars (chain-depth figure).
pub fn lineplot(
    title: &str,
    xlabel: &str,
    ylabel: &str,
    xs: &[f64],
    series: &[(&str, Vec<f64>, Vec<f64>)],
    legend: LegendPos,
    width: PlotWidth,
) -> Result<String, crate::error::Error> {
    use crate::error::Error;
    // Unicode gate (probe #2): titles/labels reach pgfplots verbatim.
    for s in [title, xlabel, ylabel]
        .into_iter()
        .chain(series.iter().map(|(n, _, _)| *n))
    {
        crate::unicode::check_data(s)?;
    }
    if xs.is_empty() || series.is_empty() {
        return Err(Error::data("lineplot: empty data", String::new()));
    }
    for (name, ys, es) in series {
        if ys.len() != xs.len() || es.len() != xs.len() {
            return Err(Error::data(
                "lineplot: ragged series".to_string(),
                format!("series {name}: ys={} es={} xs={}", ys.len(), es.len(), xs.len()),
            ));
        }
    }
    let (mut xmin, mut xmax) = (xs[0], xs[0]);
    for x in xs {
        xmin = xmin.min(*x);
        xmax = xmax.max(*x);
    }
    // Pin the axis to the data: pgfplots otherwise starts at zero,
    // leaving a meaningless gap before the first commit (or sample).
    let (vx0, vx1) = (xmin.floor(), xmax.ceil());
    // Collision model: polyline segments plus the vertical error-bar
    // whiskers; the y range keeps air below the lowest whisker and a
    // shelf's worth above the highest (explicit limits, so the drawn
    // axis is exactly the tested box).
    let (mut dymin, mut dymax) = (f64::INFINITY, f64::NEG_INFINITY);
    for (_, ys, es) in series {
        for (y, e) in ys.iter().zip(es.iter()) {
            dymin = dymin.min(y - e);
            dymax = dymax.max(y + e);
        }
    }
    // A single point (or one flat value) has no range to pad: +-20% of
    // the value keeps the axis drawable instead of ymin == ymax.
    let pad = if dymax - dymin > 1e-9 {
        Y_PAD * (dymax - dymin)
    } else {
        0.2 * dymax.abs().max(1.0)
    };
    let geom = Geom {
        vx0,
        vx1,
        vy0: dymin - pad,
        vy1: dymax + pad,
    };
    let mut obstacles: Vec<Obstacle> = Vec::new();
    for (_, ys, es) in series {
        for w in 0..xs.len() {
            obstacles.push(Obstacle::Seg(xs[w], ys[w] - es[w], xs[w], ys[w] + es[w]));
            if w + 1 < xs.len() {
                obstacles.push(Obstacle::Seg(xs[w], ys[w], xs[w + 1], ys[w + 1]));
            }
        }
    }
    let below = below_frac(0, false, true);
    let (legend, _) = resolve_decorations(
        &geom,
        &obstacles,
        None,
        legend,
        series.len(),
        series.iter().map(|(n, _, _)| n.chars().count()).max().unwrap_or(0),
        below,
    );

    let xtra = crate::unicode::transliterate_extra;
    let mut out = String::new();
    out.push_str("\\begin{tikzpicture}\n\\begin{axis}[\n");
    out.push_str(&format!(
        "  {}, ymin={}, ymax={}, xmin={}, xmax={},\n",
        width_key(width, legend, 0.0),
        fmt_coord(geom.vy0),
        fmt_coord(geom.vy1),
        fmt_num(vx0),
        fmt_num(vx1)
    ));
    out.push_str(&format!(
        "  title={{{}}},\n  xlabel={{{}}},\n  ylabel={{{}}},\n",
        xtra(title),
        xtra(xlabel),
        xtra(ylabel)
    ));
    out.push_str("  enlarge x limits=false, enlarge y limits=false,\n");
    out.push_str("  ");
    out.push_str(&legend.latex(below));
    out.push_str("\n");
    out.push_str("  error bars/y dir=both, error bars/y explicit,\n]\n");
    for (name, ys, es) in series {
        out.push_str("  \\addplot+[error bars/.cd,y explicit] coordinates {\n");
        for ((x, y), e) in xs.iter().zip(ys.iter()).zip(es.iter()) {
            out.push_str(&format!(
                "    ({},{}) +- (0,{})\n",
                fmt_num(*x),
                fmt_num(*y),
                fmt_num(e.max(0.0))
            ));
        }
        out.push_str(&format!(
            "  }};\n  \\addlegendentry{{{}}}\n",
            crate::unicode::transliterate_extra(name)
        ));
    }
    out.push_str("\\end{axis}\n\\end{tikzpicture}\n");
    Ok(out)
}

/// `width=` option for one axis: the plot key, narrowed by whatever is
/// drawn outside the axis box, so the picture ends at the width it was
/// given instead of overhanging it.
///
/// pgfplots reserves the y label and the *horizontal* tick labels
/// inside `width=`; it cannot know the x tick labels are rotated 45°,
/// so the leftmost one hangs down-left past the axis box and the whole
/// picture grows wider than its slot (an overfull hbox in a
/// camera-ready column). `reserve_cm` takes that overhang off the
/// width, which leaves the plot box filling exactly the room the
/// labels leave — the rule, stated once.
fn width_key(width: PlotWidth, legend: LegendPos, reserve_cm: f64) -> String {
    let axis = if legend == LegendPos::OutsideRight {
        width.shrunk(0.22)
    } else {
        width
    };
    if reserve_cm < 0.05 {
        format!("width={}", axis.tex())
    } else {
        format!("width={{{}-{}cm}}", axis.tex(), fmt_num(reserve_cm))
    }
}

/// Rotated x tick label overhang (cm) the axis width must give up:
/// the diagonal of the longest label, less the slot its tick sits in
/// from the axis edge, less the room pgfplots already reserves for the
/// y label and tick labels. Zero for horizontal labels — pgfplots
/// measures those itself.
fn rot_label_reserve_cm(max_tick_chars: usize, rotated: bool) -> f64 {
    if !rotated {
        return 0.0;
    }
    let spill = (max_tick_chars as f64 * TICK_CHAR_CM + TICK_LINE_CM)
        * std::f64::consts::FRAC_1_SQRT_2;
    // `enlarge x limits=0.25` puts the first tick a sixth of the box in.
    let slot = BOX_W_CM / 6.0;
    // Glyph widths are an average, so give the estimate 10% headroom:
    // an overhang costs an overfull hbox, slack costs a few mm of axis.
    ((spill - slot - Y_LABEL_ROOM_CM) * 1.1).clamp(0.0, 0.35 * COL_W_CM)
}

/// The source note under a plot, emitted *inside* the picture: one
/// `\footnotesize`, near-black paragraph set 3pt under the lowest
/// drawn edge (the rotated x tick labels) and as wide as the plot.
///
/// Both halves are pinning a defect: a note appended after
/// `\end{tikzpicture}` is cropped away by the standalone `preview`
/// build (how every plot reaches a paper), and when it survives it
/// lands a whole paragraph below the axis; and an
/// `\scriptsize` light-grey note is unreadable at print size. The
/// 3pt gap is caption air, not a parskip.
pub(crate) fn note_node(width: PlotWidth, prose: &str) -> String {
    format!(
        "\\node[anchor=north west,align=left,font=\\footnotesize,text=black!85,inner sep=0pt,outer sep=0pt,text width={}] at ([yshift=-3pt]current bounding box.south west) {{{prose}}};\n",
        width.tex()
    )
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The paper's "Branch cost is ancestry, not divergence" data
    /// (examples/regen/fig-trunk-branch.json): log-y, two series,
    /// four groups, a refline straddling the last group.
    fn paper_bars() -> (Vec<String>, Vec<String>, Vec<Vec<f64>>, Vec<Vec<f64>>, Vec<Vec<f64>>) {
        (
            vec!["R1".to_string(), "R3".to_string(), "Q2".to_string(), "Q3".to_string()],
            vec!["trunk".to_string(), "branch (audit)".to_string()],
            vec![
                vec![7.688, 26.468, 49.019, 0.47],
                vec![29.555, 79.782, 51.73, 66.205],
            ],
            vec![
                vec![7.631, 20.701, 38.674, 0.46],
                vec![24.109, 77.248, 43.79, 56.974],
            ],
            vec![
                vec![9.892, 32.295, 60.88, 0.616],
                vec![35.527, 87.222, 54.334, 74.437],
            ],
        )
    }

    fn paper_refline() -> Option<(f64, f64, f64, String)> {
        Some((3.8, 4.2, 59.627, "zero-write fork".to_string()))
    }

    fn groups() -> (Vec<String>, Vec<String>, Vec<Vec<f64>>, Vec<Vec<f64>>, Vec<Vec<f64>>) {
        (
            vec!["R1".to_string(), "Q3".to_string()],
            vec!["trunk".to_string(), "branch (audit)".to_string()],
            vec![vec![7.4, 0.47], vec![28.0, 66.0]],
            vec![vec![6.9, 0.46], vec![25.0, 60.0]],
            vec![vec![8.1, 0.48], vec![31.0, 72.0]],
        )
    }

    /// Pull one `key=number` option out of an emitted axis preamble.
    fn opt<'a>(tikz: &'a str, key: &str) -> &'a str {
        let at = tikz
            .find(&format!("{key}="))
            .unwrap_or_else(|| panic!("no {key} in {tikz}"));
        let rest = &tikz[at + key.len() + 1..];
        let end = rest.find([',', ']', ')']).unwrap_or(rest.len());
        &rest[..end]
    }

    #[test]
    fn width_fills_by_default_and_follows_the_given_fraction() {
        let (gl, sn, v, lo, hi) = groups();
        let fill = barchart(
            "t", "y", false, &gl, &sn, &v, &lo, &hi, None,
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(fill.contains("width=\\linewidth, ymin="), "{fill}");
        let four_fifths = barchart(
            "t", "y", false, &gl, &sn, &v, &lo, &hi, None,
            LegendPos::Below, PlotWidth::from_frac(0.8).unwrap(),
        )
        .unwrap();
        assert!(four_fifths.contains("width=0.8\\linewidth,"), "{four_fifths}");
        let line = lineplot(
            "t", "x", "y", &[1.0],
            &[("s", vec![2.0], vec![0.0])],
            LegendPos::Below, PlotWidth::from_frac(0.6).unwrap(),
        )
        .unwrap();
        assert!(line.contains("width=0.6\\linewidth,"), "{line}");
    }

    #[test]
    fn width_rejects_a_fraction_no_plot_survives() {
        for bad in [0.0, 0.1, 1.5, f64::NAN] {
            let err = PlotWidth::from_frac(bad).unwrap_err();
            assert!(err.msg.contains("fraction of \\linewidth"), "got: {err}");
            assert_eq!(err.line, 0, "data class error, got: {err}");
        }
        assert_eq!(PlotWidth::from_frac(1.0).unwrap().tex(), "\\linewidth");
        assert_eq!(PlotWidth::from_frac(0.75).unwrap().tex(), "0.75\\linewidth");
    }

    #[test]
    fn outside_right_narrows_the_axis_so_the_picture_fits() {
        let (gl, sn, v, lo, hi) = groups();
        let tikz = barchart(
            "t", "y", false, &gl, &sn, &v, &lo, &hi, None,
            LegendPos::OutsideRight, PlotWidth::FILL,
        )
        .unwrap();
        assert!(tikz.contains("width=0.78\\linewidth"), "reserve the legend: {tikz}");
        assert!(tikz.contains("legend pos=outer north east"));
    }

    #[test]
    fn legend_auto_picks_free_corner() {
        // Rising line: the top band is empty, so the first corner in
        // AUTO_ORDER takes it.
        let got = lineplot(
            "t", "x", "y",
            &[1.0, 2.0, 3.0, 4.0],
            &[("s", vec![1.0, 2.0, 3.0, 4.0], vec![0.0, 0.0, 0.0, 0.0])],
            LegendPos::Auto,
            PlotWidth::FILL,
        )
        .unwrap();
        assert!(got.contains("anchor=north west"), "expected top-left: {got}");
    }

    #[test]
    fn legend_auto_falls_below_when_full() {
        // Rising + falling series cross both top corners and stand in
        // both bottom ones.
        let got = lineplot(
            "t", "x", "y",
            &[1.0, 2.0, 3.0, 4.0],
            &[
                ("up", vec![1.0, 2.0, 3.0, 4.0], vec![0.0, 0.0, 0.0, 0.0]),
                ("dn", vec![4.0, 3.0, 2.0, 1.0], vec![0.0, 0.0, 0.0, 0.0]),
            ],
            LegendPos::Auto,
            PlotWidth::FILL,
        )
        .unwrap();
        assert!(got.contains("anchor=north,legend columns=-1"), "expected below: {got}");
    }

    #[test]
    fn legend_auto_degenerate_point_falls_below() {
        let got = lineplot(
            "t", "x", "y", &[1.0],
            &[("s", vec![2.0], vec![0.0])],
            LegendPos::Auto, PlotWidth::FILL,
        )
        .unwrap();
        assert!(got.contains("anchor=north,legend columns=-1"), "expected below: {got}");
    }

    #[test]
    fn legend_auto_parses_and_errors_name_set() {
        assert_eq!(LegendPos::parse("auto").unwrap(), LegendPos::Auto);
        let err = LegendPos::parse("center").unwrap_err();
        assert!(err.msg.contains("auto|below|top-left"), "{err}");
    }

    #[test]
    fn error_unknown_legend_word_has_no_line() {
        // Legend words ride JSON/API strings, never the manuscript:
        // line 0 omits the line part, the echo carries the word.
        let err = LegendPos::parse("middle").unwrap_err();
        assert_eq!(err.line, 0, "got: {err}");
        assert!(err.echo.contains("middle"), "got: {err}");
        assert!(!err.to_string().contains(" --> line"), "got: {err}");
        assert_eq!(err.col, Some(1), "got: {err}");
    }

    #[test]
    fn error_ragged_series_has_no_line() {
        let gl = vec!["a".to_string(), "b".to_string()];
        let sn = vec!["s".to_string()];
        let v = vec![vec![1.0]]; // 1 value, 2 groups
        let err = barchart(
            "t", "y", false, &gl, &sn, &v, &v, &v, None,
            LegendPos::Auto, PlotWidth::FILL,
        )
        .unwrap_err();
        assert!(err.msg.contains("ragged values"), "got: {err}");
        assert_eq!(err.line, 0, "got: {err}");
        assert!(err.echo.contains("[1]"), "shapes echoed, got: {err}");
    }

    #[test]
    fn legend_keywords_all_positions() {
        for (word, want) in [
            ("below", "anchor=north,legend columns=-1"),
            ("top-left", "anchor=north west"),
            ("top-right", "anchor=north east"),
            ("bottom-left", "anchor=south west"),
            ("bottom-right", "anchor=south east"),
            ("outside-right", "legend pos=outer north east"),
        ] {
            let pos = LegendPos::parse(word).unwrap();
            let got = lineplot(
                "t", "x", "y", &[1.0], &[("s", vec![2.0], vec![0.0])], pos, PlotWidth::FILL,
            )
            .unwrap();
            assert!(got.contains(want), "{word}");
        }
        assert!(LegendPos::parse("center").is_err());
        assert!(LegendPos::parse("").is_err());
    }

    #[test]
    fn legend_below_clears_the_rotated_tick_labels() {
        // A fixed 0.18 drop put the row inside 45°-rotated labels: the
        // drop now follows the longest label.
        let (gl, sn, v, lo, hi) = groups(); // "R1", "Q3"
        let short = barchart(
            "t", "y", false, &gl, &sn, &v, &lo, &hi, None,
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(short.contains("at={(0.5,-0.14)}"), "{short}");
        let long_labels = vec![
            "scale 1 (640c/1520e)".to_string(),
            "scale 3 (1920c/4560e)".to_string(),
        ];
        let long = barchart(
            "t", "y", false, &long_labels, &sn, &v, &lo, &hi, None,
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(long.contains("at={(0.5,-0.60)}"), "long labels drop further: {long}");
        for (chars, rotated, xlabel) in [(0, false, false), (21, true, true), (60, true, true)] {
            let f = below_frac(chars, rotated, xlabel);
            assert!((0.10..=0.60).contains(&f), "chars {chars}: {f}");
        }
    }

    #[test]
    fn bar_emits_axis_and_whiskers() {
        let (gl, sn, v, lo, hi) = groups();
        let tikz = barchart(
            "t", "latency (ms, log, scale 3)", true, &gl, &sn, &v, &lo, &hi, None,
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(tikz.contains("\\begin{axis}"));
        assert!(tikz.contains("ymode=log"));
        assert!(tikz.contains("(1,7.4"));
        assert!(tikz.contains("xticklabels={{R1},{Q3}}"));
        assert!(tikz.contains("\\addlegendentry{branch (audit)}"));
    }

    #[test]
    fn bar_refline_and_errors() {
        let (gl, sn, v, lo, hi) = groups();
        let tikz = barchart(
            "t", "y", false, &gl, &sn, &v, &lo, &hi,
            Some((2.8, 3.2, 66.0, "zero-write fork".to_string())),
            LegendPos::TopRight, PlotWidth::FILL,
        )
        .unwrap();
        assert!(tikz.contains("\\draw[dashed]"));
        assert!(tikz.contains("anchor=north east"));
        assert!(barchart(
            "t", "y", false, &[], &sn, &v, &lo, &hi, None,
            LegendPos::Below, PlotWidth::FILL,
        )
        .is_err());
        assert!(barchart(
            "t", "y", false, &gl, &sn, &[vec![1.0]], &lo, &hi, None,
            LegendPos::Below, PlotWidth::FILL,
        )
        .is_err());
        assert!(lineplot("t", "x", "y", &[], &[], LegendPos::Below, PlotWidth::FILL).is_err());
    }

    /// The reported defect: "zero-write fork" sat on the Q3 bars and in
    /// the legend's way. The model must place it free of both.
    #[test]
    fn refline_label_clears_every_bar_and_the_legend() {
        let (gl, sn, _, lo, hi) = paper_bars();
        let refline = paper_refline();
        let layout = bar_layout(
            true,
            gl.len(),
            &lo,
            &hi,
            refline.as_ref().map(|(x0, x1, y, t)| (*x0, *x1, *y, t.as_str())),
            LegendPos::Auto,
            sn.len(),
            sn.iter().map(|n| n.chars().count()).max().unwrap(),
            gl.iter().map(|l| l.chars().count()).max().unwrap(),
        );
        let place = layout.label.expect("a refline label was placed");
        assert!(layout.geom.holds(place.rect), "clipped label at {place:?}");
        for o in &layout.obstacles {
            if let Obstacle::Bar(b) = o {
                assert!(
                    overlap_area(*b, place.rect) == 0.0,
                    "label {:?} covers bar {b:?}",
                    place.rect
                );
            }
        }
        let lbox = legend_box(&layout.geom, layout.legend, sn.len(), 14, layout.below)
            .expect("corner or below");
        assert_eq!(overlap_area(lbox, place.rect), 0.0, "label vs legend");
        // The line stays visible: the label sits above it, on the free
        // air over the bar band that the line crosses.
        assert!(place.rect.1 >= vis(59.627, true), "{place:?}");
        assert_eq!(place.slot, LabelSlot::ShelfEnd, "{place:?}");
    }

    #[test]
    fn refline_label_hugs_the_line_when_there_is_air() {
        let gl = vec!["a".to_string(), "b".to_string(), "c".to_string(), "d".to_string()];
        let sn = vec!["s".to_string()];
        let v = vec![vec![10.0, 10.0, 10.0, 10.0]];
        let lo = vec![vec![9.0, 9.0, 9.0, 9.0]];
        let hi = vec![vec![11.0, 11.0, 11.0, 11.0]];
        let tikz = barchart(
            "t", "y", false, &gl, &sn, &v, &lo, &hi,
            Some((1.0, 4.0, 20.0, "zero-write fork".to_string())),
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        // Nothing in the way: the label sits right on the line at its
        // right end, no shelf.
        assert!(
            tikz.contains("anchor=south east,font=\\footnotesize,inner sep=1pt] at (axis cs:4,20)"),
            "{tikz}"
        );
    }

    #[test]
    fn note_is_footnotesize_near_black_and_tight() {
        let note = note_node(PlotWidth::FILL, "PRELIMINARY -- first readings");
        assert!(note.contains("font=\\footnotesize"), "{note}");
        assert!(note.contains("text=black!85"), "not light grey: {note}");
        assert!(note.contains("yshift=-3pt"), "small consistent gap: {note}");
        assert!(note.contains("text width=\\linewidth"), "{note}");
        assert!(note.contains("current bounding box.south west"), "{note}");
        let narrow = note_node(PlotWidth::from_frac(0.8).unwrap(), "x");
        assert!(narrow.contains("text width=0.8\\linewidth"), "{narrow}");
    }

    #[test]
    fn axis_limits_cover_every_whisker() {
        // Explicit limits: the drawn axis is the tested box, so no
        // whisker (or shelf label) is ever clipped away.
        let (gl, sn, v, lo, hi) = paper_bars();
        let tikz = barchart(
            "t", "log y", true, &gl, &sn, &v, &lo, &hi, paper_refline(),
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        let ymin: f64 = opt(&tikz, "ymin").parse().unwrap();
        let ymax: f64 = opt(&tikz, "ymax").parse().unwrap();
        assert!(ymin > 0.0, "log floor stays positive: {ymin}");
        assert!(ymin < 0.46, "below the smallest whisker: {ymin}");
        assert!(ymax > 87.222, "above the tallest whisker: {ymax}");
        assert!(tikz.contains("enlarge y limits=false"), "{tikz}");
        // Linear charts pad the data range by pgfplots' own 10%, so
        // the frame matches what the paper printed before the change
        // (bars still stand on 0, clipped at the axis floor).
        let lin = barchart(
            "t", "y", false, &gl, &sn, &v, &lo, &hi, None,
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(opt(&lin, "ymin").parse::<f64>().unwrap() < 0.0);
        assert!(opt(&lin, "ymin").parse::<f64>().unwrap() > -20.0);
        assert!(opt(&lin, "ymax").parse::<f64>().unwrap() > 87.222);
        // Line plots keep air under the lowest whisker.
        let line = lineplot(
            "t", "x", "y", &[1.0, 2.0],
            &[("s", vec![1.0, 2.0], vec![0.5, 0.5])],
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(opt(&line, "ymin").parse::<f64>().unwrap() < 0.5);
        assert!(opt(&line, "ymax").parse::<f64>().unwrap() > 2.5);
    }

    #[test]
    fn zero_span_data_keeps_a_drawable_axis() {
        // One group, or every bar equal: `ymin == ymax` is an empty
        // axis, so the frame falls back to pgfplots' own (+-20% of the
        // value; a decade either way on a log axis).
        let gl = vec!["solo".to_string()];
        let sn = vec!["s".to_string()];
        let v = vec![vec![7.0]];
        let lin = barchart("t", "y", false, &gl, &sn, &v, &v, &v, None, LegendPos::Below, PlotWidth::FILL)
            .unwrap();
        let (lo, hi): (f64, f64) = (
            opt(&lin, "ymin").parse().unwrap(),
            opt(&lin, "ymax").parse().unwrap(),
        );
        assert!(lo < 7.0 && hi > 7.0, "drawable frame, got {lo}..{hi}");
        let log = barchart("t", "y", true, &gl, &sn, &v, &v, &v, None, LegendPos::Below, PlotWidth::FILL)
            .unwrap();
        assert!(opt(&log, "ymin").parse::<f64>().unwrap() <= 0.7, "{log}");
        assert!(opt(&log, "ymax").parse::<f64>().unwrap() >= 70.0, "{log}");
        let flat = lineplot(
            "t", "x", "y", &[3.0],
            &[("s", vec![2.0], vec![0.0])],
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(opt(&flat, "ymin").parse::<f64>().unwrap() < 2.0, "{flat}");
        assert!(opt(&flat, "ymax").parse::<f64>().unwrap() > 2.0, "{flat}");
    }

    #[test]
    fn line_emits_series() {
        let tikz = lineplot(
            "t",
            "fork-chain depth",
            "branched traversal (ms)",
            &[1.0, 2.0, 5.0, 10.0],
            &[("scale 1", vec![3.0, 3.1, 5.5, 4.2], vec![0.5, 0.6, 1.0, 0.8])],
            LegendPos::Below,
            PlotWidth::FILL,
        )
        .unwrap();
        assert!(tikz.contains("\\addlegendentry{scale 1}"));
        assert!(tikz.contains("(10,4.2)"));
    }

    #[test]
    fn lineplot_error_bars_parse() {
        let got = lineplot(
            "t", "x", "y", &[1.0], &[("s", vec![2.0], vec![0.0])],
            LegendPos::Below, PlotWidth::FILL,
        )
        .unwrap();
        assert!(got.contains("(1,2) +- (0,0)"));
        assert!(!got.contains("+- (,"));
    }
}
