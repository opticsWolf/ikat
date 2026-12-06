//! Block-level document IR (stage B1a of `docs/PLAN-BACKEND.md` §5).
//!
//! `md::blocks()` is Markdown-shaped: it reports what pulldown-cmark
//! saw, in pulldown-cmark's vocabulary (`Fence { info, body }`,
//! `Directive`, `Para`, `LocalFigure`, ...). `Block` is document-shaped:
//! one variant per decision a backend has to take, carrying the raw
//! source strings that each backend escapes for itself. `doc.rs`'s LaTeX
//! emitter is the first consumer; the point of the module is that a
//! later backend (the Typst spike, B2) reads the same nodes instead of
//! re-deriving them from the manuscript, so the two never drift on what
//! a document *is*.
//!
//! Lowering is deliberately dumb. It maps blocks 1:1 and performs the
//! one host-verified rewrite that already sat in front of the emitter:
//! the `![alt](target)` local-figure split of a paragraph, which needs
//! the `BuildSpec`'s verdicts. Everything else that can fail — attr
//! parsing, registry pairing, the math and unicode gates, inline
//! rendering, table layout — stays in the emitter, in the same order
//! and with the same messages, because that is what the byte-identical
//! gate pins. Lowering never merges (a `%% table` directive stays its
//! own node) and never drops (a non-mermaid fence is `Code`, not
//! nothing) a block.
//!
//! What is *not* in this stage either: inline spans. A paragraph still
//! carries raw Markdown lines, and inline content becomes data one level
//! down — `inline::parse()` turns a text run into `Span`s and `latex`
//! renders them (stage B1b). `Paragraph` itself keeps `Vec<String>`
//! because a paragraph's lines are joined and parsed as one run at emit
//! time, which is where the reference pipeline did it too.

pub mod inline;
pub mod latex;
#[cfg(test)]
mod parity;

use std::collections::{HashMap, HashSet};

use crate::error::Error;
use crate::md::MdKind;
use crate::model::{BuildSpec, LocalFigure};

/// One block of the document with its 1-based original manuscript line.
///
/// The line is the *first* source line the block came from: a fence's
/// opening line, a table's first row, a directive's own line, a
/// paragraph's first line, an image's paragraph line. Every error the
/// emitter raises about a node carries it.
#[derive(Debug, PartialEq)]
pub struct Node {
    pub line: usize,
    pub block: Block,
}

/// The block kinds the emitter distinguishes, one variant each.
#[derive(Debug, PartialEq)]
pub enum Block {
    /// The H1 title; the last one wins (as in the hand scanner), and a
    /// second title replaces the first instead of emitting anything.
    Title(String),
    /// An ATX heading: level 2 (`##`) or level 3 (`###`), with the
    /// markup prefix stripped and any section number still attached.
    Heading { level: u8, text: String },
    /// `## Appendix`: the fixed claim-to-decision appendix.
    Appendix,
    /// `## Abstract`: opens the abstract environment.
    Abstract,
    /// A fence whose opening line mentions `mermaid` (info is the raw
    /// line, backticks and attrs included): a registered diagram
    /// (inline TikZ, or a picture mode that only names a file).
    Diagram { info: String, body: String },
    /// Any other fence, same raw info line. Emits nothing, but still
    /// flushes a pending paragraph — the old scanner's behaviour, kept
    /// on purpose.
    Code { info: String, body: String },
    /// A `%% table` attribute directive, stashed for the next table.
    TableAttrs(String),
    /// A table: raw trimmed source rows, delimiter row included.
    Table { rows: Vec<String> },
    /// A paragraph: raw trimmed source lines, one per manuscript line.
    /// Lines within a block are consecutive by construction.
    Paragraph { lines: Vec<String> },
    /// A whole-paragraph `$$...$$` span, `$$` delimiters stripped.
    DisplayMath(String),
    /// A host-verified `![alt](target)` image, rendered as a real float.
    /// `path`/`page` come from the host verdict, not from the source.
    Figure {
        alt: String,
        path: String,
        page: i64,
        target: String,
    },
}

