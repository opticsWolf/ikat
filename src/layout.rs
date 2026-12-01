//! Shared 2D geometry: segment intersection (moved verbatim from
//! `plot.rs` — the legend resolver's muscle, reused not rewritten),
//! plus the diagram node-box model, the collision pass, and the edge
//! router.
//!
//! Coordinates are TikZ cm on the placed canvas. Node boxes are
//! conservative estimates (the emitter never sees rendered text
//! metrics): half-width from the label (`box_half_w`), half-height
//! 0.45. Short labels keep the historical 3.4×0.9 box; wide ones
//! grow, and `separate_ranks` pushes the rank apart so they cannot
//! overlap. Everything here is deterministic and separation-only:
//! a diagram that was already clear comes out byte-identical.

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
/// Labels set the width, never the height.
pub(crate) const NODE_HALF_H: f64 = 0.45;

/// Label-aware box: the estimate (full label width + inner-sep
/// headroom) widens routing clearance past the conservative default
/// for long labels; short labels keep the exact old box, so clean
/// graphs route byte-identically. The placement pass hands the
/// emitter its half-widths, so one model serves routing, collision
/// and measurement.
pub(crate) fn node_box_hw(x: f64, y: f64, half_w: f64) -> (f64, f64, f64, f64) {
    (x - half_w, y - NODE_HALF_H, x + half_w, y + NODE_HALF_H)
}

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
/// index) and separation-only: a rank whose boxes already clear each
/// other is returned untouched, which is why clean diagrams keep
/// their coordinates byte for byte. The sweep repeats at most
/// `SWEEP_PASSES` times — a separation-only relaxation that only
/// fires when snapping re-introduces an overlap — with `MIN_GAP_CM`
/// air between boxes it had to move.
///
/// Cross-rank pairs are out of scope here: the layered placer puts
/// each rank on its own line (2.4cm pitch, 0.9cm boxes), so only
/// same-rank pairs can collide along the cross axis.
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
                if cross[i] - half[i] < cursor - 1e-9 {
                    cross[i] = cursor + MIN_GAP_CM + half[i];
                    pushed = true;
                }
                cursor = cursor.max(cross[i] + half[i]);
            }
            if !pushed {
                break;
            }
            rank_moved = true;
            // Re-centre on the rank's own centre: the flow keeps its
            // axis and a widened rank grows symmetrically.
            let (lo, hi) = rank_extent(members, cross, half);
            let shift = centre - (lo + hi) / 2.0;
            for &i in members.iter() {
                cross[i] = snap_cm(cross[i] + shift);
            }
        }
        moved |= rank_moved;
    }
    moved
}

/// Route one edge around non-endpoint node boxes.
///
/// Returns `None` when the straight segment is already clear — the
/// caller then emits the exact historical `\draw` line, so clean
/// graphs are provably untouched (golden parity). Otherwise a
/// midpoint pushed perpendicular to the segment until both halves
/// clear all boxes (bounded: 8 pushes of 0.6cm). Exhaustion is
/// `Err` naming the edge — never a line through a node, never a
/// loop.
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
    // Perpendicular unit, side away from the first hit box's center
    // (deterministic: no search, no tie-break needed).
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    let (px, py) = (-dy / len, dx / len);
    let hit = blocked
        .iter()
        .find(|r| seg_hits_rect(a.0, a.1, b.0, b.1, **r))
        .unwrap();
    let (cx, cy) = ((hit.0 + hit.2) / 2.0, (hit.1 + hit.3) / 2.0);
    let (mx, my) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let side = if (mx + px - cx) * px + (my + py - cy) * py >= 0.0 { 1.0 } else { -1.0 };
    for k in 1..=8 {
        let t = 0.6 * k as f64 * side;
        let m = (mx + px * t, my + py * t);
        let clear = !blocked.iter().any(|r| {
            seg_hits_rect(a.0, a.1, m.0, m.1, *r) || seg_hits_rect(m.0, m.1, b.0, b.1, *r)
        });
        if clear {
            return Ok(Some(m));
        }
    }
    Err(crate::error::Error::new(
        format!("edge {from}->{to} crosses a node box; reroute exhausted"),
        line,
        stmt.to_string(),
    ))
}

/// Composite/subgraph box around placed member points: pads and the
/// inside-top label position. Layout-first rule — inputs are placed
/// coordinates, outputs never move them.
pub(crate) fn cluster_box(pts: &[(f64, f64)]) -> Option<((f64, f64, f64, f64), (f64, f64))> {
    if pts.is_empty() {
        return None;
    }
    let (x0, x1) = (
        pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) - 1.2,
        pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max) + 1.2,
    );
    // Screen coords: top is max y. Half-row headroom for the
    // inside-top label (the state-box rule).
    let (yt, yb) = (
        pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max) + 1.1,
        pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) - 0.7,
    );
    Some(((x0, yt, x1, yb), (x0 + 0.1, yt - 0.1)))
}

/// Label-aware cluster box: member half-widths (label estimates, not
/// bare centers) plus the inside-top title width set the rect, so
/// overlong labels land inside the drawn box instead of over its
/// edge. Members without estimates keep the 1.2 default margin;
/// vertical margins match `cluster_box` exactly.
pub(crate) fn cluster_box_fit(
    pts: &[(f64, f64)],
    half_ws: &[f64],
    title_w: f64,
) -> Option<((f64, f64, f64, f64), (f64, f64))> {
    if pts.is_empty() {
        return None;
    }
    let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
    for (i, p) in pts.iter().enumerate() {
        let hw = half_ws.get(i).copied().unwrap_or(1.2).max(1.2);
        x0 = x0.min(p.0 - hw);
        x1 = x1.max(p.0 + hw);
    }
    let (yt, yb) = (
        pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max) + 1.1,
        pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) - 0.7,
    );
    // Inside-top title runs right from x0: stretch for it too.
    x1 = x1.max(x0 + 0.1 + title_w + 0.2);
    Some(((x0, yt, x1, yb), (x0 + 0.1, yt - 0.1)))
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
    /// boxes from their real label widths, absolute placed labels, and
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
                    rect: node_box_hw(x, y, box_half_w(est_w(text))),
                });
                continue;
            }
            if t.starts_with("\\node[") {
                let (Some((x, y)), Some(text)) = (at_xy(t), braced(t)) else {
                    continue;
                };
                out.push(Item {
                    what: format!("label {text}"),
                    rect: centred_box(x, y, label_half_w(est_w(text)), LABEL_HALF_H),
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
    pub(crate) fn assert_clear(what: &str, tikz: &str) {
        let items = items(tikz);
        assert!(!items.is_empty(), "{what}: no boxes parsed");
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let (a, b) = (&items[i], &items[j]);
                assert!(
                    !rects_overlap(a.rect, b.rect),
                    "{what}: {} {:?} overlaps {} {:?}\n{tikz}",
                    a.what,
                    a.rect,
                    b.what,
                    b.rect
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
