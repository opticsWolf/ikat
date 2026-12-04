---
name: ikat-cli
description: >
  ikat Markdown→LaTeX/PDF pipeline via its `ikat` console script
  (build, weave, layout, check, templates/template, skeletons/skeleton,
  flowchart, barchart, lineplot, standalone, render/overview, version). Use when the task needs to
  weave or compile documents, check TeX packages, or emit TikZ/pgfplots
  from the shell with no Python written. For in-process work use the
  ikat-api skill; when an MCP server is wired use the ikat-mcp skill.
---

# ikat skill (CLI)

Thirteen subcommands, each a thin call into the Python API. Needs the
built module on PATH (`maturin develop` installs the `ikat` script).

## Commands

```bash
ikat build DOC.md --toml T.toml --outdir OUT [--spec S.json] [--bib R.bib]
     [--author NAME…] [--affiliation INST…] [--author-affil A:N[,N…]]
     [--authors-max N]
     [--engine pdflatex|tectonic|texres] [--bib-style B] [--ensure-packages] [--no-pdf]
ikat weave DOC.md --toml T.toml --spec S.json [--bib R.bib] [--author NAME…]
     [--affiliation INST…] [--author-affil A:N[,N…]] [--authors-max N] > doc.tex   # stdout, no TeX needed
# build/weave without --author warn on stderr (placeholder author); stdout/exit codes unchanged.
ikat check DOC.tex [--install] [--verbose]                # exit 1 if anything missing
ikat templates [--template-dir DIR] | ikat template NAME [--show-preset] [--template-dir DIR]
ikat skeletons [--template-dir DIR] | ikat skeleton skeleton-plain [--template-dir DIR]
printf 'graph TD\na[x]-->b[y]\n' | ikat flowchart - [--width W]   # flowcharts, sequenceDiagram, stateDiagram-v2 (header dispatch); --width W (cm) wraps long labels to fit
echo '{...}' | ikat barchart - [--legend WORD] [--width W]   # JSON payload → tikzpicture
echo '{...}' | ikat lineplot - [--legend WORD] [--width W]
ikat barchart --preset fig.json [--legend WORD] [--width W]  # preset file (or - for stdin)
ikat lineplot --preset fig.json [--legend WORD] [--width W]
ikat standalone FIG.md --out fig.pdf [--engine ...]        # one mermaid|chart fence → PDF
ikat render PAPER.pdf [--pages SPEC] [--format png|webp|jpg] [--dpi N]
     [--width PX] [--quality N] [--out DIR] [--pdfium PATH]   # one image per page
ikat overview PAPER.pdf [--pages SPEC] [--per-sheet N] [--cols C]
     [--format png|webp|jpg|pdf] [--tile-width PX] [--gap PX]
     [--background white|transparent|#rrggbb] [--quality N] [--out FILE]
     [--pdfium PATH]                        # pages tiled onto overview sheets
ikat layout DOC.md [--toml T] [--spec S.json] [--json] [--apply]  # suggest span/pos/width, no TeX
# build/weave auto-adapt figure geometry (span/pos/width from measured size, picture height cap); each fix reports on stderr ([layout] auto_adapt=false disables)
# tables too tall for the page step down in size, promote to table*, or split across page-sized floats (header repeated, number continued) — every decision printed on stderr; tables that fit are untouched
# local ![alt](path) embeds as a float when verified (PDF/PNG/JPG, single-page or #page=N; fig:localN labels); missing/wrong-format/multi-page degrades to alt-text + stderr note
ikat skills list | show NAME | install [--dest DIR…] [--project]
     [--skill NAME…] [--force]      # bundled agent skills (SKILL.md packs)
ikat help [--json] [COMMAND]      # command list / one command's flags / registry JSON
ikat version
```

- `--spec` is BuildSpec JSON (`diagrams/plots/table_captions/bib_style/...`).
- Citations are inline code spans in brackets: ``[`k1`]`` becomes
  `\cite{k1}`, ``[`a`, `b`]`` becomes `\cite{a,b}`.
