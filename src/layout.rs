//! Shared 2D geometry: segment intersection (moved verbatim from
//! `plot.rs` — the legend resolver's muscle, reused not rewritten),
//! plus the diagram node-box model, the collision pass, and the edge
//! router.
//!
//! Coordinates are TikZ cm on the placed canvas. Node boxes are
//! conservative estimates (the emitter never sees rendered text
//! metrics): half-width from the widest label line (`box_half_w`),
//! half-height from the real line count (`node_half_h`). Short
//! one-line labels keep the historical 3.4×0.9 box; wide or tall ones
//! grow, `separate_ranks` pushes a rank apart across the flow and
//! `separate_rows` pushes ranks apart along it, so boxes cannot
//! overlap. Group frames are measured from their members' boxes
//! (`cluster_box*` + `FRAME_*_PAD`) and reserve room for their own
//! title, which is why a frame never lands on the node above it.
//! Everything here is deterministic and separation-only: a diagram
//! that was already clear comes out byte-identical.

use std::cmp::Ordering;

pub(crate) fn pt_in_rect(x: f64, y: f64, r: (f64, f64, f64, f64)) -> bool {
    x >= r.0 && x <= r.2 && y >= r.1 && y <= r.3
}

pub(crate) fn orient(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64) -> f64 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

pub(crate) fn on_seg(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64) -> bool {
    cx >= ax.min(bx) && cx <= ax.max(bx) && cy >= ay.min(by) && cy <= ay.max(by)
}

pub(crate) fn segs_cross(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let (o1, o2, o3, o4) = (
        orient(a.0, a.1, b.0, b.1, c.0, c.1),
        orient(a.0, a.1, b.0, b.1, d.0, d.1),
        orient(c.0, c.1, d.0, d.1, a.0, a.1),
        orient(c.0, c.1, d.0, d.1, b.0, b.1),
    );
    ((o1 > 0.0) != (o2 > 0.0) && (o3 > 0.0) != (o4 > 0.0))
        || (o1 == 0.0 && on_seg(a.0, a.1, b.0, b.1, c.0, c.1))
        || (o2 == 0.0 && on_seg(a.0, a.1, b.0, b.1, d.0, d.1))
        || (o3 == 0.0 && on_seg(c.0, c.1, d.0, d.1, a.0, a.1))
        || (o4 == 0.0 && on_seg(c.0, c.1, d.0, d.1, b.0, b.1))
}

pub(crate) fn seg_hits_rect(x1: f64, y1: f64, x2: f64, y2: f64, r: (f64, f64, f64, f64)) -> bool {
    pt_in_rect(x1, y1, r)
        || pt_in_rect(x2, y2, r)
        || segs_cross((x1, y1), (x2, y2), (r.0, r.1), (r.2, r.1))
        || segs_cross((x1, y1), (x2, y2), (r.2, r.1), (r.2, r.3))
        || segs_cross((x1, y1), (x2, y2), (r.2, r.3), (r.0, r.3))
        || segs_cross((x1, y1), (x2, y2), (r.0, r.3), (r.0, r.1))
}

pub(crate) fn rects_overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
}

/// Conservative node box around a placed center.
pub(crate) fn node_box(x: f64, y: f64) -> (f64, f64, f64, f64) {
    (x - 1.7, y - 0.45, x + 1.7, y + 0.45)
}

/// Node box half-width (cm) for an estimated label width: half the
/// text plus inner-sep headroom, floored at the conservative router
/// default. One model, three callers — routing clearance, the
/// collision pass and the layout measurement.
pub(crate) fn box_half_w(label_w: f64) -> f64 {
    (label_w / 2.0 + 0.3).max(1.7)
}

/// Node box half-height (cm): one label line plus the drawn border.
/// The floor of `node_half_h` — kept as a name because one-line
/// diagrams are still the overwhelmingly common case.
pub(crate) const NODE_HALF_H: f64 = 0.45;

/// One `\small` label line inside a node (cm): the 11pt baselineskip
/// of `\small` in a 10pt document, rounded up. Two lines measure
/// 0.78cm of text, which is what TikZ draws.
pub(crate) const LINE_CM: f64 = 0.39;

/// Node padding per side (cm): TikZ's default `inner sep` (3.33pt)
/// plus the drawn rule, rounded up.
pub(crate) const NODE_PAD_CM: f64 = 0.15;

/// The full single box model: half-width from `box_half_w`,
/// half-height from `node_half_h`. Every diagram path measures its
/// nodes this way — routing, the collision passes, frames and the
/// auto-adapt measurement all read the same two numbers.
pub(crate) fn node_box_wh(x: f64, y: f64, half_w: f64, half_h: f64) -> (f64, f64, f64, f64) {
    (x - half_w, y - half_h, x + half_w, y + half_h)
}

/// Line count of an emitted (escaped) label: TikZ breaks rows at
/// `\\`, so the count is what the box has to fit.
pub(crate) fn label_lines(text: &str) -> usize {
    text.matches("\\\\").count() + 1
}

/// Node box half-height from the emitted label: the real number of
/// label lines times the line pitch plus the padding, floored at the
/// historical one-line half-height so a one-line diagram keeps the
/// box it always had. A two-line label is 0.54, three lines 0.74 —
/// the height the box has to draw, not an estimate of one line.
pub(crate) fn node_half_h(text: &str) -> f64 {
    let lines = label_lines(text) as f64;
    (lines * LINE_CM / 2.0 + NODE_PAD_CM).max(NODE_HALF_H)
}

/// Frame title band (cm) above a group's top member box: one
/// `\footnotesize` line plus the clearance `MIN_GAP_CM` the frame
/// keeps from whatever sits above it. Sized so the historical
/// one-line frame margin (1.1cm above the member center, i.e. 0.65
/// above its box) is exactly reproduced.
pub(crate) const FRAME_TOP_PAD: f64 = 0.65;

/// Frame margin (cm) below the group's bottom member box. Also the
/// historical 0.7cm-below-center margin, expressed against the box.
pub(crate) const FRAME_BOTTOM_PAD: f64 = 0.25;

/// Height (cm) of a frame's `\footnotesize` title line: the text the
/// inside-edge label draws, and the part of `FRAME_TOP_PAD` (0.65) the
/// band holds next to the member box.
pub(crate) const FRAME_TITLE_H: f64 = 0.3;

/// Frame air (cm) to the left and right of the member boxes. A frame
/// used to sit a fixed 1.2cm from the member *centers*, which cut
/// through every node box wider than that (the box model floors at
/// 1.7) — members now set the frame and this is the air around them.
pub(crate) const FRAME_SIDE_PAD: f64 = 0.2;

/// Edge-label box half-height (cm): one `\footnotesize` line plus the
/// 1pt `inner sep` of the knockout. Label widths come from
/// `label_half_w`.
pub(crate) const LABEL_HALF_H: f64 = 0.21;

/// Edge-label box half-width (cm) for an estimated label width.
pub(crate) fn label_half_w(label_w: f64) -> f64 {
    label_w / 2.0 + 0.1
}

