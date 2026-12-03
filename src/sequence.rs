//! Mermaid `sequenceDiagram` subset → TikZ.
//!
//! Covered syntax (dispatched from `flowchart_to_tikz` on the
//! header line — no new fence type, no new entry point):
//!
//! ```text
//! sequenceDiagram
//! participant C as Caller
//! actor T as TeX
//! C->>T: weave(md)
//! T-->>C: PDF
//! alt engine tectonic
//! C->>T: --engine tectonic
//! else default
//! C->>T: pdflatex
//! end
//! ```
//!
//! - `participant NAME [as Label]`, `actor NAME [as Label]`
//!   (actors render as boxes — no stick figures in papers)
//! - `A->>B: text` solid, `A-->>B: text` dashed messages
//! - `alt text` / `else [text]` / `opt text` / `end` boxes
//!   spanning all participant columns
//! - everything else (`loop`, `par`, `rect`, `autonumber`,
//!   `Note`, `activate`, ...) is a string error naming the
//!   statement — the strict-subset doctrine applies unchanged
//!
//! Layout is deterministic: participant columns in declaration
//! order (undeclared names append in first-use order), one row
//! per message, boxes drawn behind the messages they span.

use crate::emit::{edge_label_node, esc_label, tikz_node, unquote, PICTURE_HEAD};

const DX: f64 = 3.5;
const DY: f64 = 1.1;

/// Air between the outermost participant and a box edge (cm).
const BOX_PAD: f64 = 1.4;

/// Everything the diagram draws, recorded while parsing and rendered
/// once the collision pass has fixed the column positions: boxes
/// span columns by index, so they follow the columns wherever the
/// pass puts them.
enum Draw {
    /// `A->>B: text` at `y`, dashed or solid, with its knockout.
    Msg {
        from: usize,
        to: usize,
        y: f64,
        dashed: bool,
        text: String,
    },
    /// `else` divider across the columns it opened on.
    Divider { last: usize, y: f64 },
    /// `alt`/`opt` rectangle plus its inside label; `top_row` is the
    /// message row where the box opens (its top edge is one
    /// participant-box height above that row, so a two-line
    /// participant cannot be cut by the box), `last_row_y` the y of
    /// the box's last message row, which the bottom edge and the
    /// label are measured from.
    Rect {
        last: usize,
        top_row: usize,
        last_row_y: f64,
        label: String,
    },
}

/// Estimated participant-label width (cm): the longest emitted line,
/// measured exactly the way the flowchart placer measures its nodes.
fn est_width(label: &str) -> f64 {
    crate::autolayout::label_len(&esc_label(label)) as f64 * crate::autolayout::NODE_CHAR_CM
}

struct Block {
    /// Box label lines: `alt`/`opt` text, then each `else` text.
    labels: Vec<String>,
    /// Message-row index where the box opens.
    top_row: usize,
    /// Absolute 1-based line of the opening statement.
    top_line: usize,
    /// Opening statement text (echo for missing-`end`).
    stmt: String,
}

fn col_x(i: usize) -> f64 {
    i as f64 * DX
}

fn msg_y(row: usize) -> f64 {
    -1.2 - row as f64 * DY
}

/// `participant NAME [as Label]` → (name, label). Actor identical.
fn parse_decl(words: &[&str]) -> Option<(String, String)> {
    if words.len() < 2 {
        return None;
    }
    let name = words[1].to_string();
    let label = if words.len() >= 4 && words[2] == "as" {
        words[3..].join(" ")
    } else if words.len() == 2 {
        name.clone()
    } else {
        return None;
    };
    Some((name, unquote(&label)))
}

/// `A->>B: text` / `A-->>B: text` → (from, to, dashed, text).
fn parse_msg(stmt: &str) -> Option<(String, String, bool, String)> {
    let (head, text) = stmt.split_once(':')?;
    let head = head.trim();
    let (dashed, parts) = if let Some(i) = head.find("-->>") {
        (true, (head[..i].trim(), head[i + 4..].trim()))
    } else if let Some(i) = head.find("->>") {
        (false, (head[..i].trim(), head[i + 3..].trim()))
    } else {
        return None;
    };
    if parts.0.is_empty() || parts.1.is_empty() {
        return None;
    }
    Some((parts.0.to_string(), parts.1.to_string(), dashed, unquote(text.trim())))
}

