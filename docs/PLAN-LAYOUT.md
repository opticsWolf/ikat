# PLAN-LAYOUT — auto-layout and build fixes from the review benchmark

Base: v0.21.0 (`dev`), branch `dev_layout`. Target version 0.22.0.

**Done — shipped in 0.22.0.** Every issue below is fixed and its
`tests/test_layout_review.py` marker removed (no xfail left):
N-2, N-3, N-4, I-08, #12, I-10's QUICKREF header in L1a (plus a named
error for a missing `.bst`); N-1 and I-01 label wrap in L1b; I-02,
I-03 and I-01 `transform shape` in L2; I-04, I-05 and I-07 (option B:
the cell-derived spec is the default for every auto-spec table) in
L3. I-06 needed no L4: after L2 + L3 the review sets on two pages
with 0 overfull in both geometries. Known leftovers: a split
captionless table emits `\caption{ (continued)}` with a leading
space. The table below is the 0.21.0 audit, kept as the record.

## 1 Where this comes from

An external audit built a real review manuscript (3 mermaid diagrams,
5 multi-column tables with inline math, 33 references) with ikat
0.13.7 in 1-column and 2-column `article` geometry and compared the
auto-laid-out builds against hand-tuned ones: auto layout cost 6 extra
pages in 1-column and 2 in 2-column, overlapped diagram boxes, rotated
tables that fit upright, and the author block crashed pdflatex.

The findings were re-checked against 0.21.0 with a stand-in manuscript
of the same element mix, now the regression fixture
`tests/fixtures/layout/review/` (an enzyme-assay review: one 3-route
diagram with long labels, one 4-column table with math cells, two
authors with affiliations, one citation; `one.toml` = `article`
1-column, `two.toml` = `article` twocolumn, both `[spans] diagram =
"wide"`, `auto_adapt = true`).

Measured on 0.21.0 (fixture, no `--author` unless stated):

| | 1-column | 2-column |
|---|---|---|
| pages (2 expected) | 4 | 4 |
| widest overfull box | 139 pt (diagram) | 15 pt (diagram) |
| table | landscape page, fits upright | landscape page, fits upright |
| citations | `[?]` | `[?]` |
| with `--author` x2 + affiliations | pdflatex fatal | pdflatex fatal |

`tests/test_layout_review.py` pins every issue below as
`xfail(strict=True)`. **The stage that fixes an issue removes its
marker**; strict xfail makes an unannounced pass a failure.

## 2 Issues

IDs `I-xx` are the audit's; `N-x` were found during the re-check.

