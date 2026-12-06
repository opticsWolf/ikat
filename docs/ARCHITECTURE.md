# ikat architecture

Version 0.23.0: the stages B0–B2 of `docs/PLAN-BACKEND.md` (document IR,
host API, Typst spike) ·
port complete since stage R6 of `docs/PORT-TO-RUST.md`.

Per-module test counts are deliberately not recorded here — they go
stale every release that adds a test, which is every release.
Regenerate them: `cargo test` (Rust) and
`VIRTUAL_ENV=$PWD/.venv maturin develop && .venv/Scripts/pytest tests/`
(Python, against the built module).

There is **one implementation**. `src/` owns the data model, the text
layer (fences, attrs, spans, floats), host I/O (documents, compiler,
texenv), the CLI, the agent-tool registry and the MCP server.
`python/ikat/` is the binding: a re-export list, the `pip install`
console-script shim (`ikat.cli`) and the FastMCP transport glue
(`ikat.mcp_server`) — no rules, no second copy. The diagram below is
the data flow inside `src/`; every module named in it is the Rust
owner, not a Python twin.

```
mini.md + ikat.toml
      │  fences, tables, citations
      ▼
┌────────────── Rust src/pipeline.rs ────────────────┐
│ Element(kind, body, caption, label, span?)         │
│ resolve_span(): toml default ← fence attr ← call   │
│ figure_env(): figure vs figure* + width            │
│ (public Python names are re-exports of these)      │
└──────┬──────────────────────────────┬──────────────┘
       │ mermaid fence                │ data (plots)
       ▼                              ▼
┌─ Rust src/mermaid.rs ──┐  ┌── Rust src/plot.rs ───┐
│ parse → layered layout │  │ tables → pgfplots code│
│ → tikzpicture          │  │ bar+whiskers, log-y,  │
└────────────────────────┘  │ lines+error bars      │
                            └───────────────────────┘
       └──────────────┬───────────────┘
                      ▼
        complete .tex ──► ikat.compile ──► pdflatex/bibtex ──► PDF
```

## 1. The layer contract

Six rules, each of them mechanical since the port (stage R6) rather
than aspirational:

- **Rust owns everything computable, and everything stateful.** Parsing,
  layout, numeric formatting, code generation, the `BuildSpec` model,
  the template/skill assets (embedded with `include_str!`), path
  resolution, subprocesses and the tool registry live in `src/`. The
  Python layer never post-processes Rust output and never re-decides a
  Rust rule: an engine that needs different bytes (`tectonic` drops
  `\usepackage[utf8]{inputenc}`) gets a Rust variant
  (`doc::tex_for_tectonic`), never a Python pass over the `.tex`.
- **Rust owns the filesystem it was given.** Since stage R3 the core
  resolves paths (`md`, `toml`, `[template]` files), stats and verifies
  local figures, counts PDF pages (`flate2`), resolves executables
  through `PATH`/`PATHEXT` and runs `pdflatex`/`bibtex`/`tlmgr`. The
  boundary is not "no I/O": it is that every path arrives as an
  argument, nothing is guessed from ambient state, and the Python
  layer passes exactly the paths it always did. Existence, format and
  page counts are computed once, in the build — a missing graphic is a
  `file:line:` note, never a TeX-log mystery.
- **Rust owns the command line and the protocol surfaces.** `src/cli.rs`
  is the one clap tree; the native `[[bin]] ikat` and
  `_core.cli_main` are the same `cli::run`, so the wheel and the binary
  cannot drift. The fourteen agent tools are `src/registry.rs` data
  (specs, `schemars` schemas, validation, dispatch); they are served by
  the Python FastMCP transport and, in an `mcp` build, by the native
  MCP server behind the `ikat mcp` verb.
- **Python owns the binding.** What is left is the three things a Rust
  crate cannot do for Python hosts: the `pip install` console-script
  shim (argparse's `ikat help` text, UTF-8 stdio, `build_parser()` as
  the argparse *view* of the clap tree), the FastMCP transport glue,
  and the harness directories the skill installer writes into
  (`ikat.skills.default_destinations`, which the CLI asks at run time so
  tests can monkeypatch it). Everything else in `python/ikat/` is a
  re-export.
- **No matplotlib, ever.** Data graphics compile inside the document's
  own TeX run (pgfplots), so figure fonts are document fonts by
  construction. The pipeline cannot produce a font-mismatched figure.
- **No Node.js.** Mermaid renders through our own flowchart-subset
  parser, not mermaid-cli + browser + SVG round-trip.


## 2. End-to-end flow

There are two entry paths, and the distinction matters:

**Fragment path** (`pipeline.weave_fragment`, used by `demo.py`):
markdown + toml → `Element` list (kind, body TeX, caption, label,
span/pos/width). No registries, no numbering, no bibliography —
each fence converts standalone. This is the fast loop for single
figures and the demo.

**Document path** (`document.build_document` / `build_from_paths`,
used by `ikat build`, the showcase `build.py`, and the retired
paper builder): markdown + toml + `BuildSpec` → `ir::lower()`
(one `Block` per document decision) → `doc::convert()`'s LaTeX
emitter, which returns a 5-tuple — woven body, document title (the H1),
diagram count, table count, and `FloatNeeds` (which of
`float`/`placeins`/`dblfloatfix`/`graphicx` the body provably
requires). Inline text is its own stage: each run goes
`ir::inline::parse()` → `ir::latex::spans_to_latex()` (B1b), so the
citation/emphasis/math decisions exist as data before any LaTeX does.
Python then wraps the body: generated preamble, or a
level-1 `preamble_file`, or a level-3 `skeleton`; validates that
the wrapper carries every needed package; appends the bibliography
lines; and hands the complete `.tex` to `compile_pdf`.

The hand-off between the layers is narrow on purpose:

| direction | mechanism |
|---|---|
| Python → Rust | `BuildSpec` JSON (`spec_from_dict` is the single constructor the API, CLI `--spec`, and MCP `spec_json` all share), toml text, markdown text, paths as strings |
| Rust → Python | woven body + title + counts + `FloatNeeds` as `#[pyclass]` objects; error strings (line-numbered errors are M4.1) |
| Python → TeX | complete `.tex`, staged `.bib`/`.bst`, figure PDFs — all staged by Rust |
| TeX → Python | the PDF path, or `CompileError` (a `RuntimeError`) with the log tail |

Both paths now *are* Rust functions: `pipeline.weave_fragment` and
`document.build_document`/`build_from_paths` are re-exports of
`_core`, and the native binary calls the same library entries without
an interpreter.


## 3. Rust core (`src/`, via `ikat._core`)

### 3.1 `mermaid.rs` — flowchart subset → TikZ

Deliberately not mermaid: `graph TD`/`graph LR` with `-->`, `<-->`
bidirectional and `==>` edges, `---` links, `|label|` edge labels
(quoted labels strip), `&` fan-in/fan-out, `[]` box nodes, `{}`
diamond nodes, `{{}}` dark boundary bars and `subgraph ID [title]`
frames. Anything else — other directions, other node shapes,
styling statements — is a string error naming the offending
statement, because a diagram that almost renders is worse than one
that refuses.