pub fn to_tikz(src: &str, base: usize) -> Result<String, crate::error::Error> {
    use crate::error::Error;
    // (parse text, raw echo, body-relative 0-based line).
    let mut raw_lines: Vec<(String, String, usize)> = Vec::new();
    for (idx, l) in src.lines().enumerate() {
        let cut = l.find("%%").map(|i| &l[..i]).unwrap_or(l);
        let t = cut.trim();
        if !t.is_empty() {
            raw_lines.push((t.to_string(), l.to_string(), idx));
        }
    }
    let mut lines = raw_lines.iter();
    let (first, first_raw, first_idx) = lines.next().ok_or_else(|| {
        Error::new("empty mermaid block", base, String::new())
    })?.clone();
    if first != "sequenceDiagram" {
        return Err(Error::new(
            format!("not a sequenceDiagram (got `{first}`)"),
            base + first_idx,
            first_raw.clone(),
        ));
    }

    let mut names: Vec<String> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    let ensure = |name: &str, names: &mut Vec<String>, labels: &mut Vec<String>| {
        if !names.contains(&name.to_string()) {
            names.push(name.to_string());
            labels.push(name.to_string());
        }
    };
    let mut draws: Vec<Draw> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut row: usize = 0;

    for (stmt, raw, idx) in lines {
        let line: usize = base + *idx;
        let words: Vec<&str> = stmt.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        match words[0] {
            "participant" | "actor" => {
                let (name, label) = parse_decl(&words).ok_or_else(|| {
                    Error::new(format!("bad declaration `{stmt}`"), line, raw.clone())
                })?;
                if !names.contains(&name) {
                    names.push(name);
                    labels.push(label);
                }
            }
            "alt" | "opt" => {
                let text = stmt[words[0].len()..].trim();
                if text.is_empty() {
                    return Err(Error::new(
                        format!("`{}` needs a label in `{stmt}`", words[0]),
                        line,
                        raw.clone(),
                    ));
                }
                blocks.push(Block {
                    labels: vec![unquote(text)],
                    top_row: row,
                    top_line: line,
                    stmt: raw.clone(),
                });
            }
            "else" => {
                let b = blocks.last_mut().ok_or_else(|| {
                    Error::new(format!("`else` without `alt` in `{stmt}`"), line, raw.clone())
                })?;
                b.labels.push(unquote(stmt["else".len()..].trim()));
                draws.push(Draw::Divider {
                    last: names.len().saturating_sub(1),
                    y: msg_y(row) + DY / 2.0,
                });
            }
            "end" => {
                let b = blocks.pop().ok_or_else(|| {
                    Error::new(format!("`end` without opener in `{stmt}`"), line, raw.clone())
                })?;
                if names.len() < 2 {
                    return Err(Error::new(
                        format!("box needs two participants in `{stmt}`"),
                        line,
                        raw.clone(),
                    ));
                }
                draws.push(Draw::Rect {
                    last: names.len() - 1,
                    top_row: b.top_row,
                    last_row_y: msg_y(row.saturating_sub(1)),
                    label: b.labels.join(" / "),
                });
                // Box label sits INSIDE below the bottom edge's air:
                // the band above the top edge is shared with the
                // previous message's `fill=white` label box (wider
                // than its glyphs), and `width` fractions scale
                // coordinates but not text, so no outside slot is
                // safe at every scale. Below the last message lives
                // nothing but lifelines: `fill=white` covers those
                // behind the text, as message labels already do.
                // `inner sep=0pt` makes the anchor the true text top.
                // (`Draw::Rect` renders the rectangle and that label,
                // in this order, once the columns are final.)
            }
            _ => {
                // Message, or a strict-subset error naming the statement.
                let (from, to, dashed, text) = parse_msg(stmt).ok_or_else(|| {
                    Error::new(format!("unsupported statement `{stmt}`"), line, raw.clone())
                })?;
                if from == to {
                    return Err(Error::new(
                        format!("self-messages are not supported in `{stmt}`"),
                        line,
                        raw.clone(),
                    ));
                }
                ensure(&from.clone(), &mut names, &mut labels);
                ensure(&to.clone(), &mut names, &mut labels);
                draws.push(Draw::Msg {
                    from: names.iter().position(|n| n == &from).unwrap(),
                    to: names.iter().position(|n| n == &to).unwrap(),
                    y: msg_y(row),
                    dashed,
                    text,
                });
                row += 1;
            }
        }
    }
    if let Some(b) = blocks.pop() {
        return Err(Error::new(
            format!("missing `end` for `{}`", b.labels.join(" / ")),
            b.top_line,
            b.stmt,
        ));
    }
    if names.is_empty() {
        return Err(Error::new("no participants", base, String::new()));
    }

    // Column x positions after the collision pass: participants are
    // one rank of labels, so the sweep pushes neighbours apart along x
    // and re-centres the row. Column order is the declaration order,
    // the diagram stays centred, and a row of short labels comes back
    // byte-identical (3.5cm pitch, 3.4cm boxes).
    let mut xs: Vec<f64> = (0..names.len()).map(col_x).collect();
    let half: Vec<f64> = labels
        .iter()
        .map(|l| crate::layout::box_half_w(est_width(l)))
        .collect();
    // Same box model as the flowcharts: the participant box height is
    // the label's real line count, so a two-line participant is two
    // lines tall and its lifeline starts below the box, not inside it.
    let half_h: Vec<f64> = labels
        .iter()
        .map(|l| crate::layout::node_half_h(&esc_label(l)))
        .collect();
    let rank = vec![0usize; names.len()];
    crate::layout::separate_ranks(&rank, &mut xs, &half);

    let mut out = String::from(PICTURE_HEAD);
    for (i, (name, label)) in names.iter().zip(labels.iter()).enumerate() {
        out.push_str(&tikz_node(name, xs[i], 0.0, "box", label));
    }
    let y_end = msg_y(row.saturating_sub(1)) - 0.6;
    for (i, x) in xs.iter().enumerate() {
        out.push_str(&format!(
            "  \\draw[dashed] ({x:.1},{:.1}) -- ({x:.1},{y_end:.1});\n",
            -(half_h[i] - 0.05)
        ));
    }
    for d in draws {
        match d {
            Draw::Msg {
                from,
                to,
                y,
                dashed,
                text,
            } => {
                let style = if dashed { "dashed,->" } else { "->" };
                out.push_str(&format!(
                    "  \\draw[{style}] ({:.1},{y:.1}) -- ({:.1},{y:.1}) {};\n",
                    xs[from],
                    xs[to],
                    edge_label_node(&text)
                ));
            }
            Draw::Divider { last, y } => {
                let (x0, x1) = (xs[0] - BOX_PAD, xs[last] + BOX_PAD);
                out.push_str(&format!(
                    "  \\draw[dashed] ({x0:.1},{y:.1}) -- ({x1:.1},{y:.1});\n",
                ));
            }
            Draw::Rect {
                last,
                top_row,
                last_row_y,
                label,
            } => {
                let (x0, x1) = (xs[0] - BOX_PAD, xs[last] + BOX_PAD);
                // Top edge one participant-box height above its first
                // row, plus the historical 0.05cm of air: a two-line
                // participant (0.54 half-height) pushes the box down
                // instead of being cut by it.
                let tallest = half_h.iter().fold(0.0f64, |m, h| m.max(*h));
                let top = msg_y(top_row) + tallest + 0.05;
                let bottom = last_row_y - 0.8;
                out.push_str(&format!(
                    "  \\draw ({x0:.1},{top:.1}) rectangle ({x1:.1},{bottom:.1});\n"
                ));
                out.push_str(&format!(
                    "  \\node[anchor=north west,font=\\footnotesize\\itshape,fill=white,inner sep=0pt] at ({:.1},{:.1}) {{{}}};\n",
                    x0 + 0.1,
                    last_row_y - 0.1,
                    esc_label(&label)
                ));
            }
        }
    }
    out.push_str("\\end{tikzpicture}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIPE: &str = "sequenceDiagram\nparticipant C as Caller\nparticipant P as Python\nC->>P: weave(md)\nP-->>C: tex";

    /// A participant's placed column, read off the emitted picture.
    fn node_x(tikz: &str, id: &str) -> f64 {
        let pat = format!("({id}) at (");
        let line = tikz
            .lines()
            .find(|l| l.contains(&pat) && l.contains("node ("))
            .unwrap_or_else(|| panic!("no node {id} in\n{tikz}"));
        line.split(" at (")
            .nth(1)
            .and_then(|r| r.split(',').next())
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("no x for {id}"))
    }

    fn on_grid(v: f64) -> bool {
        (v - crate::layout::snap_cm(v)).abs() < 1e-9
    }

    #[test]
    fn error_unsupported_statement_carries_line() {
        // `loop` is body line 4 (0-based 3), base 7 → line 10.
        let src = "sequenceDiagram\nparticipant A\nparticipant B\nloop every day\nA->>B: x\nend";
        let e = to_tikz(src, 7).unwrap_err();
        assert!(e.msg.contains("unsupported statement"), "got: {e}");
        assert_eq!(e.line, 10, "got: {e}");
        assert!(e.echo.contains("loop"), "got: {e}");
    }

    #[test]
    fn column_layout_math() {
        // Declaration order left to right, one gap model: participant
        // boxes keep the same `MIN_GAP_CM` air the flowcharts keep, so
        // the 3.5cm pitch (3.4cm boxes, 0.1cm air) is widened by the
        // collision pass and the row stays centred on its own centre.
        let tikz = to_tikz("sequenceDiagram\nparticipant A\nparticipant B\nparticipant C\nA->>C: hi", 1).unwrap();
        let x = |id: &str| node_x(&tikz, id);
        let half = crate::layout::box_half_w(est_width("A"));
        let (a, b, c) = (x("A"), x("B"), x("C"));
        assert!(a < b && b < c, "declaration order: {a} {b} {c}");
        assert!(b - half - (a + half) >= crate::layout::MIN_GAP_CM - 1e-9, "gap A|B");
        assert!(c - half - (b + half) >= crate::layout::MIN_GAP_CM - 1e-9, "gap B|C");
        // The pass re-centres on the rank's own centre (the old extent
        // ran 0.0..7.0), so the widened row stays where the flow was.
        assert!(((a + c) / 2.0 - 3.5).abs() < 0.051, "row centre kept: {a} {c}");
        for v in [a, b, c] {
            assert!(on_grid(v), "on the printed grid: {v}");
        }
    }

    #[test]
    fn alt_box_spanning() {
        let tikz = to_tikz("sequenceDiagram\nparticipant A\nparticipant B\nA->>B: x\nalt fail\nA->>B: retry\nelse ok\nA->>B: done\nend", 1).unwrap();
        assert!(tikz.contains("rectangle"), "box, got:\n{tikz}");
        assert!(tikz.contains("dashed"), "else divider, got:\n{tikz}");
        assert!(tikz.contains("fail / ok"), "labels joined, got:\n{tikz}");
    }

    #[test]
    fn loop_is_an_error() {
        assert!(to_tikz("sequenceDiagram\nparticipant A\nparticipant B\nloop every day\nA->>B: x\nend", 1).is_err());
    }

    #[test]
    fn missing_end_is_an_error() {
        assert!(to_tikz("sequenceDiagram\nparticipant A\nparticipant B\nalt x\nA->>B: y", 1).is_err());
        assert!(to_tikz("sequenceDiagram\nparticipant A\nparticipant B\nend", 1).is_err());
    }

    #[test]
    fn knockout_on_labels() {
        let tikz = to_tikz(PIPE, 1).unwrap();
        assert!(tikz.contains("node[midway,above,fill=white"), "knockout, got:\n{tikz}");
    }

    #[test]
    fn declaration_order_not_use_order() {
        // `B->>A` must not make B column 0: declaration wins, and the
        // columns keep the shared gap model, so A is the leftmost box.
        let tikz = to_tikz("sequenceDiagram\nparticipant A\nparticipant B\nB->>A: first use is B", 1).unwrap();
        let (a, b) = (node_x(&tikz, "A"), node_x(&tikz, "B"));
        assert!(a < b, "declaration wins: {a} {b}\n{tikz}");
        let half = crate::layout::box_half_w(est_width("A"));
        assert!(b - a - 2.0 * half >= crate::layout::MIN_GAP_CM - 1e-9, "gap: {a} {b}");
    }

    #[test]
    fn dashed_vs_solid() {
        let tikz = to_tikz(PIPE, 1).unwrap();
        let dashed = tikz.matches("\\draw[dashed,->]").count();
        let solid = tikz.matches("\\draw[->]").count();
        assert_eq!((solid, dashed), (1, 1), "one each, got:\n{tikz}");
    }

    #[test]
    fn wide_participant_labels_push_their_columns_apart() {
        // Two long participant labels on a 3.5cm pitch: the boxes
        // overlapped before the collision pass.
        let src = "sequenceDiagram\nparticipant A as Manuscript source and spec\nparticipant B as Weave into a TeX body\nA->>B: convert()";
        let hw = crate::layout::box_half_w(est_width("Manuscript source and spec"));
        assert!(2.0 * hw > DX, "labels wide enough to overlap, hw={hw}");
        let tikz = to_tikz(src, 1).unwrap();
        assert_eq!(tikz.matches("node[midway").count(), 1, "message label untouched");
        crate::layout::probe::assert_clear("wide participants", &tikz);
        // Column order survives, and the row is re-centred.
        let a = tikz.find("(A) at (").unwrap();
        let b = tikz.find("(B) at (").unwrap();
        assert!(a < b, "declaration order kept");
    }

    #[test]
    fn alt_boxes_follow_the_columns_they_span() {
        // The rectangle is drawn from placed columns, so a pushed
        // column cannot leave its box behind.
        let src = "sequenceDiagram\nparticipant A as Manuscript source and spec\nparticipant B as Weave into a TeX body\nA->>B: convert()\nalt engine tectonic\nA->>B: retry\nend";
        let tikz = to_tikz(src, 1).unwrap();
        let rect = tikz
            .lines()
            .find(|l| l.contains("rectangle"))
            .expect("box drawn");
        let x0: f64 = rect.split('(').nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
        let ax: f64 = tikz
            .lines()
            .find(|l| l.contains("(A) at ("))
            .unwrap()
            .split(" at (")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (x0 - (ax - BOX_PAD)).abs() < 1e-9,
            "box edge follows the column: {x0} vs {ax}"
        );
    }
}
