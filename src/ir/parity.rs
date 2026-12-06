//! Differential test for the inline stage (B1b).
//!
//! `parse` + `spans_to_latex` must equal `esc::inline` — the reference
//! implementation this stage replaced — on every input, and must fail
//! with the same message, line and caret column when it fails. Nothing
//! here compares against a *golden*: the oracle is the code that shipped
//! before the split, so a green run means the refactor moved no byte.
//!
//! The corpus is the real thing plus the nasty cases: every paragraph,
//! heading, title and caption ikat's own manuscripts and fixtures carry,
//! read from disk at test time (`CARGO_MANIFEST_DIR`), a hand-written list
//! of strings that exercise each pass, and a deterministic fuzz over the
//! pipeline's alphabet (the passes interact, and no list enumerates the
//! shapes). Files that are not in this checkout are skipped silently — the
//! test is not a fixture check, the Python suite is.
//!
//! One difference is expected, and asserted rather than skipped: the
//! reference's placeholder restore can corrupt its own output, and a span
//! list cannot reproduce that (see `check` and
//! `the_reference_placeholder_collision_is_not_reproduced`).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::inline::parse;
use super::latex::spans_to_latex;

/// Keys a citation group may name: enough for one group to resolve and
/// another to dangle, so both paths run over the whole corpus.
fn keys() -> HashSet<String> {
    ["k1".to_string(), "k2".to_string(), "alpha".to_string()].into()
}

/// Both implementations, on one input: output, notes, or the error.
fn check(text: &str, keys: Option<&HashSet<String>>, line: usize) {
    crate::notes::clear();
    let want = crate::esc::inline(text, keys, line);
    let mut want_notes = Vec::new();
    crate::notes::drain_into(&mut want_notes);

    crate::notes::clear();
    let got = parse(text, keys, line).map(|spans| spans_to_latex(&spans));
    let mut got_notes = Vec::new();
    crate::notes::drain_into(&mut got_notes);

    match (&want, &got) {
        (Ok(w), Ok(g)) => {
            if w.contains('\u{0}') {
                // Known defect of the reference, not of the IR: it stashes
                // rendered LaTeX behind `\x00N\x00`, so a text digit
                // sitting between two stashes forms a false marker
                // (`$a$1$b$`), the restore substitutes the wrong fragment
                // and NUL bytes survive into the output. A span list has
                // no placeholders to collide, so the IR cannot and must
                // not reproduce it — and no golden or fixture reaches it
                // (none carries a NUL). Asserted in
                // `the_reference_placeholder_collision_is_not_reproduced`.
                assert!(!g.contains('\u{0}'), "IR leaked a NUL for {text:?}");
                return;
            }
            assert_eq!(g, w, "latex differs for {text:?}");
            assert_eq!(got_notes, want_notes, "notes differ for {text:?}");
        }
        (Err(w), Err(g)) => assert_eq!(
            (g.msg.clone(), g.line, g.col),
            (w.msg.clone(), w.line, w.col),
            "error differs for {text:?}"
        ),
        _ => panic!("the two paths disagree on failing for {text:?}: oracle={want:?} ir={got:?}"),
    }
}

/// The one place the two paths are allowed to differ, spelled out: the
/// reference's placeholder restore can corrupt its own output, and the
/// span IR renders the right thing instead.
#[test]
fn the_reference_placeholder_collision_is_not_reproduced() {
    // Two math stashes with a textual `1` between them: the pattern for
    // stash 1 (`\x001\x00`) matches across the boundary too.
    let text = "$a$1$b$";
    crate::notes::clear();
    let want = crate::esc::inline(text, None, 1).unwrap();
    assert!(want.contains('\u{0}'), "reference no longer collides: {want:?}");
    let got = spans_to_latex(&parse(text, None, 1).unwrap());
    assert_eq!(got, "$a$1$b$");
}

/// One input, with and without a key set, at a non-zero line.
fn check_both(text: &str) {
    let ks = keys();
    check(text, None, 7);
    check(text, Some(&ks), 7);
}

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn read(rel: &str) -> Option<String> {
    fs::read_to_string(repo(rel)).ok()
}