Layout is deterministic layered (BFS depth from the roots, nodes
ordered within a layer), so the same source always emits the same
coordinates — byte parity is a feature, not an accident. Edges
carry `node[midway,above,fill=white,inner sep=1pt]` labels: the
white knockout keeps diagonal edges from striking through their
own labels. Fence attributes (`span`, `pos`, `width`, `scale`)
are parsed in Rust; the `[scale=]` splice exists in both the Rust
and the Python mirror (a past double-bracket bug is pinned by a
test on each side).

`sequenceDiagram` dispatches on its header line through the same
`flowchart_to_tikz` entry (Phase C.1): participant columns in
declaration order, one row per message, `alt`/`else`/`opt` boxes
spanning all columns with the label outside above the top edge
(inside it would strike the first message's label — proven by
probe, fixed before the showcase). The knockout (`fill=white`)
and node (`\node (id) at (x,y)`) vocabulary live in `emit.rs`,
lifted verbatim from `mermaid.rs` — the golden paper proves the
move byte-neutral.

`stateDiagram-v2` (Phase C.2, `state.rs`) reuses the flowchart
placer itself: `Graph`/`depths`/`layered_xy` are `pub(crate)` in
`mermaid.rs`, states become nodes and transitions become edges.
Layout first, boxes second — the composite rect is computed from
placed member coordinates, so a box can never move them. The
box-label rule (inside-top with half-row headroom, after an
outside-above label struck an edge label in review) is recorded
in the code for the D.1 subgraph boxes to reuse. `[*]` renders
as a filled dot (start) and bullseye (end); nested composites
are a build error.

Phase D.1 (`layout.rs`, `mermaid.rs`): the legend resolver's
segment geometry (`segs_cross`, `seg_hits_rect`) moved here and
is reused, not rewritten. `depths()` is longest-path layering
(multi-parent = max+1; cyclic depths cap at n, still
terminating). `subgraph ID [title]`…`end` clusters draw
post-layout via the shared `cluster_box`/`cluster_rect`
(same numbers as state composites). Edges crossing a
non-endpoint node box (conservative 3.4×0.9cm estimate)
reroute via a pushed perpendicular midpoint (8 pushes;
exhaustion names the edge); clear segments emit the exact
historical line, so clean graphs are provably untouched.
Since 0.22.0 (`layout::route_edge`) the historical push side is
tried first and, only when it fails, the other side and the same
offsets from points a third along the segment — so wide fan-outs
(4–9 long-labelled siblings) route while every graph that routed
before keeps its exact bend. `mermaid::flowchart_to_tikz_fit(src,
base_line, target_cm)` renders as written, measures the picture with
`autolayout::measure_tikz`, and only when it is wider than the
target wraps labels at word boundaries onto balanced `<br/>` lines
(least lines, most even; the per-line budget is bisected to the
largest that fits). No target, or a picture that fits, is
byte-identical. The weaver passes the span width; the CLI
(`ikat flowchart --width`) and `flowchart_to_tikz(src, width=)`
expose it. The
showcase Figure 1 re-laid under max-depth (reviewed, clean);
the golden main paper never calls the emitter (precompiled
mode), so it stays byte-identical by construction.

Phase D.2 (`layout.rs`, `mermaid.rs`, `sequence.rs`): every placed
element gets an axis-aligned box — nodes from `box_half_w` (real
label width plus inner-sep headroom, floored at the 1.7cm
conservative default), edge labels from `label_half_w` — and
`separate_ranks` resolves overlaps after placement, before emit.
Within a rank the sweep pushes siblings apart along the cross axis
by the overlap plus `MIN_GAP_CM` (0.4cm), re-centres the rank on its
own centre so the flow stays centred, and snaps every coordinate to
the printed 0.1cm grid; the rank axis is never touched, so rows stay
rows and columns stay columns. The pass is separation-only: a rank
whose boxes already clear each other comes back untouched, which is
why clean diagrams are byte-identical (before/after sweep over all
61 mermaid fences in the repo: three move, and all three are the
overlap the pass exists to fix). The sweep repeats at most three
times — a separation-only relaxation that only fires when snapping
re-introduces an overlap — over a fixed order (cross coordinate,
then element index), never randomly, so it terminates and repeats
exactly. Sequence diagrams hand their participant columns to the
same pass (one rank: the columns), which is why `alt`/`else` boxes
are drawn from final column indices rather than parse-time x. Edge
labels are checked against the node boxes and the labels placed
before them (`label_slot`): the default `midway,above` slot is tried
first, so only a genuinely blocked label moves, and it moves to the
nearest of fifteen grid-safe slots (below the line, then along it)
before falling back to "warn and keep the midpoint". `measure_tikz`
follows: the widest placed box sets the width whenever it beats
coordinates plus the fixed margins, so auto-adapt shrinks to the
diagram it grew into instead of clipping the labels it made room
for. Known limit, deliberate: a label wider than its rank pitch
(`graph LR` with long labels) still overflows *along* the rank axis —
the rank axis is fixed by design, so such a rank is measured, not
moved.

Phase D.3 (`layout.rs`, `mermaid.rs`, `emit.rs`, `sequence.rs`,
`state.rs`, `autolayout.rs`): the box model became the *whole* box
model, and every diagram path uses it — flowchart, subgraph/stratum,
sequence, state composite, and the standalone route that produces
the paper's precompiled figure PDFs.

- **Height from the real line count** (`node_half_h`): a label's
  box is `lines × LINE_CM / 2 + NODE_PAD_CM`, floored at the
  historical one-line 0.45 so one-line diagrams keep their boxes
  byte for byte. A two-line node used to be measured one line tall,
  which is why a second line could spill out of its box and land on
  the frame below (the stratum figure's Doctrine-I bar).
- **`separate_rows`** owns the rank axis the way `separate_ranks`
  owns the cross axis: whole ranks are pushed apart by their
  members' real heights, never individually, so rows stay rows. An
  LR rank sweeps on the *height* now (`separate_ranks` with
  `node_half_h`), so stacked multi-line LR siblings separate
  vertically instead of overlapping.
- **The gap is the gap**: a rank is separated when its boxes are
  closer than `MIN_GAP_CM`, not only when they overlap. Two boxes
  0.03cm apart read as one thick border — the sibling crowding the
  paper's read-questions figure — so the sweep guarantees the air,
  snaps outward and applies its re-centring shift rigidly; a rank
  already at `MIN_GAP_CM` is still untouched (52 of 61 repo fences
  byte-identical; the five that move are boxes that were 0.03–0.3cm
  apart, plus one 0.1cm edit each for grid snapping).
- **Frames are obstacles**: a group frame is measured from its
  members' *boxes* (`cluster_box_fit_h`: side air
  `FRAME_SIDE_PAD`, title band `FRAME_TOP_PAD`, margin
  `FRAME_BOTTOM_PAD`, rects snapped outward), so a frame wraps its
  members instead of cutting through them, and the rank that closes
  a frame reserves the title band — `separate_rows` takes those
  per-node extras, in the flowchart subgraphs and the state
  composites alike. `cluster_box` is the default-frame baseline the
  weave note compares against, which is why short-label subgraphs
  still report nothing.
- **Dark fills take light text** (`emit::PICTURE_HEAD`): `{{label}}`
  is the new `hex` style — black fill, `text=white` — and the label
  colour is a property of the node, so *every* line a `\\` break
  draws inherits it. `{{…}}` used to be a parse error (the paper's
  stratum figure could not be generated at all), and a mid-grey
  second line on black was unreadable.