/// Where `node[midway,above,fill=white]` puts an edge label: the
/// knockout stands on the line's upper side, so its center sits about
/// half a box above the midpoint. `emit::placed_label_node` centers
/// instead, and the nudge search keeps one model for both (the 0.1cm
/// of anchor slack is well inside `MIN_GAP_CM`).
pub(crate) const ABOVE_OFFSET: f64 = 0.32;

/// Axis-aligned box centered at `(x, y)`.
pub(crate) fn centred_box(x: f64, y: f64, half_w: f64, half_h: f64) -> (f64, f64, f64, f64) {
    (x - half_w, y - half_h, x + half_w, y + half_h)
}

/// Where an edge label lands: keep its default slot, move it, or give
/// up (`None` — the caller keeps the default and says so).
pub(crate) enum Slot {
    Keep,
    Move(f64, f64),
}

/// Nudge slots (cm) tried in order after the default, nearest first.
/// Half-centimeter steps clear a 0.42cm label box and stay on the
/// printed grid; `above` labels stand on the upper side of their
/// line, so the room is below it, then further off it, then along
/// it (a short label on a crowded short edge slides instead of
/// floating away from its own edge). Bounded by construction:
/// fifteen slots, no search, no loop.
const SLOTS: [(f64, f64); 15] = [
    (0.0, -0.5),
    (0.0, 0.5),
    (-0.5, 0.0),
    (0.5, 0.0),
    (0.0, -1.0),
    (0.0, 1.0),
    (-1.0, 0.0),
    (1.0, 0.0),
    (-1.0, -0.5),
    (1.0, -0.5),
    (0.0, -1.5),
    (0.0, 1.5),
    (-1.5, 0.0),
    (1.5, 0.0),
    (0.0, 2.0),
];

/// First slot for an edge label of half-width `half_w` whose default
/// center is `(cx, cy)` that clears every box in `blocked` — the
/// default slot itself when it is already clear (`Slot::Keep`, so
/// clean diagrams keep their `midway,above` byte for byte). `None`
/// when every slot is blocked.
pub(crate) fn label_slot(
    cx: f64,
    cy: f64,
    half_w: f64,
    blocked: &[(f64, f64, f64, f64)],
) -> Option<Slot> {
    let clear = |x: f64, y: f64| {
        let b = centred_box(x, y, half_w, LABEL_HALF_H);
        !blocked.iter().any(|r| rects_overlap(b, *r))
    };
    if clear(cx, cy) {
        return Some(Slot::Keep);
    }
    for (dx, dy) in SLOTS {
        let (x, y) = (snap_cm(cx + dx), snap_cm(cy + dy));
        if clear(x, y) {
            return Some(Slot::Move(x, y));
        }
    }
    None
}

/// Minimum clearance kept between two boxes the pass had to push apart
/// (cm). Untouched neighbors keep whatever gap they already had: the
/// pass separates, it never spreads.
pub(crate) const MIN_GAP_CM: f64 = 0.4;

/// Coordinate quantum (cm): the emitters print one decimal, so the
/// pass snaps to it — aligned elements stay aligned.
pub(crate) const GRID_CM: f64 = 0.1;

/// Bounded relaxation passes per rank. The sweep is monotone (pushes
/// only move boxes apart), so one pass settles a rank; the second and
/// third only mop up what grid snapping can re-introduce. Fixed cap,
/// no randomness: the pass always terminates and repeats exactly.
const SWEEP_PASSES: usize = 3;

/// Snap to the printed grid.
pub(crate) fn snap_cm(v: f64) -> f64 {
    (v / GRID_CM).round() * GRID_CM
}

/// Snap outward: down for a lower bound, up for an upper one — the
/// rounding a frame must use so the one-decimal coordinates it prints
/// can never shrink it inside a member box.
fn snap_lo(v: f64) -> f64 {
    // The epsilon keeps an exact grid value on the grid: 0.45+0.25 is
    // 0.7000000000000001 cm, and flooring that would lose a step.
    ((v / GRID_CM) + 1e-9).floor() * GRID_CM
}

fn snap_hi(v: f64) -> f64 {
    ((v / GRID_CM) - 1e-9).ceil() * GRID_CM
}

/// `(lo, hi)` extent of one rank's boxes along the cross axis.
fn rank_extent(members: &[usize], cross: &[f64], half: &[f64]) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &i in members {
        lo = lo.min(cross[i] - half[i]);
        hi = hi.max(cross[i] + half[i]);
    }
    (lo, hi)
}

/// Push overlapping boxes that share a rank apart along the cross
/// axis, then re-centre each rank on its own centre so the flow stays
/// aligned; the rank axis is never touched, so rows stay rows and
/// columns stay columns.
///
/// Deterministic (fixed sweep order: cross coordinate, then element
/// index) and separation-only: a rank whose boxes already keep
/// `MIN_GAP_CM` air is returned untouched, which is why clean diagrams
/// keep their coordinates byte for byte. The sweep repeats at most
/// `SWEEP_PASSES` times — a separation-only relaxation that only
/// fires when snapping re-introduces a collision — and the air it
/// promises is `MIN_GAP_CM`, not "more than nothing": two boxes
/// 0.03cm apart are a collision the eye reads as one thick border,
/// which is the sibling crowding the paper's read-questions figure
/// shows. Pushes and the re-centring shift are snapped *outward* and
/// as a whole, so the printed one-decimal grid can never eat the gap
/// and a second call finds nothing to do.
///
/// Cross-rank pairs are out of scope here: `separate_rows` owns the
/// rank axis — this sweep only ever moves boxes along the cross axis,
/// so rows stay rows and columns stay columns.
///
/// Returns whether anything moved.
pub(crate) fn separate_ranks(rank: &[usize], cross: &mut [f64], half: &[f64]) -> bool {
    let n = cross.len().min(rank.len()).min(half.len());
    if n == 0 {
        return false;
    }
    let max_rank = rank[..n].iter().copied().max().unwrap_or(0);
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); max_rank + 1];
    for i in 0..n {
        rows[rank[i]].push(i);
    }
    let mut moved = false;
    for members in rows.iter_mut().filter(|r| !r.is_empty()) {
        let (lo, hi) = rank_extent(members, cross, half);
        let centre = (lo + hi) / 2.0;
        let mut rank_moved = false;
        for _ in 0..SWEEP_PASSES {
            members.sort_by(|&a, &b| {
                cross[a]
                    .partial_cmp(&cross[b])
                    .unwrap_or(Ordering::Equal)
                    .then(a.cmp(&b))
            });
            let mut pushed = false;
            let mut cursor = cross[members[0]] + half[members[0]];
            for &i in &members[1..] {
                if cross[i] - half[i] < cursor + MIN_GAP_CM - 1e-9 {
                    cross[i] = snap_hi(cursor + MIN_GAP_CM + half[i]);
                    pushed = true;
                }
                cursor = cursor.max(cross[i] + half[i]);
            }
            if !pushed {
                break;
            }
            rank_moved = true;
            // Re-centre on the rank's own centre: the flow keeps its
            // axis and a widened rank grows symmetrically. The shift is
            // snapped once and applied to every member, so a rigid move
            // cannot change the gaps it just established.
            let (lo, hi) = rank_extent(members, cross, half);
            let shift = snap_cm(centre - (lo + hi) / 2.0);
            for &i in members.iter() {
                cross[i] += shift;
            }
        }
        moved |= rank_moved;
    }
    moved
}

