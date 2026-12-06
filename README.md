# ikat

[![CI](https://github.com/opticsWolf/ikat/actions/workflows/ci.yml/badge.svg)](https://github.com/opticsWolf/ikat/actions)
[![GitHub Pages](https://github.com/opticsWolf/ikat/actions/workflows/pages.yml/badge.svg)](https://opticswolf.github.io/ikat/)
[![PyPI](https://img.shields.io/pypi/v/ikat?logo=pypi)](https://pypi.org/project/ikat/)
[![crates.io](https://img.shields.io/crates/v/ikat?logo=rust)](https://crates.io/crates/ikat)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](https://github.com/opticsWolf/ikat/blob/main/LICENSE-MIT)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-green)](https://github.com/opticsWolf/ikat/blob/main/LICENSE-APACHE)
[![Python](https://img.shields.io/badge/python-%3E%3D3.10-blue?logo=python)](https://www.python.org/)
[![Rust](https://img.shields.io/badge/rust-2021-orange?logo=rust)](https://www.rust-lang.org/)
[![ikat](https://img.shields.io/badge/ikat-website-blue)](https://opticsWolf.github.io/ikat/)

**Weave Markdown into camera-ready LaTeX.** `ikat` is an md→tex/pdf
pipeline whose compute core is Rust (via PyO3/maturin) with thin Python
wrappers: Markdown documents go in, conference-ready PDFs come out, and
every figure is generated — never screenshotted.

The name is a fabric pattern: in *ikat* weaving, threads are patterned
**before** they reach the loom, so the design is carried by the material
itself. Likewise, an ikat document carries its figures as data and
diagram source: the pipeline weaves them into TikZ/pgfplots at build
time, set in the document's own fonts. No matplotlib, no pasted PNGs,
no font mismatch between text and figures.

## What it does

- **Markdown → LaTeX** (`ikat.pipeline`): headings, tables, citations,
  code, footnotes, and fenced elements → a complete `.tex` document.
- **Mermaid → TikZ** (`ikat._core.flowchart_to_tikz`, Rust): the
  `graph TD/LR` flowchart subset (boxes, diamonds, `{{…}}` boundary
  bars, subgraph frames), `sequenceDiagram` messages
  (`->>`/`-->>`) with `alt`/`else`/`opt` boxes, and
  `stateDiagram-v2` states with `[*]` markers, `-->` transitions,
  and one level of composite boxes → a `tikzpicture` with
  deterministic layout. One box model serves every grammar: width
  from the widest label line, height from the real line count,
  group frames measured from their members and kept as obstacles,
  siblings separated across a rank and ranks along it. A diagram
  wider than the span it is placed in wraps its long labels at word
  boundaries to fit (`ikat flowchart --width W`,
  `flowchart_to_tikz(src, width=)`); one that fits is untouched.
  Dispatch is on the header line; every grammar is strict
  (unknown statements are string errors). No Node.js, no browser,
  no SVG round-trip.
- **Data → pgfplots** (`ikat._core`, Rust): bar charts with
  min/max whiskers, log axes, line plots → `tikzpicture` code compiled
  by your LaTeX installation, so figure fonts always match the paper.
  Legend placement is a keyword: `auto` (default) tries the inside
  corners against the drawn data and falls back below the axis;
  `below` pins the under-axis row; the four corners and
  `outside-right` place it by hand. Anything else is a build error.
- **Per-element spanning** (`ikat.toml`): one/two-column layout is not
  global — each element kind (diagram, plot, table) declares
  `column` or `wide`, overridable per element from Markdown. Float
  sizing measures the document's own page (class, template head or
  `[document] margins`), so a one-column `article` is never treated
  like an IEEE column.
- **Tables that fit**: pipe tables → `tabularx` with a column spec
  derived from the cells (ragged-right, width-weighted `X` columns,
  `l`/`c` for short columns; `table_specs` overrides it), then a
  fit ladder: smaller type, a wider span, a landscape page, a split
  with the header repeated.
- **Compile** (`ikat.compile`): `pdflatex`/`bibtex` driver that turns
  the woven tree into PDF, with `tectonic` and `texres` engine
  options (`compile_pdf(..., engine=...)`, `--engine` on the
  `build`/`standalone` CLIs and the example builders). The tectonic
  crate as an optional cargo feature (off by default) is
  **Linux-only by design**: its C/C++ XeTeX core builds through
  pkg-config, which has no answer where no system C libraries
  exist; CI compiles the embed on ubuntu (`cargo test --features
  tectonic`). The supported path everywhere is the `tectonic`
  binary (`TECTONIC_EXE` or PATH; CI pins 0.17.0 by checksum),
  and the Python cascade falls back to it automatically wherever
  the embedded binding is absent. Wheels stay lean (feature off).
  `--bib refs.bib` stages the file and names it
  (`\bibliography{refs}`); a bibliography style the TeX install
  lacks is reported before compiling, with the fix
  (`--ensure-packages`, or `--bib-style plain|ieeetr|…`).
- **Rust host API** (0.23.0, `docs/PLAN-BACKEND.md`):
  `ikat::markdown_to_pdf(ExportInput)` takes manuscript and
  `ikat.toml` text, a `BuildSpec`, optional `.bib` text and figure
  bytes, and returns the PDF bytes, the source and the notes; ikat
  makes and removes its own work dir. An experimental `typst` cargo
  feature (off by default, not in the wheel) adds engine `"typst"`:
  in-process PDF with no TeX install, for documents without diagrams
  or plots, at the cost of ~45 MiB in the host binary.

## Install

```bash
pip install ikat            # wheels: CPython 3.10-3.15, PyPy 3.11 (win/mac/linux)
pip install "ikat[mcp]"     # + the stdio MCP server extra
```

The wheel is self-sufficient for everything that does not render
PDF: weaving to LaTeX on stdout (`ikat weave`), mermaid/TikZ and
pgfplots emission, layout suggestions, package checks, templates,
skeletons, and the skills installer. Exporting pages out of an
existing PDF (`ikat render`, `ikat overview`) needs a TeX install
neither: the wheel bundles pdfium (~5 MB) and the release binaries
ship it next to `ikat`. In a source checkout run
`python scripts/fetch_pdfium.py` once and export
`IKAT_PDFIUM=vendor/pdfium/<platform>` (or pass `--pdfium`); the lookup
never searches the current directory, so a library planted in a downloaded
repo is not loaded. PDF output additionally needs
a TeX distribution with `pdflatex` on PATH —
[TinyTeX](https://yihui.org/tinytex) is the lightweight default;
skip the classic toolchain entirely with `--engine texres` (a
[one-binary Rust TeX distribution](https://github.com/leoliu0/texres):
LaTeX + packages + fonts + BibTeX bundled, fully offline) or
`--engine tectonic` (a [tectonic](https://tectonic-typesetting.github.io)
binary, bundle fetched on first run). Once a distribution exists,
`ikat check --install` fetches the exact packages a document needs
(see [LaTeX requirements](#latex-requirements) for the full table).

## Showcase paper

[Read the ikat showcase paper (PDF)](site/assets/ikat-paper.pdf), or browse its [Markdown source and build instructions](examples/ikat-paper/).

## Layout

```text
ikat/
  src/            Rust core (40 files; pyo3 bindings in lib.rs,
                  the native binary in main.rs):
                  md.rs (block splitter on pulldown-cmark, line
                  numbers), mermaid.rs (flowcharts, label wrap),
                  sequence.rs (sequenceDiagram), state.rs
                  (stateDiagram-v2), emit.rs (shared TikZ emission),
                  table.rs (column spec + fit ladder), plot.rs
                  (pgfplots + legend auto-placement), preset.rs
                  (bar/line JSON presets), doc.rs (head/body
                  assembly, author front matter), ir/ (document
                  IR: blocks, inline spans, the LaTeX renderer,
                  parity test), export.rs (markdown_to_pdf, PDF
                  bytes in memory), typst_backend.rs (opt-in
                  `typst` feature, experimental), document.rs
                  (BuildSpec builds, file verification), model.rs
                  (BuildSpec/BuildResult), pipeline.rs (fences,
                  spans, floats), mathwidth.rs (TeX-calibrated math
                  width), esc.rs + unicode.rs (escaping, unicode
                  gate, BOM), config.rs (ikat.toml, derived page
                  geometry), autolayout.rs (float measuring +
                  policy), layout.rs (shared 2D geometry, edge
                  routing), notes.rs, standalone.rs, templates.rs,
                  texenv.rs (package + .bst scan), compile.rs
                  (pdflatex/bibtex/tectonic/texres driver),
                  tectonic.rs (embedded engine), render.rs (pdfium
                  pages/overviews), cli.rs + console.rs (the
                  command line), registry.rs + mcp.rs + skills.rs
                  (agent tool registry, MCP server, skill
                  installer), error.rs (line/column errors),
                  md_spike.rs (parser-spike harness, tests only)
  python/ikat/    thin wrappers over _core: pipeline.py,
                  document.py, compile.py, texenv.py, cli.py
                  (`ikat` script shim), mcp_server.py (FastMCP
                  stdio), layout.py, preset.py, standalone.py,
                  render.py (pdfium lookup), registry.py (tool
                  table + skill installer, data from Rust),
                  skills/ (Agent Skills: ikat guide,
                  ikat-api, ikat-cli, ikat-mcp — bundled in the wheel,
                  served as MCP resources)
  templates/      9 preamble heads + skeleton-plain, embedded in
                  the binary with include_str! (src/templates.rs)
  tests/          pytest suite incl. the surface drift tests
                  (commands/flags/tools/skills pinned to the code)
  docs/           ARCHITECTURE.md, QUICKREF.md, ROADMAP.md,
                  CHANGELOG.md, RESEARCH.md, FORMAT-DRAFT.md,
                  PLAN-dev.md, PORT-TO-RUST.md, PLAN-RENDER.md,
                  PLAN-LAYOUT.md, PLAN-BACKEND.md
  examples/       mini.md starter + ikat-paper/ showcase (7-page
                  paper built by ikat itself), auto-proof/ (the
                  layout-bench corpus + the auto-layout showcase,
                  byte-identical to the hand build),
                  bench_fetch.py (downloads the bench cache),
                  plot/float/skeleton/heads proof scripts
  site/           this website (index.html + assets incl. the
                  showcase PDF, check_links.py)
  .github/        ci.yml (3-OS matrix + tex proofs), pages.yml
                  (site validate + link gate + deploy), release.yml
                  (tag-triggered PyPI/crates publish)
```

## Develop

Requires Rust (cargo) and Python ≥ 3.10.

```bash
uv venv .venv && uv pip install -p .venv maturin pytest
VIRTUAL_ENV=$PWD/.venv maturin develop
.venv/Scripts/pytest tests/      # windows
cargo test                       # Rust unit tests
```

## LLM agent surface: API, MCP, CLI, skills

Use ikat programmatically through its Python API, automate it with the
CLI, or connect the optional stdio MCP server as agent tools. The repo
also includes focused [Python API](python/ikat/skills/ikat-api/SKILL.md),
[CLI](python/ikat/skills/ikat-cli/SKILL.md), and [MCP](python/ikat/skills/ikat-mcp/SKILL.md)
skills, plus a general [ikat guide](python/ikat/skills/ikat/SKILL.md). These interfaces
use the same Rust-backed pipeline; the skills guide the agent but do not
install or run ikat.

Same core operations across API, CLI, and MCP. Python API is the reference;
the CLI and MCP server call it directly (`ikat[mcp]` pins `mcp>=1,<2`).

```bash
ikat build doc.md --toml ikat.toml --outdir out --ensure-packages
ikat weave doc.md --spec spec.json > doc.tex   # tex to stdout, no TeX needed
ikat check doc.tex [--install]                 # missing packages (-> exit 1)
ikat templates | ikat template arxiv --show-preset
ikat skeletons | ikat skeleton skeleton-plain
printf 'graph TD\na[x]-->b[y]\n' | ikat flowchart -
echo '{"title":"t",...}' | ikat barchart - [--legend top-left]
ikat standalone fig.md --out fig.pdf   # one mermaid|chart fence → PDF
ikat render paper.pdf [--pages 1,3-5] [--format png|webp|jpg] [--dpi N] [-o DIR]
ikat overview paper.pdf [--pages SPEC] [--per-sheet N] [--format png|webp|jpg|pdf] [-o FILE]
ikat layout doc.md --toml ikat.toml [--apply]  # suggest span/pos/width, no TeX
ikat skills install [--dest DIR…] [--force]    # bundle the agent skills
ikat help [--json] [COMMAND]           # command list / flags / registry JSON
ikat version
```

`--spec` is BuildSpec JSON (diagrams/plots/table_captions/authors/
affiliations/author_affils + opt-in authors_max collapse, bib_style/…;
unknown keys ignored). MCP server over stdio:

```bash
python -m ikat.mcp_server
```

```jsonc
// Claude Desktop / pi client config
{ "mcpServers": { "ikat": {
  "command": "/path/to/.venv/Scripts/python.exe",
  "args": ["-m", "ikat.mcp_server"],
  "cwd": "/path/to/ikat" } } }
```

| operation | Python API | CLI | MCP tool |
|---|---|---|---|
| weave document | `build_document` / `build_from_paths` | `ikat build` / `weave` | `weave_document` |
| flowchart | `flowchart_to_tikz` | `ikat flowchart` | `flowchart_to_tikz` |
| bar chart | `barchart_to_tikz` / `load_preset` | `ikat barchart` (JSON or `--preset`, `--legend`) | `barchart_to_tikz` (`preset_json=`) |
| line plot | `lineplot_to_tikz` / `load_preset` | `ikat lineplot` (JSON or `--preset`, `--legend`) | `lineplot_to_tikz` (`preset_json=`) |
| standalone | `compile_standalone` / `wrap_standalone` / `fence_to_tikz` | `ikat standalone` | `standalone_figure` (.tex only) |
| PDF pages → images | `render_pages(pdf, ...)` / `parse_page_spec(spec, n)` | `ikat render` | — (file output is CLI/API only, like `compile_pdf`) |
| PDF pages → sheets | `render_overview(pdf, ...)` (`fmt="pdf"` = vector N-up) | `ikat overview` | — |
| auto-layout | `suggest_layout` / `apply_layout` / `layout_report` | `ikat layout [--apply]` | `suggest_layout` (advisory; plots report-only); weaver auto-adapts inline diagrams since 0.13.2 and table fit (column / multi-column span / landscape page / split) since 0.13.7, measured against the document's own page geometry since 0.22.0; fixes report on stderr; the showcase's float shapes stay untouched |
| check packages | `check_tex_env` | `ikat check` | `check_tex_packages` |
| install packages | `ensure_tex_packages` | `ikat check --install` | `ensure_tex_packages` |
| templates | `list_templates` / `template_path` / `template_preset` | `ikat templates` / `template` | `list_templates` / `get_template` |
| skeletons | `list_skeletons` / `template_path` | `ikat skeletons` / `skeleton` | `list_skeletons` / `get_skeleton` |

`compile_pdf` stays out of MCP (workdir-bound, minutes-long);
drive it from the CLI.

## Floats: span, position, width

Every floatable element (diagram, picture, plot, table) takes
`{...}` attributes on its fence — tables via a `%% table {...}`
comment on the line above:

````markdown
```mermaid {span=column pos=both width=0.8}
%% table {pos=barrier}
````

| attr | values | default |
|---|---|---|
| `span` | `column` \| `wide` | per-kind `[spans]` (`picture` falls back to `diagram`) |
| `pos` | `top` \| `bottom` \| `both`(`[!tb]`) \| `page` \| `here` \| `force`(`[H]`) \| `barrier` | `[floats] pos_default` (`top`) |
| `width` | fraction of span (`0.8`) or TeX length (`5cm`) | span width |
| `captionpos` | `top` \| `bottom` | figures bottom, tables top |

Hard LaTeX rules are build errors, not log mysteries: `figure*`
with `here`/`force` is illegal (use `span=column`); wide+bottom
auto-loads `dblfloatfix`; `force`/`barrier` auto-load
`float`/`placeins` (generated head) or are required in template
heads (validated). Document-wide tuning lives in `[floats]`
(fractions, counters, `barrier_sections`, `pos_default`) and is
emitted only when non-default — default documents weave
byte-identically.

## Manuscript subset (warn-and-render, never a TeX-log mystery)

Manuscripts are ASCII + Latin accents + a transliteration table
(section signs, dashes, math symbols, sub/superscripts, combining-mark
folding after ASCII bases) plus compat fallbacks (smart quotes,
U+2212 minus, table-legend symbols, late subscripts) — each applied
fallback records a note, and Greek auto-maps. Only truly
unrepresentable characters (emoji, CJK) fail the weave with
`file:line:`. Bullet/ordered lists render as paragraphs;
reference definitions drop; captionless tables take `Table N`;
remote figures render as alt-text; local `![alt](path)` embeds
as a real float when the host verifies it (exists, PDF/PNG/JPG,
single-page or `#page=N`); footnotes become `\footnote` —
every adaptation reported. Emphasis may span `$…$` math;
display-math numbering rides inside as `\tag{N}`; the only
display-math environment is `matrix`. Full table: `docs/QUICKREF.md`.

## Templates

The generated preamble fits the common case; journals are not
the common case. `[template]` in `ikat.toml` hands you the head
(level 1) or the whole document (level 3):

```toml
[template]
preamble_file = "journal-head.tex"      # replaces the generated head
preamble_append = ["\\usepackage{natbib}"]  # extra lines before \\begin{document}
```

- `preamble_file` (resolved relative to the toml) replaces
  everything before `\begin{document}` — class, packages, title,
  author. The body tail (`\maketitle` … bibliography …
  `\end{document}`) stays generated.
- Safety over silence: ikat validates the replacement carries a
  `\documentclass` and every package the woven body provably
  needs (`tikz` for diagrams, `pgfplots` for plots, `graphicx`
  for precompiled figures, `tabularx` for tables). A head that
  drops one fails fast naming it, instead of dying in a TeX log.
- Path-based builds resolve it for you:
  `build_from_paths(md, toml, spec)`; `spec.preamble_override`
  set directly beats the toml value.

### Shipped library

Nine starting heads in `templates/` (each documents its
companion config). Tokens `{{{title}}}`, `{{{author}}}` and
`{{{thanks}}}` fill from the manuscript H1 + spec author/thanks;
an emptied `\\thanks{}` is dropped (it kills IEEEtran titles).

| name | class | bib_style | needs flag |
|---|---|---|---|
| `arxiv` | article 11pt, arXiv-safe | IEEEtran | — |
| `article-1col` / `-2col` | article + geometry | IEEEtran | — |
| `article-3col` | article + multicol (all spans column) | IEEEtran | — |
| `ieee-conference` | IEEEtran conference (the generated default, explicit) | IEEEtran | — |
| `acm-sigconf` | acmart sigconf (no hyperref/lmodern/geometry: class-owned) | ACM-Reference-Format | abstract first |
| `springer-llncs` | llncs runningheads | splncs04 | — |
| `elsevier` | elsarticle preprint | elsarticle-num | abstract first |
| `aps` | revtex4-2 (title+authors ride AfterEndPreamble; no tabularx: REVTeX clashes) | apsrev4-2 | abstract first |

`abstract_before_maketitle = true` (in `[template]`) hoists the
body's abstract env before `\\maketitle` for top-matter classes
(ACM, Elsevier, APS set the abstract in the title block — a late
abstract is silently dropped, proven by probe). `template_preset(name)`
returns each head's bib_style + toml snippet:

```python
from ikat import template_path, template_preset
preset = template_preset("elsevier")
# {'bib_style': 'elsarticle-num', 'toml': '[template]\nabstract_before_maketitle = true\n'}
```

Every head is compile-proven locally (abstract + TikZ + table
through pdflatex, title/abstract text verified in the PDF);
`examples/headsproof.py` re-runs the proof. Publisher classes
were installed from TeX Live archives into the local texmf tree
(same trick as IEEEtran/pgfplots) — on a full TeX Live they just
work. Heads are starting points, not submissions: always verify
against the publisher's proof.

### Level 3: whole-document skeletons

`skeleton = "paper-skel.tex"` (in `[template]`, mutually
exclusive with `preamble_file`) replaces the WHOLE document —
head and tail. The skeleton is complete `.tex` with tokens:

| token | fills from |
|---|---|
| `{{title}}` `{{author}}` `{{thanks}}` | as level 1 (brace them: `\title{{{title}}}`; empty `\thanks{}` drops) |
| `{{body}}` | woven body — required exactly once |
| `{{bibliography}}` | bib style + name — required exactly once unless `bib_name` is empty (biblatex skeletons print refs themselves) |
| `{{abstract}}` | the whole woven abstract env — required exactly once when the manuscript has one (needs `abstract_before_maketitle`) |

Unknown `{{word}}` tokens and duplicates are build errors;
`%` comments may document tokens freely (counting and rendering
skip them). Package validation scans the whole skeleton, and
`preamble_append` splices before `\begin{document}` as usual.
This unlocks multicol wraps, per-journal tails, and biblatex —
whatever the generated tail cannot express. `skeleton-plain.tex`
(article + the tokens, `placeins`/`float` preloaded) is the
starting point, compile-proven to PDF; level-1 heads stay the
recommended path.

## LaTeX requirements

ikat emits standard LaTeX; it never bundles classes or packages.
The `pdflatex` engine needs a working TeX installation (and
`bibtex` if you stage a `.bib`); the `texres` engine bundles
its own archive (this table applies to the pdflatex path). TeX Live `scheme-full` covers everything;
minimal schemes (TinyTeX included) need at least:

| what | packages | needed when |
|---|---|---|
| base document | `amsmath amssymb tabularx graphicx hyperref lmodern textcomp` + your document class (`IEEEtran`, …) | always |
| inline diagrams | `pgf` (`tikz`) + TikZ libraries `shapes.geometric arrows.meta positioning` | any woven `tikzpicture` |
| data plots | `pgfplots` (compat 1.18) | any woven `axis` environment |
| landscape tables | `pdflscape` | a table that fits no upright span (weaver places it on a landscape page) |

Precompiled-PDF figures need nothing beyond the base set — one
reason to prefer them for journal submissions.

`bibtex` also needs the document's `.bst`: the default style
`IEEEtran.bst` ships in TeX Live's separate `ieeetran` package (not
in TinyTeX), so install it, build with `--ensure-packages`, or pick
a base style with `--bib-style plain|abbrv|unsrt|alpha|ieeetr`.

```bash
tlmgr install amsmath amssymb tabularx graphicx hyperref lmodern \
  textcomp pgf pgfplots pdflscape IEEEtran
```

Ask ikat what a given body needs instead of guessing:

```python
from ikat import tex_requirements
tex_requirements(has_tikz=True, has_plots=False)
# ['\\usepackage{tikz}',
#  '\\usetikzlibrary{shapes.geometric,arrows.meta,positioning}']
```

The document builder does this automatically: `build_document`
scans the woven body and injects only the packages it contains.

Never debug a missing `.sty` by hand again — the texliveonfly-style
helper probes any `.tex` preamble and installs what's absent:

```python
from ikat import check_tex_env, ensure_tex_packages
check_tex_env(open("doc.tex").read())
# {'missing': ['pgfplots.sty'], 'unprobed': [], 'ok': False, ...}
ensure_tex_packages(open("doc.tex").read())  # tlmgr install + re-probe
```

`compile_pdf(workdir, main, ensure_packages=True)` runs the same
check before compiling and raises with a fix-it hint (manual
texmf install or MiKTeX Portable) instead of a cryptic TeX error.

Notes:

- If `tlmgr` fails (broken mirror/GPG — seen in the wild),
  install from a TeX Live archive instead: unpack
  `systems/texlive/tlnet/archive/<pkg>.tar.xz`, copy its `tex/`
  tree into your texmf-local tree, run `mktexlsr`. That is how the
  dev setup gained `IEEEtran` and `pgfplots`. Windows alternative:
  MiKTeX Portable needs no admin rights and auto-installs missing
  packages at compile time (its own manager/mirrors); ikat's
  `compile_pdf` shells to `pdflatex`, so it works unchanged.
- arXiv's TeX Live ships everything above, so an ikat bundle
  (`.tex` + `.bbl` + figure PDFs, no class/style files) compiles
  there as-is.

## License

MIT OR Apache-2.0.