/// Map one Markdown block to its document block.
fn block_of(kind: MdKind) -> Block {
    match kind {
        MdKind::Title(t) => Block::Title(t),
        MdKind::H2(t) => Block::Heading { level: 2, text: t },
        MdKind::H3(t) => Block::Heading { level: 3, text: t },
        MdKind::Appendix => Block::Appendix,
        MdKind::Abstract => Block::Abstract,
        MdKind::Fence { info, body } if info.contains("mermaid") => Block::Diagram { info, body },
        MdKind::Fence { info, body } => Block::Code { info, body },
        MdKind::Table(rows) => Block::Table { rows },
        MdKind::Directive(attrs) => Block::TableAttrs(attrs),
        MdKind::Para(lines) => Block::Paragraph { lines },
        MdKind::DisplayMath(t) => Block::DisplayMath(t),
        // `md::blocks()` never yields these (the split below is their
        // only producer, and it sets the inner line equal to the block
        // line); the arm exists so the mapping is total.
        MdKind::LocalFigure { alt, path, page, target, line: _ } => {
            Block::Figure { alt, path, page, target }
        }
    }
}

/// Lower a manuscript to document blocks.
///
/// `spec` is read for `local_figures` only: a host-verified image is
/// split out of its paragraph into its own node, and a rejected target
/// is noted once, both before any emission work and in source order.
/// Nothing else about the spec is consulted — the emitter still pairs
/// fences with registry entries, tables with captions and so on.
pub fn lower(md_text: &str, spec: &BuildSpec) -> Result<Vec<Node>, Error> {
    let blocks = crate::md::blocks(md_text)?;
    // Compat (0.13.4): split host-verified `![alt](target)` images out
    // of paragraph lines into `Figure` nodes (real floats); unverified
    // targets keep the alt-text path in `inline()`, with the host's
    // verdict noted once per target.
    if spec.local_figures.is_empty() {
        return Ok(blocks
            .into_iter()
            .map(|b| Node { line: b.line, block: block_of(b.kind) })
            .collect());
    }
    let figs: HashMap<&str, &LocalFigure> =
        spec.local_figures.iter().map(|f| (f.target.as_str(), f)).collect();
    let mut noted: HashSet<String> = HashSet::new();
    let mut nodes: Vec<Node> = Vec::with_capacity(blocks.len());
    for b in blocks {
        let line = b.line;
        let ls = match b.kind {
            MdKind::Para(ls) => ls,
            kind => {
                nodes.push(Node { line, block: block_of(kind) });
                continue;
            }
        };
        let mut run: Vec<String> = Vec::new();
        let mut segs: Vec<Node> = Vec::new();
        for l in &ls {
            let mut pos = 0usize;
            let mut split = false;
            for cap in crate::esc::image_re().captures_iter(l) {
                let m = cap.get(0).unwrap();
                let (alt, tgt) = (cap[1].to_string(), cap[2].to_string());
                match figs.get(tgt.as_str()) {
                    Some(f) if f.embed => {
                        if pos < m.start() {
                            run.push(l[pos..m.start()].to_string());
                        }
                        if !run.is_empty() {
                            segs.push(Node {
                                line,
                                block: Block::Paragraph { lines: std::mem::take(&mut run) },
                            });
                        }
                        segs.push(Node {
                            line,
                            block: Block::Figure {
                                alt,
                                path: f.path.clone(),
                                page: f.page,
                                target: tgt,
                            },
                        });
                        pos = m.end();
                        split = true;
                    }
                    Some(f) => {
                        if noted.insert(tgt.clone()) {
                            crate::notes::push(f.note.clone());
                        }
                    }
                    None => {}
                }
            }
            if split {
                if pos < l.len() {
                    run.push(l[pos..].to_string());
                }
            } else {
                run.push(l.clone());
            }
        }
        if !run.is_empty() {
            segs.push(Node { line, block: Block::Paragraph { lines: std::mem::take(&mut run) } });
        }
        nodes.extend(segs);
    }
    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manuscript every lowering test shares: one block of each
    /// kind the emitter distinguishes, in the order a paper uses them.
    const MANUSCRIPT: &str = "\
# Of Tests and Blocks

## Abstract
We test lowerings.

## Method
Para line one
para line two.

### Detail
```mermaid
graph TD
A --> B
```

```
plain fence
```

%% table {pos=bottom}

| A |
|---|

$$x^2$$

## Appendix
";

    #[test]
    fn every_block_kind_lowers_in_order_with_its_line() {
        crate::notes::clear();
        let nodes = lower(MANUSCRIPT, &BuildSpec::default()).unwrap();
        let want = vec![
            Node { line: 1, block: Block::Title("Of Tests and Blocks".to_string()) },
            Node { line: 3, block: Block::Abstract },
            Node {
                line: 4,
                block: Block::Paragraph { lines: vec!["We test lowerings.".to_string()] },
            },
            Node { line: 6, block: Block::Heading { level: 2, text: "Method".to_string() } },
            Node {
                line: 7,
                block: Block::Paragraph {
                    lines: vec!["Para line one".to_string(), "para line two.".to_string()],
                },
            },
            Node { line: 10, block: Block::Heading { level: 3, text: "Detail".to_string() } },
            Node {
                line: 11,
                block: Block::Diagram {
                    info: "```mermaid".to_string(),
                    body: "graph TD\nA --> B".to_string(),
                },
            },
            Node {
                line: 16,
                block: Block::Code { info: "```".to_string(), body: "plain fence".to_string() },
            },
            Node { line: 20, block: Block::TableAttrs("pos=bottom".to_string()) },
            Node {
                line: 22,
                block: Block::Table {
                    rows: vec!["| A |".to_string(), "|---|".to_string()],
                },
            },
            Node { line: 25, block: Block::DisplayMath("x^2".to_string()) },
            Node { line: 27, block: Block::Appendix },
        ];
        assert_eq!(nodes, want);
    }

    /// A paragraph is only split when the host verified the target.
    #[test]
    fn unlisted_image_stays_paragraph_text() {
        crate::notes::clear();
        let md = "# T\n\nbefore ![a](fig.png) after\n";
        let nodes = lower(md, &BuildSpec::default()).unwrap();
        assert_eq!(
            nodes[1],
            Node {
                line: 3,
                block: Block::Paragraph {
                    lines: vec!["before ![a](fig.png) after".to_string()],
                },
            }
        );
    }

    /// One image between two runs of text: paragraph, figure, paragraph,
    /// all carrying the image's line.
    #[test]
    fn host_verified_image_splits_its_paragraph() {
        crate::notes::clear();
        let mut spec = BuildSpec::default();
        spec.local_figures = vec![LocalFigure {
            target: "fig.png".to_string(),
            path: "/abs/fig.png".to_string(),
            page: 2,
            embed: true,
            note: String::new(),
        }];
        let md = "# T\n\nbefore ![a](fig.png) after\n";
        let nodes = lower(md, &spec).unwrap();
        assert_eq!(
            nodes[1],
            Node {
                line: 3,
                block: Block::Paragraph { lines: vec!["before ".to_string()] },
            }
        );
        assert_eq!(
            nodes[2],
            Node {
                line: 3,
                block: Block::Figure {
                    alt: "a".to_string(),
                    path: "/abs/fig.png".to_string(),
                    page: 2,
                    target: "fig.png".to_string(),
                },
            }
        );
        assert_eq!(
            nodes[3],
            Node {
                line: 3,
                block: Block::Paragraph { lines: vec![" after".to_string()] },
            }
        );
    }

    /// A rejected target embeds nothing, keeps the alt-text path, and
    /// reports the host's reason exactly once even when repeated.
    #[test]
    fn rejected_image_keeps_alt_text_and_notes_once() {
        crate::notes::clear();
        let mut spec = BuildSpec::default();
        spec.local_figures = vec![LocalFigure {
            target: "bad.png".to_string(),
            path: String::new(),
            page: 0,
            embed: false,
            note: "bad.png: not a PDF".to_string(),
        }];
        let md = "# T\n\n![a](bad.png) and ![b](bad.png)\n";
        let nodes = lower(md, &spec).unwrap();
        assert_eq!(
            nodes[1],
            Node {
                line: 3,
                block: Block::Paragraph {
                    lines: vec!["![a](bad.png) and ![b](bad.png)".to_string()],
                },
            }
        );
        let mut notes = Vec::new();
        crate::notes::drain_into(&mut notes);
        assert_eq!(notes, vec!["bad.png: not a PDF".to_string()]);
    }
}
