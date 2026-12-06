# PLAN-BACKEND — PDF without TeX, and a document IR

Base: v0.22.0 (`main`). Status: shipped in 0.23.0 — B0, B1a and B1b are
implemented; B2 is a measured spike behind the `typst` feature (§9). The go/no-go decision on it is
still open — the evidence is in §9, the decision is not made here.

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

## 9. B2 results — the Typst spike, measured

Measured **2026-12-06** on Windows 11 (10.0.26300.9974), `rustc 1.100.0
(0ef1bc386 2026-11-09)` / `cargo 1.100.0`, MSVC host, on this repository at the
B2 commits. Exact dependency versions: `typst` 0.15.1, `typst-pdf` 0.15.1,
`typst-layout` 0.15.1 (named explicitly because `typst::compile` is generic
over its output type), `typst-assets` 0.15.1 with feature `fonts`, and `mitex`
0.2.4 for LaTeX → Typst math. No font file is vendored: the fonts arrive from
`typst-assets`. The TeX reference is TeX Live 2026 (`pdfTeX 3.141592653-2.6-1.40.29`).

Reproduce with `cargo build --release --features cli,typst` and
`cargo test --features typst --lib typst` (the CI step); the measurement tests
print their tables under `--nocapture` and write artifacts only into the
directory `IKAT_SPIKE_OUT` names.

### 9.1 Windows build

| | clean `cargo build --release` | result |
|---|---|---|
| `--features cli` | **36 s** | success, `target/release/ikat.exe` |
| `--features cli,typst` | **174 s** | success, same artifact |

Clean means `cargo clean` before each, so both numbers include the whole
dependency graph. The feature costs **+138 s (+3.8×)** and needs **no
toolchain work of any kind**: no C/C++ build, no vcpkg, no pkg-config, no
system font — which is exactly what the embedded `tectonic` feature cannot
say (§2). Nothing was hacked around; the MSVC build of the feature works.

### 9.2 Size

| artifact | without `typst` | with `typst` | delta |
|---|---|---|---|
| `target/release/ikat.exe` | 5,199,360 B (4.96 MiB) | 5,389,312 B (5.14 MiB) | +190 KB (+3.7 %) |
| wheel (`maturin build --release`) | 2,736,191 B (2.61 MiB) | 2,897,538 B (2.76 MiB) | +161 KB (+5.9 %) |
| a host binary that calls `markdown_to_pdf` | 3,614,720 B (3.45 MiB) | 51,209,216 B (48.84 MiB) | **+45.4 MiB (13.2×)** |

The first two rows are smaller than the feature is, and the reason matters:
**the shipped binary and wheel contain no Typst code at all.** Nothing
reachable from `cli::run` or from the PyO3 surface calls `markdown_to_pdf`, so
the linker dead-strips the whole backend — `grep -a` finds zero occurrences of
`Libertinus`, `NewCMMath`, `krilla` or `typst` in either artifact. The +3.7 %
and +5.9 % are codegen layout, not the feature.

The honest number is the third row, measured with a six-line host binary in the
same `--release` profile that calls `markdown_to_pdf(..., engine: "typst")`:
**+45.4 MiB, or 13× the size of the tiny host that links it**, and 33 s → 181 s
of its build. That binary produced a 10,049-byte PDF in memory, with no TeX, no
filesystem and no subprocess — the B2 thesis working. So the size question is
not "does the wheel grow" (it does not) but "what does a host pay to compile
PDF in-process", and the answer is 45 MiB.

### 9.3 Speed

`tests/fixtures/backend/simple/` through `markdown_to_pdf`, `--release`,
median of five, after one warm-up compile (the bundled fonts are parsed once
per process — a one-off cost, not part of the per-document number):

| backend | median of 5 | three runs |
|---|---|---|
| `typst` (in-process, in-memory) | **2.5 ms** | 2.33 / 2.50 / 3.12 ms |
| `pdflatex` (temp dir, bibtex, subprocess) | **1.45 s** | 1.42 / 1.46 / 1.47 s |

Roughly **580× faster**, and the gap is structural: pdflatex is a process per
build plus bibtex, the Typst compile is a function call. In a debug build the
same comparison is 36–43 ms against 2.4–2.8 s, i.e. the same order of
magnitude of difference.

### 9.4 Quality — the same manuscript, both backends

`tests/fixtures/backend/simple/simple.md` built by both engines and rendered
page by page with `ikat render` (cargo feature `render`, pdfium 8125). The PNGs
are **not** in the repository; they were written outside it and their paths are
listed in the B2 dispatch report. Typst sets the note in **2 pages**, LaTeX in
**3**.

| | Typst | LaTeX (`article`, pdflatex + bibtex) |
|---|---|---|
| Title / author | centred 17 pt bold title, author line | centred title, author, and a date line |
| Abstract | unnumbered `Abstract` heading, body in the flow | `abstract` environment, narrower measure |
| Headings | `1 Introduction`, `2 Protocol`, `2.1 Input models`, `3 Results` | identical numbering |
| Math (display) | `\sum` with limits above/below, `\frac`, the `\int` with limits — all correct | identical, correct |
| Math (inline) | `x^2`, `$s$` in a table cell — correct | identical |
| Citations | `[1]`, `[2]`, numbered, author-year resolved from the same `.bib` | `[1]`, `[2]` |
| Bibliography | `Bibliography`, 2 entries, IEEE-style, comma before the title quote | `References`, 2 entries, bibtex `plain`, period before the title |
| Table | booktabs rules, header, caption **above**, numeric columns right-aligned per the delimiter row; set in place in the appendix | same rules/alignment; floats to the top of page 2 |
| Footnote | `¹` marker, note at the bottom of page 1, correct text | same |
| Fonts | Libertinus Serif 10 pt + New CM Math, 6.5 in measure | Computer Modern 10 pt, visibly narrower measure |
| Lists | the five numbered steps run into one paragraph | the same |
| Page numbers | centred at the foot (added in review) | centred at the foot |