- `--bib refs.bib` is the citation file: its keys are the set the
  manuscript may cite (dangling keys fail), and it names the
  bibliography — the `.tex` gets `\bibliography{refs}` (the file stem)
  and `build` copies `refs.bib` into `--outdir`, where `bibtex` looks.
  A `bib_name` in `--spec` wins over the stem. When the `.tex` cites
  but `bibtex` cannot run (no `.bib` for `\bibliography{X}`, or no
  `bibtex` on PATH), `build` says so on stderr instead of printing
  `[?]` silently.
- `--engine tectonic` uses the `TECTONIC_EXE`/PATH binary cascade.
- `--engine texres` runs the texres one-binary Rust TeX distribution
  (`TEXRES_EXE`/PATH; bundles LaTeX + packages + fonts + BibTeX, offline).
- Plot payloads: barchart needs `title ylabel group_labels series_names
  values mins maxs` (+ optional `log_y refline:[x0,x1,y,label] legend
  width`); lineplot needs `title xlabel ylabel xs names yss errs`
  (+ optional `legend width`). `--legend`/`--width` override the payload.
- `--width fill|0.2..1.0`: `fill` (default) emits `width=\linewidth`, so
  the axis takes the width its labels leave and fills a `figure` column
  or a `figure*` text block; a fraction pins a narrower axis. The
  legend, the refline label, bars and whiskers never overlap, and a
  preset's `footnote` lands inside the picture (footnotesize,
  near-black) just under the tick labels.
- `--preset FILE|-`: benchmark-JSON preset instead of a payload
  (`kind bar|line`, same schema as `load_preset` in ikat-api).
  `FILE` + `--preset` together is an error naming both;
  `--legend` overrides the preset's `legend` key.
- `check` covers float packages too (`placeins/float/dblfloatfix`).
- `render` and `overview` export PDF pages with pdfium (a run-time
  library, bundled in the wheel and next to the release binary):
  `render` writes one image per page as `<stem>-p<NN>.<ext>` and prints
  one written path per line; `overview` tiles the selection onto sheets
  (`--per-sheet N` splits them, `-01`, `-02`, …; `--format pdf` makes one
  vector N-up file instead). `--pages` is 1-based and shared by both:
  `1`, `1,3-5`, `8-`, `-3`, `all` (the default), duplicates rendered
  twice. `--dpi` (default 150) and `--width` are mutually exclusive,
  `--format webp` is lossless, `--quality` applies to jpg only. Not
  found → `PdfiumNotFound` (exit 1) naming the places tried; the lookup
  is `--pdfium`, `IKAT_PDFIUM`, the executable's directory, the installed
  package directory, then (debug builds only) the checkout's
  `vendor/pdfium/<platform>/`, and on Linux only the system search — never
  the current directory. In a source checkout run
  `python scripts/fetch_pdfium.py` and export
  `IKAT_PDFIUM=vendor/pdfium/<platform>`.
- Subset issues never fail the weave: lists, unicode fallbacks, figures, footnotes, and captionless tables render with notes on stderr (same channel as the auto-adapt fixes).
- `skills` manages the bundled agent skill packs: `list` shows names
  and triggers, `show NAME` prints the SKILL.md verbatim, `install`
  copies them into agent skill directories (`~/.claude/skills`,
  `~/.config/opencode/skills`, `~/.pi/agent/skills`, `~/.agents/skills`
  by default; `--project` for project-local; `--dest DIR` repeatable
  for anything else). Existing directories are skipped unless
  `--force`; `--skill NAME` narrows the set.

## Errors

Non-zero exit, multi-line rendering printed verbatim on stderr:
`path:line: message` + echo (+ `^` caret where the grammar
knows the token). Manuscript lines for content errors (diagram
statements, dangling keys, table attrs), head-file lines for
template/skeleton errors, no line part for data errors (ragged
JSON series — the echo carries shapes). Same catalog as ever:
bad JSON payload, unknown legend word (names the set), missing
registry entry (`mermaid fence #N …` → add `--spec` with a
`diagrams` entry), template dropping a needed package (names
it), missing binary (names the install). Nothing fails inside
a TeX log that could have failed here.
