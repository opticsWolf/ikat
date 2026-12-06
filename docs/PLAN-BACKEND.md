# PLAN-BACKEND — PDF without TeX, and a document IR

Base: v0.22.0 (`main`). Status: **proposal**, nothing implemented.

## 1 Where this comes from

An external design note proposed splitting ikat into a library core
and a CLI, putting an intermediate representation (IR) between
Markdown and output, and making an embedded Typst compiler the
primary PDF backend, with `.tex` kept as a source export and `rtex`
(pure-Rust LaTeX subset → PDF) as an optional previewer. The goal
behind it: a host Rust application on Windows gets Markdown → PDF
bytes in memory from a plain `cargo build`, with no TeX install and
no C/C++ toolchain.

This plan checks that note against ikat 0.22.0 and against a
measured run of rtex, and proposes what to do instead.

## 2 What ikat already has

Several of the note's premises are out of date:

| The note proposes | ikat 0.22.0 |
|---|---|
| Split `lib.rs` from `main.rs` | Done. `main.rs` is 12 lines; the CLI is `cli.rs` behind the `cli` feature; the crate is an rlib + cdylib. |
| In-memory build API | `doc::build_document(md, toml, &BuildSpec) -> Result<BuildResult, Error>` takes strings, returns the `.tex`. |
| A PDF with no TeX install | Three engines: `pdflatex` (default), `tectonic`, `texres` (`compile::compile_pdf`). `texres` and `tectonic` need no TeX Live. |
| In-memory PDF bytes | `tectonic::compile_tectonic(&str) -> Result<Vec<u8>, String>` behind the `tectonic` feature. |
| An IR | **Missing.** `md::blocks()` yields `MdBlock { line, kind: MdKind }` (Title, H2, H3, Appendix, Abstract, Fence, Table, Directive, Para, DisplayMath, LocalFigure) and `convert()` emits LaTeX strings directly. Inline content is not modelled. |

The real gaps are therefore narrower than the note assumes:

1. **No IR.** Every output path goes through LaTeX strings.
2. **No pure-Rust in-process PDF on Windows.** The embedded
   `tectonic` feature links XeTeX, HarfBuzz, FreeType, Graphite2 and
   ICU; CI builds it on Linux only. On Windows it needs vcpkg. The
   `tectonic` and `texres` engines are external binaries.

## 3 What ikat's value depends on

ikat's output is LaTeX-specific by design, and its tests pin it:

- Diagrams are mermaid → TikZ (`mermaid.rs`), plots are pgfplots.
- The layout engine (`autolayout.rs`, `table.rs`) measures floats,
  tables and diagram scale against TeX geometry and fonts
  (`Config::geometry()`, the probed column widths, the math-atom
  table measure).
- Templates are LaTeX classes and heads (`article`, IEEEtran, …).
- Golden tests are byte-identical `.tex` (the showcase paper, the
  port fixtures, the review fixture) plus compile checks on TeX Live
  and tectonic in CI.

Any non-TeX backend renders with different fonts, line breaking and
math, so none of the layout decisions carry over: a second backend
is a second product, not a switch.

## 4 rtex: measured, rejected

rtex 0.1.11 (pdfrs 0.1.12) was built and run on the showcase paper
(2026-12-05, outside the repo):

- Builds cleanly on Windows/MSVC in ~52 s; no native dependencies.
- The unmodified `ikat-paper.tex` fails (exit 1): rtex cannot embed
  PDF images, and every ikat plot is a PDF. Commenting the
  `\includegraphics` lines out does not help (its image scan ignores
  `%`); only deleting them produces a PDF.
- That PDF is not the paper: one column instead of two; all four
  TikZ diagrams dropped **with exit 0**; `[h]`/`[p]`/`[H]`, `\{attrs\}`,
  `\%\%` and ikat's `\ikatkeep` expansion printed as text; unnumbered
  headings; `\cite` printed as raw keys and no bibliography; `\ref`
  as `??`; inline sub/superscripts and Greek letters as garbage;
  booktabs tables as a shaded grid; words fused, no hyphenation;
  base-14 fonts only.

The silent drop of diagrams is disqualifying on its own: it breaks
ikat's rule that a build fails loudly rather than producing a
document that almost renders. **rtex is out**, including as a
preview.