/// Every paragraph line, paragraph run, heading and title in a
/// manuscript, as the emitter would hand them to the inline stage: a
/// paragraph's lines are joined with a space, its heading is one run.
fn manuscript_texts(rel: &str) -> Vec<String> {
    let Some(md) = read(rel) else {
        return Vec::new();
    };
    let Ok(blocks) = crate::md::blocks(&md) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for b in blocks {
        match b.kind {
            crate::md::MdKind::Title(t) | crate::md::MdKind::H2(t) | crate::md::MdKind::H3(t) => {
                out.push(t)
            }
            crate::md::MdKind::Para(lines) => {
                out.extend(lines.iter().cloned());
                out.push(lines.join(" "));
            }
            _ => {}
        }
    }
    out
}

/// Caption (and document title) strings a fixture keeps in JSON: they
/// are manuscript text as far as the inline stage is concerned, and they
/// live outside the `.md`.
fn json_captions(rel: &str, out: &mut Vec<String>) {
    let Some(src) = read(rel) else {
        return;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&src) else {
        return;
    };
    fn walk(v: &serde_json::Value, key: Option<&str>, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, v) in m {
                    walk(v, Some(k), out);
                }
            }
            serde_json::Value::Array(items) => {
                for v in items {
                    walk(v, key, out);
                }
            }
            serde_json::Value::String(s) if matches!(key, Some("caption") | Some("title")) => {
                out.push(s.clone())
            }
            _ => {}
        }
    }
    walk(&v, None, out);
}

/// Every line of a fixture file, plus the file as one run (a `\n` is
/// what stops an emphasis pair, so the whole-document shape is worth
/// its own case).
fn fixture_lines(rel: &str) -> Vec<String> {
    let Some(src) = read(rel) else {
        return Vec::new();
    };
    let mut out: Vec<String> = src.lines().map(|l| l.to_string()).collect();
    if src.len() < 64 * 1024 {
        out.push(src.clone());
    }
    out
}

/// Strings that exercise each pass: the order they run in, what they may
/// look through, and every gate.
const TRICKY: &[&str] = &[
    // Emphasis: nesting, adjacency, crossing, unmatched.
    "**a *b* c**",
    "*a **b** c*",
    "***x***",
    "**a****b**",
    "*a **b* c**",
    "**a *b** c*",
    "****",
    "*open",
    "**open",
    "2 * 3",
    "a * b * c",
    "**bold with $x^2$ math**",
    "*rate $r$ rises*",
    "**$P(z)$ depends on $n(z)$**",
    "**a\nb**",
    "*x\ny*",
    // Code spans, and what they hide or do not hide.
    "`a*b`",
    "*`a*b`*",
    "`as_of_valid(v)` and 1.1--1.3$x$",
    "`$x$`",
    "`[a]`",
    "`a[`k1`]b`",
    "`a\\_b`",
    "`<sub>2</sub>`",
    "a `b` `c` d",
    "``",
    // Math: unbalanced, protected, gated, and the reference's own
    // placeholder collision (the one input class `check` documents).
    "cost $5 and $6",
    "$x",
    "$a$1$b$",
    "val $σ + π$",
    "val $n\u{302}$",
    "$\\frac{a}{b}$ and $ẑ$",
    "10⁻⁵ and $10^{-5}$",
    "$a$b$c$",
    // Citations: author prefixes, `;` groups, dangling keys, non-cites.
    "[`k1`]",
    "[Smith: `k1`; `k2`; no open copy]",
    "[`k1`; prose with *emph*]",
    "[`nope`]",
    "see [`nope`] here",
    "[not a cite]",
    "[]",
    "[a][b]",
    "[[a]]",
    "[a [b] c]",
    "a [ b",
    "a ] b",
    "[`k1`] and [`nope`]",
    // Footnotes (post-pass today: the marker must survive unchanged).
    "[^fn]",
    "text[^a_b] more",
    "![alt](fig.png)[^x]",
    // HTML compat tags.
    "H<sub>2</sub>O",
    "5<sup>3</sup> and <sup>x</sup>",
    "<sub>a b</sub>",
    "<SUB>2</SUB>",
    // Mapped Unicode, in text and at a paragraph start.
    "†note",
    "† a dagger note",
    "§3.2 — 1–2 … ≈ × ≤ ≥ → µ ✓ ○ ◐",
    "x₁ and 5³ and ₂",
    "x₁₂₃ and ₂₂",
    "††",
    "R(λ) spectra",
    "ẑ and n\u{302} and \u{1e91}",
    "“quoted” − ∎ □ ✗ ★ ● △ ∞ ∑ ∫",
    // Escapes.
    "\\ & % # _ { } ~ ^",
    "\\textbackslash{} and 50\\%",
    // Images with and without alt text.
    "![alt](a.png)",
    "![](eq.png)",
    "before ![a](x.png) after",
    "![a b](x.png \"title\")",
    "![*emph* alt](x.png)",
    // Empty and whitespace-only runs.
    "",
    " ",
    // Non-ASCII the gate must reject (message and caret too).
    "漢字",
    "😀",
    "a \u{e000} b",
];