/// Push whole ranks apart along the rank axis so their boxes keep
/// `MIN_GAP_CM` air, using every member's real box height — plus the
/// room a group frame needs above or below the rank it closes.
///
/// `along[i]` is the coordinate on the rank axis (flow axis: `y` in
/// `TD`, screen-down negative), `up[i]`/`down[i]` the box half-extents
/// towards and away from the origin. Ranks are swept in decreasing
/// `along` order (rank 0 first) and a rank moves as a unit, so every
/// node of a rank keeps sharing one row: siblings are separated
/// across the flow by `separate_ranks` and their row is never tilted.
/// Only ranks that really collide move, and only by the overlap plus
/// the gap, snapped to the printed grid — a clear diagram comes back
/// byte-identical.
///
/// Returns whether anything moved.
pub(crate) fn separate_rows(rank: &[usize], along: &mut [f64], up: &[f64], down: &[f64]) -> bool {
    let n = along.len().min(rank.len()).min(up.len()).min(down.len());
    if n == 0 {
        return false;
    }
    let max_rank = rank[..n].iter().copied().max().unwrap_or(0);
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); max_rank + 1];
    for i in 0..n {
        rows[rank[i]].push(i);
    }
    // Rank order along the axis: the layered placer starts at 0 and
    // walks one pitch down per rank, so higher rank = smaller `along`.
    let mut order: Vec<usize> = (0..rows.len()).filter(|r| !rows[*r].is_empty()).collect();
    order.sort_by(|&a, &b| {
        let (pa, pb) = (rows[a][0], rows[b][0]);
        along[pb]
            .partial_cmp(&along[pa])
            .unwrap_or(Ordering::Equal)
            .then(a.cmp(&b))
    });
    let mut moved = false;
    // Lowest box edge placed so far along the axis.
    let mut cursor = f64::NEG_INFINITY;
    let extent = |members: &[usize], along: &[f64]| {
        let top = members
            .iter()
            .map(|&i| along[i] + up[i])
            .fold(f64::NEG_INFINITY, f64::max);
        let bottom = members
            .iter()
            .map(|&i| along[i] - down[i])
            .fold(f64::INFINITY, f64::min);
        (top, bottom)
    };
    for (k, r) in order.iter().enumerate() {
        let members = &rows[*r];
        let (top, _) = extent(members, along);
        if k > 0 && top > cursor - 1e-9 {
            // Overlap with the row above: move the whole rank away from
            // the origin by the overlap plus the gap, snapped *outward*
            // so the promised air survives the printed grid. The push is
            // never negative, so rank order survives.
            let shift = snap_hi(top - cursor + MIN_GAP_CM);
            for &i in members.iter() {
                along[i] -= shift;
            }
            moved = true;
        }
        let (_, bottom) = extent(members, along);
        cursor = bottom;
    }
    moved
}

/// Compact rank stacking: rows sit the sum of their box extents plus
/// `MIN_GAP_CM` apart, not on a fixed pitch, and a pair that carries an
/// edge label gets the label's own room — that is the only place the
/// label can stand, so only labelled pairs pay for it.
///
/// `up[k]`/`down[k]` are row `k`'s largest half-extents towards and away
/// from the origin (frame bands included), `labelled[k]` says an edge
/// label sits between rows `k` and `k+1`. Row 0 stays at 0 and every
/// following row is pushed away from the origin and snapped *outward*,
/// so the printed grid can never close a gap and the stack is
/// deterministic.
pub(crate) fn stack_rows(up: &[f64], down: &[f64], labelled: &[bool]) -> Vec<f64> {
    let n = up.len().min(down.len());
    let mut y = vec![0.0f64; n];
    for k in 1..n {
        let mut pitch = down[k - 1] + up[k] + MIN_GAP_CM;
        if labelled.get(k - 1).copied().unwrap_or(false) {
            // A label stands `ABOVE_OFFSET` above its line's midpoint and
            // is `2 * LABEL_HALF_H` tall: with pitch P its top is
            // `(y_above + y_below)/2 + ABOVE_OFFSET + LABEL_HALF_H`, and
            // that must clear the row above by `MIN_GAP_CM` — which for a
            // vertical edge gives P/2 >= down + ABOVE_OFFSET +
            // LABEL_HALF_H + MIN_GAP_CM.
            let labelled_pitch =
                2.0 * (down[k - 1] + ABOVE_OFFSET + LABEL_HALF_H + MIN_GAP_CM);
            pitch = pitch.max(labelled_pitch);
        }
        y[k] = snap_lo(y[k - 1] - pitch);
    }
    y
}

/// Route one edge around non-endpoint node boxes.
///
/// Returns `None` when the straight segment is already clear — the
/// caller then emits the exact historical `\draw` line, so clean
/// graphs are provably untouched (golden parity). Otherwise a point on
/// the segment pushed perpendicular to it until both halves clear all
/// boxes (bounded: 8 pushes of 0.6cm; the midpoint first, then a
/// little along the segment each way, and each of those on both
/// sides).
///
/// Both sides, because a box that only grazes the line blocks the near
/// side while the far side is free — that is exactly a wide fan-out's
/// inner sibling, where the parent's edge to an outer child has to
/// cross the whole row. The push along the segment exists for the same
/// reason: with a rank of boxes on the line, the half that has to climb
/// over them is shorter at a third than at the middle. The historical
/// side is tried first so no diagram that routes today changes a byte.
/// Exhaustion is `Err` naming the edge — never a line through a node,
/// never a loop.
pub(crate) fn route_edge(
    from: &str,
    to: &str,
    a: (f64, f64),
    b: (f64, f64),
    boxes: &[(String, (f64, f64, f64, f64))],
    line: usize,
    stmt: &str,
) -> Result<Option<(f64, f64)>, crate::error::Error> {
    let blocked: Vec<(f64, f64, f64, f64)> = boxes
        .iter()
        .filter(|(id, _)| id != from && id != to)
        .map(|(_, r)| *r)
        .collect();
    if !blocked.iter().any(|r| seg_hits_rect(a.0, a.1, b.0, b.1, *r)) {
        return Ok(None);
    }
    // Perpendicular unit, and the first blocking box (the one whose
    // side the historical router followed).
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    let (px, py) = (-dy / len, dx / len);
    let hit = blocked
        .iter()
        .find(|r| seg_hits_rect(a.0, a.1, b.0, b.1, **r))
        .unwrap();
    let (cx, cy) = ((hit.0 + hit.2) / 2.0, (hit.1 + hit.3) / 2.0);
    let (mx, my) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    // Which side the historical router tried first: the sign of the
    // midpoint's offset from the hit box's centre projected onto the
    // perpendicular (a box centred exactly on the midpoint keeps the
    // positive side). It is kept *first* so that every diagram that
    // routes today keeps the exact bend it always had — the offsets
    // below only ever add candidates after it.
    let first = if (mx + px - cx) * px + (my + py - cy) * py >= 0.0 { 1.0 } else { -1.0 };
    // The midpoint first (the historical bend), then a little along the
    // segment each way: when a whole rank of boxes sits on the line, the
    // half that has to climb over them is shorter at a third than at the
    // middle. Fixed ladder, no search, no randomness.
    for frac in [0.5, 0.4, 0.6] {
        let base = (a.0 + (b.0 - a.0) * frac, a.1 + (b.1 - a.1) * frac);
        for side in [first, -first] {
            for k in 1..=8 {
                let t = 0.6 * k as f64 * side;
                let m = (base.0 + px * t, base.1 + py * t);
                let clear = !blocked.iter().any(|r| {
                    seg_hits_rect(a.0, a.1, m.0, m.1, *r) || seg_hits_rect(m.0, m.1, b.0, b.1, *r)
                });
                if clear {
                    return Ok(Some(m));
                }
            }
        }
    }
    Err(crate::error::Error::new(
        format!("edge {from}->{to} crosses a node box; reroute exhausted"),
        line,
        stmt.to_string(),
    ))
}

