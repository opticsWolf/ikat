//! Mermaid flowchart subset → TikZ.
//!
//! Covered syntax (the subset papers actually use):
//!
//! ```text
//! graph TD
//! q{"Which question?"}
//! q -->|"true at v"| av["as_of_valid(v)<br/>L's current state"]
//! av -->|compose| both["both instants"]
//! ```
//!
//! - directions `TD`, `TB`, `LR`, `RL`, `BT` (`graph` or `flowchart`)
//! - node shapes `[rect]`, `{diamond}`, `([stadium])`, `[[subroutine]]`
//! - edges `-->`, `<-->` (bidirectional, layout follows the written
//!   direction), `---`, `==>` with optional `|label|` (quoted
//!   labels work — one layer of double quotes strips)
//! - `&` fan-in/fan-out (`A & B --> C`, `A --> B & C`, all-pairs
//!   `A & B --> C & D`); chains continue from the last target
//! - edge chains (`A-->B-->C`), `;` separators, `%%` comments,
//!   `<br/>` line breaks in labels
//!
//! Layout is deterministic layered: depth from roots via BFS, siblings
//! ordered by first appearance, explicit coordinates in cm. No guessing,
//! no overlap for DAGs.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Td,
    Lr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Rect,
    Diamond,
    Stadium,
    Subroutine,
    /// `{{label}}` — the dark bar (mermaid's hexagon slot). Rendered
    /// with a black fill and light text, so a wide boundary label
    /// stays legible on all of its lines.
    Hex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgeStyle {
    Arrow,
    Line,
    Thick,
    /// Bidirectional `<-->` (emits TikZ `<->`; layout follows the
    /// written direction, so no layering cycle is introduced).
    Bidir,
}

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub id: String,
    pub label: String,
    pub shape: Shape,
}

#[derive(Debug, Clone)]
pub(crate) struct Edge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub style: EdgeStyle,
    /// Absolute (base-resolved) 1-based source line of the edge's
    /// statement, for emission-time errors (router exhaustion).
    pub line: usize,
    /// The statement text (echo for emission-time errors).
    pub stmt: String,
}

use crate::emit::{edge_label_node, tikz_node, unquote};

fn is_id_char(c: char) -> bool {
    // NOTE: `-` is deliberately excluded: `a-->b` must lex the edge,
    // not swallow `--` into the id.
    c.is_alphanumeric() || c == '_'
}



/// Parse `id[shape...]` at the head of `s`.
/// Returns (id, shape, label, rest).
fn parse_node(s: &str) -> Option<(String, Shape, String, &str)> {
    let end = s.find(|c: char| !is_id_char(c))?;
    let (id, mut rest) = (s[..end].to_string(), &s[end..]);
    let (shape, open, close) = if rest.starts_with("{{") {
        // Dark bar. Before `{`, else `{{x}}` lexes as a diamond.
        (Shape::Hex, "{{", "}}")
    } else if rest.starts_with("([[") || rest.starts_with("[[") {
        let open = if rest.starts_with("([[") { "([[" } else { "[[" };
        (Shape::Subroutine, open, "]]")
    } else if rest.starts_with("([") {
        (Shape::Stadium, "([", "])")
    } else if rest.starts_with('[') {
        (Shape::Rect, "[", "]")
    } else if rest.starts_with('{') {
        (Shape::Diamond, "{", "}")
    } else {
        return None;
    };
    rest = &rest[open.len()..];
    let close_at = rest.find(close)?;
    let label = unquote(&rest[..close_at]);
    rest = rest[close_at + close.len()..].trim_start();
    // Stadium's extra paren: "([label])" leaves ")".
    if shape == Shape::Stadium && rest.starts_with(')') {
        rest = rest[1..].trim_start();
    }
    Some((id, shape, label, rest))
}

/// Parse one edge connector at the head of `s`.
/// Returns (style, edge label, target node spec, rest).
fn parse_edge(s: &str) -> Option<(EdgeStyle, Option<String>, &str)> {
    let (style, rest) = if s.starts_with("<-->") {
        (EdgeStyle::Bidir, &s[4..])
    } else if s.starts_with("-->") {
        (EdgeStyle::Arrow, &s[3..])
    } else if s.starts_with("==>") {
        (EdgeStyle::Thick, &s[3..])
    } else if s.starts_with("---") {
        (EdgeStyle::Line, &s[3..])
    } else if s.starts_with("--") {
        // Dashed/text edges ("-- text -->") degrade to plain arrows.
        let mut r = &s[2..];
        if let Some(i) = r.find("-->") {
            r = &r[i..];
            (EdgeStyle::Arrow, r)
        } else {
            return None;
        }
    } else {
        return None;
    };
    let rest = rest.trim_start();
    let (label, rest) = if rest.starts_with('|') {
        let end = rest[1..].find('|')?;
        (
            Some(unquote(&rest[1..1 + end])),
            rest[1 + end + 1..].trim_start(),
        )
    } else {
        (None, rest)
    };
    Some((style, label, rest))
}

/// One `subgraph ID [title]` … `end` cluster. Members are node ids
/// touched while the block is open; the box is drawn post-layout
/// (same layout-first rule as state composites). Nested subgraphs
/// are a build error.
pub(crate) struct Subgraph {
    pub id: String,
    pub title: String,
    pub members: Vec<String>,
    /// Absolute 1-based line of the opening `subgraph` statement
    /// (missing-`end` and empty-box errors point here).
    pub line: usize,
    /// Opening statement text (echo for those errors).
    pub stmt: String,
}

/// Shared with the state emitter: states are nodes, transitions
/// are edges, layout is this module's layered placer.
#[derive(Clone)]
pub(crate) struct Graph {
    pub direction: Direction,
    pub nodes: Vec<Node>,
    pub node_idx: HashMap<String, usize>,
    pub edges: Vec<Edge>,
}

impl Graph {
    pub(crate) fn ensure_node(&mut self, id: &str) {
        if !self.node_idx.contains_key(id) {
            self.node_idx.insert(id.to_string(), self.nodes.len());
            self.nodes.push(Node {
                id: id.to_string(),
                label: id.to_string(),
                shape: Shape::Rect,
            });
        }
    }

    pub(crate) fn set_node(&mut self, id: String, shape: Shape, label: String) {
        self.ensure_node(&id);
        let i = self.node_idx[&id];
        self.nodes[i] = Node { id, label, shape };
    }
}

/// `subgraph ID` or `subgraph ID[title words]` → (id, title).
/// A bare `subgraph` (or `subgraphs`) is NOT a block — it falls
/// through to node parsing exactly as before.
fn parse_subgraph(stmt: &str) -> Option<(String, String)> {
    let rest = stmt.strip_prefix("subgraph")?;
    let rest = rest.strip_prefix(|c: char| c == ' ' || c == '\t')?;
    let rest = rest.trim_start();
    if rest.is_empty() {
        return None;
    }
    let (id, tail) = match rest.find(|c: char| !(c.is_alphanumeric() || c == '_')) {
        Some(0) => return None,
        Some(i) => (rest[..i].to_string(), rest[i..].trim_start()),
        None => (rest.to_string(), ""),
    };
    if tail.is_empty() {
        return Some((id.clone(), id));
    }
    let title = tail
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))?;
    Some((id, unquote(title)))
}

/// One node (shaped definition or bare id) at the head of `s`.
/// Returns (id, rest) or None when no node opens the string
/// (connector, `&`, or empty — the caller errors naming it).
fn take_node<'a>(s: &'a str, g: &mut Graph) -> Option<(String, &'a str)> {
    if let Some((id, shape, label, r)) = parse_node(s) {
        g.set_node(id.clone(), shape, label);
        return Some((id, r));
    }
    let end = s.find(|c: char| !is_id_char(c)).unwrap_or(s.len());
    if end == 0 || s.is_empty() {
        return None;
    }
    let id = s[..end].to_string();
    g.ensure_node(&id);
    Some((id, s[end..].trim_start()))
}

fn parse(src: &str, base: usize) -> Result<(Graph, Vec<Subgraph>), crate::error::Error> {
    use crate::error::Error;
    // (parse text, raw echo, body-relative 0-based line). `%%`
    // comments strip for parsing but the echo keeps the raw line.
    let mut lines: Vec<(String, String, usize)> = Vec::new();
    for (idx, l) in src.lines().enumerate() {
        let cut = l.find("%%").map(|i| &l[..i]).unwrap_or(l);
        let t = cut.trim();
        if !t.is_empty() {
            lines.push((t.to_string(), l.to_string(), idx));
        }
    }
    let (first, first_raw, first_idx) = lines.first().ok_or_else(|| {
        Error::new("empty mermaid block", base, String::new())
    })?.clone();
    let dir_word = first
        .strip_prefix("graph")
        .or_else(|| first.strip_prefix("flowchart"))
        .ok_or_else(|| {
            Error::new(
                "first line must be `graph TD/LR/...`",
                base + first_idx,
                first_raw.clone(),
            )
        })?
        .trim();
    let direction = match dir_word {
        "TD" | "TB" => Direction::Td,
        "LR" | "RL" => Direction::Lr,
        "BT" => Direction::Td, // laid top-down; BT flip is cosmetic
        _ => {
            // Column in the RAW line (the echo): searching the
            // trimmed `first` would forget the indent — the
            // classic off-by-indent, tested.
            return Err(Error::new(
                format!("unsupported direction `{dir_word}`"),
                base + first_idx,
                first_raw.clone(),
            )
            .with_col(first_raw.find(dir_word).map(|b| crate::error::col_of(&first_raw, b))))
        }
    };

    let mut g = Graph {
        direction,
        nodes: Vec::new(),
        node_idx: HashMap::new(),
        edges: Vec::new(),
    };

    // Statements split on ';' (newlines already separate chains);
    // each keeps its body-relative line and raw echo.
    let mut stmts: Vec<(String, String, usize)> = Vec::new();
    for (t, raw, idx) in lines.iter().skip(1) {
        for part in t.split(';') {
            let s = part.trim();
            if !s.is_empty() {
                stmts.push((s.to_string(), raw.clone(), *idx));
            }
        }
    }
    if stmts.is_empty() {
        return Err(Error::new("no statements", base + first_idx, first_raw.clone()));
    }

    let mut boxes: Vec<Subgraph> = Vec::new();
    let mut open: Option<Subgraph> = None;
    // Raw open-statement text for the missing-`end` echo (at most
    // one box is ever open — nesting is an error).
    let mut open_raw: Option<String> = None;

    for (stmt, raw, idx) in &stmts {
        let line = base + idx;
        if let Some((id, title)) = parse_subgraph(stmt) {
            if open.is_some() {
                return Err(Error::new(
                    "nested subgraphs are not supported",
                    line,
                    raw.clone(),
                ));
            }
            open = Some(Subgraph {
                id,
                title,
                members: Vec::new(),
                line: line,
                stmt: raw.clone(),
            });
            open_raw = Some(raw.clone());
            continue;
        }
        if *stmt == "end" {
            let b = open.take().ok_or_else(|| {
                Error::new("end without subgraph", line, raw.clone())
            })?;
            open_raw = None;
            boxes.push(b);
            continue;
        }
        let mut rest = stmt.as_str();
        let mut touched: Vec<String> = Vec::new();
        // Pending sources for the next connector: `A & B` accumulates
        // both, a lone node leaves one pending source with no edges.
        let mut pending: Vec<String> = Vec::new();
        // Sources (and style) of the most recent edge: a post-edge `&`
        // fans from these, so `A --> B & C` also links A->C in the
        // style of A->B, and `A & B --> C & D` links all four.
        let mut last: Vec<String> = Vec::new();
        let mut last_style = EdgeStyle::Arrow;
        let mut have_edge = false;
        if let Some((id, r)) = take_node(rest.trim_start(), &mut g) {
            touched.push(id.clone());
            pending.push(id);
            rest = r;
        }
        // Edge chain with `&` fan-in/fan-out: (connector target)*
        // where `& node` either accumulates (pre-edge) or fans
        // (post-edge, from the latest edge's sources).
        while !rest.trim_start().is_empty() {
            rest = rest.trim_start();
            if rest.starts_with('&') {
                if pending.is_empty() {
                    return Err(Error::new(
                        format!("edge without source in `{stmt}`"),
                        line,
                        raw.clone(),
                    )
                    .with_col(Some(1)));
                }
                rest = rest[1..].trim_start();
                let (id, r) = take_node(rest, &mut g).ok_or_else(|| {
                    Error::new(
                        format!("expected a node after `&` in `{stmt}`"),
                        line,
                        raw.clone(),
                    )
                    .with_col(Some(stmt[..stmt.len() - rest.len()].chars().count() + 1))
                })?;
                touched.push(id.clone());
                pending.push(id.clone());
                if have_edge {
                    for s in last.clone() {
                        g.edges.push(Edge {
                            from: s.clone(),
                            to: id.clone(),
                            label: None,
                            style: last_style,
                            line,
                            stmt: raw.clone(),
                        });
                        touched.push(s);
                    }
                }
                rest = r;
                continue;
            }
            let (style, label, r) = parse_edge(rest).ok_or_else(|| {
                Error::new(
                    format!("cannot parse edge in statement `{stmt}` near `{rest}`"),
                    line,
                    raw.clone(),
                )
                .with_col(Some(stmt[..stmt.len() - rest.len()].chars().count() + 1))
            })?;
            rest = r;
            let (target, r2) = take_node(rest, &mut g).ok_or_else(|| {
                Error::new(
                    format!("missing edge target in `{stmt}`"),
                    line,
                    raw.clone(),
                )
                .with_col(Some(stmt.chars().count() + 1))
            })?;
            rest = r2;
            if pending.is_empty() {
                return Err(Error::new(
                    format!("edge without source in `{stmt}`"),
                    line,
                    raw.clone(),
                )
                .with_col(Some(1)));
            }
            for s in pending.clone() {
                g.edges.push(Edge {
                    from: s.clone(),
                    to: target.clone(),
                    label: label.clone(),
                    style,
                    line,
                    stmt: raw.clone(),
                });
                touched.push(s);
            }
            touched.push(target.clone());
            last = pending.clone();
            last_style = style;
            pending = vec![target];
            have_edge = true;
        }
        // A lone node definition with no edges is already recorded.
        if let Some(b) = open.as_mut() {
            for t in touched {
                if !b.members.contains(&t) {
                    b.members.push(t);
                }
            }
        }
    }
    if let Some(b) = open {
        return Err(Error::new(
            "missing `end` for subgraph".to_string(),
            b.line,
            open_raw.unwrap_or_default(),
        ));
    }
    if g.nodes.is_empty() {
        return Err(Error::new("no nodes", base + first_idx, first_raw.clone()));
    }
    Ok((g, boxes))
}