#[test]
fn tricky_strings_match_the_reference() {
    for t in TRICKY {
        check_both(t);
    }
}

/// Deterministic fuzz over the pipeline's alphabet: the passes interact
/// (a stashed citation inside a backticked run, an emphasis pair that
/// crosses one), and the hand-written list cannot enumerate the shapes.
/// A plain xorshift keeps the test reproducible without a dependency.
#[test]
fn generated_strings_match_the_reference() {
    const PIECES: &[&str] = &[
        "*", "**", "`", "[", "]", "$", ":", ";", "^", "\\", "&", "_", "{", "}", "~",
        "<sub>", "</sub>", "<sup>", "</sup>", "a", "1", "k1", " ", " ", "\n", "—", "₂",
        "ₙ", "³", "µ", "✓", "†", "ẑ",
    ];
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..8000 {
        let len = (next() % 18) as usize;
        let mut text = String::new();
        for _ in 0..len {
            text.push_str(PIECES[(next() % PIECES.len() as u64) as usize]);
        }
        check_both(&text);
    }
}

#[test]
fn repository_manuscripts_match_the_reference() {
    let mut corpus: Vec<String> = Vec::new();
    // The papers and fixtures ikat ships. `examples/demo*` manuscripts do
    // not exist in this checkout (only `demo.py`), so the glob below is
    // what carries the examples.
    for rel in [
        "examples/ikat-paper/ikat-paper.md",
        "tests/fixtures/layout/review/review.md",
        "examples/mini.md",
        "examples/regen/ACCEPTED.md",
        "examples/ikat-paper/README.md",
        "examples/standalone/fig-branch-tree.md",
        "examples/standalone/fig-ledger-flow.md",
        "examples/standalone/fig-read-questions.md",
        "examples/standalone/fig-stratum.md",
    ] {
        corpus.extend(manuscript_texts(rel));
    }
    for rel in [
        "examples/ikat-paper/fig-loc.json",
        "examples/ikat-paper/fig-tests.json",
        "tests/fixtures/layout/review/spec.json",
    ] {
        json_captions(rel, &mut corpus);
    }
    for rel in [
        "tests/fixtures/port/cli_help.txt",
        "tests/fixtures/port/document_spec.txt",
        "tests/fixtures/port/document_with_file.txt",
        "tests/fixtures/port/layout_showcase.txt",
        "tests/fixtures/port/pipeline_attrs.txt",
        "tests/fixtures/port/pipeline_extract_fences.txt",
        "tests/fixtures/port/pipeline_figure_env.txt",
        "tests/fixtures/port/pipeline_span_pos.txt",
        "tests/fixtures/port/registry_llm_tool_definitions.txt",
        "tests/fixtures/port/standalone.txt",
        "tests/fixtures/port/texenv_needs.txt",
    ] {
        corpus.extend(fixture_lines(rel));
    }
    // A checkout without the examples still runs the tricky list; only
    // the on-disk half is skipped.
    assert!(
        !corpus.is_empty(),
        "no corpus file found under {} — the differential test read nothing",
        env!("CARGO_MANIFEST_DIR")
    );
    for text in &corpus {
        check_both(text);
    }
}
