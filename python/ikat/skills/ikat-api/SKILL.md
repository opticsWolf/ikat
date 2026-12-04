---
name: ikat-api
description: >
  ikat Markdown→LaTeX/PDF pipeline via its Python API (build_document,
  build_from_paths, BuildSpec/spec_from_dict, barchart_to_tikz,
  lineplot_to_tikz, compile_pdf, texenv, templates). Use when the task
  needs to weave documents, generate pgfplots figures, or drive TeX
  builds from Python. For shell-only work use the ikat-cli skill; when
  an MCP server is wired use the ikat-mcp skill instead.
---

# ikat skill (Python API)

ikat weaves Markdown (fences, tables, citations) into camera-ready
LaTeX/PDF. Compute lives in a Rust core (`ikat._core`, maturin/PyO3);
Python carries strings and assembles documents. Needs a built module
first: `VIRTUAL_ENV=$PWD/.venv maturin develop`.

## Entry points

| Need | Call |
|---|---|
| Full document (numbering, captions, bib) | `build_document(md_text, toml_src, spec)` or `build_from_paths(md, toml, spec)` → `BuildResult(tex, ..., notes=[...])` — `.notes` carries every adaptation (fixes, fallbacks, embeds) |
| Single figure, no registries | `weave_fragment(md, toml_src)` → `[Element]` |
| Flowchart → tikzpicture | `flowchart_to_tikz(src, width=None)` — `graph TD/LR` subset + `subgraph` clusters; longest-path layers; crossing edges auto-reroute; `width` (cm) wraps long node labels at word boundaries onto balanced lines so the picture fits (`width=None`, the default, is the natural size) |
| Build the spec | `spec_from_dict(raw)` — the ONE constructor (CLI `--spec` and MCP `spec_json` share it); unknown keys ignored |
| Bar chart / line plot → tikzpicture | `barchart_to_tikz(...)` / `lineplot_to_tikz(...)`, `legend=` and `width=` keywords (`width=None` fills `\linewidth`; 0.2..1.0 pins a fraction), or `load_preset(path_or_json)` for benchmark JSON |
| Sequence diagram → tikzpicture | `flowchart_to_tikz("sequenceDiagram\n...")` — same entry point, header dispatch; `participant`/`actor`, `->>` solid, `-->>` dashed, `alt`/`else`/`opt`/`end` (strict subset: `loop`/`par`/`Note`/self-msgs error) |
| State diagram → tikzpicture | `flowchart_to_tikz("stateDiagram-v2\n...")` — `[*]` markers, `A --> B [: label]`, `state "Label" as Name`, one composite level (nesting errors) |
| Standalone figure | `compile_standalone(tikz_src, workdir, engine=)` → PDF `Path`; `wrap_standalone(tikz)` → `fig.tex` source; `fence_to_tikz(lang, body)` for `mermaid`\|`chart` fences |
| PDF pages → images | `render_pages(pdf, out_dir=None, pages=None, fmt="png", dpi=150, width=None, quality=90, pdfium=None)` → `[Path]` (`<stem>-p<NN>.<ext>`, `fmt` png/webp/jpg) |
| PDF pages → overview | `render_overview(pdf, out=None, pages=None, per_sheet=None, cols=None, fmt="png", tile_width=400, gap=16, background="white", quality=90, pdfium=None)` → `[Path]`, one per sheet (`fmt="pdf"` = one vector N-up file) |
| Page spec | `parse_page_spec(spec, page_count)` → 1-based ints in the order given (`"1,3-5"`, `"8-"`, `"all"`); `pages=` above also takes a list of ints. pdfium binds once per process (the first library found wins); a missing library raises `PdfiumNotFound`, a missing PDF `FileNotFoundError` |
| Compile | `compile_pdf(workdir, main, ensure_packages=False, engine="pdflatex"\|"tectonic")`; raises `CompileError` with the log tail |
| TeX env | `check_tex_env(tex)` report / `ensure_tex_packages(tex)` install+re-probe |
| Templates | `list_templates()`, `template_path(name)`, `template_preset(name)`, `list_skeletons()` |
| Bib keys | `bib_keys(bib_src)` — derive the cited-key set, never freeze it. The manuscript cites with an inline code span in brackets: ``[`k1`]`` → `\cite{k1}`, ``[`a`, `b`]`` → `\cite{a,b}`; a key outside `spec.bib_keys` stays literal text. `bib_name` is the `\bibliography{}` argument (the `.bib` basename, not a path); the file itself has to sit next to the `.tex` for `bibtex` |
| Agent-tool registry | `from ikat.registry import TOOL_REGISTRY, execute_tool, llm_tool_definitions` — all 14 MCP tools as data (params with defaults/enums, annotation flags). `execute_tool(name, arguments)` dispatches with no MCP installed; `llm_tool_definitions()` feeds OpenAI-style function calling; both generated from the same specs the MCP server renders |
| Auto-layout (M7.1) | `suggest_layout(md_text, toml_src="", spec=None)` → list of `{index kind key line est_w_cm est_h_cm span pos width action reason}`; `apply_layout(md, suggs)` → `(new_md, n_changed)` rewrites diagram/table attrs; `layout_report(suggs)` → human lines. Advisory: plots are report-only (caller owns `plot_attrs`); pictures/external PDFs keep hand attrs; weaver auto-applies span/pos/width to inline diagrams since 0.13.2 and fits tables since 0.13.6 (size, `table*`, or split) — applied fixes land in `BuildResult.notes` |