/// The *default* frame around placed member points: the box model's
/// smallest node (`box_half_w` floor, one line) plus the frame pads.
/// This is the baseline a frame is compared against — anything wider
/// or taller than this is a label-driven expansion worth reporting.
/// Layout-first rule: inputs are placed coordinates, outputs never
/// move them.
pub(crate) fn cluster_box(pts: &[(f64, f64)]) -> Option<((f64, f64, f64, f64), (f64, f64))> {
    if pts.is_empty() {
        return None;
    }
    let half_ws = vec![box_half_w(0.0); pts.len()];
    let half_hs = vec![NODE_HALF_H; pts.len()];
    cluster_box_fit_h(pts, &half_ws, &half_hs, 0.0)
}

/// The frame as an obstacle: member boxes (width *and* the real line
/// height) plus `FRAME_SIDE_PAD` air, the title band on one side and
/// the margin on the other. Extents come from the member boxes, so a
/// two-line member grows the frame instead of spilling out of it, and a
/// member box is always *inside* the frame — the old fixed 1.2cm margin
/// cut through every node wider than it. The band (`FRAME_TOP_PAD`) is
/// the frame's own clearance from the rank on that side: the same
/// numbers the placement reserves. Rects snap outward to the printed
/// grid, so the one-decimal coordinates TikZ draws can never round a
/// member box out through its frame.
pub(crate) fn cluster_box_fit_h(
    pts: &[(f64, f64)],
    half_ws: &[f64],
    half_hs: &[f64],
    title_w: f64,
) -> Option<((f64, f64, f64, f64), (f64, f64))> {
    cluster_box_fit_side(pts, half_ws, half_hs, title_w, TitleSide::Top)
}

/// Which inside edge of a frame carries its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TitleSide {
    /// Band above the top member boxes (the historical position).
    Top,
    /// Band below the bottom member boxes: used when every top corner
    /// would sit under an incoming edge, so the title moves to the
    /// frame side no edge enters from.
    Bottom,
}

/// A frame rect plus where its title goes and whether the text needs a
/// white knockout (nothing was clear — legible beats absent).
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameTitle {
    pub rect: (f64, f64, f64, f64),
    pub at: (f64, f64),
    pub anchor: &'static str,
    pub knockout: bool,
}

/// Frame rect with the title band on `side`, plus the title anchor for
/// that side's left corner.
pub(crate) fn cluster_box_fit_side(
    pts: &[(f64, f64)],
    half_ws: &[f64],
    half_hs: &[f64],
    title_w: f64,
    side: TitleSide,
) -> Option<((f64, f64, f64, f64), (f64, f64))> {
    if pts.is_empty() {
        return None;
    }
    let hw = |i: usize| {
        half_ws
            .get(i)
            .copied()
            .unwrap_or(box_half_w(0.0))
            .max(box_half_w(0.0))
    };
    let hh = |i: usize| half_hs.get(i).copied().unwrap_or(NODE_HALF_H);
    let mut x0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut yt = f64::NEG_INFINITY;
    let mut yb = f64::INFINITY;
    for (i, p) in pts.iter().enumerate() {
        x0 = x0.min(p.0 - hw(i) - FRAME_SIDE_PAD);
        x1 = x1.max(p.0 + hw(i) + FRAME_SIDE_PAD);
        yt = yt.max(p.1 + hh(i));
        yb = yb.min(p.1 - hh(i));
    }
    // The title runs from x0 to the right: stretch for it too, and
    // stretch symmetrically — a title wider than its group grows the
    // frame around the members instead of pushing one edge out.
    let need = 0.1 + title_w + 0.2;
    if x1 - x0 < need {
        let centre = (x0 + x1) / 2.0;
        x0 = centre - need / 2.0;
        x1 = centre + need / 2.0;
    }
    let (x0, x1) = (snap_lo(x0), snap_hi(x1));
    // The y edges snap *inward*: outward rounding would grow the frame
    // past the envelope the placement reserved for it and eat the very
    // gap `stack_rows` established, while inward rounding still
    // contains the member boxes (the band is 0.65 and the margin 0.25,
    // both well over one grid step) and still holds the title.
    let (yt, yb) = match side {
        TitleSide::Top => (
            snap_lo(yt + FRAME_TOP_PAD),
            snap_hi(yb - FRAME_BOTTOM_PAD),
        ),
        TitleSide::Bottom => (
            snap_lo(yt + FRAME_BOTTOM_PAD),
            snap_hi(yb - FRAME_TOP_PAD),
        ),
    };
    match side {
        TitleSide::Top => Some(((x0, yt, x1, yb), (x0 + 0.1, yt - 0.1))),
        TitleSide::Bottom => Some(((x0, yt, x1, yb), (x0 + 0.1, yb + 0.1))),
    }
}

/// The box a frame title occupies, for a frame rect, a width and a
/// side/alignment: `(left, bottom, right, top)` in screen coords, i.e.
/// the same (min-x, min-y, max-x, max-y) convention the probe uses.
fn title_box(r: (f64, f64, f64, f64), title_w: f64, side: TitleSide, right: bool) -> (f64, f64, f64, f64) {
    let (x0, x1) = if right {
        (r.2 - 0.1 - title_w, r.2 - 0.1)
    } else {
        (r.0 + 0.1, r.0 + 0.1 + title_w)
    };
    match side {
        TitleSide::Top => (x0, r.1 - 0.1 - FRAME_TITLE_H, x1, r.1 - 0.1),
        TitleSide::Bottom => (x0, r.3 + 0.1, x1, r.3 + 0.1 + FRAME_TITLE_H),
    }
}

