# ikat — Quick Reference

**v0.23.0 · md → tex/pdf pipeline, Rust core + thin Python**

## Showcase paper

[Read the exported ikat paper (PDF)](../site/assets/ikat-paper.pdf). Its [Markdown source and build instructions](../examples/ikat-paper/) are also in the repository.

## Install & build

```bash
pip install ikat                     # users: published wheel (add "ikat[mcp]" for the MCP server)
# contributors, from source:
uv venv .venv && uv pip install -p .venv maturin pytest "mcp>=1,<2"
VIRTUAL_ENV=$PWD/.venv maturin develop   # builds ikat._core in place
cargo test                               # Rust tests (add --features cli,mcp,render for all)
cargo test --features typst --lib typst  # the experimental Typst backend (slow first build)
.venv/Scripts/pytest tests/              # pytest (pytest tests/ elsewhere)
```

## CLI (`ikat`)

```bash
ikat build DOC.md --toml ikat.toml --outdir out [--spec S.json] [--bib R.bib]
     [--author NAME…] [--affiliation INST…] [--author-affil A:N[,N…]]
     [--authors-max N]
     [--engine pdflatex|tectonic|texres] [--bib-style B] [--ensure-packages] [--no-pdf]
ikat weave DOC.md --toml ikat.toml --spec S.json [--bib R.bib] [--author NAME…]
     [--affiliation INST…] [--author-affil A:N[,N…]] [--authors-max N] > doc.tex   # no TeX needed
# build/weave without --author warn on stderr (placeholder author); stdout/exit codes unchanged.
ikat check DOC.tex [--install] [--verbose]                   # exit 1 if missing
ikat templates | ikat template NAME [--show-preset]
ikat skeletons | ikat skeleton skeleton-plain
printf 'graph TD\na[x]-->b[y]\n' | ikat flowchart -
echo '{...}' | ikat barchart - [--legend WORD] [--width W]   # JSON payload, stdout tikz
echo '{...}' | ikat lineplot - [--legend WORD] [--width W]
ikat standalone FIG.md --out fig.pdf             # one mermaid|chart fence → PDF
ikat render PAPER.pdf [--pages SPEC] [--format png|webp|jpg] [--dpi N]
     [--width PX] [--quality N] [--out DIR] [--pdfium PATH]   # one image per page
ikat overview PAPER.pdf [--pages SPEC] [--per-sheet N] [--cols C]
     [--format png|webp|jpg|pdf] [--tile-width PX] [--gap PX]
     [--background COLOR] [--quality N] [--out FILE] [--pdfium PATH]
ikat layout DOC.md [--toml T] [--spec S.json] [--json] [--apply]  # no TeX needed
ikat skills list | show ikat-cli | install [--dest DIR…] [--project] [--skill N…] [--force]
ikat help [--json] [COMMAND]          # command list, or one command's flags
ikat version
```

`barchart` payload: `title ylabel group_labels series_names values mins maxs`
+ optional `log_y refline:[x0,x1,y,label] legend width`.
`lineplot` payload: `title xlabel ylabel xs names yss errs` + optional
`legend width`.
`--preset FILE|-`: benchmark JSON instead of a payload (`kind bar|line`,
`series_names` shared; bar adds `group_labels values mins maxs`, line adds
`xs yss errs`; optional `legend width footnote`). Python: `load_preset(path_or_json).
`--width fill|0.2..1.0`: `fill` (default) emits `width=\linewidth`, so the
axis fills the float after reserving the y label and tick labels; a fraction
pins a narrower axis.

### PDF pages (`render`, `overview`)

pdfium is loaded at run time (bundled in the wheel and next to the release
binary; `python scripts/fetch_pdfium.py` in a source checkout). `--pages` is
1-based and shared: `1`, `1,3-5`, `8-`, `-3`, `all` (default), duplicates
rendered twice.

`render` writes one image per page (`<stem>-p<NN>.<ext>`, `-p` padded to the
page count's digits) and prints one written path per line. `--format` png
(default) / webp (lossless) / jpg; `--dpi` (150) and `--width PX` are mutually
exclusive; `--quality` is jpg only; `-o DIR` defaults to
`<pdf dir>/<stem>-pages/`.

`overview` tiles pages onto sheets: `--per-sheet N` splits the selection
(`stem-01`, `stem-02`, …), `--cols C` fixes the grid width (default
`ceil(sqrt(per-sheet))`), `--tile-width` (400) and `--gap` (16) set the raster
geometry, `--background white|transparent|#rrggbb`, and `--format pdf` writes
one vector N-up file instead (a PDF page per sheet). `-o FILE` defaults to
`<pdf dir>/<stem>-overview.<ext>`.