## BuildSpec registries (hand-owned, not inferred)

`diagrams=[DiagramEntry(key, caption, mode)]`,
`plots=[(key, caption)]` + `plot_dir` + `plot_insert_before` +
`plot_attrs={key: "pos=bottom"}`,
`table_captions=[...]` + `table_specs={index: "XXl"}`,
`title_thanks/author/bib_name/bib_style/bib_keys`,
`authors=[...]`/`affiliations=[...]`/`author_affils=[[...]]`
(full author front matter: names + numeric superscript marks,
`author_affils[i]` = 0-based affiliation indices per author)
+ opt-in `authors_max=N` (first N names + ", et al."; 0 = never),
`preamble_override/preamble_append/skeleton` (level-1 vs level-3,
mutually exclusive), `graphicspaths`, `local_figures=[LocalFigure(target, path, page, embed, note)]`
(host-verified local `![alt](path)` embeds as floats; bridge downloads pre-fill entries) +
`figure_dir` (resolution base, default: the md file's parent). Renaming a caption cannot
desynchronize the document — the spec names it, not the markdown.

## Legend keyword

`legend="auto"` (default: first collision-free inside corner in
TL,TR,BR,BL order, else the below-axis row) | `"below"` | four
corners | `"outside-right"`. Anything else is `ValueError` naming
the set.

## Presets

`load_preset(path_or_src)`: benchmark JSON → tikzpicture. File
path or raw JSON string; errors name the file. Schema: `kind`
`bar`|`line`, `title`, `ylabel` (+ `xlabel` for lines); bar
fields `group_labels series_names values mins maxs` (+ optional
`log_y refline:[x0,x1,y,label]`), line fields `xs series_names
yss errs`. Optional `legend` (same keywords), optional
`footnote` (rendered `{\footnotesize …\par}` after the picture).
Validation: rectangular series, `min ≤ value ≤ max` elementwise,
`xs` strictly increasing — violations name the file and key.

## Doctrine (do not work around)

- Warn-and-render subset: dangling citation keys, unknown
  template/skeleton tokens, wide+here floats, unknown attrs/keys,
  and unrepresentable characters (emoji, CJK) raise — never
  catch-and-continue into a TeX log mystery. Everything else
  degrades with a note: lists to paragraphs, refdef drops, auto
  `Table N`, alt-text figures, local-figure embeds, `\footnote`,
  unicode fallbacks. Read `BuildResult.notes` (every adaptation
  lands there); `build_from_paths` upgrades errors to `file:line:`
  (head file for template errors), and the CLI prints notes on
  stderr.
- No invented numbers in figures: plot data comes from measurement
  (grep/wc/benches), marked `[NOT YET MEASURED]` otherwise.
- `compile_pdf` is workdir-bound and slow: batch builds, don't
  call it per figure.
- Full surface map: `docs/QUICKREF.md`. Milestones: `docs/ROADMAP.md`.