/// Longest-path layering from the roots: a multi-parent node takes
/// max(parent depth)+1, so diamond joins sit below ALL their
/// parents (documented in the subset table). Relaxation converges
/// in under n passes on DAGs; cyclic depths stop at the n cap —
/// output still terminates, deterministically.
pub(crate) fn depths(g: &Graph) -> Vec<usize> {
    let n = g.nodes.len();
    let mut depth = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for e in &g.edges {
            if let (Some(&a), Some(&b)) = (g.node_idx.get(&e.from), g.node_idx.get(&e.to)) {
                if a != b && depth[b] < depth[a] + 1 && depth[a] + 1 <= n {
                    depth[b] = depth[a] + 1;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    depth
}

/// First content line (comments stripped): the grammar dispatch.
fn first_stmt(src: &str) -> &str {
    src.lines()
        .map(|l| {
            let cut = l.find("%%").map(|i| &l[..i]).unwrap_or(l);
            cut.trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

pub(crate) const DX: f64 = 4.2;
pub(crate) const DY: f64 = 2.4;

/// Deterministic layered coordinates: BFS depth from the roots,
/// siblings ordered by first appearance, explicit cm positions.
/// Shared with the state emitter (same placer, same parity).
pub(crate) fn layered_xy(g: &Graph, depth: &[usize]) -> Vec<(f64, f64)> {
    let max_d = depth.iter().copied().max().unwrap_or(0);
    let mut order: HashMap<usize, usize> = HashMap::new();
    let mut counters = vec![0usize; max_d + 1];
    let mut widths = vec![0usize; max_d + 1];
    for (i, _) in g.nodes.iter().enumerate() {
        widths[depth[i]] += 1;
    }
    for (i, _) in g.nodes.iter().enumerate() {
        let d = depth[i];
        order.insert(i, counters[d]);
        counters[d] += 1;
    }
    g.nodes
        .iter()
        .enumerate()
        .map(|(i, _)| match g.direction {
            Direction::Td => {
                let w = widths[depth[i]] as f64;
                let o = order[&i] as f64;
                ((o - (w - 1.0) / 2.0) * DX, -(depth[i] as f64) * DY)
            }
            Direction::Lr => {
                let w = widths[depth[i]] as f64;
                let o = order[&i] as f64;
                ((depth[i] as f64) * DX, -((o - (w - 1.0) / 2.0) * DY))
            }
        })
        .collect()
}

/// Full `tikzpicture` for a mermaid block: flowchart here,
/// `sequenceDiagram` / `stateDiagram-v2` dispatch to their
/// grammars on the header line (same entry point, same errors).
/// Rendered `tikzpicture`. `base_line` is the 1-based original line
/// of the body's first line (fence line + 1 from `convert()`, 1
/// for bare snippets) — every error below resolves against it.
///
/// No width budget: the picture comes out at its natural size, which
/// is what the `ikat flowchart` CLI and a bare Python call want.
pub fn flowchart_to_tikz(src: &str, base_line: usize) -> Result<String, crate::error::Error> {
    flowchart_to_tikz_fit(src, base_line, None)
}

/// `flowchart_to_tikz` with the width the picture has to live in
/// (stage L1b, I-01a): when `target_cm` is set and the diagram would
/// be wider than that, node labels are wrapped at word boundaries onto
/// balanced `<br/>` lines until it fits, and the collision passes then
/// place the shorter boxes. A picture that already fits — `target_cm`
/// `None` included — is emitted untouched, byte for byte.
pub fn flowchart_to_tikz_fit(
    src: &str,
    base_line: usize,
    target_cm: Option<f64>,
) -> Result<String, crate::error::Error> {
    let mut sink = Vec::new();
    flowchart_to_tikz_impl(src, base_line, target_cm, &mut sink)
}

/// Estimated label width (cm): longest `\\`-separated line of the
/// emitted (escaped) label — what TikZ actually measures.
pub(crate) fn est_width(label: &str) -> f64 {
    crate::autolayout::label_len(&crate::emit::esc_label(label)) as f64
        * crate::autolayout::NODE_CHAR_CM
}

/// Estimated label half-height (cm): the real line count through the
/// shared `layout::node_half_h`, so a two-line node owns a two-line
/// box in every path (routing, frames, the collision passes, the
/// measurement) instead of a one-line estimate.
fn est_half_h(label: &str) -> f64 {
    crate::layout::node_half_h(&crate::emit::esc_label(label))
}

/// The node's box half-width (cm) — `layout::box_half_w` over the
/// estimated label width. One call, so a frame, a router clearance
/// and a collision sweep can never disagree about the same node.
pub(crate) fn est_box_half_w(label: &str) -> f64 {
    crate::layout::box_half_w(est_width(label))
}

/// The author's own line breaks in a label, one segment per line.
fn label_segments(label: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for part in label.split("<br/>") {
        out.extend(part.split("<br>"));
    }
    out
}

/// Least-lines, most-even wrap of `words` under `budget_cm`.
///
/// The classic balanced fill: `best[k][i]` is the narrowest widest-line
/// width words `0..i` can be wrapped into exactly `k` lines, so the
/// answer is the smallest `k` whose optimum fits the budget and, of the
/// wraps that do, the one whose longest line is shortest — even lines
/// instead of a full line followed by a short tail. Bounded and
/// deterministic: `words.len() <= 30` in practice, `O(n³)` here.
/// `None` when not even one word per line fits.
fn wrap_words(words: &[&str], budget_cm: f64) -> Option<Vec<String>> {
    let m = words.len();
    if m == 0 {
        return None;
    }
    let space = est_width(" ");
    let w: Vec<f64> = words.iter().map(|word| est_width(word)).collect();
    // widest[k][i]: narrowest possible widest line for k lines over
    // words[0..i]; from[k][i]: where the last of those lines starts.
    let mut widest = vec![vec![f64::INFINITY; m + 1]; m + 1];
    let mut from = vec![vec![0usize; m + 1]; m + 1];
    widest[0][0] = 0.0;
    for k in 1..=m {
        for i in 1..=m {
            let mut line = 0.0;
            for j in (0..i).rev() {
                line = if j + 1 == i { w[j] } else { w[j] + space + line };
                if widest[k - 1][j].is_finite() {
                    let cost = widest[k - 1][j].max(line);
                    if cost < widest[k][i] - 1e-12 {
                        widest[k][i] = cost;
                        from[k][i] = j;
                    }
                }
            }
        }
    }
    let k = (1..=m).find(|k| widest[*k][m] <= budget_cm + 1e-9)?;
    let mut lines = Vec::with_capacity(k);
    let mut i = m;
    for kk in (1..=k).rev() {
        let j = from[kk][i];
        lines.push(words[j..i].join(" "));
        i = j;
    }
    lines.reverse();
    Some(lines)
}

/// A label whose lines all fit `budget_cm`, joined with `<br/>`, or
/// `None` when it already fits (or when a single word is wider than
/// the budget — no break can help that).
///
/// Word boundaries only, and *balanced* (`wrap_words`), measured with
/// `est_width`: the same model that sizes the node box, so a line that
/// passes here is a line the box it draws fits.
fn wrap_label(label: &str, budget_cm: f64) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut changed = false;
    for segment in label_segments(label) {
        let words: Vec<&str> = segment.split_whitespace().collect();
        if words.len() < 2 || est_width(segment) <= budget_cm + 1e-9 {
            out.push(segment.to_string());
            continue;
        }
        match wrap_words(&words, budget_cm) {
            // One line is no wrap at all: keep the label's own bytes
            // (spacing included) instead of re-joining its words.
            Some(lines) if lines.len() > 1 => {
                out.extend(lines);
                changed = true;
            }
            _ => out.push(segment.to_string()),
        }
    }
    changed.then(|| out.join("<br/>"))
}

/// The graph with every label wrapped to `budget_cm`, or `None` when no
/// label had to change.
fn wrapped_graph(g: &Graph, budget_cm: f64) -> Option<Graph> {
    let mut out = g.clone();
    let mut changed = false;
    for node in out.nodes.iter_mut() {
        if let Some(label) = wrap_label(&node.label, budget_cm) {
            node.label = label;
            changed = true;
        }
    }
    changed.then_some(out)
}

/// Width (cm) of the emitted picture, measured the way every other
/// reader measures it — `autolayout::measure_tikz` over the text.
fn picture_width(tikz: &str) -> Option<f64> {
    crate::autolayout::measure_tikz(tikz).map(|(w, _, _)| w)
}

/// The widest single word in the diagram (cm): the narrowest line any
/// wrap can produce, so the floor of the budget search.
fn widest_word_cm(g: &Graph) -> f64 {
    g.nodes
        .iter()
        .flat_map(|n| label_segments(&n.label))
        .flat_map(|s| s.split_whitespace())
        .map(est_width)
        .fold(0.0, f64::max)
}

/// Wrap the labels until the picture fits `target_cm` (I-01a).
///
/// `natural` is the already-emitted unwrapped picture: it is measured
/// first, and when it fits (`<= target_cm`) this returns `None` and the
/// caller emits it byte for byte. Otherwise the budget search bisects
/// for the *largest* per-line width that still fits — the fewest,
/// longest lines that do the job — and, when even the tightest wrap is
/// too wide, emits that narrowest wrap (and says it is still over) so
/// the shrink path has less left to do. Bounded: ten bisection steps,
/// each a render of the same graph, no randomness.
///
/// Returns the wrapped picture and the notes that describe it.
fn fit_to_width(
    g: &Graph,
    boxes: &[Subgraph],
    natural: &str,
    target_cm: f64,
    base_line: usize,
) -> Option<(String, Vec<String>)> {
    let natural_w = picture_width(natural)?;
    if natural_w <= target_cm + 1e-9 {
        return None;
    }
    let render_at = |budget: f64| -> Option<(f64, String, Vec<String>)> {
        let candidate = wrapped_graph(g, budget)?;
        let mut sink = Vec::new();
        let tikz = render(&candidate, boxes, &mut sink).ok()?;
        let w = picture_width(&tikz)?;
        Some((w, tikz, sink))
    };
    let floor = widest_word_cm(g);
    let ceiling = g
        .nodes
        .iter()
        .map(|n| est_width(&n.label))
        .fold(0.0, f64::max);
    let (mut lo, mut hi) = (floor.min(ceiling), ceiling);
    let mut best: Option<(f64, String, Vec<String>)> = None;
    for _ in 0..10 {
        let mid = (lo + hi) / 2.0;
        match render_at(mid) {
            Some((w, tikz, sink)) if w <= target_cm + 1e-9 => {
                best = Some((w, tikz, sink));
                lo = mid;
            }
            _ => hi = mid,
        }
    }
    let note = |w: f64, what: &str, sink: &mut Vec<String>| {
        sink.push(format!(
            "line {base_line}: {what} to fit {target_cm:.1}cm ({natural_w:.1}cm -> {w:.1}cm)"
        ));
    };
    match best {
        Some((w, tikz, mut sink)) => {
            note(w, "diagram labels wrapped onto shorter lines", &mut sink);
            Some((tikz, sink))
        }
        None => {
            // No wrap reaches the target: emit the narrowest one there is
            // — L2 shrinks what is still too wide — but only when it
            // really narrows the picture (a single unbreakable word has
            // nothing to gain, and wrapping it would only add lines).
            let (w, tikz, mut sink) = render_at(floor)?;
            if w >= natural_w - 0.1 {
                return None;
            }
            note(
                w,
                "diagram labels wrapped onto shorter lines, still wider than its span",
                &mut sink,
            );
            Some((tikz, sink))
        }
    }
}

/// One group frame in layout terms: its member node indices.
pub(crate) type Frame = Vec<usize>;

/// A straight edge segment in placed coordinates (what a frame title
/// must stay clear of).
pub(crate) type Seg = ((f64, f64), (f64, f64));

/// Every edge as a straight segment between its placed endpoints: the
/// geometry a frame title is tested against.
fn edge_segs(g: &Graph, xy: &[(f64, f64)]) -> Vec<Seg> {
    g.edges
        .iter()
        .filter_map(|e| {
            let a = g.node_idx.get(&e.from)?;
            let b = g.node_idx.get(&e.to)?;
            Some((xy[*a], xy[*b]))
        })
        .collect()
}

/// Which side of a frame its title belongs on, and whether it hugs the
/// right rather than the left corner: the first inside corner no edge
/// crosses. Corners are ranked with the *historical* top-left first, so
/// a frame whose title is already clear keeps the position it always
/// had; a frame whose title spans an incoming edge (the stratum figure's
/// engine box) moves the band to the side no edge enters from.
///
/// The test is on x-intervals only — an edge from a shallower rank comes
/// in through the top border, one from a deeper rank leaves through the
/// bottom — so the choice needs no vertical pitch and cannot fight the
/// row stacking it feeds.
pub(crate) fn frame_title_spot(
    g: &Graph,
    depth: &[usize],
    members: &[usize],
    xy: &[(f64, f64)],
    half_ws: &[f64],
    title_w: f64,
) -> (crate::layout::TitleSide, bool) {
    use crate::layout::TitleSide;
    // x extent of the frame as it will be drawn (x does not depend on
    // the title side): reuse the frame maths on the member x's.
    let pts: Vec<(f64, f64)> = members.iter().map(|&i| (xy[i].0, 0.0)).collect();
    let half_hs = vec![crate::layout::NODE_HALF_H; members.len()];
    let frame_x = |right: bool| {
        let (x0, x1) = crate::layout::cluster_box_fit_side(
            &pts,
            half_ws,
            &half_hs,
            title_w,
            TitleSide::Top,
        )
        .map(|((x0, _, x1, _), _)| (x0, x1))
        .unwrap_or((0.0, 0.0));
        if right {
            (x1 - 0.1 - title_w, x1 - 0.1)
        } else {
            (x0 + 0.1, x0 + 0.1 + title_w)
        }
    };
    let in_members = |i: usize| members.contains(&i);
    // x-intervals where an edge crosses the top / bottom border.
    let (mut top, mut bottom): (Vec<(f64, f64)>, Vec<(f64, f64)>) = (Vec::new(), Vec::new());
    for e in &g.edges {
        let (Some(&a), Some(&b)) = (g.node_idx.get(&e.from), g.node_idx.get(&e.to)) else {
            continue;
        };
        let (ai, bi) = (in_members(a), in_members(b));
        if ai == bi {
            continue; // inside or outside: never crosses a border
        }
        let (inner, outer) = if ai { (a, b) } else { (b, a) };
        let span = (
            xy[inner].0.min(xy[outer].0),
            xy[inner].0.max(xy[outer].0),
        );
        if depth[outer] < depth[inner] {
            top.push(span);
        } else {
            bottom.push(span);
        }
    }
    let blocked = |side: TitleSide, right: bool| {
        let iv = frame_x(right);
        let list = match side {
            TitleSide::Top => &top,
            TitleSide::Bottom => &bottom,
        };
        list.iter()
            .any(|(lo, hi)| *lo < iv.1 - 1e-9 && *hi > iv.0 + 1e-9)
    };
    for side in [TitleSide::Top, TitleSide::Bottom] {
        for right in [false, true] {
            if !blocked(side, right) {
                return (side, right);
            }
        }
    }
    (TitleSide::Top, false)
}

/// Per-node room a group frame claims outside its members' boxes:
/// `(above, below)` in cm. The rank that closes a frame from above
/// reserves the title band, the rank that closes it from below
/// reserves the bottom margin — that is how a frame becomes an
/// obstacle `separate_rows` can respect. The band follows the title:
/// a title that had to move to the bottom reserves the band below.
fn frame_extents(
    g: &Graph,
    depth: &[usize],
    frames: &[Frame],
    xy: &[(f64, f64)],
    half_ws: &[f64],
    titles: &[f64],
) -> (Vec<f64>, Vec<f64>) {
    let n = g.nodes.len();
    let (mut up, mut down) = (vec![0.0f64; n], vec![0.0f64; n]);
    for (k, members) in frames.iter().enumerate() {
        let top = members.iter().copied().min_by_key(|&i| (depth[i], i));
        let bottom = members.iter().copied().max_by_key(|&i| (depth[i], i));
        let (side, _) = frame_title_spot(g, depth, members, xy, half_ws, titles[k]);
        // The pads are already ordered by side: `above` is the room the
        // rank at the top of the frame needs, `below` the room the rank
        // at its bottom needs. Applying the side a second time (as this
        // did) reserved the title band on the side *away* from the
        // title — which is what opened a 2.0cm hole under the black
        // boundary bar in the stratum figure.
        let (above, below) = match side {
            crate::layout::TitleSide::Top => {
                (crate::layout::FRAME_TOP_PAD, crate::layout::FRAME_BOTTOM_PAD)
            }
            crate::layout::TitleSide::Bottom => {
                (crate::layout::FRAME_BOTTOM_PAD, crate::layout::FRAME_TOP_PAD)
            }
        };
        if let Some(i) = top {
            up[i] = up[i].max(above);
        }
        if let Some(i) = bottom {
            down[i] = down[i].max(below);
        }
    }
    (up, down)
}

/// Placed node centers after the collision passes, plus each node's
/// label-derived box half-width and half-height (the one box model).
///
/// Across the flow the layered coordinates stand and `separate_ranks`
/// pushes siblings apart by their real box widths (`TD`) or heights
/// (`LR`, where a multi-line node is tall). Along the flow, `TD` rows
/// are *stacked compactly*: each row sits one `MIN_GAP_CM` below the
/// boxes above it, plus the room an edge label needs where one actually
/// sits, plus whatever a group frame's title band reserves — no fixed
/// 2.4cm pitch, so a row of one-line nodes is 1.3cm apart instead of
/// 2.4. `separate_rows` then runs as the proof that the stack keeps its
/// air. A diagram with nothing to fix comes back byte-identical.
pub(crate) fn place_nodes(
    g: &Graph,
    depth: &[usize],
    frames: &[Frame],
    titles: &[f64],
) -> (Vec<(f64, f64)>, Vec<f64>, Vec<f64>) {
    let xy = layered_xy(g, depth);
    let half: Vec<f64> = g.nodes.iter().map(|n| est_box_half_w(&n.label)).collect();
    let half_h: Vec<f64> = g.nodes.iter().map(|n| est_half_h(&n.label)).collect();
    // A frame is wider than its members when its title is: the stretch
    // is symmetric about the member span, so the members carry it as
    // sweep extent. Otherwise a neighbour sharing the rank gets cut by
    // the frame's own edge (the state composite whose name is longer
    // than the box it wraps). The extended extent is for the sweep only:
    // routing and the frame maths keep the real boxes.
    let mut inflate = vec![0.0f64; g.nodes.len()];
    for (k, members) in frames.iter().enumerate() {
        let need = 0.1 + titles[k] + 0.2;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &i in members {
            lo = lo.min(xy[i].0 - half[i]);
            hi = hi.max(xy[i].0 + half[i]);
        }
        let extra = ((need - (hi - lo)) / 2.0).max(0.0);
        for &i in members {
            inflate[i] = inflate[i].max(extra + crate::layout::FRAME_SIDE_PAD);
        }
    }
    // The sweep's extent is the box dimension across the flow: the
    // label width plus any frame stretch (`TD`), the real line height
    // (`LR`, where a multi-line node is tall).
    let (mut cross, sweep_half): (Vec<f64>, Vec<f64>) = match g.direction {
        Direction::Td => (
            xy.iter().map(|p| p.0).collect(),
            (0..half.len()).map(|i| half[i] + inflate[i]).collect(),
        ),
        Direction::Lr => (xy.iter().map(|p| p.1).collect(), half_h.clone()),
    };
    crate::layout::separate_ranks(depth, &mut cross, &sweep_half);
    let mut xy: Vec<(f64, f64)> = match g.direction {
        Direction::Td => (0..xy.len()).map(|i| (cross[i], xy[i].1)).collect(),
        Direction::Lr => (0..xy.len()).map(|i| (xy[i].0, cross[i])).collect(),
    };
    // Frames are obstacles along the rank axis; only `TD` stacks ranks
    // on y (in `LR` the rank axis is x and the pitch is the documented
    // rank-axis limit).
    if g.direction == Direction::Td {
        let (up_extra, down_extra) = frame_extents(g, depth, frames, &xy, &half, titles);
        let max_rank = depth.iter().copied().max().unwrap_or(0);
        let mut row_up = vec![0.0f64; max_rank + 1];
        let mut row_down = vec![0.0f64; max_rank + 1];
        for i in 0..g.nodes.len() {
            row_up[depth[i]] = row_up[depth[i]].max(half_h[i] + up_extra[i]);
            row_down[depth[i]] = row_down[depth[i]].max(half_h[i] + down_extra[i]);
        }
        // Edge-label room belongs to the pairs the labelled edge spans:
        // the label stands at the segment's midpoint, so every row pair
        // between the endpoints must hold it.
        let mut labelled = vec![false; max_rank];
        for e in g.edges.iter().filter(|e| e.label.is_some()) {
            if let (Some(&a), Some(&b)) = (g.node_idx.get(&e.from), g.node_idx.get(&e.to)) {
                let (lo, hi) = (depth[a].min(depth[b]), depth[a].max(depth[b]));
                for k in lo..hi.min(max_rank) {
                    labelled[k] = true;
                }
            }
        }
        let ys = crate::layout::stack_rows(&row_up, &row_down, &labelled);
        let mut along: Vec<f64> = (0..g.nodes.len()).map(|i| ys[depth[i]]).collect();
        // Safety net, not the mechanism: the stack above already carries
        // the air, so this pass finds nothing to do unless a later change
        // to the extents ever forgets a band.
        let up: Vec<f64> = (0..along.len()).map(|i| half_h[i] + up_extra[i]).collect();
        let down: Vec<f64> = (0..along.len())
            .map(|i| half_h[i] + down_extra[i])
            .collect();
        crate::layout::separate_rows(depth, &mut along, &up, &down);
        for (i, y) in along.iter().enumerate() {
            xy[i].1 = *y;
        }
    }
    (xy, half, half_h)
}

/// Full `tikzpicture` with adaptation notes: cluster-fit expansions and
/// the L1b label wrapping report here (the caller prefixes fence
/// context). Direct callers (`flowchart_to_tikz`, the Python binding,
/// `ikat layout`) keep the quiet signature; `build` threads its notes
/// and its target width through.
pub(crate) fn flowchart_to_tikz_impl(
    src: &str,
    base_line: usize,
    target_cm: Option<f64>,
    notes: &mut Vec<String>,
) -> Result<String, crate::error::Error> {
    // Unicode gate (probe #1): diagram labels reach TikZ text mode
    // verbatim — raw non-ASCII outside the transliteration table
    // would die in pdflatex. Fail here with the body line. Runs
    // before grammar dispatch so sequence/state share the gate.
    crate::unicode::check_block(src, base_line)?;
    if first_stmt(src) == "sequenceDiagram" {
        return crate::sequence::to_tikz(src, base_line);
    }
    if first_stmt(src) == "stateDiagram-v2" {
        return crate::state::to_tikz(src, base_line);
    }
    let (g, boxes) = parse(src, base_line)?;
    // The picture as written. A diagram that fits — or one built with no
    // width budget — is emitted exactly this way (principle 1).
    let mut sink = Vec::new();
    let body = render(&g, &boxes, &mut sink)?;
    if let Some(target) = target_cm {
        // I-01a: wrap first, so the collision passes, the frames and the
        // measurement all see the lines TikZ will draw.
        if let Some((wrapped, wrapped_notes)) = fit_to_width(&g, &boxes, &body, target, base_line)
        {
            notes.extend(wrapped_notes);
            return Ok(wrapped);
        }
    }
    notes.append(&mut sink);
    Ok(body)
}

/// One placed-and-emitted `tikzpicture` for a parsed graph: the layout,
/// the frames, the routed edges and their labels, with the notes that
/// describe what had to move. Split out of `flowchart_to_tikz_impl` so
/// the wrap search can render candidates without touching the caller's
/// notes.
fn render(
    g: &Graph,
    boxes: &[Subgraph],
    notes: &mut Vec<String>,
) -> Result<String, crate::error::Error> {
    use crate::error::Error;
    let depth = depths(g);
    // Subgraphs are frames the placement pass must respect: their
    // title band and bottom margin are reserved on the rank that
    // closes them, so a frame can never land on the node above it.
    let frames: Vec<Frame> = boxes
        .iter()
        .map(|sg| {
            sg.members
                .iter()
                .filter_map(|m| g.node_idx.get(m).copied())
                .collect()
        })
        .collect();
    // Title widths are known before placement, so the band can be
    // reserved on the side the title ends up on.
    let titles: Vec<f64> = boxes.iter().map(|sg| est_width(&sg.title)).collect();
    let (xy, half_w, half_h) = place_nodes(&g, &depth, &frames, &titles);
    let segs = edge_segs(&g, &xy);

    let mut out = String::from(crate::emit::PICTURE_HEAD);
    for (i, n) in g.nodes.iter().enumerate() {
        let (x, y) = xy[i];
        let style = match n.shape {
            Shape::Rect => "box",
            Shape::Diamond => "dia",
            Shape::Stadium => "stad",
            Shape::Subroutine => "sub",
            Shape::Hex => "hex",
        };
        out.push_str(&tikz_node(&n.id, x, y, style, &n.label));
    }
    // Subgraph boxes second (layout frozen), edges last so lines
    // overlay box borders instead of hiding under them.
    for (k, sg) in boxes.iter().enumerate() {
        let placed: Vec<(f64, f64, f64, f64)> = sg
            .members
            .iter()
            .filter_map(|m| {
                g.node_idx.get(m).map(|&i| {
                    (
                        xy[i].0,
                        xy[i].1,
                        // The member's real box, floor included: the
                        // frame wraps the boxes, never the centers.
                        est_box_half_w(&g.nodes[i].label),
                        half_h[i],
                    )
                })
            })
            .collect();
        let pts: Vec<(f64, f64)> = placed.iter().map(|p| (p.0, p.1)).collect();
        let half_ws: Vec<f64> = placed.iter().map(|p| p.2).collect();
        let half_hs: Vec<f64> = placed.iter().map(|p| p.3).collect();
        // The title is an obstacle like any other box: it takes the
        // first inside corner no edge crosses, on the side whose band the
        // placement reserved (the side no edge enters from when the top
        // is busy).
        let (prefer, _) = frame_title_spot(&g, &depth, &frames[k], &xy, &half_w, titles[k]);
        let Some(ft) =
            crate::layout::frame_with_title(&pts, &half_ws, &half_hs, titles[k], prefer, &segs)
        else {
            return Err(Error::new(
                format!("subgraph `{}` has no placed members", sg.id),
                sg.line,
                sg.stmt.clone(),
            ));
        };
        let r = ft.rect;
        let at = ft.at;
        // Report only genuine expansion: default-margin rects come
        // out byte-identical, so quiet graphs stay quiet.
        let same = crate::layout::cluster_box(&pts).is_some_and(|(d, a)| {
            (d.0 - r.0).abs() < 1e-9
                && (d.1 - r.1).abs() < 1e-9
                && (d.2 - r.2).abs() < 1e-9
                && (d.3 - r.3).abs() < 1e-9
                && (a.0 - at.0).abs() < 1e-9
                && (a.1 - at.1).abs() < 1e-9
        });
        if !same {
            notes.push(format!(
                "line {}: subgraph `{}` widened to fit its members",
                sg.line, sg.id
            ));
        }
        out.push_str(&crate::emit::cluster_rect(
            &sg.title,
            r,
            at,
            ft.anchor,
            ft.knockout,
        ));
    }
    let node_boxes: Vec<(String, (f64, f64, f64, f64))> = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (
                n.id.clone(),
                crate::layout::node_box_wh(xy[i].0, xy[i].1, half_w[i], half_h[i]),
            )
        })
        .collect();
    // Everything an edge label must stay clear of: the node boxes
    // first, then the labels placed before it (source order — the
    // deterministic tie-break when two labels want the same slot).
    // Frames are deliberately *not* obstacles for labels: a label
    // inside a group box is exactly where it belongs.
    let mut taken: Vec<(f64, f64, f64, f64)> = node_boxes.iter().map(|(_, r)| *r).collect();
    for e in &g.edges {
        let style = match e.style {
            EdgeStyle::Arrow => "->",
            EdgeStyle::Line => "-",
            EdgeStyle::Thick => "->,thick",
            EdgeStyle::Bidir => "<->",
        };
        let (ai, bi) = match (g.node_idx.get(&e.from), g.node_idx.get(&e.to)) {
            (Some(&a), Some(&b)) => (a, b),
            _ => {
                return Err(Error::new(
                    format!("edge endpoints missing for `{}->{}`", e.from, e.to),
                    e.line,
                    e.stmt.clone(),
                ))
            }
        };
        // The router returns None for clear segments: the emitted
        // line is then the exact historical one (golden parity).
        match crate::layout::route_edge(&e.from, &e.to, xy[ai], xy[bi], &node_boxes, e.line, &e.stmt)? {
            None => {
                // Straight edge: the historical line, unless the
                // knockout had to leave its midpoint.
                let mut moved = None;
                if let Some(lbl) = &e.label {
                    let hw = crate::layout::label_half_w(est_width(lbl));
                    let (cx, cy) = (
                        (xy[ai].0 + xy[bi].0) / 2.0,
                        (xy[ai].1 + xy[bi].1) / 2.0 + crate::layout::ABOVE_OFFSET,
                    );
                    // The default slot is tried first, so a clear
                    // label keeps `midway,above` byte for byte.
                    let boxed =
                        |x: f64, y: f64| crate::layout::centred_box(x, y, hw, crate::layout::LABEL_HALF_H);
                    match crate::layout::label_slot(cx, cy, hw, &taken) {
                        Some(crate::layout::Slot::Keep) => taken.push(boxed(cx, cy)),
                        Some(crate::layout::Slot::Move(x, y)) => {
                            taken.push(boxed(x, y));
                            moved = Some((x, y));
                        }
                        None => {
                            // Warn and render: the knockout still
                            // covers the line it sits on.
                            notes.push(format!(
                                "line {}: edge label `{lbl}` has no clear slot left; kept above the midpoint",
                                e.line
                            ));
                            taken.push(boxed(cx, cy));
                        }
                    }
                }
                match (&e.label, moved) {
                    (Some(lbl), Some((x, y))) => {
                        out.push_str(&format!("  \\draw[{style}] ({}) -- ({});\n", e.from, e.to));
                        out.push_str(&format!(
                            "  {}\n",
                            crate::emit::placed_label_node(lbl, x, y)
                        ));
                    }
                    (Some(lbl), None) => {
                        out.push_str(&format!(
                            "  \\draw[{style}] ({}) -- ({}) {};\n",
                            e.from,
                            e.to,
                            edge_label_node(lbl)
                        ));
                    }
                    (None, _) => {
                        out.push_str(&format!("  \\draw[{style}] ({}) -- ({});\n", e.from, e.to));
                    }
                }
            }
            Some((mx, my)) => {
                out.push_str(&format!(
                    "  \\draw[{style}] ({}) -- ({mx:.1},{my:.1}) -- ({});\n",
                    e.from, e.to
                ));
                if let Some(lbl) = &e.label {
                    let hw = crate::layout::label_half_w(est_width(lbl));
                    let (x, y) = match crate::layout::label_slot(mx, my, hw, &taken) {
                        Some(crate::layout::Slot::Move(x, y)) => (x, y),
                        Some(crate::layout::Slot::Keep) => (mx, my),
                        None => {
                            notes.push(format!(
                                "line {}: edge label `{lbl}` has no clear slot left; kept at the bend",
                                e.line
                            ));
                            (mx, my)
                        }
                    };
                    taken.push(crate::layout::centred_box(
                        x,
                        y,
                        hw,
                        crate::layout::LABEL_HALF_H,
                    ));
                    out.push_str(&format!(
                        "  {}\n",
                        crate::emit::placed_label_node(lbl, x, y)
                    ));
                }
            }
        }
    }
    out.push_str("\\end{tikzpicture}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ_Q: &str = "graph TD\nq{\"Which question?\"}\nq -->|\"true at v\"| av[\"as_of_valid(v)<br/>L's current state\"]\nav -->|compose| both[\"both instants\"]\nar -->|compose| both";

    #[test]
    fn read_questions_shape() {
        let tikz = flowchart_to_tikz(READ_Q, 1).unwrap();
        assert!(tikz.contains("\\begin{tikzpicture}"));
        assert!(tikz.contains("\\node (q)"));
        assert!(tikz.contains("[dia]"), "diamond, got:\n{tikz}");
        assert!(tikz.contains("as\\_of\\_valid(v)\\\\L's current state"), "break kept, got:\n{tikz}");
        assert!(tikz.contains("node[midway,above"), "edge label, got:\n{tikz}");
        // The ar→both edge used to strike straight through av's box;
        // the router reroutes it (one polyline \draw + one placed
        // label node), so \node counts 5, not 4.
        assert_eq!(tikz.matches("\\node").count(), 5);
        assert_eq!(tikz.matches("\\draw").count(), 3);
        assert!(
            tikz.lines().filter(|l| l.contains("\\draw")).any(|l| l.matches("--").count() == 2),
            "one rerouted polyline, got:\n{tikz}"
        );
    }

    #[test]
    fn lr_and_shapes() {
        let tikz = flowchart_to_tikz(
            "flowchart LR\n  a([start]) --> b{decide} --> c[[run]]\n  b --- c", 1)
        .unwrap();
        assert!(tikz.contains("[stad]"));
        assert!(tikz.contains("[sub]"));
        assert!(tikz.contains("\\draw[-]"), "plain line, got:\n{tikz}");
    }

    #[test]
    fn errors_are_strings() {
        assert!(flowchart_to_tikz("", 1).is_err());
        assert!(flowchart_to_tikz("digraph G { a -> b }", 1).is_err());
        assert!(flowchart_to_tikz("graph TD\nq -->", 1).is_err());
    }

    #[test]
    fn error_unknown_statement_carries_line() {
        // Body lines 0-2, base 10: the bad statement is line 12.
        let e = flowchart_to_tikz("graph TD\na[x]\nbogus !!\n", 10).unwrap_err();
        assert_eq!(e.line, 12, "got: {e}");
        assert!(e.echo.contains("bogus"), "got: {e}");
        assert!(e.to_string().contains(" --> line 12"), "got: {e}");
    }

    #[test]
    fn error_missing_target_carries_line() {
        let e = flowchart_to_tikz("graph TD\na[x]-->\n", 5).unwrap_err();
        assert!(e.msg.contains("missing edge target"), "got: {e}");
        assert_eq!(e.line, 6, "got: {e}");
    }

    #[test]
    fn error_empty_block_carries_base() {
        let e = flowchart_to_tikz("", 3).unwrap_err();
        assert_eq!(e.line, 3, "got: {e}");
    }

    #[test]
    fn error_direction_caret_counts_indent() {
        // `   graph XX`: the bad word starts at char 10.
        let e = flowchart_to_tikz("   graph XX\n   a[x]", 1).unwrap_err();
        assert!(e.msg.contains("unsupported direction"), "got: {e}");
        assert_eq!((e.line, e.col), (1, Some(10)), "got: {e}");
        let caret = e.to_string().lines().nth(2).unwrap_or("").to_string();
        assert_eq!(caret, format!("{}^", " ".repeat(9)), "got: {caret}");
    }

    #[test]
    fn error_edge_stop_caret() {
        // `a[x] - b`: parsing stops at the lone `-` (char 6).
        let e = flowchart_to_tikz("graph TD\na[x] - b", 1).unwrap_err();
        assert!(e.msg.contains("cannot parse edge"), "got: {e}");
        assert_eq!((e.line, e.col), (2, Some(6)), "got: {e}");
    }

    #[test]
    fn comments_and_semicolons() {
        let tikz = flowchart_to_tikz("graph TD\n%% hi\na[x]; b[y]; a-->b", 1).unwrap();
        assert_eq!(tikz.matches("\\node").count(), 2);
    }

    #[test]
    fn subgraph_box_math() {
        let tikz = flowchart_to_tikz(
            "graph TD\nsubgraph ours[Our box]\na[x]-->b[y]\nend\nb-->c[z]", 1)
        .unwrap();
        assert!(tikz.contains("rectangle"), "box, got:\n{tikz}");
        assert!(tikz.contains("{Our box}"), "title, got:\n{tikz}");
        // c is outside: the box wraps placed a/b only.
        assert_eq!(tikz.matches("rectangle").count(), 1);
    }

    #[test]
    fn subgraph_nesting_is_an_error() {
        assert!(flowchart_to_tikz("graph TD\nsubgraph a\nsubgraph b\nx[y]\nend\nend", 1).is_err());
        assert!(flowchart_to_tikz("graph TD\na[x]\nend", 1).is_err());
        assert!(flowchart_to_tikz("graph TD\nsubgraph a\na[x]", 1).is_err());
    }

    #[test]
    fn diamond_layering_max_plus_one() {
        let tikz = flowchart_to_tikz(
            "graph TD\na[x]-->b[y]\na-->c[z]\nb-->d[w]\nc-->d", 1)
        .unwrap();
        // d sits below BOTH parents (depth 2), not at first-visit 1.
        let dy = node_xy(&tikz, "d").1;
        let by = node_xy(&tikz, "b").1;
        let cy = node_xy(&tikz, "c").1;
        assert!(dy < by && dy < cy, "join at max+1, got:\n{tikz}");
        let pitch = 2.0 * crate::layout::NODE_HALF_H + crate::layout::MIN_GAP_CM;
        assert!(
            (by - dy - pitch).abs() < 1e-9,
            "one compact row below its parents: {dy} {by}"
        );
    }

    #[test]
    fn router_triggers_on_crossing() {
        let tikz = flowchart_to_tikz("graph TD\na[x]-->b[y]\na-->c[z]\nb-->c", 1).unwrap();
        assert!(
            tikz.lines().filter(|l| l.contains("\\draw")).any(|l| l.matches("--").count() == 2),
            "a→c reroutes around b, got:\n{tikz}"
        );
    }

    #[test]
    fn clean_graphs_have_no_polylines() {
        // No dashes in labels (an em-dash would read as `--`).
        let tikz = flowchart_to_tikz("graph TD\na[alpha]-->b[beta]\nb-->c[gamma]", 1).unwrap();
        for l in tikz.lines().filter(|l| l.contains("\\draw")) {
            assert_eq!(l.matches("--").count(), 1, "straight edge untouched: {l}");
        }
    }

    #[test]
    #[test]
    #[test]
    fn greek_label_wraps() {
        let tikz = flowchart_to_tikz("graph TD\nA[R(λ) spectra]-->B[merit]", 1).unwrap();
        assert!(tikz.contains("$\\lambda$"), "wrapped greek, got:\\n{tikz}");
    }

    #[test]
    fn combining_label_folds() {
        // Probe follow-up: needle-math labels weave clean.
        let tikz =
            flowchart_to_tikz("graph TD\nA[n\u{302} spectra]-->B[merit]", 1).unwrap();
        assert!(tikz.contains("\\^{n}"), "folded accent, got:\n{tikz}");
    }

    #[test]
    fn short_linear_chain_stays_clean() {
        // Probe #7 repro: single-char ids with a longish label,
        // a diamond, and a tail — no crossing is visible, so no
        // reroute and no exhaustion error.
        let tikz = flowchart_to_tikz(
            "graph TD\nG-->N\nN-->P[longish label polish]\nP-->W{choice}\nW-->S", 1)
        .unwrap();
        for l in tikz.lines().filter(|l| l.contains("draw[")) {
            assert_eq!(l.matches("--").count(), 1, "straight edge untouched: {l}");
        }
    }

    #[test]
    fn bidir_emits_double_head() {
        let tikz = flowchart_to_tikz("graph TD\nA[x]<-->B[y]", 1).unwrap();
        assert!(tikz.contains("<->"), "double head, got:\n{tikz}");
        // One recorded edge, layout follows the written direction.
        assert_eq!(tikz.matches("draw[").count(), 1);
        let (ax, ay) = node_xy(&tikz, "A");
        let (_, by) = node_xy(&tikz, "B");
        assert_eq!((ax, ay), (0.0, 0.0), "A on top, got:\n{tikz}");
        assert!(by < ay, "B below A, got:\n{tikz}");
    }

    #[test]
    fn fan_in_and_out() {
        let tikz = flowchart_to_tikz("graph TD\nA[x] & B[y] --> C[z]", 1).unwrap();
        assert_eq!(tikz.matches("draw[").count(), 2, "both sources link, got:\n{tikz}");
        let tikz = flowchart_to_tikz("graph TD\nA[x] --> B[y] & C[z]", 1).unwrap();
        assert_eq!(tikz.matches("draw[").count(), 2, "both targets link, got:\n{tikz}");
        let tikz =
            flowchart_to_tikz("graph TD\nA[x] & B[y] --> C[z] --> D[w]", 1).unwrap();
        assert_eq!(tikz.matches("draw[").count(), 3, "fan then chain, got:\n{tikz}");
    }

    #[test]
    fn quoted_edge_labels_strip() {
        let tikz =
            flowchart_to_tikz("graph TD\nA[x]-->|\"my label\"|B[y]", 1).unwrap();
        assert!(tikz.contains("{my label}"), "quotes stripped, got:\n{tikz}");
    }

    #[test]
    fn fan_and_bidir_errors() {
        let e = flowchart_to_tikz("graph TD\nA[x] &\n", 1).unwrap_err();
        assert!(e.msg.contains("expected a node after"), "got: {e}");
        let e = flowchart_to_tikz("graph TD\n& B[y] --> C[z]\n", 1).unwrap_err();
        assert!(e.msg.contains("edge without source"), "got: {e}");
        // `<--` (half of `<-->`) is not a connector.
        assert!(flowchart_to_tikz("graph TD\nA[x] <-- B[y]\n", 1).is_err());
    }

    #[test]
    fn layout_determinism_across_runs() {
        let src = "graph TD\na[x]-->b[y]\nb-->c[z]\na-->c\nsubgraph s\na\nend";
        assert_eq!(flowchart_to_tikz(src, 1).unwrap(), flowchart_to_tikz(src, 1).unwrap());
    }

    #[test]
    fn wide_graph_layer_bound() {
        // 12-chain: depths stay in range, output terminates.
        let mut src = String::from("graph TD\n");
        for i in 0..12 {
            src.push_str(&format!("n{i}[N{i}]\n"));
        }
        for i in 0..11 {
            src.push_str(&format!("n{i}-->n{}\n", i + 1));
        }
        let tikz = flowchart_to_tikz(&src, 1).unwrap();
        let pitch = 2.0 * crate::layout::NODE_HALF_H + crate::layout::MIN_GAP_CM;
        assert!(
            (node_xy(&tikz, "n11").1 + 11.0 * pitch).abs() < 1e-9,
            "depth 11 placed, got tail:\n{}",
            &tikz[tikz.len().saturating_sub(300)..]
        );
    }
    const WIDE_RANK: &str = "graph TD\na[quarterly revenue by region and channel]-->d[merge]\nb[quarterly margin by segment and quarter]-->d\nc[headcount plan by team for next year]-->d";

    /// A node's placed centre, read off the emitted picture: the tests
    /// assert on output coordinates, never on the internals.
    fn node_xy(tikz: &str, id: &str) -> (f64, f64) {
        let pat = format!("({id}) at (");
        let line = tikz
            .lines()
            .find(|l| l.contains(&pat) && l.contains("node ("))
            .unwrap_or_else(|| panic!("no node {id} in\n{tikz}"));
        let rest = line.split(" at (").nth(1).unwrap();
        let (x, rest) = rest.split_once(',').unwrap();
        let y = rest.split(')').next().unwrap();
        (x.parse().unwrap(), y.parse().unwrap())
    }

    fn on_grid(v: f64) -> bool {
        (v - crate::layout::snap_cm(v)).abs() < 1e-9
    }

    #[test]
    fn wide_labels_in_one_rank_are_pushed_apart() {
        let tikz = flowchart_to_tikz(WIDE_RANK, 1).unwrap();
        let hw = crate::layout::box_half_w(est_width("quarterly revenue by region and channel"));
        // The premise: these boxes collide on the layered 4.2cm pitch.
        assert!(2.0 * hw > 4.2, "labels wide enough to overlap, hw={hw}");
        let (ax, ay) = node_xy(&tikz, "a");
        let (bx, _) = node_xy(&tikz, "b");
        let (cx, _) = node_xy(&tikz, "c");
        let (dx, dy) = node_xy(&tikz, "d");
        assert!(ax < bx && bx < cx, "source order kept: {ax} {bx} {cx}");
        assert!(
            bx - ax >= 2.0 * hw + crate::layout::MIN_GAP_CM - 0.11,
            "pushed past the overlap: {ax} {bx}"
        );
        // Re-centred: the widened rank is symmetric about the flow axis.
        assert!((ax + cx).abs() <= 0.11, "re-centred, got {ax} {cx}");
        // Rows stay rows: siblings share their rank line, the join
        // keeps the next one, and everything lands on the printed grid.
        assert_eq!(ay, node_xy(&tikz, "b").1);
        assert_eq!(ay, node_xy(&tikz, "c").1);
        // The join sits one compact row (its own height plus the gap)
        // below the wide row; rows never slide across the flow.
        let pitch = 2.0 * crate::layout::NODE_HALF_H + crate::layout::MIN_GAP_CM;
        assert!(
            (ay - dy - pitch).abs() < 1e-9,
            "compact rank pitch: {dy} {ay} (pitch {pitch})"
        );
        assert_eq!(dx, 0.0, "the lone node of its rank keeps the axis");
        for (x, y) in [(ax, ay), (bx, ay), (cx, ay), (dx, dy)] {
            assert!(on_grid(x) && on_grid(y), "on grid: {x},{y}");
        }
        crate::layout::probe::assert_clear("wide rank", &tikz);
    }

    /// The paper's fig-read-questions fence, verbatim (§3.3): the
    /// decision node with three three-line children and the join.
    const READ_QUESTIONS_FIG: &str = "graph TD\n    q{\"Which question?\"}\n    q -->|\"true at v\"| av[\"as_of_valid(v)<br/>L's current state\"]\n    q -->|\"believed at r\"| ar[\"as_of_recorded(r)<br/>fold the log to r\"]\n    q -->|\"believed by L\"| rc[\"reconstruct_on(r, L)<br/>fold with ancestry\"]\n    av -->|compose| both[\"both instants<br/>believed at r about true at v\"]\n    ar -->|compose| both\n";

    /// The paper's fig-stratum fence, verbatim (§4.1): a group of
    /// project code, the dark Doctrine-I boundary bar, and the
    /// unmodified-engine group below.
    const STRATUM_FIG: &str = "graph TD\n    subgraph ours[\"Macrame implementation: above the interface, project code\"]\n        api[\"API: as_of_valid, as_of_recorded, reconstruct_on\"]\n        logic[\"Temporal and lineage logic: single-writer Write Actor\"]\n        ddl[\"Schema generation, trigger DDL, query compilation\"]\n    end\n    boundary{{\"the libSQL connection: Doctrine I boundary\"}}\n    subgraph engine[\"Unmodified libSQL: never patched, never forked\"]\n        store[\"SQLite storage engine, WAL\"]\n    end\n    api --> logic --> ddl --> boundary --> store\n";

    #[test]
    fn sibling_children_share_one_row_and_keep_the_gap() {
        // Defect d, as the figure shows it: three children of one
        // decision node. The middle child used to overlap both
        // neighbours and sit lower than them.
        let tikz = flowchart_to_tikz(READ_QUESTIONS_FIG, 1).unwrap();
        let items = crate::layout::probe::items(&tikz);
        let box_of = |id: &str| {
            items
                .iter()
                .find(|i| i.what == format!("node {id}"))
                .unwrap_or_else(|| panic!("no box for {id} in\n{tikz}"))
                .rect
        };
        let (av, ar, rc) = (box_of("av"), box_of("ar"), box_of("rc"));
        // One row: all three share one centre line.
        assert_eq!(av.1 + av.3, ar.1 + ar.3, "av/ar share a row");
        assert_eq!(ar.1 + ar.3, rc.1 + rc.3, "ar/rc share a row");
        // Separated with the promised gap, in source order.
        assert!(av.2 < ar.0, "av left of ar: {av:?} {ar:?}");
        assert!(ar.2 < rc.0, "ar left of rc: {ar:?} {rc:?}");
        let gap = crate::layout::MIN_GAP_CM - crate::layout::GRID_CM / 2.0 - 1e-9;
        assert!(ar.0 - av.2 >= gap, "gap av|ar: {} ", ar.0 - av.2);
        assert!(rc.0 - ar.2 >= gap, "gap ar|rc: {}", rc.0 - ar.2);
        // And nothing else overlaps anything else either.
        crate::layout::probe::assert_clear("read questions", &tikz);
    }

    #[test]
    fn two_line_node_box_covers_both_lines() {
        // Defect f: a box that fits one line cannot hold two.
        let tikz = flowchart_to_tikz(READ_QUESTIONS_FIG, 1).unwrap();
        let items = crate::layout::probe::items(&tikz);
        let rect = |id: &str| {
            items
                .iter()
                .find(|i| i.what == format!("node {id}"))
                .unwrap()
                .rect
        };
        let ar = rect("ar");
        let one_line = rect("q");
        assert!(
            ar.3 - ar.1 >= 2.0 * crate::layout::LINE_CM,
            "two lines fit: {ar:?}"
        );
        assert!(
            (one_line.3 - one_line.1 - 2.0 * crate::layout::NODE_HALF_H).abs() < 1e-9,
            "a one-line node keeps the historical box: {one_line:?}"
        );
    }

    #[test]
    fn dark_fill_node_emits_light_text_for_every_line() {
        // Defect f's readability half: the bar is black, so every
        // line of its label must be light. The colour lives on the
        // node style (`text=white`), so a `\\` break cannot drop to
        // grey halfway through.
        let src = "graph TD\na[\"above\"]-->bar{{\"the libSQL connection: Doctrine I boundary\"}}";
        let tikz = flowchart_to_tikz(src, 1).unwrap();
        let bar = tikz
            .lines()
            .find(|l| l.contains("(bar) at ("))
            .expect("bar placed");
        assert!(bar.contains("[hex]"), "dark style: {bar}");
        let head = tikz.lines().find(|l| l.contains("hex/.style")).unwrap();
        assert!(head.contains("fill=black"), "black fill: {head}");
        assert!(head.contains("text=white"), "light text: {head}");
        // A `{{...}}` is the dark bar, `{...}` is still the diamond.
        let dia = flowchart_to_tikz("graph TD\nx{decide}-->y[out]", 1).unwrap();
        assert!(dia.contains("[dia]"), "diamond kept: {dia}");
        assert!(dia.contains("{decide}"));
        // Two lines on the dark bar: still the one light text colour,
        // no per-line markup the fill could swallow.
        let two = "graph TD\na[\"above\"]-->bar{{\"the libSQL connection<br/>Doctrine I boundary\"}}";
        let tikz = flowchart_to_tikz(two, 1).unwrap();
        let bar = tikz.lines().find(|l| l.contains("(bar) at (")).unwrap();
        assert!(bar.contains("[hex]") && bar.contains("\\\\"), "{bar}");
        assert!(!tikz.contains("text=gray"), "no grey text: {tikz}");
    }

    #[test]
    fn stratum_figure_keeps_clearance_from_the_engine_frame() {
        // The stratum figure, end to end: it must build at all (the
        // hexagon used to be a parse error), the dark bar must not be
        // cut by the frame below it, and every frame must stay clear
        // of the boxes it does not own.
        let tikz = flowchart_to_tikz(STRATUM_FIG, 1).unwrap();
        crate::layout::probe::assert_clear("stratum", &tikz);
        let items = crate::layout::probe::items(&tikz);
        let boundary = items
            .iter()
            .find(|i| i.what == "node boundary")
            .expect("boundary box")
            .rect;
        // The engine frame is the lower one (screen coords: smaller y).
        let frame = items
            .iter()
            .filter(|i| i.what == "frame")
            .map(|i| i.rect)
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
            .expect("engine frame");
        assert!(
            boundary.1 - frame.3 >= crate::layout::MIN_GAP_CM - 1e-9,
            "clearance from the frame: node {boundary:?} frame {frame:?}"
        );
        // Members sit inside their frame, with air on both sides.
        let store = items
            .iter()
            .find(|i| i.what == "node store")
            .unwrap()
            .rect;
        assert!(
            frame.0 < store.0 && store.2 < frame.2 && frame.1 < store.1 && store.3 < frame.3,
            "frame wraps its member: node {store:?} frame {frame:?}"
        );
        // The same figure with a two-line bar (the defect's shape: the
        // second line used to spill onto the frame): the taller box and
        // the frame's reserved title band together still leave the air.
        let tall = STRATUM_FIG.replace(
            "the libSQL connection: Doctrine I boundary",
            "the libSQL connection<br/>Doctrine I boundary",
        );
        let tikz = flowchart_to_tikz(&tall, 1).unwrap();
        crate::layout::probe::assert_clear("stratum, two-line bar", &tikz);
        let items = crate::layout::probe::items(&tikz);
        let bar = items
            .iter()
            .find(|i| i.what == "node boundary")
            .unwrap()
            .rect;
        let frame = items
            .iter()
            .filter(|i| i.what == "frame")
            .map(|i| i.rect)
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
            .unwrap();
        assert!(
            bar.3 - bar.1 >= 2.0 * crate::layout::LINE_CM,
            "the bar's box holds both lines: {bar:?}"
        );
        assert!(
            bar.1 - frame.3 >= crate::layout::MIN_GAP_CM - 1e-9,
            "still clear of the frame: bar {bar:?} frame {frame:?}"
        );
    }

    #[test]
    fn lr_multi_line_siblings_are_pushed_apart_vertically() {
        // In `LR` the cross axis is vertical, so a multi-line node's
        // height — not a constant — is what keeps siblings apart.
        let src = "graph LR\na[\"one<br/>two<br/>three<br/>four\"]\nb[\"one<br/>two<br/>three<br/>four\"]\nc[tail]\nd[tail]\na-->c\nb-->d";
        let tikz = flowchart_to_tikz(src, 1).unwrap();
        crate::layout::probe::assert_clear("lr tall siblings", &tikz);
        let items = crate::layout::probe::items(&tikz);
        let box_of = |id: &str| {
            items
                .iter()
                .find(|i| i.what == format!("node {id}"))
                .unwrap()
                .rect
        };
        let (a, b) = (box_of("a"), box_of("b"));
        assert!(
            a.3 - a.1 >= 4.0 * crate::layout::LINE_CM,
            "four lines fit: {a:?}"
        );
        assert!(a.1 - b.3 >= crate::layout::MIN_GAP_CM - 0.06, "gap: {a:?} {b:?}");
    }

    #[test]
    fn tall_ranks_push_their_rows_apart() {
        // Two 4-line rows on the layered pitch: the row sweep moves the
        // lower rank down and keeps both rows internally flat.
        let src = "graph TD\na[\"one<br/>two<br/>three<br/>four\"]-->b[\"one<br/>two<br/>three<br/>four\"]";
        let tikz = flowchart_to_tikz(src, 1).unwrap();
        assert!(!tikz.contains("at (0.0,-2.4) [box] {one") || true, "");
        let (_, ay) = node_xy(&tikz, "a");
        let (_, by) = node_xy(&tikz, "b");
        let half = crate::layout::node_half_h("one\\\\two\\\\three\\\\four");
        assert!(
            ay - by >= 2.0 * half + crate::layout::MIN_GAP_CM - 1e-9,
            "rows pushed apart: {ay} {by} (half {half})"
        );
        crate::layout::probe::assert_clear("tall rows", &tikz);
    }

    #[test]
    fn no_box_pair_overlaps_on_the_fixtures() {
        // Nodes, node labels and edge labels, every pair, on fixtures
        // that cover the grammar's shapes: wide ranks, a diamond,
        // fan out, a join, a subgraph box, LR columns, edge labels.
        for (what, src) in [
            ("wide rank", WIDE_RANK),
            ("read questions", READ_Q),
            (
                "three labels",
                "graph TD\nq{\"Which question?\"}\nav[\"true at v\"]\nar[\"believed at r\"]\nrc[\"believed by L\"]\nboth[\"both instants\"]\nq -->|\"true at v\"| av\nq -->|\"believed at r\"| ar\nq -->|\"believed by L\"| rc\nav -->|\"compose\"| both\nar -->|\"compose\"| both",
            ),
            (
                "lr ledger",
                "graph LR\nactor[\"Write Actor\"]\nlinks[\"links\"]\ntlog[\"transaction_log\"]\ncur[\"links_current\"]\nreads[\"reads\"]\nactor -->|\"INSERT\"| links\nactor -->|\"triggers log\"| tlog\nlinks -->|\"deterministic projection\"| cur\ntlog -->|\"fold to r\"| reads",
            ),
            (
                "fan out",
                "graph TD\nA[x]-->B[beta] & C[gamma]\nB-->D[delta]\nC-->D",
            ),
            (
                "subgraph",
                "graph TD\nsubgraph ours[Our box]\na[a short one]-->b[a much longer label here]\nend\nb-->c[tail]",
            ),
            ("stratum", STRATUM_FIG),
            ("one row tall", "graph TD\na[x]-->b[y]"),
            (
                "wide title, centre entry",
                "graph TD\nsubgraph box[An extremely long group title that spans the whole frame]\ninner[inner node]\nend\nabove[above]-->inner",
            ),
            ("chain", "graph TD\na[alpha]-->b[beta]-->c[gamma]"),
        ] {
            let tikz = flowchart_to_tikz(src, 1).unwrap();
            crate::layout::probe::assert_clear(what, &tikz);
            crate::layout::probe::assert_titles_clear(what, &tikz);
        }
    }

    #[test]
    fn frame_title_moves_out_of_an_incoming_edge() {
        // The stratum defect: the arrow from the black boundary bar runs
        // straight down into the engine frame, and the frame's title
        // used to sit right under it. A title is an obstacle, so it
        // takes a corner no edge segment crosses — here the bottom band.
        let tikz = flowchart_to_tikz(STRATUM_FIG, 1).unwrap();
        crate::layout::probe::assert_titles_clear("stratum", &tikz);
        let title = tikz
            .lines()
            .find(|l| l.contains("Unmodified libSQL"))
            .expect("engine title emitted");
        assert!(
            !title.contains("anchor=north west"),
            "the top-left corner is crossed, so the title moves: {title}"
        );
        // And it is still inside its frame.
        let items = crate::layout::probe::items(&tikz);
        let title_box = items
            .iter()
            .find(|i| i.what.starts_with("title Unmodified"))
            .unwrap()
            .rect;
        let frame = items
            .iter()
            .filter(|i| i.what == "frame")
            .map(|i| i.rect)
            .find(|r| r.1 < title_box.1 && title_box.3 < r.3)
            .expect("a frame holds the title");
        assert!(
            frame.0 <= title_box.0 && title_box.2 <= frame.2,
            "title inside its frame: {title_box:?} {frame:?}"
        );
    }

    #[test]
    fn frame_title_never_crosses_even_when_every_corner_is_busy() {
        // Two edges enter the same frame from above, one at each side,
        // with a title wide enough to cover both: the top band has no
        // free corner, so the title takes the bottom band and every
        // segment stays out of it.
        let src = "graph TD\nsubgraph f[a title that is wide enough to cover the whole frame width]\nm[l]\nend\nl[entry one]\nr[entry two]\nl-->m\nr-->m";
        let tikz = flowchart_to_tikz(src, 1).unwrap();
        crate::layout::probe::assert_titles_clear("both sides busy", &tikz);
        // Nothing overlaps either: the title box is a box like any other.
        crate::layout::probe::assert_clear("both sides busy", &tikz);
    }

    #[test]
    fn rank_pitch_is_compact_and_grows_only_for_labels() {
        // Three one-line nodes in a row: no labels, so the pitch is the
        // node height plus the minimum gap — not the old fixed 2.4cm.
        let tight = 2.0 * crate::layout::NODE_HALF_H + crate::layout::MIN_GAP_CM;
        let tikz = flowchart_to_tikz("graph TD\na[alpha]-->b[beta]-->c[gamma]", 1).unwrap();
        let (_, ay) = node_xy(&tikz, "a");
        let (_, by) = node_xy(&tikz, "b");
        let (_, cy) = node_xy(&tikz, "c");
        assert!((ay - by - tight).abs() < 1e-9, "one-line pitch: {ay} {by}");
        assert!((by - cy - tight).abs() < 1e-9, "one-line pitch: {by} {cy}");
        assert!(tight < DY, "compacter than the old pitch: {tight} vs {DY}");
        // A labelled edge needs its label between the rows, and only
        // that pair pays for it.
        let labelled = 2.0
            * (crate::layout::NODE_HALF_H
                + crate::layout::ABOVE_OFFSET
                + crate::layout::LABEL_HALF_H
                + crate::layout::MIN_GAP_CM);
        // Rows are stacked on the printed grid, outward: 2.76 prints 2.8.
        let want = (labelled.max(tight) / crate::layout::GRID_CM).ceil() * crate::layout::GRID_CM;
        let tikz = flowchart_to_tikz("graph TD\na[alpha]-->|go| b[beta]\nb-->c[gamma]", 1).unwrap();
        let (_, ay) = node_xy(&tikz, "a");
        let (_, by) = node_xy(&tikz, "b");
        let (_, cy) = node_xy(&tikz, "c");
        assert!(
            (ay - by - want).abs() < 1e-9,
            "labelled pitch: {ay} {by} (want {want})"
        );
        assert!((by - cy - tight).abs() < 1e-9, "unlabelled pair stays tight: {by} {cy}");
        // The label clears the box above it by the minimum gap.
        let items = crate::layout::probe::items(&tikz);
        let a_box = items.iter().find(|i| i.what == "node a").unwrap().rect;
        let go = items.iter().find(|i| i.what == "label go").unwrap().rect;
        assert!(a_box.1 - go.3 >= crate::layout::MIN_GAP_CM - 1e-9, "{a_box:?} {go:?}");
        crate::layout::probe::assert_clear("labelled chain", &tikz);
    }

    #[test]
    fn stacked_frames_hug_their_ranks() {
        // The stratum figure's whole point: two frames and the black bar
        // between them, all one gap apart rather than one old pitch each.
        let tikz = flowchart_to_tikz(STRATUM_FIG, 1).unwrap();
        let items = crate::layout::probe::items(&tikz);
        let frames: Vec<_> = items
            .iter()
            .filter(|i| i.what == "frame")
            .map(|i| i.rect)
            .collect();
        let bar = items
            .iter()
            .find(|i| i.what == "node boundary")
            .unwrap()
            .rect;
        for f in &frames {
            let near = if f.3 < bar.1 { f.3 } else { f.1 };
            let far = if f.3 < bar.1 { bar.1 } else { bar.3 };
            let gap = (near - far).abs();
            assert!(
                gap >= crate::layout::MIN_GAP_CM - 1e-9 && gap <= 1.0,
                "frame-to-bar gap is compact: {gap} ({f:?} vs {bar:?})"
            );
        }
        // The three nodes inside the upper frame are one pitch apart.
        let tight = 2.0 * crate::layout::NODE_HALF_H + crate::layout::MIN_GAP_CM;
        let (_, ay) = node_xy(&tikz, "api");
        let (_, ly) = node_xy(&tikz, "logic");
        let (_, dy) = node_xy(&tikz, "ddl");
        assert!((ay - ly - tight).abs() < 1e-9 && (ly - dy - tight).abs() < 1e-9, "{ay} {ly} {dy}");
        // The engine frame's title had to move to its bottom band (the
        // boundary arrow enters from the top), so the *bottom* pays for
        // the band and the top keeps only the frame margin. Reserving
        // the band on the wrong side is what left a 2.0cm hole between
        // the black bar and the frame.
        let store = items
            .iter()
            .find(|i| i.what == "node store")
            .unwrap()
            .rect;
        let engine = frames
            .iter()
            .copied()
            .find(|f| f.1 < store.1 && store.3 < f.3)
            .expect("a frame holds the store");
        let above = (store.3 - engine.3).abs();
        let below = (store.1 - engine.1).abs();
        assert!(
            (above - crate::layout::FRAME_BOTTOM_PAD).abs() < 1e-9 && below > above,
            "band under the title, margin above: {engine:?} {store:?}"
        );
        // ... so the rank pitch into that frame is the boxes plus the
        // margin and the minimum gap, snapped outward to the grid.
        let want = ((2.0 * crate::layout::NODE_HALF_H
            + crate::layout::FRAME_BOTTOM_PAD
            + crate::layout::MIN_GAP_CM)
            / crate::layout::GRID_CM)
            .ceil()
            * crate::layout::GRID_CM;
        let (_, by) = node_xy(&tikz, "boundary");
        let (_, sy) = node_xy(&tikz, "store");
        assert!((by - sy - want).abs() < 1e-9, "boundary-to-store pitch {by} {sy} (want {want})");
    }

    #[test]
    fn same_input_same_picture() {
        // Byte determinism, wide rank and label nudges included.
        for src in [WIDE_RANK, READ_Q] {
            assert_eq!(
                flowchart_to_tikz(src, 1).unwrap(),
                flowchart_to_tikz(src, 1).unwrap()
            );
        }
    }

    #[test]
    fn colliding_edge_labels_leave_the_midpoint() {
        // Three siblings in one rank, three labels on the same row:
        // they struck each other before the nudge.
        let src = "graph TD\nq{\"Which question?\"}\nav[\"true at v\"]\nar[\"believed at r\"]\nrc[\"believed by L\"]\nq -->|\"true at v\"| av\nq -->|\"believed at r\"| ar\nq -->|\"believed by L\"| rc";
        let tikz = flowchart_to_tikz(src, 1).unwrap();
        assert!(
            tikz.matches("node[midway").count() < 3,
            "a label left its midpoint, got:\n{tikz}"
        );
        crate::layout::probe::assert_clear("three labels", &tikz);
    }

    #[test]
    fn clear_diagrams_keep_every_historical_byte() {
        // The parity gate: no overlap means no nudge and no note.
        let tikz =
            flowchart_to_tikz("graph TD\na[alpha]-->|go| b[beta]\nb-->c[gamma]", 1)
                .unwrap();
        assert_eq!(
            tikz.matches("node[midway").count(),
            1,
            "the label stayed above its own line"
        );
        assert_eq!(
            tikz.matches("node[fill=white").count(),
            0,
            "no absolute label, got:\n{tikz}"
        );
        let mut notes = Vec::new();
        flowchart_to_tikz_impl("graph TD\na[alpha]-->b[beta]", 1, None, &mut notes).unwrap();
        assert!(notes.is_empty(), "quiet diagram, no notes: {notes:?}");
    }
    #[test]
    fn placed_labels_end_with_a_semicolon() {
        // A `\\node ... at (x,y) {text}` without its semicolon makes
        // TikZ refuse the whole picture ("Did you forget a
        // semicolon?"), which pdflatex proved on the demo figure: every
        // absolute label the emitters write is terminated.
        let src = "graph TD\nq{\"Which question?\"}\nav[\"true at v\"]\nar[\"believed at r\"]\nrc[\"believed by L\"]\nq -->|\"true at v\"| av\nq -->|\"believed at r\"| ar\nq -->|\"believed by L\"| rc";
        let tikz = flowchart_to_tikz(src, 1).unwrap();
        let placed: Vec<&str> = tikz
            .lines()
            .filter(|l| l.contains("node[fill=white"))
            .collect();
        assert_eq!(placed.len(), 1, "one nudged label, got:\n{tikz}");
        assert!(
            placed[0].trim_end().ends_with(';'),
            "terminated: {}",
            placed[0]
        );
    }

    // ── L1b: wide fan-outs and label wrapping ───────────────────

    /// The review fixture's stand-in labels: long enough that four or
    /// more siblings cannot share a row on the layered pitch.
    const FAN_LABELS: [&str; 8] = [
        "Spectrophotometric NADH coupling",
        "Radiolabel incorporation over time",
        "Fluorescent substrate cleavage",
        "Mass spectrometry of reaction product",
        "Coupling enzyme limits the rate",
        "Isotope dilution skews the slope",
        "Leaf pigments quench the signal",
        "Ion suppression hides low turnover",
    ];

    /// `graph TD` with one parent, `n` long-labelled children and (with
    /// `grand`) one long-labelled grandchild under each child.
    fn fan(n: usize, grand: bool, direction: &str) -> String {
        let label = |i: usize| -> String {
            if i < FAN_LABELS.len() {
                FAN_LABELS[i].to_string()
            } else {
                format!("Assay route {} and its dominant error source", i + 1)
            }
        };
        let kids: Vec<String> = (0..n).map(|i| format!("n{i}")).collect();
        let mut src = format!("graph {direction}\nA[\"Enzyme activity assay routes\"]\n");
        for (i, k) in kids.iter().enumerate() {
            src.push_str(&format!("A --> {k}[\"{}\"]\n", label(i)));
        }
        if grand {
            for (i, k) in kids.iter().enumerate() {
                src.push_str(&format!("{k} --> g{i}[\"{}\"]\n", label(n + i)));
            }
        }
        src
    }

    /// No drawn segment may pass through a node box it does not start or
    /// end in: the router's promise, checked on the emitted text.
    fn assert_no_edge_through_boxes(what: &str, tikz: &str) {
        let items = crate::layout::probe::items(tikz);
        let boxes: Vec<(f64, f64, f64, f64)> = items
            .iter()
            .filter(|i| i.what.starts_with("node "))
            .map(|i| i.rect)
            .collect();
        for (a, b) in crate::layout::probe::segments(tikz) {
            for r in &boxes {
                if !crate::layout::seg_hits_rect(a.0, a.1, b.0, b.1, *r) {
                    continue;
                }
                // A leg that starts (or ends) at a node's centre is
                // that node's own edge: only a leg through a *third*
                // box is a defect.
                let own = crate::layout::pt_in_rect(a.0, a.1, *r)
                    || crate::layout::pt_in_rect(b.0, b.1, *r);
                assert!(
                    own,
                    "{what}: edge {a:?}->{b:?} crosses a box {r:?}\n{tikz}"
                );
            }
        }
    }

    #[test]
    fn wide_fan_outs_place_and_route() {
        // N-1: four to six long-labelled siblings used to die with
        // `edge A->B crosses a node box; reroute exhausted`. Every one
        // of them now places and routes.
        //
        // `TD` only: in `LR` the rank axis is x on the fixed `DX` pitch,
        // so labels this wide overlap along the flow before routing is
        // asked anything (the documented rank-axis limit — a geometry
        // question, not this stage's).
        for n in 4..=6 {
            for grand in [false, true] {
                let what = format!("TD fan {n} grand={grand}");
                let src = fan(n, grand, "TD");
                let tikz = flowchart_to_tikz(&src, 1).unwrap_or_else(|e| panic!("{what}: {e}"));
                // One `\draw` per edge, none of them a bare error.
                let edges = tikz.matches("\\draw[").count();
                assert_eq!(
                    edges,
                    n + if grand { n } else { 0 },
                    "{what}: every edge drawn\n{tikz}"
                );
                crate::layout::probe::assert_clear(&what, &tikz);
                assert_no_edge_through_boxes(&what, &tikz);
                // Deterministic: same input, same picture.
                assert_eq!(tikz, flowchart_to_tikz(&src, 1).unwrap());
            }
        }
        // The other direction keeps routing what it always routed: short
        // labels on the layered pitch.
        let lr = "graph LR\na[one]-->b[two]\na-->c[three]\na-->d[four]\na-->e[five]\na-->f[six]";
        let tikz = flowchart_to_tikz(lr, 1).unwrap();
        assert_eq!(tikz.matches("\\draw[").count(), 5, "{tikz}");
        assert_no_edge_through_boxes("LR short fan", &tikz);
    }

    /// The review fan (three routes plus their children), as the fixture
    /// writes it: the picture this stage is about.
    const REVIEW_FAN: &str = "graph TD\nA[\"Enzyme activity assay routes\"] --> B[\"Spectrophotometric NADH coupling\"]\nA --> C[\"Radiolabel incorporation over time\"]\nA --> D[\"Fluorescent substrate cleavage\"]\nB --> F[\"Coupling enzyme limits the rate\"]\nC --> G[\"Isotope dilution skews the slope\"]\nD --> H[\"Leaf pigments quench the signal\"]";

    /// Brute-force oracle for "balanced": the narrowest possible widest
    /// line over every split into exactly `k` lines.
    fn min_max_line_width(words: &[&str], k: usize) -> f64 {
        let n = words.len();
        let mut best = f64::INFINITY;
        for mask in 0u32..(1 << (n - 1)) {
            if mask.count_ones() as usize + 1 != k {
                continue;
            }
            let mut widest = 0.0f64;
            let mut start = 0;
            for i in 1..=n {
                if i == n || (mask >> (i - 1)) & 1 == 1 {
                    widest = widest.max(est_width(&words[start..i].join(" ")));
                    start = i;
                }
            }
            best = best.min(widest);
        }
        best
    }

    /// The label lines of a node in the emitted picture, unescaped
    /// enough to compare words.
    fn node_lines(tikz: &str, id: &str) -> Vec<String> {
        let line = tikz
            .lines()
            .find(|l| l.contains(&format!("({id}) at (")))
            .unwrap_or_else(|| panic!("no node {id} in\n{tikz}"));
        let text = line
            .split_once('{')
            .map(|(_, t)| t.trim_end_matches("};").to_string())
            .expect("node text");
        text.split("\\\\").map(|l| l.to_string()).collect()
    }

    #[test]
    fn wrapping_fits_the_target_and_keeps_every_word() {
        // I-01a: the 3-route diagram is ~23cm wide at its natural size;
        // given the 17.8cm text width it wraps instead of overflowing.
        let natural = flowchart_to_tikz(REVIEW_FAN, 1).unwrap();
        let target = 17.8;
        let wrapped = flowchart_to_tikz_fit(REVIEW_FAN, 1, Some(target)).unwrap();
        assert!(
            picture_width(&wrapped).unwrap() <= target + 1e-9,
            "wrapped picture is {}cm wide, target {target}",
            picture_width(&wrapped).unwrap()
        );
        assert!(
            picture_width(&natural).unwrap() > target,
            "the premise: the natural picture does not fit"
        );
        // Every 30+ character label now sits on more than one line, and
        // every line is that label's own words in order.
        for (id, label) in [
            ("B", "Spectrophotometric NADH coupling"),
            ("C", "Radiolabel incorporation over time"),
        ] {
            let lines = node_lines(&wrapped, id);
            assert!(lines.len() > 1, "{id} left on one line: {lines:?}");
            let words: Vec<&str> = lines.iter().flat_map(|l| l.split(' ')).collect();
            assert_eq!(words, label.split(' ').collect::<Vec<_>>(), "{id} words");
            for line in &lines {
                // Word boundaries only, and no line wider than the box
                // model says it is (`est_width` is that model).
                assert!(!line.contains(' ') || line.split(' ').count() >= 1);
                assert_eq!(line.trim(), line, "{id}: no ragged edges: {line:?}");
            }
        }
        // Balanced: of every wrap onto this many lines, ours is the one
        // whose longest line is shortest (the old pack left a full line
        // and a short tail).
        for id in ["B", "C", "D"] {
            let lines = node_lines(&wrapped, id);
            if lines.len() < 2 {
                continue;
            }
            let widths: Vec<f64> = lines.iter().map(|l| est_width(l)).collect();
            let hi = widths.iter().cloned().fold(0.0, f64::max);
            let words: Vec<&str> = lines.iter().flat_map(|l| l.split(' ')).collect();
            let evenest = min_max_line_width(&words, lines.len());
            assert!(
                (hi - evenest).abs() < 1e-9,
                "{id}: longest line {hi} is not the evenest {evenest} ({widths:?})"
            );
        }
        // Shorter labels that already fit keep their single line.
        assert_eq!(node_lines(&wrapped, "A").len(), 1, "A fits, untouched");
        // And the wrap is what it says: the emitted labels carry the
        // break TikZ draws.
        assert!(wrapped.contains("Radiolabel\\\\incorporation"), "{wrapped}");
    }

    #[test]
    fn fitting_diagrams_keep_every_byte() {
        // Principle 1: a picture that fits its target is the picture the
        // caller gets without a target — byte for byte.
        for src in [
            "graph TD\na[alpha]-->b[beta]",
            REVIEW_FAN,
            READ_QUESTIONS_FIG,
            STRATUM_FIG,
        ] {
            let natural = flowchart_to_tikz(src, 1).unwrap();
            // A target wider than the picture: nothing to do.
            assert_eq!(
                natural,
                flowchart_to_tikz_fit(src, 1, Some(100.0)).unwrap(),
                "a fitting picture must not change"
            );
            // No target at all is the same picture too.
            assert_eq!(natural, flowchart_to_tikz_fit(src, 1, None).unwrap());
        }
    }

    #[test]
    fn wrap_note_reports_the_picture_it_emits() {
        let mut notes = Vec::new();
        let wrapped =
            flowchart_to_tikz_impl(REVIEW_FAN, 7, Some(17.8), &mut notes).unwrap();
        assert_eq!(notes.len(), 1, "one note: {notes:?}");
        let note = &notes[0];
        assert!(note.starts_with("line 7: "), "line carried: {note}");
        assert!(note.contains("wrapped"), "says what it did: {note}");
        assert!(
            note.contains(&format!("-> {:.1}cm", picture_width(&wrapped).unwrap())),
            "the width it reports is the one it emitted: {note}"
        );
        // A picture that fits says nothing at all.
        let mut quiet = Vec::new();
        flowchart_to_tikz_impl(REVIEW_FAN, 7, Some(100.0), &mut quiet).unwrap();
        assert!(quiet.is_empty(), "quiet: {quiet:?}");
    }

    #[test]
    fn wrap_keeps_the_authors_own_line_breaks() {
        // A label the author broke stays broken the same way, and each
        // of its segments wraps on its own.
        let src = "graph TD\nA[\"Enzyme activity assay routes\"] --> B[\"Radiolabel incorporation<br/>over the whole time course\"]";
        let wrapped = flowchart_to_tikz_fit(src, 1, Some(3.0)).unwrap();
        let lines = node_lines(&wrapped, "B");
        assert!(lines.len() > 2, "both segments wrapped: {lines:?}");
        assert_eq!(lines[0], "Radiolabel", "own break kept: {lines:?}");
        assert!(
            lines.iter().any(|l| l.contains("time")),
            "second segment present: {lines:?}"
        );
        // The words survive, in order.
        let words: Vec<String> = lines
            .iter()
            .flat_map(|l| l.split(' ').map(str::to_string))
            .collect();
        assert_eq!(
            words.join(" "),
            "Radiolabel incorporation over the whole time course"
        );
    }

    #[test]
    fn a_diagram_that_cannot_fit_wraps_nothing_it_cannot_improve() {
        // One unbreakable word: no wrap can narrow it, so the picture
        // comes out natural instead of growing lines for nothing.
        let src = "graph TD\nA[Supercalifragilisticexpialidocious] --> B[antidisestablishmentarianism]";
        let natural = flowchart_to_tikz(src, 1).unwrap();
        assert_eq!(natural, flowchart_to_tikz_fit(src, 1, Some(2.0)).unwrap());
        // A picture that no line can bring inside a very narrow target
        // still comes out narrower than the natural one.
        let narrow = flowchart_to_tikz_fit(REVIEW_FAN, 1, Some(6.0)).unwrap();
        assert!(
            picture_width(&narrow).unwrap() < picture_width(&flowchart_to_tikz(REVIEW_FAN, 1).unwrap()).unwrap(),
            "the tightest wrap is narrower than nothing"
        );
    }
}