- **Measurement follows the height** (`measure_tikz`): placed boxes
  set the height as they already set the width, so a tall diagram is
  measured at the size it grew into.
- **The tests read the output, not the internals** (`layout::probe`):
  node boxes now come from their labels' real heights, frames are
  parsed from their drawn rectangle and titles from their anchor,
  and `assert_clear` allows containment but forbids a frame that
  *cuts* a box — the exact stratum defect.
- **A title is an obstacle, not decoration** (`frame_with_title`,
  `frame_title_spot`, `TitleSide`): the title band is a strip of the
  frame the edges may not cross, so the side is picked from the
  edges' own geometry — a frame whose edges leave downwards keeps its
  title on top, one whose edge arrives from above moves it to the
  bottom band. Corners are tried left then right, the other side
  next; only a frame crossed on both sides falls back to the
  preferred side with a `fill=white` knockout. The side is decided
  *before* placement (`frame_title_spot` reads x intervals only, and
  x does not depend on the title side), which is what lets the band
  be reserved on the rank that will actually hold it — the pads are
  ordered by side in one place (`cluster_box_fit_side`, and
  `frame_extents` for the reserves), so a bottom title charges the
  bottom rank. Applying the side twice opened a 2.0cm hole under the
  stratum's black bar.
- **Ranks stack on their boxes, not on a constant** (`stack_rows`):
  row `k` sits `down[k-1] + up[k] + MIN_GAP_CM` below row `k-1`
  (1.3cm for one-line rows, was a fixed 2.4), and only a row pair
  that an edge label actually spans pays for the label
  (`2 × (down + ABOVE_OFFSET + LABEL_HALF_H + MIN_GAP_CM)`), since
  the midpoint is the only place the label can stand. Rows snap
  outward on the 0.1cm grid; `separate_rows` stays behind them as a
  no-op safety net so the no-overlap guarantee does not depend on
  the stack getting every extent right.
- **A stretched frame hands its stretch to its members**
  (`place_nodes`): when a frame's title is wider than its member
  span, the extra half-width is added to the members' sweep extent,
  so a neighbour sharing the rank is separated from the frame's own
  side edge instead of being cut by it (the state composite whose
  name is longer than the box it wraps). Routing and the frame maths
  keep the real boxes; only the cross-axis sweep sees the stretch.

### 3.2 `plot.rs` — data → pgfplots

Two emitters, no plotting library: `barchart` (grouped bars with
min/max whiskers, optional log-y, optional dashed refline) and
`lineplot` (series with symmetric error bars, axis pinned to the
data so no meaningless pre-first-point gap appears). Numbers are
formatted plain-decimal (4 significant decimals max, no trailing
zeros, no scientific notation); tick labels are TeX-escaped
(`$\sim$` for approximations, never `~`).