/// Frame rect and title placement for a group, with the title treated
/// as an obstacle like any other box: the first inside corner no edge
/// segment crosses wins, in the order top-left, top-right, then the
/// bottom band's left and right. A frame whose title is wider than its
/// group has no clear corner — the bottom corners still work, because
/// the band moves to the frame side no edge enters from. When even that
/// fails the title keeps the historical top-left spot with a white
/// knockout, and the picture stays legible instead of dropping the
/// label.
pub(crate) fn frame_with_title(
    pts: &[(f64, f64)],
    half_ws: &[f64],
    half_hs: &[f64],
    title_w: f64,
    prefer: TitleSide,
    segs: &[((f64, f64), (f64, f64))],
) -> Option<FrameTitle> {
    let clear = |r: (f64, f64, f64, f64)| {
        !segs
            .iter()
            .any(|(a, b)| seg_hits_rect(a.0, a.1, b.0, b.1, r))
    };
    // The preferred side first (it is the one whose band the placement
    // reserved), then the other side, each left corner before right.
    let other = match prefer {
        TitleSide::Top => TitleSide::Bottom,
        TitleSide::Bottom => TitleSide::Top,
    };
    for side in [prefer, other] {
        let Some((rect, _)) = cluster_box_fit_side(pts, half_ws, half_hs, title_w, side) else {
            return None;
        };
        for right in [false, true] {
            let t = title_box(rect, title_w, side, right);
            if clear(t) {
                let (anchor, at) = match (side, right) {
                    (TitleSide::Top, false) => ("north west", (rect.0 + 0.1, rect.1 - 0.1)),
                    (TitleSide::Top, true) => ("north east", (rect.2 - 0.1, rect.1 - 0.1)),
                    (TitleSide::Bottom, false) => ("south west", (rect.0 + 0.1, rect.3 + 0.1)),
                    (TitleSide::Bottom, true) => ("south east", (rect.2 - 0.1, rect.3 + 0.1)),
                };
                return Some(FrameTitle {
                    rect,
                    at,
                    anchor,
                    knockout: false,
                });
            }
        }
    }
    // Every corner is crossed: keep the preferred side — the band the
    // placement reserved — and knock the text out of whatever runs under
    // it. Legible beats moved into a margin nobody reserved.
    let (rect, at) = cluster_box_fit_side(pts, half_ws, half_hs, title_w, prefer)?;
    Some(FrameTitle {
        rect,
        at,
        anchor: match prefer {
            TitleSide::Top => "north west",
            TitleSide::Bottom => "south west",
        },
        knockout: true,
    })
}

#[cfg(test)]
pub(crate) mod probe {
    //! Output-side geometry for the collision tests: the boxes an
    //! emitted `tikzpicture` really places, re-derived from the
    //! emitted text with the emitter's own models. Testing the output
    //! (not the internals) is the point — the invariant is about what
    //! TikZ draws.

    use super::*;
    use std::collections::HashMap;

    /// One placed element and its box.
    #[derive(Debug)]
    pub(crate) struct Item {
        pub what: String,
        pub rect: (f64, f64, f64, f64),
    }

    /// `x` at the head of `s`, with the rest.
    fn num(s: &str) -> Option<(f64, &str)> {
        let end = s
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
            .unwrap_or(s.len());
        if end == 0 {
            return None;
        }
        s[..end].parse::<f64>().ok().map(|v| (v, &s[end..]))
    }

    /// `(x, y)` after the first ` at (`.
    fn at_xy(s: &str) -> Option<(f64, f64)> {
        let rest = s.split_once(" at (")?.1;
        let (x, rest) = num(rest)?;
        let (y, _) = num(rest.strip_prefix(',')?)?;
        Some((x, y))
    }