| ID | Status 0.21.0 | Problem | Where |
|---|---|---|---|
| N-1 | open | 4+ sibling nodes with long labels fail: `edge A->B crosses a node box; reroute exhausted` (3 siblings, or 4 short ones, route fine) | `src/layout.rs:481`, `src/mermaid.rs` |
| N-2 | open | `--bib FILE` only filters citation keys: the `.tex` keeps `\bibliography{refs-paper}`, the `.bib` is not copied to `--outdir`, `has_bib` finds none, bibtex is skipped, exit 0, every citation `[?]` | `src/cli.rs:760 apply_bib`, `src/compile.rs:235 has_bib`, `src/model.rs:39` |
| N-3 | open | a leading U+FEFF (PowerShell pipes, some editors) fails the unicode gate | md / stdin readers, `src/unicode.rs` |
| N-4 | open | a captionless table prints `Table 1: Table 1` (`\caption{Table 1}` under LaTeX's own `Table 1:` label) | `src/doc.rs:1066` |
| I-01 | open | a fraction `width=` becomes `tikzpicture[scale=f]`: coordinates shrink, boxes and text do not, so boxes collide and overflow; long labels are never wrapped | `src/pipeline.rs:647`, `src/doc.rs:98`, `src/mermaid.rs` |
| I-02 | open | the advisor and weaver always measure the IEEE defaults (`column_cm` 8.9, `textwidth_cm` 17.8): in 1-column documents every float "overflows the 8.9cm column" and goes `figure*`/`table*`; the real `article-1col` text width is ~16.5 cm, so scales are computed for a page that is too wide | `src/config.rs:604 LayoutPolicy`, `src/autolayout.rs`, `src/table.rs` |
| I-03 | open | a diagram up to `col/min_width` (22 cm) wide is shrunk into one column (`span=column pos=here`, "crowding risk remains") even with `[spans] diagram = "wide"` | `src/autolayout.rs:571-632` |
| I-04 | open | table worst-token estimator measures a whole `$...$` cell as one unbreakable token (6.9 cm for `$v_{\text{max}} = 4.1\,\mu\text{mol}...$`), so the table goes landscape | `src/table.rs:250-300 longest_segment/worst_token_cm` |
| I-05 | partly | `landscape = false` is honoured now, but (a) the build note says "landscape pages are off" while it emits `\begin{landscape}` (no rung fits, landscape on), (b) `ikat layout` says "set compact_tables = true to take a landscape page automatically" while the build already takes one without it | `src/table.rs:790`, `src/autolayout.rs:820-880` |
| I-06 | open | landscape `[p]` pages and dedicated float pages strand text: 2 pages of content take 4 | follows from I-02/I-04; re-measure after L2/L3 |
| I-07 | open | `tabularx` columns are all `X` (equal width: a 1-digit column as wide as the prose column) and justified (stretched word gaps) | `src/table.rs` emitter |
| I-08 | open | `authors` + `affiliations` under `article`: `\author{\parbox{..}{.. \par\vspace{0.4em}{\footnotesize ..\par}}}`; `article`'s `\author` is not `\long`, pdflatex dies "Paragraph ended before \author was complete" | `src/doc.rs:240-320` |
| I-09 | fixed | scalar author no longer emits `\IEEEauthorblockN` under article; landscape uses pdflscape, heading keeps use `\ikatkeep`, `rotating`/`needspace` auto-load when the body needs them | — |
| I-10 | fixed | `which()` retries PATHEXT (finds `tlmgr.bat`); no Python CLI SyntaxWarning; `__version__` synced. Left: `docs/QUICKREF.md` header still says v0.13.6 | docs |
| #12 | open (docs) | the citation syntax `` [`key`] `` is only in FORMAT-DRAFT and examples, not in QUICKREF or the skill packs | docs, skills |

## 3 Principles (all stages)

1. **A float that already fits is untouched, byte for byte.** Fixes
   act only where output is broken today (overflow, mis-measured
   landscape, crash, error). The showcase paper (`tests/test_paper.py`,
   IEEEtran 2-column) should stay byte-identical; if a stage cannot
   keep it, it stops and reports the diff instead of editing the paper
   tree.
2. Explicit fence attributes and explicit `[layout]` / `[tables]` keys
   always win over derived values.
3. Every adaptation reports one note into `BuildResult.notes`; notes
   and `ikat layout` reasons must describe what the weaver actually
   emits (one decision function, two readers, where practical).
4. Example harness (`examples/`, 36 `.tex`): every changed `.tex` is
   listed in the stage report with the reason and a before/after page
   overview (`ikat overview X.pdf --out ...png`). Unchanged is the
   default expectation for documents that compiled cleanly before.

## 4 Stages

Four workers run in parallel on child branches of `dev_layout`; file
ownership keeps the merges simple. Workers do **not** edit
`docs/CHANGELOG.md` or bump versions; they put the changelog text in
their report. L4 is decided after L2 and L3 are merged.

### L1a — build correctness (N-2, N-3, N-4, I-08, I-10 docs, #12)

Owns: `src/cli.rs` (bib/author helpers), `src/compile.rs`,
`src/model.rs`, `src/doc.rs` front-matter + caption code,
`src/unicode.rs`/readers for the BOM, `python/ikat/cli.py` if needed,
`docs/QUICKREF.md`, skill packs.

- N-2: `--bib PATH` (build and weave, and the Python/MCP equivalents
  that take a bib path) sets `spec.bib_name` to the file stem unless
  the spec set one explicitly, and `build` copies the file into
  `--outdir` when it is not already there. When the `.tex` has
  `\cite` but bibtex cannot run (no `.bib` for `\bibliography{X}`,
  or no `bibtex` on PATH) the build adds a note/warning instead of
  silently printing `[?]`. The showcase builds through the Python API
  with `bib_name` set — its output must not change.
- N-3: strip one leading U+FEFF from Markdown files, stdin payloads and
  mermaid/JSON inputs before any gate runs.
- N-4: a captionless table gets no `\caption{Table N}` duplicate:
  emit `\caption{}` -> LaTeX prints `Table N:`; better, a caption-less
  float with the number only (choose the one that keeps `\label`
  references working; keep the existing note).
- I-08: the multi-author front matter must survive a non-`\long`
  `\author` (`\endgraf` for `\par`, or `\\[0.4em]` inside the parbox);
  keep IEEEtran output byte-identical if at all possible.
- Docs: QUICKREF header to the current version (and make
  `tests/test_version.py` or a new test pin it); document the citation
  syntax `` [`key`] `` / `` [`a`, `b`] `` in QUICKREF and the
  ikat / ikat-cli / ikat-api skill packs (skill drift tests stay green).
- Removes xfail on: `test_n2_*`, `test_n3_*`, `test_n4_*`, `test_i08_*`.

### L1b — diagram routing and label wrapping (N-1, I-01a)

Owns: `src/mermaid.rs`, `src/layout.rs`, `src/sequence.rs` only if
needed.

- N-1: a fan-out whose siblings are wide must place and route.
  Find why A->B crosses a box (likely the parent's straight edge to
  the outer child passes through the neighbour's box once the row is
  wide): widen sibling spacing, bend the edge, or route via a channel
  — never a hard error for a plain tree.
- I-01a: wrap long node labels at word boundaries onto lines (`\\`
  inside the node, the box model already measures real line counts)
  **when the unwrapped diagram would not fit its target width**
  (`flowchart_to_tikz` gets an optional target width in cm; the weaver
  passes the span width). Diagrams that fit stay byte-identical. The
  plain `ikat flowchart` CLI keeps its output unless `--width` is
  given (add the option, help text, drift-tested).
- Removes xfail on: `test_n1_*`, `test_i01_long_labels_wrap_onto_lines`
  (adapt that test to call with a target width if the API needs it).

### L2 — geometry and diagram placement (I-02, I-03, I-01b)

Owns: `src/config.rs` (`LayoutPolicy`), `src/autolayout.rs` diagram
path (`suggest_for` and geometry plumbing), `src/pipeline.rs
figure_env`, `src/doc.rs:90-120` (scale injection).

- I-02: derive the effective geometry from the document when the
  `[layout]` keys are absent: `columns`, class/template and
  `[document] margins`. Calibrate the text widths of the shipped heads
  (`article-1col/2col/3col`, `ieee-conference`, the rest) with a TeX
  probe (`\the\textwidth`, `\the\columnwidth`) and keep the table in
  code with the probe numbers in a comment/test. In a 1-column
  document `column_cm == textwidth_cm` and no `wide` (`figure*` /
  `table*`) is ever suggested or emitted. Tables (`src/table.rs`) read
  the same derived geometry — expose it, L3 must not re-derive it.
- I-03: with `[spans] diagram = "wide"` (or a per-kind wide default),
  a diagram wider than `1.15 x column` goes `wide` (`figure*[t]`)
  instead of being shrunk into the column.
- I-01b: when a diagram still has to shrink (`width` fraction < 1),
  scale node text with the coordinates (`transform shape`, or step
  the node font and recompute) so nothing overflows, and never below
  the crowding floor; update the QUICKREF paragraph "Fraction width
  scales TikZ coordinates, not text". Must coordinate with L1b's
  wrapping: wrap first, shrink only what is still too wide.
- Removes xfail on: `test_i02_*`, `test_i01_diagram_fits_its_span`
  (that one also needs L1b; if it still fails only because L1b is not
  merged, leave its marker and say so).

### L3 — tables (I-04, I-05, I-07)

Owns: `src/table.rs`, the table branch of `src/autolayout.rs`
(~780-890).

- I-04: measure the unbreakable width of a math cell from its
  rendered parts, not its source: strip `\text{}`/`\mathrm{}` wrappers,
  thin spaces and braces, measure with `src/mathwidth.rs` where
  possible, and allow breaks at top-level spaces, relations and
  binary operators the way TeX may break inline math. Prose words in
  `\text{}` measure as words.
- I-05: one source of truth for the landscape decision; the build note
  and the `ikat layout` reason must agree with the emitted TeX, and
  the "landscape pages are off" wording appears only when
  `landscape = false`.
- I-07: `tabularx` column spec from content: ragged-right X columns
  (`>{\raggedright\arraybackslash}X`, `array` auto-loaded, added to
  the shipped heads where they list packages) and X weights by
  p90 cell width (`>{\hsize=..\hsize}` with weights summing to the
  column count), short id/number columns as `l`/`c`. Only for tables
  that ikat sizes itself; an explicit `table_specs` entry wins
  (warn when it has no X column and leaves the span unfilled).
- Uses the derived geometry from L2 when merged; until then the
  defaults. Removes xfail on `test_i04_*`, `test_i05_*`, `test_i07_*`.

### L4 — stranding (I-06), after L2 + L3 merge

Re-measure `test_i06_review_sets_on_two_pages`. If still failing,
work the float placement (landscape `[p]` + `\clearpage` flushes,
dedicated `page` floats for content that fits a top) in a focused
stage. Removes the last markers.

## 5 Gates (each stage, at its final commit)

- `cargo test --quiet` with: no features, `--features cli`,
  `--features python`, `--features render`, `--features cli,mcp,render`.
- `maturin develop --release` in the worktree's own venv with only the
  9 known warnings.
- `pytest -q` fully green; the only xfails left are the other stages'
  markers in `tests/test_layout_review.py`; 0 skips.
- `tests/fixtures/port/generate.py --check` 11/11; any fixture that has
  to change is listed with its diff and reason (allowed only where the
  stage changes the CLI surface on purpose, e.g. `flowchart --width`).
- Examples: the stage lists every example `.tex` whose bytes changed
  (expected: none, except where principle 1 says the old output was
  broken), with before/after overviews.
- Showcase paper byte-identical (`tests/test_paper.py`).

## 6 Release

After L4: CHANGELOG `## v0.22.0`, version bump, full gates on the
merged branch, example harness vs 0.21.0 with every diff explained,
fast-forward `dev`.