**Width** (0.13.7): every plot is sized by `width=` against the
surrounding `\linewidth` (`PlotWidth`), never by a fixed dimension.
pgfplots' `width` covers the whole axis description, so the y label
and the tick labels are reserved *inside* it and the box takes what is
left: a plot in a `figure` fills the column, in a `figure*` the text
block — no emitter-side glyph guess, and no `240pt` default leaving
empty room beside it. The one thing pgfplots cannot measure is the 45°
rotation of the categorical tick labels: the leftmost one hangs
down-left past the box, so that diagonal is estimated and taken off
the width (`rot_label_reserve_cm`), which is what keeps the picture
inside the space it was given. Y limits are written explicitly
(`data ± 10%`, pgfplots' own default, measured on a probe) so the
drawn axis *is* the box the collision model tested; a refline label
reserves one label row of air above the data by solving
`dy = D / (1 - k)` rather than iterating.

**Legend and refline label placement** (`LegendPos`, `LabelSlot`) is
the module's second job, and one rule covers both: bars, whiskers, the
legend box and the refline label are boxes, and no two may intersect.
`auto` tries the four inside corners in top-left, top-right,
bottom-right, bottom-left order at the legend's *measured* size (one
row per series, the widest entry's glyphs plus a sample line) — a
one-row legend fits the top padding band, a two-row legend usually
needs a corner with headroom and falls to the under-axis row, whose
drop is computed from the longest rotated tick label (the fixed `0.18`
landed inside the labels). The refline label is placed *first*
(against bars and whiskers only: it has the fewest homes) and an
`auto` legend then treats it as one more obstacle; a caller-pinned
corner legend is placed first instead and the label dodges it. Slots,
in order: above the line at its right end, at its left end, then a
"shelf" lifted above whatever the text would cross (the case that made
"zero-write fork" sit on the bars), then under the line, then the
middle — every candidate is a real box test on visual ranges
(log-mapped for log-y: what the eye compares). When every slot is
taken, the inside slot with the least overlap wins, so a label is
never clipped away. Unknown legend words fail naming the full set.

**Presets** (`preset.rs`, Phase A.1): benchmark JSON in,
`tikzpicture` out. The schema wraps what the showcase `build.py`
assembled by hand — `kind` (`bar`|`line`), `title`, `ylabel`
(+ `xlabel`), shared `series_names`, bar fields `group_labels`
`values`/`mins`/`maxs` (+ `log_y`, `refline`), line fields `xs`
`yss`/`errs`, optional `legend`, `width` (a fraction of
`\linewidth`; absent = fill) and `footnote`. The footnote is a TikZ
node *inside* the picture — `footnotesize`, `black!85`, 3pt under the
lowest drawn edge (the rotated tick labels), as wide as the plot:
appended after `\end{tikzpicture}` it was cropped away by the
standalone `preview` build and otherwise landed a whole paragraph
below the axis. Validation is
strict: rectangular series, `min ≤ value ≤ max` elementwise, `xs`
strictly increasing — violations name the key, never a bare serde
dump. Filesystem rule holds: Rust parses strings, Python
(`preset.py::load_preset`) reads files and names them in errors.
The emitters are untouched; the loader converts into their
argument structs.

### 3.3 `table.rs`, `esc.rs`, `ir/`, `doc.rs` — the paper path

- `table.rs`: pipe tables → `tabularx` with per-table column
  specs (the appendix `Xcl` style), caption registry, TABLE
  numbering, and one fit ladder that measures **width** (longest
  hyphen-separated fragment vs the column share) and **height**
  (wrapped lines × the level's real baselineskip × `\arraystretch`
  vs the budget) at every rung: the `\columnwidth`, then wider
  spans across text columns (`table*`, `\dimexpr2\columnwidth+
  \columnsep`), each at `\small` → `\footnotesize` →
  `\scriptsize`; then a dedicated landscape page
  (`pdflscape`, `[p]`) where the text height is the width; and only
  then a split across page-sized floats with the header repeated.
  A table is never rotated as a single float. The emitted table is
  the width of the span it needs, wrapped in a `minipage` of that
  width so the caption wraps to the table and cannot set it, with a
  fixed small padding (`\arraystretch`, `\extrarowheight` 1pt,
  `\tabcolsep` 7/4/3pt by level) that the rulers assume exactly.
  Decisions feed `BuildResult.notes`; a table that fits passes
  through with its declared shape. Since 0.22.0 a math cell is
  measured from its rendered atoms (runs between relations priced
  by the math-width model), not as one unbreakable `$…$` token, and
  every table without a `table_specs` entry gets a cell-derived
  spec: ragged-right `X` columns with `\hsize` weights from the p90
  cell width (summing to the X count), `l`/`c` for short id/number
  columns, a per-column floor at the widest unbreakable word, and
  the equal split when the floors cannot all be paid. The landscape
  decision is taken once and both the build note and the advisor's
  reason describe the emitted page.
- `esc.rs`: the Unicode→LaTeX map, and the two compat rewrites both
  inline paths step through (`![alt](target)` → alt text, `<sub>`/`<sup>`
  → chemistry math). Since B1b the inline *stage* is not here: `ir::inline`
  parses and `ir::latex` renders, and the string pipeline that used to own
  it (`inline()`, with its `\x00N\x00` placeholders) stays behind
  `#[cfg(test)]` as the oracle `ir::parity` diffs against. Escaping is
  orthogonal to splitting either way, so the table moved nowhere; the
  IEEE section-number strip lives with the heading emitter in `doc.rs`.
- `ir/mod.rs` (stage B1a of `docs/PLAN-BACKEND.md`): the block-level
  document IR, one `Block` per decision a backend has to take —
  title, heading level 2/3, appendix, abstract, diagram fence,
  plain code fence, `%% table` directive, table, paragraph, display
  math, host-verified figure — each with its original manuscript
  line. `lower()` maps `md::blocks()` onto it and does nothing
  else: attrs parsing, registry pairing, the math/unicode gates
  and inline rendering stay in the emitter, so every error and
  note fires in manuscript order with its old message. The one
  rewrite it owns is the local-figure split, moved here together
  with its once-per-target host verdict. Paragraphs still carry
  their raw lines: a paragraph is joined and parsed as one inline run
  at emit time, which is where the reference pipeline did it too.
- `ir/inline.rs` (stage B1b): the inline stage as data. `parse()`
  runs the gates and the scans that can fail — the unicode gate, the
  image and HTML-tag rewrites, the citation groups with the dangling-key
  check, code spans, the `$…$` fold — and returns `Span`s (`Text`,
  `Code`, `Math`, `Strong`, `Emph`, `Cite`). Nothing LaTeX happens here.
  Two things are kept verbatim from the string pipeline because the
  byte-identical gate pins them: the *order* of the passes (so a code
  span cannot see inside a stashed citation while a bold span can), and
  the lazy `**`/`*` pairing done on the escaped text. A `Span` boundary
  may only sit where the reference's `\x00N\x00` placeholder sat: a
  `[…]` group that is not a citation stays text because `]` is part of
  the subscript grammar, a `<sub>` tag becomes `Math` because the
  reference rewrites it to `$_{…}$` before the citation pass, and the
  footnote reference stays a LaTeX post-pass because it is matched on
  escaped output.
- `ir/latex.rs`: the LaTeX renderer for those spans, and the one entry
  the emitters call (`inline()` = parse + render). The escaping mode
  travels with the enclosing span — prose through `esc_text`, code
  through `esc_code`, math verbatim — because the reference escaped at
  two different moments.
- `ir/parity.rs`: the differential test. For the tricky list, a
  deterministic fuzz over the pipeline's alphabet, and every paragraph,
  heading, title and caption in ikat's own manuscripts and fixtures,
  `spans_to_latex(parse(t))` must equal `esc::inline(t)` byte for byte —
  and fail with the same message, line and caret column. The one
  documented exception is the reference's own placeholder collision
  (`$a$1$b$` leaves NUL bytes in its output), which a span list cannot
  and must not reproduce.
- `typst_backend.rs` (stage B2, `#[cfg(feature = "typst")]`): the second
  backend over the same IR — `ir_to_typst` plus `typst_to_pdf`, one
  single-column template, named errors for everything outside the subset.
  §3.9 below is the contract; `docs/PLAN-BACKEND.md` §B2 results is the
  evidence.
- `doc.rs`: `convert()`, the document assembler. Lowers the
  manuscript to `ir` nodes, walks them (`emit_latex`), dispatches
  fences/tables/citations/paragraphs, threads
  `FloatNeeds` upward, enforces the citation keyset (a dangling
  key fails the build instead of printing raw). Whole-paragraph
  `$$...$$` display math (M7.8) emits `\[...\]`, widening to a
  cuted `strip` past the column and to left-aligned `aligned`
  row-breaks past the full measure (matrix spans take one strip
  per piece); a
  calibrated estimator (`mathwidth.rs`: per-style glyph table
  probed from the Computer Modern math fonts, the TeX class-glue
  table with previous-atom tracking, scriptstack and fraction
  descent rules, column-aligned matrices) decides. The golden test
  rebuilds the frozen paper `.tex` byte-identical — the paper is
  the test suite.

### 3.4 `config.rs` — `ikat.toml`, validated

`Document` (class, options, columns, margins), `Spans`
(per-kind diagram/plot/table/picture/default), `Template`
(`preamble_file`, `preamble_append`, `abstract_before_maketitle`,
`skeleton`), `Floats` (fractions, counters, `barrier_sections`),
`Pos` (the seven positions with their exact LaTeX specs).
Defaults never move: `[floats]` tuning emits only when
non-default, so a default document weaves byte-identically before
and after the feature existed. Non-default values are validated
at parse time, not at TeX time.

### 3.5 `texenv.rs`, `compile.rs`, `tectonic.rs`, `md.rs`, `md_spike.rs`

- `texenv.rs`: scans any preamble into `(probe file, tlmgr
  package)` needs — the static half of the texliveonfly trick.
  Since stage R3 the subprocess half is `compile.rs` too (one
  `kpsewhich` call to probe, one `tlmgr install` to fix). Since
  0.22.0 the `\bibliographystyle{S}` of a document that has a
  `\bibliography` adds `S.bst` to the needs (`texenv::bibliography_style`,
  tlmgr package via `bib_style_tlmgr`, e.g. `IEEEtran` → `ieeetran`);
  without `--ensure-packages` a missing style stops the build in
  `compile::require_bib_style` with one sentence naming both fixes.
- `compile.rs`: the host driver — engine dispatch, the
  `pdflatex`/`bibtex` ladder, the tectonic and texres cascades, the
  one PDF-exists check, executable resolution through `PATH` +
  `PATHEXT` (`tlmgr.bat`), and the 600/120/900 s timeouts.
- `tectonic.rs`: the optional engine path (cargo feature, off by
  default so wheels stay lean; hardened Phase G — 0.9.0).
  `doc::tex_for_tectonic` produces the XeTeX variant (no
  `inputenc` line) as a Rust rendering, never a Python post-pass;
  empty `bib_name`
  emits no bibliography lines because tectonic auto-runs BibTeX
  and dies on an empty `\bibliography{}`. CI (`tex` job)
  installs the pinned 0.17.0 binary (checksum-verified) and
  builds demo + showcase with `--engine tectonic` under the
  same undefined-citation gate: `compile::compile_tectonic` passes
  `--keep-logs` (tectonic otherwise swallows the XeTeX log and
  undefined citations would pass silently — found during G.1
  verification) and the gate greps both engines' `.log` files.
  Both papers build under both engines with 0 undefined
  citations (22 + 10 pages, same geometry; engine deltas —
  all font-encoding class — ledgered in `ACCEPTED.md`). The
  embed is **Linux-gated in code** (0.11.1): the dependency
  lives under `cfg(target_os = "linux")` and the module/exports
  gate on `all(feature, target_os)`, so `--features tectonic`
  resolves on every target — a no-op where the C/C++ XeTeX core
  has no pkg-config answer. CI compiles the embed on ubuntu
  (`cargo test --features tectonic --lib tectonic`, bundle
  download included); elsewhere the supported path is the
  `TECTONIC_EXE`/PATH binary cascade, which the Python side
  reaches automatically when the binding is absent.
- texres (0.11.2) is the third engine, Python-side only:
  `_compile_texres` runs the texres one-binary Rust TeX
  distribution (`TEXRES_EXE`/PATH) — LaTeX, packages, fonts and
  BibTeX bundled, all passes to convergence, stdout transcript
  kept beside the PDF for the undefined-citation gate;
  `ensure_packages` is a no-op (nothing to install). No Rust
  involvement: upstream publishes no library crate, and its
  baked-in data (~810 MB) would blow past PyPI's 100 MB cap —
  the cascade is the shippable form (ROADMAP watch item).
- `md.rs` (E.1/M5.4): the block splitter. pulldown-cmark owns
  boundaries (`Parser::into_offset_iter`, `TABLES` only — no
  other extensions); content comes from raw source slices, so
  `esc.rs`, fence attrs, tables, and directives behave exactly as
  the retired hand scanner did. Inline events are ignored. The
  fence-aware pre-pass drops `>` quotes (the old scanner dropped
  them mid-paragraph too), extracts `%% table` directives by
  table sequence number, and errors loudly on `[label]:`
  reference definitions (the stream would swallow them silently).
  Paragraphs break only on blank lines (line arithmetic, never
  newline counting — spans swallow newlines); consecutive `Para`
  blocks are blank-separated by construction, so the emitter
  flushes between them (the one consumption bug the golden test
  caught mid-switch).
- `md_spike.rs`: the frozen hand-scanner oracle beside a thin
  production-backed mapping. Post-switch it runs as the permanent
  cross-check: oracle vs `md::blocks()` on the full corpus
  (141+35+3 blocks, empty diff) plus latent-divergence synthetics.
  If the mapping ever drifts from the hand rules, this reddens
  before the golden does.

### 3.6 `autolayout.rs` — measure floats, suggest `span`/`pos` (M7.1, Phase H — 0.9.2)

Advisory only at the `ikat layout` layer (the weaver auto-applies since 0.13.2 — see below). `suggest_layout`
walks the manuscript exactly the way `convert()` pairs fences
with registry entries (same subset mapping — compat notes instead
of subset errors since 0.13.3 — with lines), measures each float, and returns per-fence
`(span, pos, width)` with a one-line reason carrying numbers.
`--apply` (Python side) rewrites fence attrs. Since 0.13.2 `convert()` auto-applies span/pos/width to inline diagrams (explicit attrs win, each decision noted), caps picture heights, and expands cluster boxes to fit labels — the showcase paper is byte-identical before/after (baseline test), the frozen paper's only delta is the cap string (proven no-op). Since 0.13.3 the subset is warn-and-render (lists to paragraphs, refdef drops, auto captions, figure/footnote handling, unicode fallbacks — every adaptation noted); only unrepresentable characters still fail. Since 0.13.4 host-verified local figures embed as real floats (caption from alt, `fig:localN` labels, `#page=N` support, height cap); since stage R3 the verification itself (stat, format, PDF page count) is `src/document.rs`.

Measurement sources: diagrams scan their own emitted TikZ
(`tikz_bbox` over `(x,y)` numerics — node ids and `axis cs:`
skipped), padded by the `layout::node_box` halves (1.7/0.45) plus
edge-label air; a preset plot has no natural width (it fills
`\linewidth`), so its estimate is the column itself plus a height
from the emitters' measured aspect and the rows they stack outside
the box (under-axis legend, source note, rotated tick labels) — and
it suggests `force` with no `width=`, since a filled plot has nothing
to shrink; tables use row count × `\small` pitch and
widest-cell-per-column × per-char width; precompiled
pictures and external plot PDFs are unmeasurable and keep hand
attrs. Geometry (0.22.0): both readers measure against
`Config::geometry()` → `Geometry{columns, column_cm, textwidth_cm,
textheight_cm}`, derived from `[document] columns`, the class or the
template head (`PROBED_GEOMETRY`, calibrated with
`\the\textwidth`/`\the\columnwidth`/`\the\textheight`) or
`[document] margins`; an explicit `[layout]` key wins. A one-column
document has `column_cm == textwidth_cm` and never gets a `*` float;
a diagram the document declares `wide` keeps the wide span once it
is 1.15× the column. Policy (`[layout]`, new `LayoutPolicy` in `config.rs`):
pre-empt non-lead content over `page_frac` of the text height to
`page`; the section lead is exempt with `lead_bonus_cm` extra
budget; short tables/plots pin `force`, short diagrams sit `here`;
tables over `wide_ratio` × column go `wide`+`top`; `width=`
shrinks for column overflow only (`[scale=f,transform shape]`:
coordinates, node boxes and text scale together), floored by the crowding floor from placed `\node (ID) at`
labels (same-rank pairs, `NODE_CHAR_CM` 0.21 calibrated on the
showcase sequence) and capped at 15% over the fit. Acceptance:
applied to a showcase copy, the engine reproduces the hand layout
(8pp, identical distribution, 0 overfull — Fig 2 `0.57` vs hand
`0.58`, Table 3 `force` vs hand `barrier`).

### 3.7 `render.rs` — PDF pages to images and overview sheets (P2, behind the `render` feature)

The only module that touches a PDF from the outside: `render_pages` writes one
image per selected page (`<stem>-p<NN>.<ext>`, png/webp/jpg) and
`render_overview` tiles the selection onto sheets — raster
png/webp/jpg with a gap, a background and equal sheet sizes, or one vector
N-up PDF with a sheet per PDF page (`FPDF_ImportNPagesToOne`). The shared
`--pages` grammar (`parse_page_spec`: `N`, `N-M`, `N-`, `-M`, `all`, order and
duplicates kept) is pure and compiled without the feature, as are the option
types and the lookup order, so a plain `cargo test` covers the grammar and only
the rendering tests need a library. `src/cli.rs` (`ikat render`,
`ikat overview`) and `src/lib.rs` (`render_pages`, `render_overview`,
`parse_page_spec`) are thin callers: options in, written paths out.

pdfium is a **run-time** dependency, not a build one: `pdfium-render` ships
pre-generated bindings and `dlopen`s the library, so nothing C/C++ is needed to
compile and `cargo test` builds without it. The lookup order is the plan's
(explicit path, `IKAT_PDFIUM`, the executable's directory, the installed `ikat`
package directory, then in **debug** builds only the checkout's
`vendor/pdfium/<platform>/`, and on **Linux only** pdfium's own system search)
and it **binds once per process** — the first call's library wins, which is why
`PdfiumNotFound` arrives as a `RuntimeError` subclass with the places tried in
its message. Since the P2 review the lookup is deliberately closed to
implicit directories: the current directory and its ancestors are never
searched (a downloaded repo's `vendor/pdfium/<platform>/pdfium.dll` must not
load), release builds compile the checkout step out, and Windows/macOS get no
system-library fallback because their loaders' search order includes
attacker-influenced directories (CWE-427). `scripts/fetch_pdfium.py` pins one
`bblanchon/pdfium-binaries` release with per-archive sha256; wheels carry the
library and `pdfium-LICENSE` inside `python/ikat/`, release archives carry them
next to `ikat(.exe)`.

### 3.8 `export.rs` — Markdown to PDF bytes in memory (B0)

The host entry point of `docs/PLAN-BACKEND.md`: `markdown_to_pdf(ExportInput)`
takes the manuscript and `ikat.toml` as text, a `BuildSpec`, optional `.bib`
text and a list of `(relative path, bytes)` assets, and returns
`ExportOutput { pdf, source, notes }`. It is the CLI's build flow
(`cmd_build`) with the file paths replaced by a work dir it makes itself:
the assets are written there, `bib` becomes `refs.bib` (or the spec's
`bib_name`) with its keys as the citation filter, an empty `spec.figure_dir`
points at that directory so local figures resolve, the weave is
`document::build_document`, and the compile is `compile::compile_pdf` with the
caller's engine (`pdflatex` | `tectonic` | `texres`). Always compiled — no
feature gate, no new crate — so a host gets it from a plain `cargo build`.
Asset paths are refused if they are absolute or contain `..`, because a host
must not be able to write outside the directory ikat made, and a failed
compile keeps the work dir and carries its path plus the tail of the engine
log in `ExportError::Compile`; a successful build removes it.

`source` is the whole document the engine was given — the `.tex` for a TeX
driver, the Typst source when the `typst` feature built it — so a host can
save the source of the PDF it just rendered. With the feature on, engine
`typst` takes a second path (§3.9) that shares the asset-name and `.bib`
rules but writes no work dir at all, because the Typst compiler reads from an
in-memory world; without the feature the name is an unknown engine, refused
before anything is written.

### 3.9 `typst_backend.rs` — the second backend (B2)

Behind the `typst` feature (never on by default; nothing in the default
dependency graph pulls Typst, `typst-pdf`, `typst-assets` or `mitex`). Two
halves:

- `ir_to_typst(&[ir::Node], &BuildSpec) -> Result<String, Error>` walks the
  *same* IR the LaTeX emitter walks, one arm per `Block`, and writes one
  single-column template: title block, unnumbered `Abstract` heading,
  `1`/`1.1` numbered headings, a lettered appendix, numbered pages, justified
  paragraphs in Libertinus Serif with New Computer Modern Math. Inline content
  goes through `ir::inline::parse` and a Typst renderer for `Span` — `Text`
  escapes the markup characters (and a run that opens with `1.` gets `1\.`, so
  a paragraph, heading or cell never turns into a Typst list item), `Code` becomes `#raw(…)`, `Math` goes through MiTeX,
  `Strong`/`Emph` wrap, `Cite` renders `@key` with the author prefix kept as
  text, and `[^label]` in a `Text` run becomes `#footnote[…]` from
  `notes::read_fn`. Tables become `#table(…)` (header row repeating via
  `table.header`, alignment from the delimiter row, `spec.table_captions` as
  the caption and `{captionpos}` honoured), code fences become `#raw(…)`
  blocks, display math is converted and set as block math, and
  `#bibliography("<bib_name>.bib")` closes the document when a key was cited.
  Everything the subset cannot set is a **named error at the manuscript
  line**, never a silent drop: a mermaid fence, any registered plot, a
  `{span}`/`{pos}`/`{width}` table directive (placement the template cannot
  honour), a LaTeX skeleton or preamble override, and any math MiTeX cannot
  convert.
- `typst_to_pdf(&str, &[(String, Vec<u8>)]) -> Result<Vec<u8>, String>`
  compiles in memory against a minimal `World`: the fonts `typst-assets`
  bundles (parsed once per process), the caller's files as the whole file
  system, and no package resolver at all — an `@preview` import is an error
  by construction, so the same source compiles to the same bytes on any day.
  Diagnostics come back as the compiler's own text with the `main.typ` line.

This is a spike, not a shipped backend: the go/no-go evidence and the
measurements live in `docs/PLAN-BACKEND.md` §B2 results.

## 4. The Python layer (`python/ikat/`) — a binding

1,002 lines (from 2,611 at the 0.13.7 basis), and none of them decide
anything: every module below either re-exports `_core` names or adapts a
Python type the core cannot see (`Path`, a `BuildSpec` object, a
`KeyError` message). The shapes
that survive are the ones `tests/`, `examples/`, the SKILL.md packs and
`docs/QUICKREF.md` import by path — `ikat.compile`, `ikat.document`,
`ikat.layout`, `ikat.pipeline`, `ikat.preset`, `ikat.registry`,
`ikat.skills`, `ikat.standalone`, `ikat.texenv` — because a port that
renames the surface is an API break, not a port.

- `__init__.py`: the re-export list (`__all__`, 43 names — every name
  v0.13.7 exported; `tests/test_public_api.py` pins them, so the
  package namespace can grow but not silently shrink).
- `compile.py`, `standalone.py`, `pipeline.py`, `preset.py`,
  `texenv.py`: re-exports plus the `Path`/`str` marshalling those names
  take. No `try/except` re-wrap is left anywhere — the core raises
  `CompileError` and `SkillNotFound` itself (§7).
- `document.py`: `BuildSpec`/`BuildResult`/`DiagramEntry`/`LocalFigure`
  are `#[pyclass]` wrappers of `src/model.rs`, and `with_file` is the
  one value-level guard left (it catches a `ValueError` to prepend the
  path the host alone knows).
- `layout.py`: three functions, because `suggest` accepts a `BuildSpec`
  object or a dict while the core takes spec JSON.
- `registry.py`: the `ToolSpec`/`ToolParam` view of
  `_core.registry_json()` and one factory for the 15 tool callables.
- `render.py`: the two render signatures of `docs/PLAN-RENDER.md` §2 plus
  `parse_page_spec`, and the one thing Python knows that the core cannot:
  `Path(__file__).parent`, the installed package directory where a wheel keeps
  its bundled pdfium (§3.7). `PdfiumNotFound` is `_core`'s object, re-exported.
- `cli.py`: the console-script shim (§4.3). Since the P2 hardening it also
  hands the wheel's bundled pdfium to the Rust lookup as `IKAT_PDFIUM`
  (`_bundled_pdfium`) when the environment names none — `ikat.render` passes
  its package directory explicitly, and the console script is the other host of
  the same `cli::run`. `_core.pdfium_library_name()` /
  `_core.pdfium_platform_dir()` keep the platform vocabulary in `src/render.rs`.
- `mcp_server.py`: the FastMCP transport glue (§4.3).
- `skills/__init__.py`: `InstallResult`, `default_destinations`, the
  `install` mapping — and `SkillNotFound`, which is `_core`'s.

### 4.1 `pipeline.py` — fences, spans, floats

`pipeline.py` is a pure re-export surface (stage R1 of
`docs/PORT-TO-RUST.md`): `extract_fences`, `weave_fragment`,
`Element`, `figure_env`, `resolve_span`, `resolve_pos` and
`config_spans` are `_core` names, and the module keeps only the
docstrings and the public spellings. The logic lives in
`src/pipeline.rs`: `extract_fences` splits the manuscript;
`weave_fragment` maps each fence to an `Element` (`_core.Element`,
so the attribute names `span`/`pos`/`width`/`captionpos` stay
public). Span resolution is a three-level cascade — toml kind
default, fence attribute, explicit call-site argument — with
`picture` falling back to `diagram`. Position resolution
(`resolve_pos`) mirrors it against `[floats]`. `figure_env` chooses
`figure` vs `figure*` plus width, and refuses the illegal
combination (wide + `here`/`force`) as a build error with the fix
attached.

There is one attribute parser (`pipeline::parse_attrs`): the
fragment path (fence info lines) and the document path (`convert`,
`%% table`, plot attrs) share its rules, its width rule and its
message table, and differ only in two pinned policies —
substring key lookup (so `pos=` also matches inside `captionpos=`)
plus unknown-key tolerance on the fragment path, exact `k=v` tokens
with the caret/echo/line context on the document path. Both
behaviours are frozen in `tests/fixtures/port/`, so the two modes
cannot be merged without changing output; the rules behind them no
longer exist twice.

### 4.2 `document.py` — the build spec and the paths

`BuildSpec` is the whole build in one object — a `#[pyclass]` over
`src/model.rs`'s serde struct since stage R2, so the API, `--spec` files
and MCP `spec_json` share one schema and one set of defaults: `diagrams`
(keyed caption registry), `plots` (keyed captions) + `plot_dir` +
`plot_insert_before` + `plot_attrs` (per-plot span/pos tuning),
`table_captions` + `table_specs` (per-table colspecs),
`title_thanks`/`author`, plus the full author front matter
`authors`/`affiliations`/`author_affils` (M7.10: composed in
doc.rs into one wrapped `\parbox` with numeric superscript marks,
lines broken with `\endgraf` because `article`'s `\author` is not
`\long`; legacy scalar author keeps byte parity when `authors` is empty),
`bib_name`/`bib_style`/`bib_keys`
(derived from the `.bib` via `--bib`, never frozen; since 0.22.0
`bib_name` defaults to the `.bib` file stem and the file is staged
into the outdir, so `\bibliography{refs}` resolves),
`graphicspaths`, `preamble_override`/`preamble_append`/`skeleton`.
Every text input (md/toml/spec/`.bib`, stdin, the string APIs, MCP)
passes `unicode::strip_bom` first, so one leading U+FEFF is ignored.
`spec_from_dict` is the one constructor; `to_json` round-trips
it for `--spec` files. Registries are hand-owned — the spec, not
the markdown, names captions — so renaming a caption cannot
desynchronize the document. `build_document` is `_core`'s (the
`convert()` of `src/document.rs`, returning a `BuildResult`: title,
body, full tex, counts). Template helpers (`list_templates`,
`template_path`, `template_preset`, `list_skeletons`) serve the
CLI, MCP, and headsproof alike; `template_path` returns a `Path`, and
its "no ikat template" message is the one error text still formatted in
Python — the available-names list is a Python-shaped message.

`with_file(path, head_path, fn, *args)` — the host-side half of the
error contract (§7) — is the last piece of logic in the module: it
catches a core `ValueError` and prefixes the path (or the head path the
template errors belong to) that the host alone knows.

### 4.3 `compile.py`, `texenv.py`, `standalone.py`, `cli.py`, `registry.py`, `mcp_server.py`

- `compile.py`: `compile_pdf(workdir, main, ensure_packages, engine)`
  wraps `_core.compile_pdf` (`src/compile.rs`), which drives
  `pdflatex`+`bibtex` passes, or the tectonic cascade (embedded
  binding on Linux feature builds, else the binary with
  `--keep-logs`), or texres (one binary, all passes + BibTeX to
  convergence), raising `CompileError` with the log tail instead of a
  return code. `ensure_packages=True` gates the build on the texenv
  probe (no-op for texres). The module re-exports `CompileError`
  (created in `src/error.rs` since R6) and `tex_for_tectonic`.
  Deliberately excluded from MCP (workdir-bound, minutes-long) —
  drive it from the CLI.
- `texenv.py`: `check` (report) / `ensure` (install + re-probe)
  are re-exports of `src/compile.rs`, which owns the one
  `kpsewhich` probe and the one `tlmgr install`; failure carries
  the manual texmf-install recipe and the MiKTeX Portable
  fallback. `probe` keeps its one line: the core returns
  `(file, found)` pairs, the Python name a dict.
- `standalone.py`: `fence_to_tikz` (`mermaid`|`chart`, the chart
  body may be a preset path), `wrap_standalone` (minimal
  `[tikz,border=5pt]{standalone}` plus the `tex_requirements` set
  `doc.rs` already computes) and `compile_standalone` (mkdir,
  write `fig.tex`, drive `compile_pdf`) are all `_core` calls
  since stage R3. MCP gets the source only (`standalone_figure`),
  never the binary.
- `cli.py`: since stage R4 a ~160-line shim over `src/cli.rs`. The
  argument tree (`build weave layout check templates template
  skeletons skeleton flowchart barchart lineplot standalone skills
  version help`, plus `skills list|show|install`, plus `mcp` in an
  `mcp` build), the subcommand bodies and their output are the crate's:
  `_core.cli_main(argv)` is the same `pub fn run` the native
  `[[bin]] ikat` calls, so the wheel and the binary cannot drift. Two
  hosts, one seam — `CliIo` is process stdio for the binary,
  `sys.stdout`/`sys.stderr`/`sys.stdin` for the extension module. Plot
  commands take a JSON payload (file or stdin) with an optional
  `--legend` override. Stdio is UTF-8 either way: `cli.py` reconfigures
  the Python streams, `src/console.rs` writes `WriteConsoleW` on a
  Windows console. The shim keeps three things Python still owns — the
  UTF-8 stdio fix, `build_parser()` (the argparse *view* of
  `_core.cli_spec()`, generated from the clap tree for the R0 help
  fixture and the skill drift tests), and `ikat help`, whose registry
  JSON comes from `src/registry.rs` (the native binary's
  `ikat help --json` calls the same `cli::tool_definitions_json()`).
  `ikat mcp` is a `#[cfg(feature = "mcp")]` verb and the wheel is built
  without that feature, so the pip CLI's tree — and the `cli_help.txt`
  fixture rendered from it — is unchanged.
- `registry.py`: the view of `TOOL_REGISTRY` — the 14 agent tools as
  data. The table itself is Rust since stage R5 (`src/registry.rs`:
  specs as serde data, `schemars` argument schemas from typed structs,
  `serde_json` validation, dispatch into the library);
  `execute_tool(name, arguments)` is `_core.call_tool` and
  `llm_tool_definitions()` is the Rust rendering. One source of truth;
  the MCP server renders from it and the drift tests pin the skills to
  it. The 15 callables are one factory over the same specs (stage R6),
  so a tool cannot exist in the schema and not in the module.
- `mcp_server.py`: ~100 lines of FastMCP transport glue over
  `_core.registry_json()`: signatures, docstrings, return types and
  annotations are rebuilt per spec, and every call routes through
  `_core.call_tool`; the four bundled skill packs serve as `skill://…`
  resources. The surface tests pin the tool list, the schema fidelity,
  the annotations, and every command/tool/API name the skills teach —
  the skill files cannot rot. `tests/test_mcp_stdio.py` drives this
  server over a real stdio session; `tests/cli_binary.rs` speaks MCP to
  `ikat mcp` in an `mcp` build.

## 5. Spanning model

Two-column classes (`IEEEtran`, `acmart`, …) distinguish `figure`
(one column) from `figure*` (both). ikat resolves per element:

`ikat.toml [spans]` kind default → ```` ```mermaid {span=…} ````
fence attribute → explicit call-site argument.

Defaults (`diagram = "wide"`, `plot/table = "column"`) encode the
lesson from the Macrame paper: flowcharts need text width, data
graphics hold a column. The showcase paper proves the mix: a wide
pipeline diagram, a column float-resolution diagram, column plots,
and a `table*` token contract — all in one document.

## 6. Templates and skeletons

Level 1 (`preamble_file`) replaces everything before
`\begin{document}`; ikat validates the replacement carries a
`\documentclass` and every package the body provably needs, and
`preamble_append` splices extra lines before
`\begin{document}`. Nine shipped heads cover arXiv, 1/2/3-column
articles, IEEE, ACM, LNCS, Elsevier, APS — each with its
`bib_style` + toml preset, each compile-proven with abstract +
TikZ + table and PDF text verification.

Level 3 (`skeleton`) replaces the whole document. Token contract:
`{{body}}` and `{{bibliography}}` exactly once each
(`{{bibliography}}` waived when `bib_name` is empty, for biblatex
skeletons), `{{abstract}}` exactly once when the manuscript has
one (the whole woven env, honoring
`abstract_before_maketitle`). Unknown and duplicate tokens are
errors; `%` comments are invisible to both counting and
rendering, so skeletons can document themselves.
`skeleton-plain.tex` (article + tokens, `placeins`/`float`
preloaded) is the starting point. Validation scans the whole
skeleton for package needs — the generated tail's assumptions do
not leak into custom documents.

## 7. Strictness catalog (M4.1 closed, Phase F — 0.8.0)

Fail-fast sites, each with a test: unknown mermaid statements,
missing edge targets, empty diagrams; ragged plot series;
dangling citation keys; unknown template/skeleton tokens and
duplicates; template heads missing class or packages; wide floats
with `here`/`force`; unknown float attrs or keys; unknown legend
words; `--bib` keysets that exclude a cited key; reference
definitions; bullet/ordered list markers; raw non-ASCII outside the
transliteration table and Latin pass-through (Greek/symbols raise
with a replacement hint); router exhaustion; subgraph/composite
nesting. Emphasis spanning math is supported, not rejected. The
doctrine: nothing fails in a TeX log that could have failed in
Rust or in the wrapper.

Errors are `src/error.rs::Error { msg, line, col, echo }`
(`--help` never needed: the message IS the documentation):

- `line` is 1-based in the relevant source — manuscript lines
  for scanner/diagram/table errors (fence bodies resolve as
  `fence line + row`; `md.rs` blocks carry original numbers
  across pre-pass deletions), head-file lines for template
  errors, snippet-relative for direct API calls. `line == 0`
  means no manuscript line applies (JSON/TOML data errors:
  ragged series, preset shapes, config values) — the `--> line`
  part is then omitted, never rendered as `0`, and the echo
  (offending shapes/values) carries the context.
- `col` is `Some` where the grammar knows the token span
  (attr keys, direction words, edge stop positions, template
  token braces, citation keys, the `titlesec` word) and the
  renderer adds a `^` line in character columns — including
  through leading whitespace (the classic off-by-indent is
  pinned by test). Elsewhere `col` stays `None`: absence of a
  caret is never a failure, only missing precision.
- `echo` is the offending source text — raw lines (indent
  kept) so carets align under it.
- The Display string crosses the PyO3 boundary unchanged; the
  *class* is decided once, by `src/error.rs::ErrorKind` (stage R6):
  `Data` → `ValueError`, `Compile` → `CompileError` (a
  `RuntimeError`), `Skill` → `SkillNotFound` (a `KeyError`),
  `NotFound` → `FileNotFoundError`, `Io` → `OSError`. The two named
  classes are `create_exception!` types exported from `_core` and
  re-exported at their historical paths (`ikat.compile.CompileError`,
  `ikat.skills.SkillNotFound`), so `except CompileError` and
  `pytest.raises(...)` clauses are unchanged and no Python wrapper
  re-wraps a Rust marker. The class never changes the text: the CLI
  prints the rendering verbatim, MCP returns it as the error text.
- The host is the only layer that sees paths, and
  `src/error.rs::with_file` (reached through `document.with_file`)
  upgrades the error to `file:line: message` (template/skeleton lines
  resolve against the head file, everything else against the md;
  line-less errors become `path: message`).

## 8. Testing and CI

Five layers: `cargo test` (unit + golden-paper byte parity +
spike diffs + the native binary's end-to-end runs, including MCP
`initialize`/`tools/list` over stdio in an `mcp` build), pytest
(end-to-end weaves, surface pinning, float/skeleton/template suites,
and `tests/test_error_classes.py` for the exception classes), compile
proofs (`plotproof`, `floatsproof`, `headsproof`, `skelproof`,
`tectproof` — each compiles real TeX and verifies PDF content, not just
exit codes), and the showcase paper (`examples/ikat-paper/`, a 7-page
paper about ikat built by ikat: the release demo and the composition
proof). `tests/fixtures/port/` is the fifth: the R0 oracle that
recorded the Python layer's bytes before the port and still diffs
`generate.py --check` (11/11) against the Rust implementation.
`.github/workflows/ci.yml` runs cargo + pytest on
ubuntu/windows/macos and rebuilds the demo + showcase on real
TeX Live, failing on any undefined citation. `release.yml` gates
tags on version equality and publishes PyPI wheels, crates.io and the
native binaries (`--features cli,mcp`) in parallel.

## 9. Roadmap

The plan of record is `docs/ROADMAP.md` (status, engine ladder,
watch items, non-goals); the shipped history is
`docs/CHANGELOG.md` (per-version, derived from commit messages
- minors combined up to v0.10.0). Done: pipeline parity + golden master (M1,
M4.4), floats (M5.1), skeletons (M5.2), CLI/MCP/surface parity
(M4.2, M4.8), legend auto-placement (M2.4), CI + release
workflows (M4.2b), preset loader + regen harness (M2.1, M2.2 —
Phase A, 0.3.0), layout + heading guards (M3.4, Phase D —
0.6.0), parser switch (M5.4, Phase E — 0.7.0), line-numbered
errors (M4.1, Phase F — 0.8.0), tectonic hardening (M4.10,
Phase G — 0.9.0), auto-layout (M7.1, Phase H — 0.9.2/0.10.0).
After them: author front matter + opt-in collapse (M7.10/
M7.10b — 0.10.14/0.10.15), the Linux-gated tectonic embed
CI-exercised on ubuntu (0.11.1), and texres as the third engine
via its binary cascade (0.11.2). The Rust port (`docs/PORT-TO-RUST.md`,
stages R0–R6 — 0.14.0 → 0.20.0) then moved every computable rule into
`src/` and left Python as the binding described in §4; R6 closed with
the error classes in Rust, the Python leftovers gone and `ikat mcp` in
the native binary. No open milestones; the next engine step (in-memory
texres embed) is analyzed in the ROADMAP watch item.