    /// Text of the first `{...}` group.
    fn braced(s: &str) -> Option<&str> {
        let start = s.find('{')?;
        let mut depth = 0usize;
        for (i, c) in s.char_indices().filter(|(i, _)| *i >= start) {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return s.get(start + 1..i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Label width estimate for already-escaped emitted text (the same
    /// number `mermaid::est_width` fed the emitters).
    fn est_w(text: &str) -> f64 {
        crate::autolayout::label_len(text) as f64 * crate::autolayout::NODE_CHAR_CM
    }

    /// The first two parenthesised endpoint tokens of a `\draw` line.
    fn endpoints(s: &str) -> Option<(&str, &str)> {
        let mut it = s.split('(').skip(1);
        let a = it.next()?.split(')').next()?;
        let b = it.next()?.split(')').next()?;
        Some((a, b))
    }

    /// The `(x,y)` of the `n`-th parenthesised pair on a line.
    fn nth_xy(s: &str, n: usize) -> Option<(f64, f64)> {
        let tok = s.split('(').nth(n + 1)?.split(')').next()?;
        let (x, rest) = num(tok.trim())?;
        let (y, _) = num(rest.strip_prefix(',')?)?;
        Some((x, y))
    }

    /// The two corners of a `\draw (x,y) rectangle (x,y)` frame.
    fn first_xy(s: &str) -> Option<(f64, f64)> {
        nth_xy(s, 0)
    }

    fn second_xy(s: &str) -> Option<(f64, f64)> {
        nth_xy(s, 1)
    }

    /// Every straight edge segment an emitted picture draws, in placed
    /// coordinates: node ids resolve to their centres, literal `x,y`
    /// tokens resolve to themselves, and a rerouted polyline contributes
    /// one segment per leg. `rectangle` frames and `midway` labels are
    /// not edges.
    pub(crate) fn segments(tikz: &str) -> Vec<((f64, f64), (f64, f64))> {
        let mut centres: HashMap<&str, (f64, f64)> = HashMap::new();
        for line in tikz.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("\\node (") {
                if let Some((id, _)) = rest.split_once(')') {
                    if let Some(xy) = at_xy(rest) {
                        centres.insert(id, xy);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for line in tikz.lines() {
            let t = line.trim();
            if !t.starts_with("\\draw[") || t.contains(" rectangle ") {
                continue;
            }
            let path = match t.split_once("] ") {
                Some((_, p)) => p,
                None => continue,
            };
            let mut pts: Vec<(f64, f64)> = Vec::new();
            for tok in path.split('(').skip(1) {
                let end = match tok.split(')').next() {
                    Some(e) => e,
                    None => continue,
                };
                if let Some(p) = resolve(end, &centres) {
                    pts.push(p);
                }
            }
            for w in pts.windows(2) {
                out.push((w[0], w[1]));
            }
        }
        out
    }

    /// Panic when any frame title is struck by an edge. A title is an
    /// obstacle like a node box: no segment may pass through it.
    pub(crate) fn assert_titles_clear(what: &str, tikz: &str) {
        let items = items(tikz);
        let segs = segments(tikz);
        for it in items.iter().filter(|i| i.what.starts_with("title ")) {
            for (a, b) in &segs {
                assert!(
                    !seg_hits_rect(a.0, a.1, b.0, b.1, it.rect),
                    "{what}: {} {:?} is crossed by edge {a:?}->{b:?}\n{tikz}",
                    it.what,
                    it.rect
                );
            }
        }
    }

    /// An endpoint token: a node id, or a literal `x,y`.
    fn resolve(tok: &str, centres: &HashMap<&str, (f64, f64)>) -> Option<(f64, f64)> {
        let tok = tok.trim();
        if let Some(p) = centres.get(tok) {
            return Some(*p);
        }
        let (x, rest) = num(tok)?;
        let (y, _) = num(rest.strip_prefix(',')?)?;
        Some((x, y))
    }

    /// Boxes of every placed element in an emitted `tikzpicture`: node
    /// boxes from their real label widths *and* line heights, group
    /// frames from their drawn rectangle, absolute placed labels, and
    /// the `midway,above` knockout of a straight edge (positioned from
    /// the node ids, exactly where TikZ puts it).
    pub(crate) fn items(tikz: &str) -> Vec<Item> {
        let mut centres: HashMap<&str, (f64, f64)> = HashMap::new();
        for line in tikz.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("\\node (") {
                if let Some((id, _)) = rest.split_once(')') {
                    if let Some(xy) = at_xy(rest) {
                        centres.insert(id, xy);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for line in tikz.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("\\node (") {
                let (Some((id, _)), Some((x, y)), Some(text)) =
                    (rest.split_once(')'), at_xy(rest), braced(rest))
                else {
                    continue;
                };
                out.push(Item {
                    what: format!("node {id}"),
                    rect: node_box_wh(x, y, box_half_w(est_w(text)), node_half_h(text)),
                });
                continue;
            }
            if t.starts_with("\\node[") {
                let (Some((x, y)), Some(text)) = (at_xy(t), braced(t)) else {
                    continue;
                };
                // Marker circles (`[*]` start/end) carry no text: nothing
                // to collide with a label.
                if text.trim().is_empty() {
                    continue;
                }
                // A frame title is anchored at a corner: it grows away
                // from that corner, so it is not a centred box.
                if let Some(anchor) = t.split("anchor=").nth(1).and_then(|a| a.split(',').next()) {
                    let w = est_w(text);
                    let (x0, x1) = if anchor.contains("west") {
                        (x, x + w)
                    } else {
                        (x - w, x)
                    };
                    let (yb, yt) = if anchor.contains("north") {
                        (y - FRAME_TITLE_H, y)
                    } else {
                        (y, y + FRAME_TITLE_H)
                    };
                    out.push(Item {
                        what: format!("title {text}"),
                        rect: (x0, yb, x1, yt),
                    });
                    continue;
                }
                out.push(Item {
                    what: format!("label {text}"),
                    rect: centred_box(x, y, label_half_w(est_w(text)), LABEL_HALF_H),
                });
                continue;
            }
            if t.starts_with("\\draw") && t.contains(" rectangle ") {
                let (Some(a), Some(b)) = (first_xy(t), second_xy(t)) else {
                    continue;
                };
                out.push(Item {
                    what: "frame".to_string(),
                    rect: (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)),
                });
                continue;
            }
            if t.starts_with("\\draw") && t.contains("node[midway") {
                let (Some((a, b)), Some(text)) = (endpoints(t), braced(t)) else {
                    continue;
                };
                let (Some(pa), Some(pb)) = (resolve(a, &centres), resolve(b, &centres)) else {
                    continue;
                };
                let (mx, my) = ((pa.0 + pb.0) / 2.0, (pa.1 + pb.1) / 2.0);
                out.push(Item {
                    what: format!("label {text}"),
                    rect: centred_box(mx, my + ABOVE_OFFSET, label_half_w(est_w(text)), LABEL_HALF_H),
                });
            }
        }
        out
    }

    /// Panic naming the first overlapping pair. Touching is not an
    /// overlap (`rects_overlap` is strict), so grid snapping cannot
    /// turn a clear diagram red.
    ///
    /// Frames are obstacles with one allowance: a frame surrounds its
    /// own members, so containment is legal (that is what a group box
    /// is for) — but a frame may never *cut* another box. A node or a
    /// label that is half in and half out of the dashed rectangle is
    /// exactly the stratum defect this pins.
    pub(crate) fn assert_clear(what: &str, tikz: &str) {
        let items = items(tikz);
        assert!(!items.is_empty(), "{what}: no boxes parsed");
        let inside = |f: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| {
            f.0 <= b.0 && f.1 <= b.1 && b.2 <= f.2 && b.3 <= f.3
        };
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let (a, b) = (&items[i], &items[j]);
                if !rects_overlap(a.rect, b.rect) {
                    continue;
                }
                if a.what == "frame" || b.what == "frame" {
                    let (f, other) = if a.what == "frame" {
                        (a.rect, b.rect)
                    } else {
                        (b.rect, a.rect)
                    };
                    assert!(
                        inside(f, other) || inside(other, f),
                        "{what}: frame {:?} cuts {} {:?}\n{tikz}",
                        f,
                        if a.what == "frame" { &b.what } else { &a.what },
                        other
                    );
                    continue;
                }
                panic!(
                    "{what}: {} {:?} overlaps {} {:?}\n{tikz}",
                    a.what, a.rect, b.what, b.rect
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_helpers_still_green() {
        // The move is mechanical: same cases the legend resolver
        // relied on, re-asserted at the new home.
        assert!(segs_cross((0.0, 0.0), (2.0, 2.0), (0.0, 2.0), (2.0, 0.0)));
        assert!(!segs_cross((0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)));
        assert!(seg_hits_rect(0.0, 0.0, 2.0, 0.0, (0.9, -0.5, 1.1, 0.5)));
        assert!(!seg_hits_rect(0.0, 0.0, 2.0, 0.0, (0.9, 0.6, 1.1, 1.0)));
        assert!(rects_overlap((0.0, 0.0, 1.0, 1.0), (0.5, 0.5, 2.0, 2.0)));
    }

    #[test]
    fn clean_edge_is_none() {
        let b = vec![("c".to_string(), node_box(9.0, 9.0))];
        assert_eq!(route_edge("a", "b", (0.0, 0.0), (2.0, 0.0), &b, 1, "a-->b").unwrap(), None);
    }

    #[test]
    fn push_goes_away_from_the_box() {
        // Vertical edge through a centered box: the midpoint must
        // leave to one side (|x| > 0) and both halves must clear.
        let b = vec![("c".to_string(), node_box(0.0, -2.4))];
        let m = route_edge("a", "d", (0.0, 0.0), (0.0, -4.8), &b, 2, "a-->d").unwrap().unwrap();
        assert!(m.0.abs() > 0.5, "pushed aside, got {m:?}");
        assert!(!seg_hits_rect(0.0, 0.0, m.0, m.1, b[0].1));
        assert!(!seg_hits_rect(m.0, m.1, 0.0, -4.8, b[0].1));
    }

    #[test]
    fn a_grazed_neighbour_sends_the_bend_to_the_far_side() {
        // N-1 in geometry terms: the parent's edge to an outer child of
        // a 4-wide fan-out passes 0.002cm over the inner sibling's box,
        // and the side the historical rule picks (the one the hit box's
        // centre sits on) pushes the midpoint straight into that box.
        // The far side has room, and the picture routes.
        let a = (0.0, 0.0);
        let b = (-12.0, -1.3);
        let boxes = vec![("c".to_string(), (-7.975, -1.75, -0.025, -0.85))];
        // Premise: the straight segment really is blocked.
        assert!(seg_hits_rect(a.0, a.1, b.0, b.1, boxes[0].1));
        let m = route_edge("a", "b", a, b, &boxes, 1, "a-->b")
            .expect("a plain tree routes")
            .expect("a bend");
        assert!(!seg_hits_rect(a.0, a.1, m.0, m.1, boxes[0].1), "first half clear: {m:?}");
        assert!(!seg_hits_rect(m.0, m.1, b.0, b.1, boxes[0].1), "second half clear: {m:?}");
        // The far side is above the line the box sits under.
        assert!(m.1 > -0.65, "bent away from the box, got {m:?}");
    }

    #[test]
    fn a_clear_segment_still_gets_no_bend() {
        // Golden parity: the extra candidates must never invent a bend
        // for a segment that was already clear.
        let boxes = vec![
            ("c".to_string(), (-7.9, -1.75, -4.0, -0.85)),
            ("d".to_string(), (4.0, -1.75, 7.9, -0.85)),
        ];
        assert_eq!(
            route_edge("a", "b", (0.0, 0.0), (-12.15, -1.3), &boxes, 1, "a-->b").unwrap(),
            None
        );
    }

    #[test]
    fn iteration_bound_errors() {
        // A wall wider than the 8-push reach (4.8cm): no sideways
        // midpoint can clear it — error, not a loop, not a line
        // through a node.
        let wall: Vec<(String, (f64, f64, f64, f64))> = (-24..=24)
            .map(|k| (format!("w{k}"), (k as f64 * 0.5 - 0.4, -3.0, k as f64 * 0.5 + 0.4, -1.0)))
            .collect();
        let e = route_edge("a", "b", (0.0, 0.0), (0.0, -4.8), &wall, 3, "a-->b").unwrap_err();
        assert!(e.to_string().contains("a->b"), "names the edge, got: {e}");
        assert!(e.to_string().contains(" --> line 3"), "line carried, got: {e}");
    }

    #[test]
    fn wide_neighbours_in_one_rank_are_pushed_apart() {
        // Three siblings with 33/33/8-char labels: 7.5cm boxes on the
        // 4.2cm pitch the layered placer hands out.
        let rank = [0usize, 0, 0];
        let half = [3.75, 3.75, 1.7];
        let mut cross = [-4.2, 0.0, 4.2];
        let before = rank_extent(&[0, 1, 2], &cross, &half);
        // The premise: the old geometry really did overlap.
        assert!(rects_overlap(
            centred_box(cross[0], 0.0, half[0], NODE_HALF_H),
            centred_box(cross[1], 0.0, half[1], NODE_HALF_H)
        ));
        assert!(separate_ranks(&rank, &mut cross, &half), "the pass moves it");
        for i in 0..3 {
            for j in (i + 1)..3 {
                let (a, b) = (
                    centred_box(cross[i], 0.0, half[i], NODE_HALF_H),
                    centred_box(cross[j], 0.0, half[j], NODE_HALF_H),
                );
                assert!(!rects_overlap(a, b), "boxes {i},{j} still touch: {a:?} {b:?}");
                assert!(b.0 - a.2 >= MIN_GAP_CM - 1e-9, "gap kept: {a:?} {b:?}");
            }
        }
        // Re-centred on its own centre (grid snapping costs <=0.05).
        let after = rank_extent(&[0, 1, 2], &cross, &half);
        let drift = ((after.0 + after.1) - (before.0 + before.1)) / 2.0;
        assert!(drift.abs() <= 0.06, "rank centre kept, drift={drift}");
        // Snapped: every coordinate lands on the printed grid.
        for v in cross {
            assert!((v - snap_cm(v)).abs() < 1e-9, "{v} off grid");
        }
    }

    #[test]
    fn clear_rank_is_untouched() {
        // The default 4.2 pitch with short labels: nothing to do, and
        // "nothing" means not one ulp of movement (byte parity).
        let rank = [0usize, 0, 1, 0];
        let half = [1.7, 1.7, 1.7, 1.7];
        let mut cross = [-2.1, 2.1, 0.0, 6.3];
        assert!(!separate_ranks(&rank, &mut cross, &half));
        assert_eq!(cross, [-2.1, 2.1, 0.0, 6.3]);
    }

    #[test]
    fn sweep_is_deterministic_and_terminates() {
        let rank = [1usize, 0, 1, 0, 2, 1];
        let half = [2.5, 1.9, 2.5, 1.9, 3.0, 2.5];
        let mut a = [-2.1, -2.1, 2.1, 2.1, 0.0, 0.0];
        let mut b = a;
        separate_ranks(&rank, &mut a, &half);
        separate_ranks(&rank, &mut b, &half);
        assert_eq!(a, b, "same input, same output");
        // Idempotent once clear: a second call reports no movement.
        assert!(!separate_ranks(&rank, &mut a, &half));
    }

    #[test]
    fn label_slot_keeps_clear_slots_and_nudges_blocked_ones() {
        let blocked = vec![node_box(0.0, 0.0)];
        assert!(
            matches!(label_slot(0.0, -4.0, 1.0, &blocked), Some(Slot::Keep)),
            "clear default stays put"
        );
        match label_slot(0.0, 0.0, 1.0, &blocked) {
            Some(Slot::Move(x, y)) => {
                let b = centred_box(x, y, 1.0, LABEL_HALF_H);
                assert!(!rects_overlap(b, node_box(0.0, 0.0)), "moved clear: {b:?}");
                assert_eq!((x, y), (snap_cm(x), snap_cm(y)), "moved on grid");
            }
            _ => panic!("blocked default must move"),
        }
    }

    #[test]
    fn label_slot_gives_up_after_the_bounded_search() {
        // A wall covering every slot: no loop, no line through a node —
        // the caller keeps the default and reports it.
        let wall: Vec<(f64, f64, f64, f64)> = (-8..=8)
            .map(|k| {
                let x = k as f64 * 0.5;
                (x - 0.3, -3.0, x + 0.3, 3.0)
            })
            .collect();
        assert!(label_slot(0.0, 0.0, 1.0, &wall).is_none());
    }

    #[test]
    fn two_line_label_is_two_lines_tall() {
        // The height comes from the real line count: one line keeps the
        // historical 0.9cm box, two lines own 1.08, three 1.47 — the
        // box has to draw both lines, not one line and a spill.
        assert_eq!(label_lines("single"), 1);
        assert_eq!(label_lines("first\\\\second"), 2);
        assert_eq!(label_lines("a\\\\b\\\\c"), 3);
        assert_eq!(node_half_h("single"), NODE_HALF_H);
        let two = node_half_h("first\\\\second");
        assert!(
            (two - (2.0 * LINE_CM / 2.0 + NODE_PAD_CM)).abs() < 1e-9,
            "two lines: {two}"
        );
        assert!(two > NODE_HALF_H, "two lines are taller than one: {two}");
        let three = node_half_h("a\\\\b\\\\c");
        assert!(three > two, "three lines are taller: {three}");
        // A two-line label's box really spans both baselines.
        let r = node_box_wh(0.0, 0.0, 1.7, two);
        assert!(r.3 - r.1 >= 2.0 * LINE_CM, "box covers both lines: {r:?}");
        // Escapes are not line breaks.
        assert_eq!(label_lines("a\\_b"), 1);
    }

    #[test]
    fn rows_are_pushed_apart_by_real_heights() {
        // Two 6-line rows on the layered 2.4cm pitch: their boxes
        // overlap by 0.24 — the sweep must move the lower row down.
        let rank = [0usize, 1];
        let half_h = [node_half_h("a\\\\b\\\\c\\\\d\\\\e\\\\f"); 2];
        let mut along = [0.0f64, -2.4];
        assert!(rects_overlap(
            node_box_wh(0.0, along[0], 1.7, half_h[0]),
            node_box_wh(0.0, along[1], 1.7, half_h[1])
        ));
        assert!(separate_rows(&rank, &mut along, &half_h, &half_h));
        let (a, b) = (
            node_box_wh(0.0, along[0], 1.7, half_h[0]),
            node_box_wh(0.0, along[1], 1.7, half_h[1]),
        );
        assert!(!rects_overlap(a, b), "rows separated: {a:?} {b:?}");
        assert!(a.1 - b.3 >= MIN_GAP_CM - 1e-9, "gap kept: {a:?} {b:?}");
        assert_eq!(along[0], 0.0, "the first row never moves");
        assert_eq!(along[1], snap_cm(along[1]), "snapped to the grid");
    }

    #[test]
    fn clear_rows_are_untouched() {
        // Default pitch, one- and two-line labels: nothing is pushed,
        // and "nothing" means not one ulp of movement (byte parity).
        let rank = [0usize, 1, 2];
        let half_h = [NODE_HALF_H, node_half_h("one\\\\two"), NODE_HALF_H];
        let mut along = [0.0f64, -2.4, -4.8];
        assert!(!separate_rows(&rank, &mut along, &half_h, &half_h));
        assert_eq!(along, [0.0, -2.4, -4.8]);
    }

    #[test]
    fn frame_wraps_its_members_and_reserves_its_title() {
        // One member node, one-line label: the frame is the member box
        // plus the side air, and its top edge sits the title band above
        // the box — never through it (the old 1.2cm center margin cut
        // every box narrower than 1.2+1.7).
        let pts = [(0.0, 0.0)];
        let half_ws = [box_half_w(0.0)];
        let half_hs = [NODE_HALF_H];
        let (r, _) = cluster_box_fit_h(&pts, &half_ws, &half_hs, 0.0).unwrap();
        assert!(r.0 <= -half_ws[0], "left edge wraps the box: {r:?}");
        assert!(r.2 >= half_ws[0], "right edge wraps the box: {r:?}");
        assert!(
            (r.1 - (NODE_HALF_H + FRAME_TOP_PAD)).abs() < 1e-9,
            "title band above the box: {r:?}"
        );
        assert!(
            (r.3 - (-NODE_HALF_H - FRAME_BOTTOM_PAD)).abs() < 1e-9,
            "margin below the box: {r:?}"
        );
        // A multi-line member grows the frame with the box (in grid
        // steps: the band never shrinks below its title).
        let (r2, _) = cluster_box_fit_h(&pts, &half_ws, &[node_half_h("one\\\\two")], 0.0).unwrap();
        assert!(r2.1 >= NODE_HALF_H + FRAME_TOP_PAD - 1e-9, "band kept: {r2:?}");
        assert!(r2.3 <= -(NODE_HALF_H + FRAME_BOTTOM_PAD) + 1e-9, "margin kept: {r2:?}");
        let (r4, _) = cluster_box_fit_h(&pts, &half_ws, &[node_half_h("a\\\\b\\\\c\\\\d")], 0.0).unwrap();
        assert!(r4.1 > r.1 && r4.3 < r.3, "taller member, taller frame: {r4:?}");
        // The frame contains every member box it drew around.
        for hh in [NODE_HALF_H, node_half_h("a\\\\b\\\\c\\\\d")] {
            let (rf, _) = cluster_box_fit_h(&pts, &half_ws, &[hh], 0.0).unwrap();
            assert!(rf.1 >= hh && rf.3 <= -hh, "member inside: {rf:?} half={hh}");
        }
        // The default baseline (the comparison the emitter reports
        // against) is exactly this member-aware default.
        assert_eq!(cluster_box(&pts), Some((r, (r.0 + 0.1, r.1 - 0.1))));
        // A wide title grows the frame symmetrically around the members.
        let (r3, _) = cluster_box_fit_h(&pts, &half_ws, &half_hs, 20.0).unwrap();
        let (c2, c3) = ((r2.0 + r2.2) / 2.0, (r3.0 + r3.2) / 2.0);
        assert!((c2 - c3).abs() < 1e-9, "title grows both sides: {r3:?}");
        assert!(r3.2 - r3.0 >= 20.0, "title fits: {r3:?}");
        // The bottom band mirror-images the top one, for a title that
        // had to move away from an incoming edge.
        let (rb, _) = cluster_box_fit_side(&pts, &half_ws, &half_hs, 0.0, TitleSide::Bottom).unwrap();
        assert!(
            (rb.3 - (-NODE_HALF_H - FRAME_TOP_PAD)).abs() < 1e-9,
            "bottom band: {rb:?}"
        );
        assert!(
            (rb.1 - (NODE_HALF_H + FRAME_BOTTOM_PAD)).abs() < 1e-9,
            "top margin when the band is below: {rb:?}"
        );
    }

    #[test]
    fn probe_reads_the_boxes_the_emitter_prints() {
        let tikz = "  \\node (a) at (0.0,0.0) [box] {alpha};\n  \\node (b) at (4.2,0.0) [box] {beta};\n  \\draw[->] (a) -- (b) node[midway,above,fill=white,inner sep=1pt,font=\\footnotesize] {go};\n";
        let items = probe::items(tikz);
        assert_eq!(items.len(), 3, "two nodes and one edge label: {items:?}");
        // alpha is 5 chars: 1.7 half-width, the floor; the label sits
        // between the boxes at the midpoint, above the line.
        assert_eq!(items[0].rect, (-1.7, -0.45, 1.7, 0.45));
        assert!((items[2].rect.1 - (ABOVE_OFFSET - LABEL_HALF_H)).abs() < 1e-9);
        probe::assert_clear("clean pair", tikz);
    }
}