## 5 Proposal

Keep LaTeX as the primary and reference backend. Add a real IR
first, because it pays off with or without a second backend; then
try Typst as an opt-in backend for simple documents, and decide on
measurements, not on the design note.

### B0 — host API over what exists (small)

A convenience entry point for host applications:

```rust
pub fn markdown_to_pdf(md: &str, toml: &str, spec: &BuildSpec,
                       engine: Engine) -> Result<Vec<u8>, Error>
```

`build_document` plus the chosen engine: in-process `tectonic` where
the feature is built, otherwise a temp-dir compile with `texres` /
`pdflatex`. Figures stay host-verified (`local_figures`); an
in-memory asset map is added only if a host needs it.

Gate: the existing test suites; one new test per engine available in CI.

### B1 — IR extraction (the core of the work)

- New `ir` module: block nodes lifted from `MdKind`, plus inline
  spans (text, emphasis, code, inline math, citation, reference,
  link) that today live inside `Para(Vec<String>)` and are rewritten
  by string passes.
- The LaTeX emitter consumes the IR; layout decisions
  (`autolayout`, `table`) attach to IR nodes instead of strings.
- No output change: the showcase golden, the 11 port fixtures, the
  review fixture and `examples/regen` stay **byte-identical**. That
  is the acceptance criterion; any diff is a bug.

Benefit without Typst: inline content becomes testable as data,
the string passes in `doc.rs` shrink, and later outputs (HTML
preview, Typst) have something to consume.

### B2 — Typst spike behind a `typst` feature (time-boxed)

- `typst` + `typst-pdf` in-process, fonts bundled with
  `include_bytes!` (one serif + one mono family), one simple
  single-column template.
- Supported: headings, paragraphs, lists, inline/display math,
  plain tables, code blocks, raster/SVG images, citations via
  `hayagriva` from the same `.bib`.
- **Not supported, and a named error, never a silent drop:**
  mermaid diagrams, pgfplots, `span`/`pos` float policy, template
  classes, auto-layout. Math is LaTeX syntax in ikat's Markdown, so
  it needs a LaTeX → Typst math converter; evaluate an existing crate
  (e.g. `mitex`) before writing one.
- Never on by default; the default features stay as they are.

Measure and record in this file:

| Question | How |
|---|---|
| Windows build | clean `cargo build --features typst` on MSVC, time and success |
| Size | release binary and wheel size with and without the feature |
| Speed | in-memory compile time on a fixture |
| Quality | a simple-document fixture (no diagrams, no plots) set in both backends, rendered with `ikat render`, compared page by page |
| Coverage | which fixtures fail with the named error, and why |

### Go / no-go after B2

- **Go** (promote to a supported, documented backend for simple
  documents) only if: the Windows build is clean, math and
  citations are correct on the fixture, and the binary/wheel growth
  is acceptable.
- **No-go**: keep B0 + B1, drop the feature, record the numbers here.

Diagrams and plots in Typst (via Typst packages such as `cetz` /
`fletcher`) would be a separate plan, only after a go.

## 6 Non-goals

- Replacing LaTeX output or the TeX-calibrated layout engine.
- Layout parity between backends; the Typst path is a different
  product tier, not a faster LaTeX.
- rtex, at any role (section 4).
- Arbitrary user `.tex` or publisher `.cls` through Typst; those
  remain the TeX engines' job.

## 7 Risks

- **Two backends to maintain.** Mitigated by the IR (B1) and by a
  deliberately small Typst subset with loud errors outside it.
- **IR refactor regressions.** Mitigated by the byte-identical gate;
  B1 lands in slices (block nodes first, inline spans second), each
  with all goldens green.
- **Binary and wheel size** from Typst and bundled fonts. Measured in
  B2; the feature stays out of the default wheel if it is large.
- **Math conversion fidelity** (LaTeX → Typst). Measured on the
  fixture; unsupported commands are a named error.

## 8 Order and effort

| Stage | Depends on | Size |
|---|---|---|
| B0 host API | — | small |
| B1a IR block nodes | — | medium |
| B1b IR inline spans | B1a | medium–large |
| B2 Typst spike + measurements | B1b | medium, time-boxed |
| Decision | B2 | — |

B0 and B1a are independent and can run in parallel.