Two rows deserve a note. The list collapse is **inherited**, not new: `md::blocks()`
lowers lists to paragraph text (the 0.13.3 compat rule), so both backends print
them run-in; a list node in the IR would fix both. (The spike as first measured
set that paragraph as a one-item Typst list, because it opens with `1.`; the
review escapes a leading number-and-dot, so it is now run-in text as in LaTeX.) And the page-count difference
is geometry, not density: the Typst template's 6.5 in measure against ikat's
derived LaTeX measure.

### 9.5 Coverage — what the subset actually admits

`lower` + `ir_to_typst` + `typst_to_pdf` over the 11 port fixtures, the review
fixture and the showcase paper (`cargo test --features typst --lib
typst_backend::tests::coverage_over -- --nocapture`):

| manuscript | outcome |
|---|---|
| `tests/fixtures/port/cli_help.txt` | ok (45,596 B PDF) |
| `tests/fixtures/port/document_spec.txt` | ok (15,601 B) |
| `tests/fixtures/port/document_with_file.txt` | file not found (searched at `refs-paper.bib`) |
| `tests/fixtures/port/layout_showcase.txt` | mermaid diagrams are not supported — line 205 |
| `tests/fixtures/port/pipeline_attrs.txt` | ok (27,782 B) |
| `tests/fixtures/port/pipeline_extract_fences.txt` | ok (21,274 B) |
| `tests/fixtures/port/pipeline_figure_env.txt` | ok (26,161 B) |
| `tests/fixtures/port/pipeline_span_pos.txt` | ok (26,173 B) |
| `tests/fixtures/port/registry_llm_tool_definitions.txt` | `$$` outside a whole-paragraph span |
| `tests/fixtures/port/standalone.txt` | ok (23,633 B) |
| `tests/fixtures/port/texenv_needs.txt` | ok (11,315 B) |
| `tests/fixtures/layout/review/review.md` | mermaid diagrams are not supported — line 11 |
| `examples/ikat-paper/ikat-paper.md` | mermaid diagrams are not supported — line 58 |

The port "fixtures" are oracle dumps rather than manuscripts, so their
pass/fail split says little beyond "the backend does not crash on arbitrary
text". The two real manuscripts — the review benchmark and the showcase paper —
both stop at their **first mermaid fence**, at the right line, with a message
that says what to do. That is the designed behaviour (§5, B2: "never a silent
drop"), and it also means the Tier-1 claim is exact: the Typst backend covers
documents with no diagrams and no plots, and says so immediately otherwise.

### 9.6 Applying the go / no-go criteria

| criterion (§5) | measured |
|---|---|
| The Windows build is clean | **Yes.** 174 s, MSVC, no native toolchain, no hack. |
| Math and citations are correct on the fixture | **Yes.** Two display equations and one inline formula match the LaTeX setting; both citations resolve from the same `.bib`; the footnote, the table and the appendix heading are all present and correct. |
| Binary / wheel growth is acceptable | **Depends what is asked.** The shipped `ikat.exe` and wheel grow by 3.7 % and 5.9 % because the backend is not linked into them at all; a host that actually calls `markdown_to_pdf` grows by **+45.4 MiB (13.2×)**. |
| Coverage | Documents without diagrams and plots build; every diagram is a named error. No template classes, no auto-layout, no `span`/`pos`. |

**Recommendation (the decision is the coordinator's).** The spike answers its
own question better than the plan expected on two counts and worse on one. It
is fast — 2.5 ms against 1.45 s, three orders of magnitude, and the PDF needs no
TeX install, no process, no filesystem and no network, which is the original
goal of the note in §1. On quality the fixture is at parity where parity is
testable (math, citations, bibliography, table, footnote, headings), and the
remaining gaps are designed ones (no diagrams, no plots, no template classes, no
auto-layout) that fail loudly at the manuscript line rather than rendering
almost. The cost is the 45 MiB a host links, and that is the whole question:
**no-go as a general-purpose backend for ikat's own artifacts** — nothing in the
shipped CLI or wheel would grow, so there is no benefit there to buy, and the
tier it covers is exactly the tier ikat's papers are *not* in (both real
manuscripts stop at a mermaid fence on their first page or two) — but **go, if
the coordinator wants it, as a separate, documented "simple documents, in-process
PDF" tier** for host applications that accept ~45 MiB of binary to skip a TeX
install: the evidence says it works, works fast, and fails honestly. What it
must not become is a hidden second frontend for the existing document path: the
feature stays off by default, the default dependency graph stays Typst-free, and
every existing golden stays byte-identical.

If the answer is no-go, delete `src/typst_backend.rs`, the four dependencies,
the feature and the CI step; B0 and B1 keep their value and nothing else in this
plan depends on B2.