Missing library → `PdfiumNotFound` (exit 1 / `RuntimeError`), message listing
the places actually tried. The lookup is exactly: `--pdfium`, `IKAT_PDFIUM`,
the executable's directory, the installed package directory, then — debug
builds only — the checkout's `vendor/pdfium/<platform>/`, and on Linux only
pdfium's own system search. The current directory is never searched, so a
downloaded repo's `vendor/pdfium/...` is not loaded. In a source checkout run
`python scripts/fetch_pdfium.py` and set `IKAT_PDFIUM=vendor/pdfium/<platform>`
(the wheel-layout alternative: `python scripts/fetch_pdfium.py --dest python/ikat`).

## Legend keyword

`auto` (default) → `below` → `top-left` `top-right` `bottom-left`
`bottom-right` → `outside-right`. Anything else is a build error.

`auto` tries inside corners in TL, TR, BR, BL order at the legend's
*measured* size, testing each box against the drawn data (line +
error-bar segments; bar slots to the whisker top, log-mapped; refline;
the refline label) and falls back below when all four are occupied. The
refline label takes the first free slot along its line — above it at
either end, then a shelf above the bars it would cross — so labels,
legend, bars and whiskers never overlap. Inside corners cannot touch
axis labels; the below row's drop follows the longest rotated tick
label.

## Diagram subsets (all through `flowchart_to_tikz`, header dispatch)

| grammar | covered | errors |
|---|---|---|
| `graph TD/LR/...` | directions TD/TB/LR/RL/BT; nodes `[]` `{}` `{{}}` (dark bar) `([])` `[[]]`; edges `-->`, `<-->` bidir, `---`, `==>` with `\|label\|` (quoted ok); `&` fan-in/out; chains, `;`, `%%`, `<br/>`; `subgraph ID [title]`…`end` (nesting errors); multi-parent takes max(parent)+1; crossing edges reroute (exhaustion errors) | other directions/shapes, styling, dotted edges |
| `sequenceDiagram` | `participant`/`actor` (+ `as` labels); `->>` solid, `-->>` dashed; `alt`/`else`/`opt`/`end` boxes | `loop`/`par`/`Note`/self-messages, anything else |
| `stateDiagram-v2` | `[*]` endpoints; `A --> B [: label]`; `state "Label" as Name`; one composite level | nested composites, `direction`, notes |

Layout: flowcharts layered BFS; sequences one row per message;
states reuse the flowchart placer (layout first, boxes second).
One box model everywhere: width from the widest label line, height
from the real line count, group frames measured from member boxes
and treated as obstacles — the title band follows the title, and the
title takes a corner no edge enters (top for a frame whose edges
leave downwards, otherwise the bottom band). Siblings are separated
across a rank and ranks along it on their real heights plus 0.4cm of
air, with room for an edge label only where a label actually sits;
a dark fill (`{{}}`) carries light text on every line.

## Float attributes (per element)

Diagrams/plots take `{...}` on the fence; tables via `%% table {...}`
on the line above.

| attr | values | default |
|---|---|---|
| `span` | `column` \| `wide` | `[spans]` per kind (`diagram` wide; plot/table column) |
| `pos` | `top` `bottom` `both`(`[!tb]`) `page` `here` `force`(`[H]`) `barrier` | `[floats] pos_default` (`top`) |
| `width` | fraction (`0.8`) or TeX length (`5cm`) | span width |
| `captionpos` | `top` \| `bottom` | figures bottom, tables top |

Hard errors: `figure*` + `here`/`force`; unknown attrs/keys.
Wide+bottom loads `dblfloatfix`; `force`/`barrier` load
`float`/`placeins` (or the template must carry them).

Display math fills its own paragraph as one `$$...$$` span (M7.8):
the weaver emits `\[...\]` (`\tag{N}` rides inside, from the
exporter's `$$tex \tag{N}$$`). Width is decided by a TeX-calibrated
estimator (`src/mathwidth.rs`: glyph widths probed at 10/7/5 pt,
the class-glue table with previous-atom tracking, zero glue in
script styles, stacked script max, column-aligned matrices). A span
wider than the column
takes a full-width `strip` (cuted); wider than the full measure
breaks BEFORE top-level `=`/`+`/`-` into left-aligned `aligned`
rows (the relation opens the continuation, original style; matrix
spans split into one strip per piece instead — `&` is illegal in
`aligned`). Whole-paragraph only: stray `$$`, empty spans, alien
environments, and unbalanced braces are hard errors.
Fraction `width` scales the whole picture: the weaver injects
`[scale=f,transform shape]`, so node boxes and their text shrink with
the coordinates. Without `transform shape` the boxes keep full size,
collide and overflow the float — never write `[scale=…]` by hand.
`[floats]` tuning (fractions, counters, `barrier_sections`,
`barrier_before_refs`) emits only when non-default.
`[tables]` owns the fit knobs. The order is fixed, smallest step
first: the single `\columnwidth` (`\small`), then a wider span
across text columns (`table*`, `\dimexpr2\columnwidth+\columnsep`
on a 3-column class), each stepping `\small` -> `ootnotesize` ->
`\scriptsize`; then a real landscape page (`pdflscape`'s
`landscape` environment, `[p]`), which reads correctly in a viewer;
and only then a split across page-sized floats with the header
repeated. A table is never rotated as a single float and never set
wider than the span it needs.
`compact_tables` (default off) runs the font ladder even when
nothing overflows; `landscape` (default on) allows the landscape
rung; `span_steps` (default on) steps through intermediate
multi-column spans; `arraystretch` (default 1.12) sets the row air.
Every level emits its own small padding — `\arraystretch`,
`\extrarowheight` 1pt, and `	abcolsep` 7pt / 4pt / 3pt — so rows
breathe without turning airy, and the caption lives in a `minipage`
of the table's own width so it wraps to the table instead of
setting it. Caption spacing is part of that shape, not the class's:
both `\abovecaptionskip` and `\belowcaptionskip` are zeroed inside
the box (local only) and one `\vspace{0.75\baselineskip}` sits
between the caption and the rule it faces — below a top caption,
above a bottom one. A class's convention cannot be trusted for that
gap: `article` puts 10pt *above* a top caption and 0pt below it,
which set the caption straight on the `\hline`, and IEEEtran swaps
the two for tables. Since 0.22.0 every table whose column spec
ikat writes (no `table_specs` entry) gets a spec derived from its
cells: ragged-right `>{\raggedright\arraybackslash}X` columns,
`\hsize` weights from the p90 cell width summing to the X count,
`l`/`c` for short id/number columns, and a floor so no column is
narrower than its widest unbreakable word (a table too wide for its
span keeps the equal split). Math cells are measured from their
rendered atoms, not their source characters, so a `$...$` cell is
not one unbreakable token. Explicit `table_specs` win (a spec with
no `X` is reported as leaving the span unfilled). Every decision
lands in `BuildResult.notes`, and the note names the page that is
emitted; the auto-layout notes name the opt-in (`compact_tables`)
only when a table sets tight at its declared span and the build has
not already taken that rung.
`barrier_before_refs` (default off) flushes pending floats ahead
of `\bibliography`: without it, end-queued floats spill into/past
`References` (bio-medsea's Figs 7-14 landed after it). Opt-in so
default weaves stay byte-identical; needs `placeins` (auto-added
to generated heads, required in skeletons/overrides).

## Auto-layout (`ikat layout`, M7.1)

Advisory, not automatic: measures every float and suggests
`span`/`pos`/`width` with one-line reasons carrying numbers.
`--apply` rewrites mermaid-fence and `%% table` attrs in place;
plots are report-only (they ride `plot_attrs`, owned by the caller).
Strict-subset and registry errors propagate with manuscript lines —
a file that cannot weave cannot be measured.

### Weave-time auto-adapt (0.13.2, tables 0.13.6)

`build`/`weave` auto-applies the advisor to inline mermaid
diagrams: measured geometry fills un-set `span`/`pos`/`width`
(narrow goes column, tall takes a dedicated page, column
overflow shrinks above the label-crowding floor, and a diagram
the document declares `wide` keeps the text width once it is
1.15 × wider than the column). Both readers measure the
*document's* geometry — the `[layout]` numbers when set, else the
class/head/`[document] margins` — so a one-column `article` is no
longer measured against an IEEE column and never gets `figure*`.
Picture-mode (external PDF) figures get an unconditional height cap
(`[width=W,height=0.85\textheight,keepaspectratio]`, via
`[floats] figure_max_height`) — tall PDFs scale instead of
clipping. Subgraph boxes expand to fit long labels; routing
clearance widens past the default for them. Explicit fence
attrs always win and stay silent; every applied adaptation
reports into `BuildResult.notes` (stderr on the CLI, e.g.
`mermaid fence #2: tall diagram ... -> dedicated page`).
`[layout] auto_adapt = false` restores hand-only behavior.
Plots are untouched (bounded axes; frozen track). Tables get a
height ladder since 0.13.6: the wrapped height is estimated per
level (real `\baselineskip` pitch), `\small` → `\footnotesize`
→ `\scriptsize` step down, a table that only fits at text width
is promoted to `table*`, and one too tall for any page is split
across page-sized floats with the header repeated and the number
continued (`Table N (continued)`). Cells whose longest
hyphen-separated fragment cannot fit the column at any size
promote too, instead of printing on top of the next column. A
table that already fits is untouched, byte for byte. The
showcase paper is byte-identical since 0.13.2 for figures; the
0.13.6 table pass regenerated it once (58 → 1 overfull box,
page count unchanged) and it is pinned again by
`tests/test_paper.py`.

Policy (`[layout]` knobs, geometry derived from the document): short
tables and
plots pin with `force` ([H] prints at the paragraph); short
diagrams sit with `here` (fail-soft `[h]`→`[ht]`); tall diagrams
take a dedicated `page` — non-lead content taller than
`page_frac` (0.6) of the text height is pre-empted there before
any other test. A section's lead diagram is exempt and gets
`lead_bonus_cm` (1.0) extra in-flow budget instead — section
starts land near fresh columns. Tables wider than `wide_ratio`
(1.25) × the column go `wide`+`top` — unless taller than the
page-top budget (`top_frac` (0.7) × text height): `[t]` cannot
legally hold those, so they take a dedicated `wide`+`page`
instead of queueing toward the document end (a 41-row table
piled three pages at the end until this rule). Column tables
taller than the text height go `page` too (`[H]` would blast
through the page bottom). The third and later `wide` floats
since a section heading earn a spread-the-fences note — page
tops queue behind each other. A diagram the document declares
`wide` (`[spans] diagram`, or a fence `span=wide`) keeps its span
as soon as it is 1.15 × wider than the column: it goes `wide`+`top`
(or `wide`+`page` when too tall for a top) instead of being shrunk
into one column. `width=` shrinks for column
overflow only, never for height (a shrunken diagram is still a
small diagram), floored by a crowding
floor measured from placed node labels (`NODE_CHAR_CM` 0.21,
same-rank pairs) and capped at 15% over the fit (flagged when
capped). The emitted `[scale=f,transform shape]` scales node text
with the coordinates, so a shrunk diagram does not overflow its
span. A `wide` float declared after `late_wide_lines` (15)
prose lines earns a move-the-fence note — page-top floats declared
late strand trailing pages; the engine advises, never reorders.
A `wide`+`top` float with fewer than `tail_lines` (6) body prose
lines remaining takes a dedicated `page`: no downstream tops are
left (it would pile at the end), and a still-pending float meeting
`\FloatBarrier` ejects the column — the placeins eject strands a
half-empty column behind it. Float pages never strand columns.
Skipped in prose-free manuscripts (B1 stubs carry no discussing
text, so their pins stay exact).
External graphics (precompiled diagrams, plot PDFs) keep
hand attrs: size unknown. Geometry: `column_cm`/`textwidth_cm`/
`textheight_cm` are derived from the document when the keys are
absent — `columns`, the class/head (probed with `\the\textwidth` /
`\the\columnwidth` / `\the\textheight`: `article-1col` 16.51/16.51,
`article-2col` 17.78/8.71, `article-3col` 18.54/5.95,
`ieee-conference` the calibrated 17.8/8.9, `acm-sigconf` 17.79/8.48,
`aps` 17.92/8.65, `elsevier` 13.71/13.71, `springer-llncs`
12.2/12.2, a template-less `article` 12.65 one-column and
16.48/8.07 with `twocolumn`), or `[document] margins` for a head
nothing probed — and an explicit `[layout]` key always wins. In a
one-column document `column_cm == textwidth_cm` and no `wide`
float (`figure*`/`table*`) is ever suggested or emitted; the
diagram shrinks to the fit even below `min_width`. Rest of the
table: `caption_cm` 1.0,
`here_max_cm` 7.0 (showcase-calibrated), `page_frac` 0.6,
`min_width` 0.4, `late_wide_lines` 15, `top_frac` 0.7 (the LaTeX
`topfraction`/`dbltopfraction` default), `tail_lines` 6.

Markdown subset notes (the parser is CommonMark-shaped; missing
pieces degrade with notes, never silently): line-starting
`[label]: ...` reference definitions drop with a note (write links
inline); bullet/ordered lists (`- `, `* `, `+ `, `1. `, `1) `) render
as paragraphs with one note per run (bullets strip, numbers stay);
captionless tables take an automatic `Table N` with a note — the
number is LaTeX's own (`\caption{}` under the float's label, so the
caption never repeats it); remote
`![alt](url)` figures render as alt-text, alt-less images drop, all
tallied into one figures note; local `![alt](path)` embeds as a
real float when host-verified (exists, PDF/PNG/JPG, single-page or
`#page=N`; caption from alt, `fig:localN` label, height cap) —
missing/wrong-format/multi-page targets degrade with precise notes
(`figure_dir` overrides the base dir; pre-fill `local_figures` to
register bridge downloads); `[^l]` footnotes become `\footnote`
(definitions are collected in the prepass); `<sub>` / `<sup>` become
`$_{}$` / `$^{}$` chemistry; `~~~` fences, indented code, HTML
blocks, setext headings, and H4+ feed their raw lines as paragraph
text (as the old scanner did); `>` quote markers are dropped
without breaking paragraphs.

Unicode gate (fail-fast only for unrepresentable characters, never in the TeX log): the heads are pdflatex
+ `inputenc`/`lmodern`/`textcomp`, so any non-ASCII character outside
the transliteration table fails the weave with `file:line:` + caret
naming the character (U+ code) and its replacement (Greek hints like
$\lambda$ for λ). The table covers § — – … ≈ ∅ ≤ × → ≥ µ
sub/superscripts ₀₁₂₃ₙᵢ ³ and ✓ ○ ◐ †; the fallback table covers smart quotes (``...'' ligatures), U+2212 minus, legend symbols (ASCII art or base-LaTeX math), subscripts ₄–₉, superscripts
⁰⁴⁵⁶⁷⁸⁹ⁿ⁺⁻⁼⁽⁾ (runs collapse: `10⁻⁵` → `10$^{-5}$`), and the math
symbols ∂ ∇ ∏ ∀ ∃ ∈ ⊂ ∪ ∩ ⊗ ⊕ ⊥ ∼ ∝ — applied fallbacks aggregate into one `unicode fallbacks:` note; raw Latin accents
(Böhlen, Šafařík) pass through via `inputenc`. Applies to body text,
headings, captions, table cells, display math, author names, plot
labels, and inline/standalone diagram labels (precompiled diagram
PDFs are external — their labels never reach TeX). Manuscripts are
ASCII + Latin accents + table, never raw symbols. Greek auto-maps
(λ → $\lambda$ in text, \lambda in math; omicron → plain `o`). Combining marks
fold after ASCII bases (`n` + U+0302 weaves as n-circumflex; ẑ/Ẑ map to
caron-z); inside `$…$` and display math they fold to the math accent
(`n̂` → `\hat{n}`, `ñ` → `\tilde{n}`), and a mark with no atom to
accent (`+̂`) still fails with the exact replacement hint.

Emphasis may span `$…$` math: `**$P(z)$ depends on $n(z)$**` emits
`\textbf{…$…$…}` (valid LaTeX) instead of literal stars.
Display-math numbering rides inside the span as `\tag{N}`
(`$$… \tag{12.1}$$`); trailing `(12.1)` after the span is not in
the subset. The only display-math environment is `matrix` — write
`pmatrix` as `\left( \begin{matrix} … \end{matrix} \right)` and
`cases` as `\left\lbrace \begin{matrix} … \end{matrix} \right.`.

Publish-ready default: the fallback author is a placeholder handle —
pass real `--author` names (or spec `authors`) before publishing.

`[typography]` text-flow guards (default ON). One
`\AtBeginDocument` hook sets `\clubpenalty`, `\widowpenalty`,
`\displaywidowpenalty` and `\@clubpenalty` to 10000 (the last one
matters: `\@afterheading` restores `\clubpenalty` from it after the
first paragraph of every section), pins `\intextsep` to one baseline
with no shrink (in-text floats keep the same gap in every class) and
turns on `\raggedbottom` — a flush-bottom two-column class otherwise
stretches every rubber skip in a short column, which is what put a
50pt void under a heading. `\ikatkeep{min_lines+1\baselineskip}`
before every section measures `\pagegoal-\pagetotal` and forces the
break when the heading plus `min_lines` (2) body lines do not fit:
no rubber glue, so no void, and it still holds under
`\raggedbottom` (where needspace's `-100` bidding loses to a free
break). Section headings are set ragged right where the class
justifies them: `\@hangfrom` (the kernel hook every `\@sect` runs
after its style hook) appends `\raggedright` unless the style left
`\leftskip` with stretch or an indent, so IEEEtran's centred
headings and indented ones keep their style. Kill switches:
`keep_with_next = false` (no guards, no reservation),
`ragged_bottom = false` (class's flush bottom back).
Never load `titlesec` under an IEEE class — it breaks sectioning and
`ikat check` / `validate_template` reject it; the built-in guards
are the replacement.

Error format: `path:line: message` + echo (+ `^` caret where
the grammar knows the token). Manuscript lines for content
errors, head-file lines for template/skeleton errors, no line
part for data errors (ragged JSON series etc. — the echo
carries shapes/values). String-API errors keep the Rust
rendering (` --> line N`) verbatim.

## Citations

A citation in the Markdown is an inline code span inside brackets:

| Markdown | `.tex` |
|---|---|
| ``[`k1`]`` | `\cite{k1}` |
| ``[`a`, `b`]`` | `\cite{a,b}` |

The key (not the path, not the entry title) is what goes into
`\cite`, and the key set comes from the `.bib`: `--bib refs.bib`
reads it, and any bracket key outside that set stays literal text —
a dangling key is not silent. Without `--bib`, every bracket key
cites.

`--bib` also names the bibliography now: `ikat build` emits
`\bibliography{refs}` (the file stem) and copies `refs.bib` into
`--outdir`, which is where `bibtex` looks; a `bib_name` set in
`--spec` wins over the stem. When the `.tex` cites but `bibtex`
cannot run — no `.bib` for `\bibliography{X}`, or no `bibtex` on
`PATH` — `build` says so on stderr (same `ikat build:` channel as
the notes) instead of printing `[?]` and exiting 0. The style's
`.bst` is a hard requirement: a missing one stops the build with
the file, its tlmgr package and both fixes (see "TeX needed").

## Templates

```toml
[template]
preamble_file = "head.tex"        # level 1: replaces the head (validated)
preamble_append = ["\\usepackage{x}"]  # extra lines before \begin{document}
skeleton = "skel.tex"             # level 3: whole document (exclusive w/ file)
abstract_before_maketitle = true  # ACM/Elsevier/APS top-matter classes
```

Head tokens: `{{{title}}}` `{{{author}}}` `{{{thanks}}}` (empty
`\thanks{}` drops). Skeleton tokens, each exactly once:
`{{body}}`, `{{bibliography}}` (unless `bib_name` empty),
`{{abstract}}` (when the manuscript has one). Unknown/duplicated
tokens are errors; `%` comments are ignored by the counter.
Shipped: 9 heads + `skeleton-plain` (`template_preset(NAME)` →
bib_style + toml snippet).

## LLM agent surface

The same Rust-backed operations are available through four entry points:

- **Python API:** build documents and emit TikZ/pgfplots in process.
- **CLI:** script `ikat build`, `weave`, `check`, chart and flowchart emitters, `standalone`, `render`/`overview`, templates, skeletons, and `ikat skills install` (copies the bundled skill packs into agent skill directories).
- **MCP:** optional stdio tools for connected agents; install `mcp>=1,<2` and run `python -m ikat.mcp_server`.
- **Skills:** focused [Python API](../python/ikat/skills/ikat-api/SKILL.md), [CLI](../python/ikat/skills/ikat-cli/SKILL.md), and [MCP](../python/ikat/skills/ikat-mcp/SKILL.md) guides, plus a general [ikat guide](../python/ikat/skills/ikat/SKILL.md). Install with `ikat skills install` (Claude Code, OpenCode, pi, and Agent Skills directories by default; `--dest DIR` for anything else), or read them from a wired MCP server as `skill://…` resources.

## Python API

```python
from ikat import build_from_paths, BuildSpec, DiagramEntry, bib_keys
from ikat import barchart_to_tikz, lineplot_to_tikz  # legend="auto", width=None (fill)
from ikat import compile_pdf, check_tex_env, ensure_tex_packages
from ikat import parse_page_spec, render_overview, render_pages, PdfiumNotFound
```

MCP (`python -m ikat.mcp_server`, stdio): `weave_document`,
`flowchart_to_tikz`, `barchart_to_tikz`, `lineplot_to_tikz`,
`check_tex_packages`, `ensure_tex_packages`, `float_packages`,
`list_templates`, `get_template`, `list_skeletons`,
`get_skeleton`, `version`. `compile_pdf` is CLI-only.

## Rust host API (since 0.23.0)

```rust
use ikat::{markdown_to_pdf, BuildSpec, ExportInput};
let out = markdown_to_pdf(ExportInput {
    md, toml, spec: BuildSpec::default(), bib: Some(bib_text),
    assets: vec![("figs/a.png".into(), png_bytes)],   // relative, no `..`
    engine: "pdflatex",            // | tectonic | texres | typst (feature)
    ensure_packages: false,
})?;                               // out.pdf, out.source, out.notes
```

Errors: `ExportError::{Weave, Engine, Asset, Io, Compile}`; an unknown
engine or a bad asset path is refused before anything is written; a
failed compile keeps the work dir and returns its path + log tail.
`--features typst` (off by default): in-memory Typst PDF, no TeX, no
work dir; mermaid, plots, `{span}`/`{pos}`/`{width}` and LaTeX
preambles are named errors. Evidence and go/no-go:
`PLAN-BACKEND.md` §9.

## TeX needed

`pdflatex` (+ `bibtex` with a `.bib`); minimal set: `amsmath
amssymb tabularx graphicx hyperref lmodern textcomp` + class;
+ `tikz` (+`shapes.geometric arrows.meta positioning`) for
diagrams; + `pgfplots` for plots; + `cuted` (sttools bundle) for
over-wide display math. `tex_requirements(tikz, plots)`
reports a body's needs; `ensure_tex_packages` installs them.
`bibtex` also needs the `.bst` of the document's `bib_style`
(`IEEEtran.bst` ships in the separate `ieeetran` package, not with
the class): `check`/`ikat check` report it, `--ensure-packages`
installs its tlmgr package, and a build without it stops with one
sentence naming the file, the package, `--ensure-packages` and
`--bib-style plain|abbrv|unsrt|alpha|ieeetr` instead of leaving
every citation `[?]`.
arXiv: ship `.tex` + `.bbl` + figure PDFs, no class/style files.

## CI / release

Push/PR: `test` (cargo + pytest + the `typst` feature's tests,
ubuntu/windows/macos) and `tex`
(ubuntu TeX Live builds demo + showcase paper, zero undefined
citations). Tag `v*` (must equal both package versions):
PyPI wheels + crates.io publish in parallel
(`PYPI_API_TOKEN`, `CARGO_REGISTRY_TOKEN` secrets).

*Full docs: `ARCHITECTURE.md` (split + module map),
`ROADMAP.md` (status + engine ladder), `CHANGELOG.md`
(per-version history), `RESEARCH.md`, `FORMAT-DRAFT.md`
(float/skeleton spec), `PLAN-BACKEND.md` (document IR, host API,
Typst spike).*
