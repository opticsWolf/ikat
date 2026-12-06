# Changelog

All notable changes, derived from the commit messages. Formats:
everything up to **v0.10.0** is combined per minor version
(v0.1.0 … v0.10.0); the 0.10.1+ series and later keep one entry
per released version. Phase/milestone names (M-x.y, Phases A–H)
are the roadmap's — history lives here now, planning in
`ROADMAP.md`.

## v0.23.0 — a document IR, and PDF bytes in memory

The stages of `docs/PLAN-BACKEND.md` (B0, B1a, B1b, B2). The weave now goes
through a document IR (blocks, then inline spans) before any LaTeX is
written, with output byte-identical to 0.22.0: the showcase golden, the 11
port fixtures, the review fixture and `examples/regen` do not move. Rust hosts
get `markdown_to_pdf`, and an experimental `typst` cargo feature measures a
second, in-process backend. The wheel, the CLI and the default build are
unchanged; nothing in them links Typst.

### Document IR (B1 of `PLAN-BACKEND.md`)
- The block-level document IR (stage B1a of `docs/PLAN-BACKEND.md`): `src/ir/`
  lowers `md::blocks()` to one `Block` per decision a backend takes — title,
  heading level 2/3, appendix, abstract, diagram fence, plain code fence,
  `%% table` directive, table, paragraph, display math, host-verified figure —
  and `doc::convert()` is now that lowering plus `emit_latex()`, a walk over the
  nodes. Output is byte-identical: the showcase golden, the port fixtures, the
  review fixture and `examples/regen` do not move.
- Inline content is data (stage B1b of `docs/PLAN-BACKEND.md`): `src/ir/inline.rs`
  parses a text run to `Span`s — plain text, code, math, strong, emphasis and
  citation groups (with their author prefixes) — and runs the gates that can
  fail there, with the messages, lines, caret columns and notes the string pass
  had; `src/ir/latex.rs` renders them, keeping the escaping mode with the
  enclosing span (`esc_text` for prose, `esc_code` for code, verbatim for
  math). Every emitter call site (`doc.rs`: paragraph flush, headings, title,
  captions, local-figure alt, footnote bodies; `table.rs`: cells) goes through
  parse + render, and `esc::inline` stays behind `#[cfg(test)]` as the oracle
  of a new differential test (`ir/parity.rs`) — the tricky cases, a
  deterministic fuzz and every paragraph, heading, title and caption in ikat's
  own manuscripts and fixtures must render byte for byte the same, and fail the
  same way. Footnote references and the `\dag{}` → `Note:` rule stay LaTeX
  post-passes in `doc.rs`: the reference matches both on rendered output.
  Output is byte-identical: the showcase golden, the 11 port fixtures, the
  review fixture and `examples/regen` do not move.
- Two adjacent `$…$` spans with a literal digit between them (`$a$1$b$`) no
  longer corrupt the paragraph: the inline stage used to restore its stashed
  LaTeX through `\x00N\x00` placeholders, and a text digit sitting between two
  of them formed a false marker, so the wrong fragment was substituted and NUL
  bytes reached the output. Spans have no placeholders to collide; the
  differential test keeps the old scheme's blind spot on record.

### Host API (B0 of `PLAN-BACKEND.md`)
- `markdown_to_pdf` (`src/export.rs`, re-exported at the crate root) turns
  manuscript text, `ikat.toml` text and a `BuildSpec` into `ExportOutput { pdf,
  source, notes }` without a file on disk outside a temp work dir ikat makes and
  removes: `.bib` text becomes `refs.bib` (or the spec's `bib_name`) with its
  keys as the citation filter, `(relative path, bytes)` assets are written so
  local figures resolve, and the compile is the CLI's own
  `compile::compile_pdf` for `pdflatex` | `tectonic` | `texres`. An asset path
  that is absolute or contains `..`, or an unknown engine name, is refused
  before anything is written, and a failed compile
  keeps the work dir, naming it and the tail of the engine log in
  `ExportError::Compile`. No Python binding yet; existing outputs are
  unchanged. (B2 renamed the `.tex` field `tex` → `source`, because the
  document it holds is no longer always LaTeX.)

### Typst spike (B2 of `PLAN-BACKEND.md`)
- Opt-in `typst` cargo feature (off by default; the default dependency graph
  still pulls no Typst crate) adding a second, in-process PDF backend:
  `typst` 0.15.1 + `typst-pdf` + `typst-assets` fonts + `mitex` 0.2.4 for
  LaTeX→Typst math. `src/typst_backend.rs`: `ir_to_typst` walks the same
  `ir::Node` list the LaTeX emitter walks into one single-column Typst
  template (title, abstract, `1`/`1.1` headings, lettered appendix, tables
  with a caption and delimiter-row alignment, raw code blocks, display math,
  `@key` citations with `#bibliography`, `[^label]` → `#footnote`);
  `typst_to_pdf` compiles it in memory against the bundled fonts and the
  caller's files, with no package downloads. Everything outside the subset is
  a named error at its manuscript line — mermaid fences, registered plots,
  `{span}`/`{pos}`/`{width}` table placement, a LaTeX skeleton or preamble,
  and unconverted math — never a silent drop. Pages are numbered, and a text
  run that opens with a number and a dot (`1. Generate …`) is escaped so it
  stays text instead of becoming a Typst list item.
- `export::markdown_to_pdf` accepts engine `"typst"` when the feature is
  built: the same manifest, assets and `.bib`, no temp work dir. Without the
  feature the name stays an unknown engine.
- New fixture `tests/fixtures/backend/simple/` (a note on measuring sorting
  run times: no diagrams, no plots) built by both backends, plus the
  measurements and the go/no-go evidence in `docs/PLAN-BACKEND.md` §B2
  results. Nothing in the default build, and no existing output, changes.
  CI's `test` job runs `cargo test --features typst --lib typst` on all three
  systems.

## v0.22.0 — layout: the page you have

The stages of `docs/PLAN-LAYOUT.md` (L1a, L1b, L2, L3), pinned end to end by
`tests/test_layout_review.py` on a stand-in review manuscript
(`tests/fixtures/layout/review/`, 1- and 2-column `article`). The review now
sets on two pages with no overfull box in both geometries; I-06 needed no
stage of its own. The showcase paper changes on exactly eight
`\begin{tabularx}` spec lines (23 pages, 0 overfull before and after).

### Build correctness (L1a)
- `ikat build --bib refs.bib` now names the bibliography: `\bibliography{refs}`
  replaces the hard-coded `refs-paper`, the file is copied into `--outdir` where
  bibtex looks, `weave --bib` names it too, and a `bib_name` set in `--spec` still
  wins. A build that cites but cannot resolve — no `.bib` for `\bibliography{X}`,
  no `\bibliography{}` at all, or no `bibtex` on PATH — says so on stderr instead of
  leaving `[?]` in the PDF.
- A bibliography style the TeX install lacks is a named, fixable error instead
  of bibtex's raw "I couldn't open style file": ikat reads
  `\bibliographystyle{S}`, probes `S.bst` with `kpsewhich`, lists it in
  `ikat check` / `check_tex_env`, installs its tlmgr package with
  `--ensure-packages` (`IEEEtran` → `ieeetran`), and otherwise stops the build
  naming the file, the package and both fixes (`--ensure-packages`, or
  `--bib-style plain|abbrv|unsrt|alpha|ieeetr`).
- One leading U+FEFF (PowerShell pipes, some editors) is stripped before the
  unicode gate on every text input: md/toml/spec/`.bib` files, stdin mermaid and
  preset JSON, the Python string APIs and the MCP tools.
- A captionless table no longer prints `Table 1: Table 1`: the caption text is
  empty and LaTeX contributes the label and the number.
- Multi-author front matter (`--author/--affiliation/--author-affil`) compiles
  under `article` and any other non-`\long` `\author`: the author parbox breaks
  lines with `\endgraf` instead of `\par`.
- Docs: `QUICKREF.md`'s header is back to the crate version (pinned by
  `tests/test_version.py`), and the citation syntax `` [`key`] `` /
  `` [`a`, `b`] `` is documented in QUICKREF and the skill packs.

### Diagrams (L1b)
A fan-out of four or more long-labelled siblings no longer stops the build with
`edge A->B crosses a node box; reroute exhausted`: the edge router also tries
the far side of the box it grazes, and a bend a little along the segment, so
plain-tree fans of four to nine siblings place and route (`TD` and `LR`).
Diagrams that already routed keep their exact bends. When a diagram is wider
than the space it is placed in, its node labels wrap at word boundaries onto
balanced lines so the picture fits: the weaver passes the span width and the
build note reports it (`line 12: diagram labels wrapped onto shorter lines to
fit 17.8cm (22.9cm -> 17.6cm)`). A diagram that fits is byte-identical. New:
`ikat flowchart --width W` (cm) and `flowchart_to_tikz(..., width=)`; both
default to the natural size, which is exactly the old output.

### Geometry (L2)
`ikat layout` and the weave-time auto-adaptation measure the document's own
geometry: `column_cm`, `textwidth_cm` and `textheight_cm` are derived from
`[document] columns`, the class or the template head (probe-calibrated:
`article-1col` 16.51cm, `article-2col` 17.78/8.71, `article-3col` 18.54/5.95,
`ieee-conference` 17.8/8.9, `acm-sigconf` 17.79/8.48, `aps` 17.92/8.65,
`elsevier` 13.71, `springer-llncs` 12.2, a template-less `article` 12.65 in
one column and 16.48/8.07 with `twocolumn`), or from `[document] margins`;
an explicit `[layout]` key still wins. A one-column document is no longer
measured against an 8.9cm IEEE column, so `figure*`/`table*` are never
emitted there. Tables read the same numbers (`Config::geometry()`). A diagram
the document declares `wide` keeps the full measure once it is 1.15× wider
than the column. Shrunk diagrams emit `[scale=f,transform shape]`: node boxes
and text scale with the coordinates, so a `width=` fraction can no longer
overflow its float.

### Tables (L3)
Math cells are measured from their rendered parts instead of their source
characters: a `$...$` span is no longer one unbreakable token (the review's
6.9cm "token" is 3.1cm) and the table sets upright where it belongs. The
landscape decision has one source of truth: the build note and the
`ikat layout` reason name the page that is emitted, and "landscape pages are
off" appears only with `[tables] landscape = false`. Every table's column spec
is now derived from its cells — ragged-right `X` columns instead of justified
ones, `\hsize` weights from the p90 cell width summing to the column count,
`l`/`c` for short id/number columns, and a floor so no column is narrower than
its widest unbreakable word (a table too wide for its span keeps the equal
split). This is the default for every table ikat sizes itself; it no longer
depends on `[tables] compact_tables`. Explicit `table_specs` still win, and a
spec without an `X` says it leaves the span unfilled.

## v0.21.0 — P2: render surface

Stage P2 of `docs/PLAN-RENDER.md`: the two verbs, the Python functions and the
packaging around them. No `.tex`/Markdown output changes, no error-text
changes, version stays 0.20.0, and `tests/fixtures/port/generate.py --check` is
11/11 `ok` with `cli_help.txt`'s only diff the two new subcommands.

- **`ikat render PAPER.pdf` / `ikat overview PAPER.pdf`** in `src/cli.rs`,
  behind `#[cfg(feature = "render")]`: the plan's §2 options and defaults
  (`--pages`, `--format`, `--dpi`/`--width` as a clap conflict, `--quality`,
  `-o/--out`, `--pdfium`; overview adds `--per-sheet`, `--cols`,
  `--tile-width`, `--gap`, `--background` and `--format pdf`). One written
  path per line on stdout; exit 1 for the `ValueError` / `FileNotFoundError`
  / `PdfiumNotFound` classes (the first printed bare, the others under the
  verb's name, like the other verbs).
- **Python**: `_core.render_pages`, `_core.render_overview` and
  `_core.parse_page_spec` (python + render features) return `pathlib.Path`
  lists and ints; `python/ikat/render.py` carries the documented signatures and
  passes the installed package directory as the extra pdfium search directory;
  `render_pages`, `render_overview`, `parse_page_spec` and `PdfiumNotFound` are
  re-exported from `ikat` and added to `__all__` (`tests/test_public_api.py`
  pins them next to the pre-port list). pdfium binds once per process, which
  the docstrings say.
- **Packaging**: `pyproject.toml` builds the wheel with `python`, `cli` and
  `render`; the release binary lane builds `cli,mcp,render`. Each wheel job
  fetches its platform's pdfium into `python/ikat/` before `maturin build`, so
  the wheel carries the library and `pdfium-LICENSE` next to `_core`; each
  binary job puts both next to `ikat(.exe)` in the uploaded archive, and both
  jobs smoke-test a real render. `scripts/fetch_pdfium.py` names the licence
  `pdfium-LICENSE` (one unambiguous name in the package).
- **Tests**: CLI parsing/wording tests for both verbs, `tests/cli_binary.rs`
  runs the built binary on the three-page fixture (`render` file names and
  count, `overview --per-sheet 2` sheets, `overview --format pdf`), and
  `tests/test_render.py` pins the Python contract including the error classes
  in subprocesses (the binding is process-global). The render tests now clean
  their `%TEMP%` trees up through a `Drop` guard, a P1 leftover.
- **Hardened pdfium lookup (security fix, CWE-427).** The first cut of
  §4 walked `std::env::current_dir()` and its ancestors for
  `vendor/pdfium/<platform>/` and always kept pdfium's system-library
  binding, so `ikat render x.pdf` inside a downloaded repo or archive would
  load and execute that tree's `pdfium.dll`; the `CARGO_MANIFEST_DIR` root
  baked into release artifacts named a CI build path that can be creatable
  on a user machine; and Windows' `LoadLibrary` order (macOS `dlopen`
  fallbacks) include the current directory. The lookup is now exactly
  `--pdfium`, `IKAT_PDFIUM`, the executable's directory, the installed
  package directory, then `<CARGO_MANIFEST_DIR>/vendor/pdfium/<platform>/`
  in **debug** builds only (one directory, no ancestor walk — release builds
  compile the path out), and pdfium's own system search on **Linux only**.
  The current directory is never searched in any build, and `PdfiumNotFound`
  lists only the places actually tried. Consequences: the release pytest
  lane gets `IKAT_PDFIUM` from a new `tests/conftest.py` (which fails
  loudly, never skips, when the library is missing), the binary release
  job copies the library next to `ikat(.exe)` before its render smoke test,
  and `maturin develop --release` in a checkout needs
  `IKAT_PDFIUM=vendor/pdfium/<platform>` (a debug build still finds it).
  Fixing the release lanes found a second gap: a wheel's **console script**
  could never reach the library the wheel bundles (only `ikat.render` passed
  the package directory), so `ikat render` from a `pip install` failed unless
  the user set `IKAT_PDFIUM`. `python/ikat/cli.py` now hands that directory
  over itself, and `_core.pdfium_library_name()` /
  `_core.pdfium_platform_dir()` give the Python hosts one vocabulary for the
  platform names; the wheel job's smoke test renders through the console
  script as well as the API.
- **Docs**: `ikat-cli`/`ikat-api` SKILL.md packs, `docs/QUICKREF.md`,
  `docs/ARCHITECTURE.md` (module map + the pdfium run-time dependency) and the
  README command list.

### v0.21.0 — P1: render core (merged with P2)

Stage P1 of `docs/PLAN-RENDER.md`: the pdfium-backed core behind the
`render` and `overview` verbs, as a library only. No CLI flag and no
Python function ships in this stage (that is P2), no `.tex` or PDF
output changes, and `tests/fixtures/port/generate.py --check` is 11/11
`ok` with nothing re-recorded. Version stays 0.20.0.

- **`src/render.rs`**, behind the new cargo feature `render =
  ["dep:pdfium-render", "dep:image"]`: `parse_page_spec` (the shared
  `--pages` grammar: `N`, `N-M`, `N-`, `-M`, `all`, order kept,
  duplicates kept), `RenderOpts`/`OverviewOpts` with the documented
  defaults, `render_pages` (one image per page, `<stem>-p<NN>.<ext>`,
  padded to the page count's digits) and `render_overview` (raster
  png/webp/jpg sheets *and* a vector N-up PDF, `--per-sheet` splitting
  with `-01`/`-02` suffixes, equal sheet sizes, centred cells,
  transparent or coloured background). `parse_page_spec`, the option
  types, the lookup order and the error texts are compiled and tested
  without the feature, so the spec grammar is covered by a plain
  `cargo test`.
- **pdfium is a run-time dependency.** `pdfium-render` is built for
  dynamic loading only (pre-generated bindings, no C/C++ at build time,
  no `bindgen`), and `image` carries three encoders (`png`, `jpeg`,
  `webp`), no decoders and no rayon. The lookup order is the plan's:
  explicit path, `IKAT_PDFIUM`, the executable's directory, the
  installed `ikat` package directory (passed in by the Python layer in
  P2), `vendor/pdfium/<platform>/` found by walking up from the working
  directory and from `CARGO_MANIFEST_DIR`, then the system library path.
  *P2 replaced this order with a hardened one — the current directory
  walk and the release-build manifest path were a DLL-planting hole; see
  "Hardened pdfium lookup" below.*
- **`scripts/fetch_pdfium.py`** pins one `bblanchon/pdfium-binaries`
  release (`chromium/8125`, the build `pdfium-render`'s `pdfium_latest`
  bindings target) with the sha256 of each archive for win-x64,
  linux-x64, linux-arm64, mac-x64 and mac-arm64, verifies it, and
  unpacks the library and pdfium's LICENSE into `vendor/pdfium/<platform>/`
  (gitignored). `--platform` and `--dest` override the platform and the
  destination; a second run is a no-op.
- **`ErrorKind::Pdfium`** and the Python exception
  **`PdfiumNotFound(RuntimeError)`**, created with `create_exception!`
  like `CompileError`. A missing library says where it looked and how to
  fetch it; the message lists every candidate and ends with the fix.
- **Tests**: a table-driven spec parser (every form, every message),
  the lookup order against fake directories, and end-to-end runs on a
  committed three-page fixture (`tests/fixtures/render/`,
  regenerated by its own `generate.py`): file count, names, zero
  padding, pixel size for `--dpi` and `--width`, magic bytes for all
  three raster formats, overview grid geometry, per-sheet splitting,
  transparent-background alpha, and the PDF overview's page count and
  vector-only content. 25 render tests, 0 skipped.

## v0.20.0 — R6: errors and leftovers


Stage R6 of the Rust port (`docs/PORT-TO-RUST.md`, the last one): the
error classes and the Python leftovers. No output changes — the
`tests/fixtures/port/generate.py --check` oracle is 11/11 `ok` with no
fixture re-recorded, `cargo test` is green on every feature
combination (413 tests with `--features cli,mcp`) and `pytest -q` is
183 passed / 0 skipped. Version stays 0.19.0 (the 0.20.0 bump is the
release step).

- **`ErrorKind` (`src/error.rs`)** — the five exception classes the
  Python surface raises, decided in Rust: `Data` → `ValueError`,
  `Compile` → `CompileError` (`RuntimeError`), `Skill` →
  `SkillNotFound` (`KeyError`), `NotFound` → `FileNotFoundError`,
  `Io` → `OSError`. `ErrorKind::to_pyerr` is the only place a `PyErr`
  is built; `document::HostError::kind` and `registry::ToolError::kind`
  pick the kind, so a call site cannot pick a class by accident.
- **`CompileError` and `SkillNotFound` are Rust types now**, made with
  pyo3 `create_exception!` and exported from `_core`. Same bases, same
  messages, same import paths — `ikat.compile.CompileError` and
  `ikat.skills.SkillNotFound` — so `except CompileError`,
  `except KeyError` and `pytest.raises(...)` clauses in `tests/` and
  user code are unchanged. The `CompileFailed` marker and both Python
  re-wraps are gone, so a compile failure reaches the caller with one
  fewer `raise ... from None`; `ikat.standalone.CompileError` (an
  import that existed only to re-raise) is gone with them, and
  `ikat.standalone.compile_standalone` raises the same object.
- **Leftovers gone**: `python/ikat/` 1,136 → **1,002 lines** —
  `registry.py` 259 → 191 (the 15 tool callables are one factory over
  the Rust spec instead of 15 hand-written `_call` bodies),
  `skills/__init__.py` 114 → 90, `compile.py` 54 → 38, `texenv.py`
  43 → 27, `standalone.py` 33 → 29, `pipeline.py` 42 → 35,
  `layout.py` 60 → 58, `preset.py` 16 → 23 (the `Path` `regen.py`
  passes), `document.py` 161 → 152,
  `__init__.py` 93 → 98 (docstring; the import list is the surface),
  `cli.py`/`mcp_server.py` unchanged (both are pinned: argparse's
  `ikat help` text and the FastMCP transport). No module could be
  deleted outright: every `ikat.<module>` path is imported by a test,
  an example or the R0 fixture generator, so each is now a re-export
  surface. `ikat.__all__` keeps all 43 pre-port names
  (`tests/test_public_api.py` pins them against v0.13.7's list); the
  stage briefly dropped `parse_config`, `read_skeleton` and
  `read_template`, which were restored before release.
- **Platform newlines restored** (`src/document.rs`): the standalone
  `fig.tex`, the tectonic `.tex` copy and the tectonic/texres stdout
  logs went through `std::fs::write` since R3 and came out LF on
  Windows. They now use the `Path.write_text` rule again (logs with
  `text=True` universal newlines first), so every example `.tex` is
  byte-identical to v0.13.7, not just to the previous stage.
- **`ikat mcp`** (`src/cli.rs`, `#[cfg(feature = "mcp")]`): the R5
  follow-up. The native binary serves the registry over MCP on stdio
  through `mcp::serve_stdio`, no Python and no MCP SDK. The wheel is
  built with `python,cli` only, so the pip CLI's tree, the
  argparse view and `cli_help.txt` are unchanged; `.github/workflows/
  release.yml` now builds the released binaries with `--features
  cli,mcp` and smoke-tests the verb.
- **Docs**: `docs/ARCHITECTURE.md` rewritten for the boundary the port
  produced (Rust owns model, text, host I/O, CLI, registry, MCP; Python
  is the binding, the console shim and the FastMCP glue), with the
  error-text contract in §7 extended by the class table;
  `docs/PORT-TO-RUST.md` §0 carries the done status and the measured
  end state, §7 a status per stage.
- **Tests**: `tests/test_error_classes.py` (the classes are the same
  objects at every import path and keep their bases; `compile_pdf` and
  `skill_text`/`install` raise them), `src/error.rs`'s
  `every_kind_names_its_python_class`, `src/document.rs`'s
  `host_errors_keep_their_python_classes`, and
  `tests/cli_binary.rs`'s `mcp_serves_the_registry_over_stdio`
  (`initialize` + `tools/list` against the real binary, `mcp`-gated).

## v0.19.0 — R5: MCP schema pipeline

Stage R5 of the Rust port (`docs/PORT-TO-RUST.md`, decision 1): the
agent-tool registry is Rust data and the Python layer is the transport.
No output changes — `generate.py --check` is 11/11 `ok` with
`registry_llm_tool_definitions.txt` byte-identical, and every Python name
survives as a delegation.

- **`ikat help --json` is native** (merge with R4): `cli::tool_definitions_json()`
  returns `registry::llm_tool_definitions_json()`, so the standalone
  binary prints the registry (exit 0, no Python) instead of exiting 2.
  `cli.py`'s `help --json` prints `_core.llm_tool_definitions()`, the
  same bytes; only the argparse-worded text help stays in the shim.
- **`src/registry.rs`** (new): the fourteen tool specs as serde data —
  name, description, argument table, result kind, MCP annotation flags —
  one typed argument struct per tool (`#[derive(Deserialize, JsonSchema)]`)
  whose `schemars` object schema is the tool's input schema. `required`
  is rewritten from the argument table (the structs carry materialised
  defaults), and the legend vocabulary is injected from
  `plot::LegendPos::KEYWORDS`, so the schema cannot restate either.
  New dependency: `schemars` (`derive`).
- **Validation in Rust**: unknown keys, missing required arguments,
  types, closed vocabularies, the plot-width rule (`fill`/`""` or
  `plot::MIN_W..=1.0`), and the "exactly one mermaid/chart fence" rule
  (`registry::single_fence`, which `ikat standalone` can share) all fail
  with messages naming the tool and the argument. `serde_json` then
  deserialises the filled map, so the validator and the dispatcher are
  one declaration.
- **Dispatch in Rust**: the tools run the library directly —
  `document::build_document`, `mermaid`, `plot`/`preset`,
  `autolayout::suggest_layout_json`/`layout_report`,
  `standalone::{fence_to_tikz, wrap_standalone}`, `compile::{check,
  ensure}`, `templates::*`. Result JSON is serialised from typed structs,
  so every key order the Python dicts had survives.
- **`_core.registry_json()` / `_core.llm_tool_definitions()` /
  `_core.call_tool(name, args_json)`**: the three surfaces. The LLM
  definitions are rendered with Python's `json.dumps(..., indent=1)`
  spelling (one-space indent, `\uXXXX` for non-ASCII), which is what
  stage R4's `ikat help --json` prints — `llm_tool_definitions_json()` in
  `registry.rs` is that string.
- **`registry.py` 444 → 261 lines**: `TOOL_REGISTRY`, `ToolParam`,
  `ToolSpec`, `execute_tool`, `llm_tool_definitions`, `LEGEND_KEYWORDS`
  and the per-tool callables are views/delegations over `_core`. The
  Python copies of `plot_width`, `LEGEND_KEYWORDS` and the fence rule are
  gone, and the `SyntaxWarning` from `\l` in a registry docstring went
  with them.
- **`mcp_server.py` 187 → 105 lines**: FastMCP transport glue. Tool
  names, descriptions, argument names, annotations, the server
  instructions (`registry::INSTRUCTIONS`, one copy) and the four
  `skill://…` resources are unchanged; each tool's signature is rebuilt
  from the Rust parameter specs and every call routes through
  `_core.call_tool`.
- **Duplication ledger rows folded**: `plot::lineplot_series` now owns
  the names/yss/errs length check (the PyO3 entry point and the tool
  share it), and `autolayout`'s loose plot-attr reader moved into
  `pipeline::parse_loose_attrs`, which shares the attribute-name lexer
  with the strict parsers but keeps its lenient verdicts (caller-owned
  attrs must not turn into auto-layout errors).
- **Tests**: `cargo test` 373 passed / 1 ignored without the `python`
  feature and with it, plus 4 integration tests (18 new registry tests:
  a frozen argument snapshot per tool, validation errors, `call_tool`
  round trips, the registry JSON contract, the `indent=1` rendering);
  `pytest` 178 passed / 0 skipped, including a new
  `tests/test_mcp_stdio.py` that starts `python -m ikat.mcp_server` over
  stdio and lists/calls the real tools. `generate.py --check` 11/11 `ok`,
  no fixture regenerated.
- **Optional Rust MCP server (`mcp` feature, the plan's follow-up)**:
  `src/mcp.rs` serves the same registry over stdio with `rmcp` — tool
  list and input schemas from `registry::mcp_tools()`, the instructions
  from `registry::INSTRUCTIONS`, tool failures as `isError` results, and
  `serve_stdio()` as the entry point (an ordinary `fn`, it builds its own
  runtime). `examples/mcp_stdio.rs` runs it; no CLI subcommand is wired
  to it (stage R4 owns the command tree). New optional dependencies:
  `rmcp` + `tokio`. `cargo test --features mcp` 375 passed / 1 ignored,
  and a real stdio session lists the 14 tools with the same schemas,
  enums and annotations and calls `version`, `get_template` and
  `lineplot_to_tikz` successfully.
## v0.18.0 — R4: native CLI binary

Stage R4 of the Rust port (`docs/PORT-TO-RUST.md` §7, decision 2): the
command line moves into the crate, so `ikat` is a real binary that runs
with no Python installed. No output changes — every flag, default,
exit code and failure message is the one `python/ikat/cli.py` produced,
and the R0 fixtures in `tests/fixtures/port/` (including the argparse
`--help` text) are still byte-identical. Version untouched; the phase
bump lands with the merge.

- **`src/cli.rs`**: the clap (derive) tree for all 15 verbs plus the
  three `skills` subcommands, and one library entry
  `pub fn run(args) -> i32`. Every subcommand body calls the library
  directly — `build_paths`/`build_document`, `compile_pdf`, texenv,
  templates, skills, `fence_to_tikz`, `suggest_layout`/`apply_layout`,
  the plot emitters — instead of marshalling through PyO3 the way the
  argparse bodies did. Output and stdin cross a small `CliIo` seam, so
  the binary talks to process stdio while the extension module talks to
  `sys.stdout`/`sys.stderr`/`sys.stdin` (`pytest`'s `capsys` and a
  monkeypatched `sys.stdin` keep working unchanged).
- **`src/main.rs`**: `[[bin]] ikat`, `required-features = ["cli"]`, one
  call into `cli::run`, exit with its code. `cli::run` installs
  `src/console.rs` on Windows: `WriteConsoleW` when the handle is a
  console, plain UTF-8 bytes when it is a pipe or a file, so cp1252
  terminals render error echoes instead of mojibake — and no
  `SetConsoleOutputCP` side effect on the user's shell.
- **`_core.cli_main(argv)`** is the same `cli::run` from Python;
  `python/ikat/cli.py` shrinks from 680 lines to the console-script
  shim (the UTF-8 stdio fix, the `help` verb, and `build_parser()`).
  `build_parser()` declares nothing any more: it renders
  `_core.cli_spec()` — the same clap tree, dumped as data — into
  argparse objects, because the R0 help fixture and the skill drift
  tests read argparse internals. A flag therefore cannot be taught in
  one host and missing in the other.
- **`ikat help` stays Python's until R5**: the registry dump
  (`llm_tool_definitions()`) belongs to `python/ikat/registry.py`, which
  stage R5 moves. `cli::tool_definitions_json()` is the seam (returning
  `None`, wired at merge); the native binary prints one line and exits 2
  for `help --json`, while `cli.py` intercepts `help` and keeps today's
  behaviour for `pip install` users.
- **Quirks kept**: bare `ikat` prints help and exits 0, usage errors
  exit 2, `ValueError`/`FileNotFoundError`-class failures exit 1 with
  the message unchanged, `--author-affil A:N[,N…]` is parsed 1-based
  with the same two error strings, `skills install` gates `--dest`
  against `--project`, and `--template-dir` is on every head/skeleton
  verb (R2).
- **Python policy still consulted where it is a seam**: `skills
  install`'s default destinations live in `src/skills.rs` now (the
  binary needs them) with `ikat.skills.default_destinations` delegating
  to `_core`, and the CLI asks *that name* at run time so tests can
  monkeypatch.
- **`release.yml` binary lane**: `cargo build --release --features cli
  --bin ikat` on ubuntu/windows/macos, smoke-tested and attached to the
  tag's release next to the wheels. The wheel lane is unchanged.
- **Tests**: clap-tree unit tests (names/metavars/`store_true`/append,
  the `--author-affil` and `--authors-max` wordings, `skills` gating,
  `check`'s Python-shaped JSON) plus `tests/cli_binary.rs`, which runs
  the built binary with an empty `PATH` and compares its `.tex` to
  `_core::build_paths` — the port's "no interpreter" claim, measured.

## v0.17.0 — R3: host I/O

Stage R3 of the Rust port (`docs/PORT-TO-RUST.md`, decision 5): the
filesystem and the processes move into the crate, so "Rust never
touches the filesystem" is replaced by "Rust owns the filesystem it was
given" (`docs/ARCHITECTURE.md` §1). No output changes — the R0
fixtures in `tests/fixtures/port/` are byte-identical, `ikat-paper`
weaves the same `.tex` byte-for-byte, and every Python name survives as
a one-line delegation. Version untouched; the phase bump lands with the
merge.

- **Compiler driver** (new `src/compile.rs`): `compile_pdf` with the
  pdflatex/bibtex ladder, the 600/120/900 s timeouts, the PDF-exists
  check written once, and the tectonic/texres cascades — all
  `std::process::Command`. Executables resolve through `PATH` +
  `PATHEXT`, so `tlmgr.bat`/`latexmk.bat` are found as paths (a bare
  `tlmgr` is a WinError 2 on Windows); output is captured on reader
  threads so a chatty engine cannot deadlock on a full pipe, and a
  timeout kills the child. `python/ikat/compile.py` keeps
  `CompileError` — the wrapper re-raises it from the core's
  distinguishable `CompileFailed` marker — and `tex_for_tectonic` as a
  delegation.
- **texenv into `compile.rs`**: `needs`, `probe` (one `kpsewhich` call,
  basename match), `check` and `ensure` (one `tlmgr install`, sorted
  packages, re-probe, manual-hint fallbacks) return the same report
  dicts in the same key order. `python/ikat/texenv.py` is four
  delegations; `MANUAL_HINT` has one copy, in Rust.
- **Document host layer** (new `src/document.rs`): `build_from_paths`
  path resolution, `[template] preamble_file`/`skeleton` reads,
  `_resolve_local_figures` (stat + format check + `#page=N`),
  `_pdf_page_count` on `flate2` instead of `zlib`, and the
  `with_file` attribution that used to wrap the call in Python. Reads
  keep `Path.read_text` semantics (strict UTF-8, universal newlines);
  errors keep their Python classes (`FileNotFoundError`/`OSError`/
  `ValueError`/`KeyError`). New dependency: `flate2` (the only
  unavoidable one per §8).
- **`build_paths` is a public Rust entry** (`lib.rs`, no Python
  needed) with `BuildSpec`/`BuildResult`/`DiagramEntry` re-exported, so
  stage R4's native binary calls it directly. `tests/build_paths.rs`
  builds documents from files on disk, resolves a local figure, reads a
  head file and checks an attributed error — all without the `python`
  feature.
- **`tex_for_tectonic` post-pass deleted**: the inputenc line's owner
  is `doc::tex_for_tectonic`, next to the preamble that emits it;
  `src/compile.rs` asks for the variant and `compile.py` never edits
  Rust output again (ARCHITECTURE §1 now says so).
- **`compile_standalone`, `preset.load_preset`, `skills.install` into
  Rust**: the standalone mkdir/write/compile, the preset path probe and
  read (it never raises on a 300-char JSON probe), and the skill copy
  loop (marker check, `installed`/`skipped`/`updated`, `~` expansion).
  `fence_to_tikz("chart", body)` reads a path again, the behaviour R1
  dropped — it calls the same `load_preset` rule, not a copy.
- **Test seams**: the four monkeypatched seams (`test_core.py`,
  `test_surface.py`, `test_texenv.py`, `test_standalone.py`) and the
  engine-passthrough test now put a fake executable first on `PATH`
  (`tests/fake_tex.py`: a `.bat` shim on Windows, `#!/bin/sh`
  elsewhere, recording its argv), because patching `shutil.which` /
  `subprocess.run` no longer reaches the code.
- **Tests**: `cargo test` 355 passed / 1 ignored without the `python`
  feature and with it, plus 4 integration tests; `pytest` 177 passed /
  0 skipped. `generate.py --check` 11/11 `ok`, no fixture regenerated;
  `examples/headsproof.py`, `examples/standalone/proofs.py` and
  `examples/ikat-paper/build.py` green; the showcase `.tex` is
  byte-identical (24608 bytes, md5 `d260d46f…`) and the PDF keeps its
  7 pages.

## v0.16.0 — R2: data models and assets

Stage R2 of the Rust port (`docs/PORT-TO-RUST.md`, decisions 3 and 4):
the document model and the shipped assets move into the crate, and the
Python package keeps names, not copies. Every emitted `.tex` byte is
unchanged — `examples/ikat-paper/build.py` writes a byte-identical
document — and `tests/test_paper.py`, `test_template`, `test_skeleton`
and `examples/headsproof.py` stay as they were.

- **One data model** (new `src/model.rs`): `BuildSpec`, `BuildResult`,
  `DiagramEntry` and `LocalFigure` are `#[pyclass]` structs with
  `#[derive(Serialize, Deserialize)]`, `get_all`/`set_all` properties,
  `__repr__`, `__eq__`, `.to_dict()`, a `from_dict` classmethod and
  keyword constructors with the dataclasses' defaults — Rust now owns
  defaults and validation, and the serde `BuildSpec` in `doc.rs` *is*
  this type (no second schema). Field order is the JSON key order, so
  `to_json()` reproduces `json.dumps`' shape (`", "`/`": "`, sorted
  `bib_keys`); `tests/fixtures/port/document_spec.txt` still matches
  byte-for-byte. `table_specs` is a `TableSpecs` newtype so a Python
  dict may key by `2` or `"2"` and both normalise to the JSON key the
  weaver looks up.
- **The Python dataclasses are gone** (`python/ikat/document.py`):
  `BuildSpec` and friends are re-exported from `ikat._core`,
  `to_json`/`spec_from_dict` are thin delegations, `TEMPLATE_PRESETS`
  is the core's dict view, and `_core.build_document(md, toml, spec)`
  takes the `BuildSpec` object and returns `BuildResult` instead of
  JSON (no round trip, no `dataclasses.replace`). One consumer had to
  change shape: `cli.py:_apply_authors` now assigns the front-matter
  lists instead of `list.extend`-ing what a getter returned, because
  pyclass fields read back copies. `tests/test_surface.py`'s
  `spec.__dict__.update(...)` becomes `BuildSpec.from_dict(...)` — the
  same round trip through `to_json`, the only test change.
- **Templates are embedded** (new `src/templates.rs`): the nine heads
  and `skeleton-plain.tex` moved from `python/ikat/templates/` to
  `templates/` at the repo root and ride in the crate with
  `include_str!`. `TEMPLATE_PRESETS` moved to Rust too. Lookup is per
  name: `--template-dir`/`template_dir=`, then `IKAT_TEMPLATE_DIR`,
  then the embedded copy (so one overridden head keeps the other
  eight). `list_templates`, `list_skeletons`, `template_path`,
  `template_preset` call `_core`; a `template_materialise(dir)` helper
  writes the embedded copies out (the default cache is
  `$TMP/ikat-templates-<version>`) so `template_path()` still returns
  a `Path`, and `importlib.resources` is gone for templates. The wheel
  no longer ships `ikat/templates/` — the `.pyd` carries them and a
  clean-venv install materialises them on first use.
- **`--template-dir DIR`** on `ikat templates`, `ikat template`,
  `ikat skeletons` and `ikat skeleton` (argparse for now), documented
  in the `ikat-cli` skill so the flag drift test keeps passing. The
  flag is the owner decision in `PORT-TO-RUST.md` §9.4, so
  `tests/fixtures/port/cli_help.txt` was regenerated as part of this
  stage: the diff is the four usage lines, the new option's help text
  and the `-h` column rewrap, nothing else. The other ten R0 fixtures
  are untouched; `generate.py --check` reports them `ok`.
- **Skills are embedded** (new `src/skills.rs`): the four `SKILL.md`
  packs are `include_str!`-embedded, and the frontmatter parser plus
  `skill_text`/`skill_description` live in Rust. `python/ikat/skills/`
  keeps `SkillNotFound`, destinations and the file copy (`install`
  now writes the text it reads from `_core`), so file I/O waits for
  stage R3. Embedded text is published with LF endings whatever the
  checkout uses, so `install` and the MCP resources keep matching.
- **Tests**: 22 new Rust unit tests — model defaults and the frozen
  JSON shape, serde round-trip, unknown-key behaviour, `table_specs`
  key validation, entry-key errors, template lookup order
  (arg > env > embedded), materialise idempotence, and skill
  frontmatter (fences, block scalars, quotes, rotten packs).
  `cargo test` 294 passed / 1 ignored, `pytest` 171 passed / 3 skipped.
## v0.15.0 — R1: pure text layer

Stage R1 of the Rust port (`docs/PORT-TO-RUST.md`): the pure text
layer moves out of Python. No output changes — the R0 fixtures in
`tests/fixtures/port/` are byte-identical, `examples/ikat-paper`
weaves the same body and document `.tex`, and every Python name
survives as a delegation.

- **Pipeline into Rust** (`src/pipeline.rs`, new): `extract_fences`,
  the fence attribute rules, `resolve_span`, `resolve_pos`,
  `figure_env`, `config_spans` and `weave_fragment`. `Element` is
  `_core.Element` (`#[pyclass]`, same attribute names, so
  `el.captionpos` / `el.width` still work); `python/ikat/pipeline.py`
  keeps the names and the docstrings only.
- **One attribute parser** (`pipeline::parse_attrs`): the fragment
  path (`weave_fragment`) and the document path (`convert`,
  `%% table`, plot attrs) now share one scanner, one value
  vocabulary (`config::POS_NAMES`/`CAPTIONPOS_NAMES`), one width
  rule and one message table. They differ only in the two policies
  the oracle pins: substring key lookup with unknown-key tolerance
  on the fragment path (so `{captionpos=top}` also sets `pos`, and
  `{width=0.5\linewidth}` stays an error), exact `k=v` tokens with
  line/echo/caret context on the document path. `doc.rs` keeps
  `parse_attrs(attr, what, line)` as the presentation wrapper, so
  `ElemAttrs` now lives in one module.
- **Auto-layout rewriting into Rust** (`src/autolayout.rs`):
  `report` and `apply` (`_core.layout_report` / `_core.apply_layout`)
  replace the Markdown splicing in `python/ikat/layout.py` —
  `%% table` directives attach or insert, `captionpos` survives a
  rewrite, plot suggestions stay report-only. `suggest` still returns
  the same JSON.
- **Standalone into Rust** (`src/standalone.rs`, new):
  `fence_to_tikz` (mermaid/chart dispatch and its error prefixes) and
  `wrap_standalone`, which now builds its preamble from
  `doc::tex_requirements` instead of a hardcoded package list — the
  `tikz` class option still loads TikZ, so only the library line is
  kept and the wrapper stays byte-identical. `compile_standalone`
  (mkdir + write + engine) stays Python until R3.
- **`with_file` into Rust** (`src/error.rs`): `error_with_file`
  renders `file:line: message` (+ echo) from the Rust Display string,
  including head-file attribution for template/skeleton errors and
  the line-less `path: message` form; `document.with_file` keeps the
  call/catch and delegates the rendering.
- **Deleted duplication** (`docs/PORT-TO-RUST.md` §3 rows 1-5, 10,
  11): the Python copies of fence attribute parsing, span and pos
  resolution, the float wrapper, fence extraction, error rendering
  and the standalone package set are gone. `docs/ARCHITECTURE.md`
  §4.1 no longer claims a "Rust mirror of the span/pos logic pinned
  by shared vectors" — there is one implementation.
- **Tests**: 48 new `cargo test` cases (272 → 320, at least one per
  ported rule: the pinned quirks, the width rule split, the span/pos
  grids, `figure_env` branches, the weaver, the apply/report
  rewriting, the standalone wrapper and `with_file`). Not a release:
  no version bump, no output or error-text change.

## v0.14.0 — R0: port oracle and optional pyo3

Stage R0 of the Rust port (`docs/PORT-TO-RUST.md`) — foundation only,
no behaviour change. `tests/test_paper.py` stays byte-identical and
every emitted `.tex`/`.md` byte is unchanged; `cargo test` is 272
passed / 1 ignored before and after.

- **PyO3 is optional** (`Cargo.toml`, `src/lib.rs`): `pyo3` is an
  optional dependency behind the `python` feature, `crate-type` is
  `["cdylib", "rlib"]`, `default = []`, and `extension-module` moved
  out of the dependency into that feature. Every
  `#[pyfunction]`/`#[pymodule]` (with the `verr` helper and the
  prelude import) is `#[cfg(feature = "python")]`, so `cargo test` and
  a downstream Rust build link nothing Python-specific.
  `[tool.maturin] features = ["python"]` keeps `maturin develop`
  producing the same `ikat._core`, and the `tectonic` feature is
  untouched.
- **Version drift fixed** (`src/lib.rs`, `python/ikat/__init__.py`,
  `registry.py`): `_core.__version__` is `env!("CARGO_PKG_VERSION")`,
  the package re-exports it, and the registry/CLI read that — the
  Python literal that said 0.13.6 while everything else said 0.13.7 is
  gone. `tests/test_version.py` pins the module to `Cargo.toml`,
  `pyproject.toml` and `Cargo.lock`.
- **Port oracle** (`tests/fixtures/port/`, `tests/test_port_oracle.py`):
  the Python layer's current output recorded as checked-in fixtures —
  fence attribute lines with every error and their read order, the
  span/pos grids, `figure_env` strings, `extract_fences` on the
  showcase, standalone wrappers, `layout` report + apply rewrites,
  `with_file` error renderings (md vs head-file attribution,
  `line == 0` omission), `BuildSpec` JSON round-trip, `texenv.needs`,
  `llm_tool_definitions()` and every `--help` text. A generator script
  regenerates them; a pytest regenerates in memory and requires
  byte-identical output, so every later stage diffs against bytes
  instead of against a description.

## v0.13.7 — table layout in the flow

Table decisions were re-ordered and re-measured: a table is never
rotated as a single float again, captions no longer set widths, and
every table gets a small, fixed amount of breathing room.

- **Fit order fixed** (`table.rs`): the old ladder jumped from a
  too-narrow column straight to `sidewaystable` whenever 13 columns
  did not fit at `\scriptsize` — even when the text width, or one
  size smaller upright, held the table. One ladder now measures
  width *and* height at every rung: the `\columnwidth`, then
  wider spans across text columns (`table*`, `\dimexpr2\columnwidth+
  \columnsep` on a 3-column class), each at `\small` →
  `\footnotesize` → `\scriptsize`; then a real landscape page
  (`pdflscape`'s `landscape` environment, `[p]`, page `/Rotate 90`,
  so it reads correctly in a viewer); only then a split across
  page-sized floats with the header repeated.
- **Captions wrap to the table**: the float body is a `minipage` of
  the table's own width, so the caption is set at that width and can
  never widen the table (`width=` narrows both together).
- **Breathing room**: `\arraystretch` 1.12, `\extrarowheight` 1pt and
  `\tabcolsep` 7pt / 4pt / 3pt (one notch above the old 6/3/2pt),
  scoped so a bottom caption keeps its size. The width ruler now
  assumes exactly the padding it emits, and the height model counts
  the added air (`\arraystretch` × the real baselineskip +
  `\extrarowheight` per row).
- **Width follows need**: `[tables] span_steps` (default on) spends
  the smallest multi-column span that fits instead of always
  `\textwidth`; `[tables] landscape` (default on) allows or forbids
  the landscape rung; `[tables] arraystretch` tunes the row air.
  Existing `[spans]`/`span=` attrs keep their meaning (`wide` = up to
  the full width).
- **Advisor parity** (`autolayout.rs`, tables only): the shared
  decision reports the span, the landscape page and the level, so
  `ikat layout` and the weaver agree; `python/ikat/layout.py`
  documents that landscape pages are decided by the weaver.
- **Templates**: the shipped heads and the generated preamble load
  `pdflscape` when it is installed and fall back to `lscape` (graphics
  bundle) otherwise: `\IfFileExists{pdflscape.sty}{…}{\usepackage{lscape}}`.
  Same typeset page; only pdflscape turns the page upright in a PDF
  viewer. A custom head is validated to carry `lscape` or `pdflscape`
  when the body needs a landscape table.
- **Fixes**: a single `--author` no longer emits `\IEEEauthorblockN`
  outside IEEEtran (article/elsevier/llncs builds stopped on it);
  `--ensure-packages` calls `tlmgr` by its resolved path, so Windows
  finds `tlmgr.bat`.

### Diagram collision pass (also in v0.13.7)

Nodes, node labels and edge labels no longer overlap in generated
diagrams; the flow keeps its direction and shared rows/columns stay
shared.

- **Bounding boxes for every placed element**: nodes from the real
  label width (`layout::box_half_w`, floored at the old 1.7cm
  estimate), edge labels from their text plus the knockout padding
  (`label_half_w`). Routing, collision and measurement share one
  model.
- **Deterministic overlap pass** (`layout::separate_ranks`, after
  placement, before emit): within a rank, siblings are pushed apart
  along the cross axis by the overlap plus a 0.4cm gap, the rank is
  re-centred on its own centre, and coordinates snap to the printed
  0.1cm grid; the rank axis never moves. Separation-only and bounded
  (three passes, fixed order, no randomness), so a clear rank is
  byte-identical — proved by a before/after sweep over all 61
  diagram fences in the repo: only the three that overlapped change.
- **Edge-label nudge** (`layout::label_slot`): the `midway,above`
  slot is tried first, then fifteen grid-safe slots (below the line,
  then along it); exhaustion warns in `notes` and keeps the midpoint.
- **Sequence diagrams** place their participant columns through the
  same pass, so `alt`/`else` boxes now span the columns they end up
  over.
- **Measurement follows the growth** (`measure_tikz`): the placed
  boxes set the width when they beat the coordinate span plus
  margins, so auto-adapt sizes the wider diagram instead of clipping
  it. Clean diagrams measure exactly as before.
- **Bug fixed**: `placed_label_node` emitted its `\node … at (x,y)`
  without the terminating semicolon, so TikZ refused the whole
  picture ("Did you forget a semicolon?") — found by rendering the
  demo PDFs; a rerouted-edge label was enough to hit it.
- Tests: 228 cargo (was 212), 141 pytest, plus before/after demo
  PDFs in `examples/standalone/out/{before,after}/`.

### Diagram box model: line heights, frames, dark fills (also in v0.13.7)

Two paper figures were wrong, and the 0.13.7 collision pass could
not see either: `fig-read-questions` overlapped its three children
(both neighbours of the middle box) because nothing forced air into a
rank that was 0.03cm from touching, and `fig-stratum`'s black
Doctrine-I bar kept a second line outside its box, on top of the
engine frame. One box model now serves every path — flowchart,
subgraph/stratum, sequence, state composite and the standalone route
that produces the precompiled figure PDFs.

- **Height from the real line count** (`layout::node_half_h`, beside
  `box_half_w`): `lines × LINE_CM / 2 + NODE_PAD_CM`, floored at the
  one-line 0.45cm, so a two-line node owns a 1.08cm box. Routing,
  frames, both collision passes and `measure_tikz` read the same
  numbers.
- **Ranks separate along the flow too** (`layout::separate_rows`):
  whole ranks are pushed apart by their members' heights (with the
  frame's title band and bottom margin reserved on the rank that
  closes it), so a tall node cannot land on its neighbour's row. In
  `LR` the cross sweep now uses the height rather than a constant, so
  stacked multi-line siblings separate vertically.
- **The gap is promised, not implied** (`separate_ranks`): a rank is
  separated when its boxes are closer than `MIN_GAP_CM`, not only when
  they overlap; pushes and the re-centring shift snap outward/rigidly,
  so the printed grid cannot eat the air and the pass stays
  idempotent. Before/after sweep over all 61 diagram fences in the
  repo: 52 byte-identical, 4 differ only in the shared style head, 5
  move — every one a pair of boxes that was 0.03–0.3cm apart.
- **Frames are obstacles** (`cluster_box_fit_h`): a frame is measured
  from its members' *boxes* plus side air, the title band above and
  the margin below, snapped outward — it used to sit a fixed 1.2cm
  from member *centers*, cutting through every node box (the box
  model floors at 1.7). `cluster_box` is the default baseline the
  weave note compares against, so short-label subgraphs report
  nothing.
- **`{{label}}` is supported** as `hex` (black fill, `text=white`):
  it was a parse error, which is why the paper's stratum figure could
  not be generated at all. The label colour belongs to the node, so
  every line of a multi-line label is light — a mid-grey second line
  on black is unreadable.
- **Sequence diagrams** use the same height model: the lifeline starts
  below a two-line participant box and `alt`/`else` boxes are drawn
  from the tallest participant, not from a constant.
- Tests: 248 cargo (was 228), 147 pytest (was 141). The collision
  tests read the emitted picture (`layout::probe` now parses node
  heights, frame rectangles and anchored titles) and allow containment
  while forbidding a frame that *cuts* a box.

### Frame titles are obstacles, rank pitch is compact (also in v0.13.7)

The stratum figure still had two defects the box model could not see: the
`boundary → store` arrow ran straight through the engine frame's title, and
every rank sat on a fixed 2.4cm pitch, so a five-row figure carried 2–3 node
heights of dead air. Both are general now, not figure-specific.

- **A title never sits under an edge** (`layout::frame_with_title`,
  `mermaid::frame_title_spot`): a frame's title is placed on the side
  away from its incoming edges — top if the edges leave downwards,
  bottom if they arrive from above — in the left corner of that side
  when no edge segment crosses it, the right corner otherwise, and on
  the other side when both are busy. The side is chosen before
  placement so the band can be reserved where the title will land.
  Only when both sides are crossed does the title keep the preferred
  side with a `fill=white` knockout.
- **The band follows the title** (`layout::TitleSide`,
  `cluster_box_fit_side`): `FRAME_TOP_PAD` (0.65) is reserved on the
  title's side and `FRAME_BOTTOM_PAD` (0.25) on the other, in the frame
  rect *and* in the rank reserves. The rank that closes a frame from
  the title side pays for the band; the opposite one pays the margin.
  Frame x edges snap outward and the y edges inward, so the drawn frame
  can never exceed the placement envelope and eat the promised gap.
- **Compact rank stacking** (`layout::stack_rows`): the old fixed
  2.4cm pitch is gone; a row sits `down[k-1] + up[k] + MIN_GAP_CM`
  below its predecessor, so two one-line rows are 1.3cm apart. Only a
  row pair that an edge label actually spans pays for the label
  (`2 × (down + ABOVE_OFFSET + LABEL_HALF_H + MIN_GAP_CM)`), and rows
  snap outward on the 0.1cm grid. `separate_rows` stays as a no-op
  safety net, so the no-overlap guarantees are unchanged.
- **Frames as obstacles, both ways**: a frame stretched by a long
  title now hands that stretch to its members as sweep extent, so a
  neighbour sharing the rank is no longer cut by the frame's own edge
  (found by a state-composite test).
- Tests: 253 cargo (was 248), 149 pytest (was 147). Both defects are
  pinned from the emitted picture: `frame_title_moves_out_of_an_incoming_edge`,
  `frame_title_never_crosses_even_when_every_corner_is_busy`,
  `rank_pitch_is_compact_and_grows_only_for_labels`,
  `stacked_frames_hug_their_ranks`, `composite_title_keeps_out_of_the_transitions`,
  plus `test_frame_title_takes_a_corner_no_edge_enters` and
  `test_rank_pitch_is_compact_and_grows_only_for_labels` in pytest; the
  fixture sweep calls `assert_titles_clear` on every emitted subgraph.

### Text flow around headings and floats (also in v0.13.7)

- **No stretch voids under headings**: generated preambles, template
  heads and skeletons get `\raggedbottom` (`[typography] ragged_bottom`,
  default on) and `\ikatkeep{3\baselineskip}` replaces `\needspace`
  before headings, so two-column vertical justification no longer pumps
  a heading's afterskip into a 77pt gap.
- **Widow/club guards that stick**: set in one `\AtBeginDocument` block
  (classes reset them at load; `\@clubpenalty` is pinned too), and the
  skeleton path now receives `[typography]` at all.
- **In-text float spacing**: `\intextsep` is one baseline with no
  shrink in every class, so a `here` figure's caption no longer touches
  the next paragraph.
- **Ragged-right headings** where the class justifies them (centred
  IEEEtran headings untouched), so narrow-column headings no longer
  spread their words.
- **Caption-to-rule gap**: table captions inside the 0.13.7 minipage
  sat on the first rule (article's `\belowcaptionskip` is 0pt); both
  class skips are zeroed in the box and an explicit gap faces the table.
- Late preamble lines splice before the first code `\begin{document}`
  (a comment mentioning it broke revtex).

### Plot layout: width fill, collision boxes, readable note (also in v0.13.7)

Plot layout: the axis fills the space it is given, and nothing drawn
in it overlaps anything else. Driven by the paper's bar chart "Branch
cost is ancestry, not divergence" (`examples/regen/fig-trunk-branch`:
log-y, two series, a reference line labelled "zero-write fork", a
source note), generalised to both emitters.

- **Width follows the float** (`PlotWidth`): every plot emits
  `width=` against the surrounding `\linewidth` — `fill` by default, or
  a pinned fraction (`width` in the preset JSON / `--width` on the CLI /
  `width=` on `barchart_to_tikz`/`lineplot_to_tikz`). pgfplots measures
  the whole axis description, so the y label and tick labels are
  reserved *inside* the width and the box takes the rest; the rotated
  categorical tick labels, which pgfplots cannot measure, have their
  diagonal estimated and taken off too (`rot_label_reserve_cm`), so the
  picture no longer overhangs its slot. A fixed `240pt` axis in a wide
  float used to leave half the space empty.
- **Legend, refline label, bars and whiskers are collision boxes.**
  The `auto` legend is tested at its *measured* size instead of an
  oversized 30%×25% corner, so a one-row legend takes the free air
  over the bars; the under-axis row's drop follows the longest rotated
  tick label (the fixed `0.18` sat inside 45° labels). The refline
  label is placed first, into the first free slot along its line —
  above the right end, above the left end, then a "shelf" lifted above
  the bar band it would cross — so "zero-write fork" no longer runs
  over the Q3 bars, under the legend, or into the axis clip.
- **Y limits are explicit** (`data ± 10%`, pgfplots' measured default,
  plus one label row when a refline needs a shelf), so the drawn axis
  *is* the box the collision model tested and no whisker is clipped.
- **The source note is part of the picture**: a TikZ node inside the
  `tikzpicture`, `\footnotesize` (caption size) and `black!85`, 3pt
  under the lowest drawn edge, as wide as the plot. Appended after
  `\end{tikzpicture}` it was cropped away by the standalone `preview`
  build every plot goes through, and when it survived it landed a
  paragraph below the axis in light grey.
- **Measurement and surfaces agree**: `measure_plot` returns the
  column width (a filled plot has no natural width to fit) plus a
  height from the measured aspect and the rows stacked outside the box;
  plot suggestions are `force` with no `width=` attr (it only shrank a
  plot that already fit). Registry/MCP gained the `width` parameter,
  the CLI `--width`, and the skills document both.
- Showcase fixtures (`examples/regen`, `examples/ikat-paper`) regenerate
  their snapshots; the standalone wrappers now compile at the printed
  column width (8.9cm) and the showcase plots no longer pin `width=0.75`.
  221 cargo + 144 pytest.

## v0.13.6 — 2026-11-09

Submitted-manuscript fixes: tables fit the page, symbols stop failing,
and a core panic on UTF-8 math is gone. Driven by
`Navette_GA/literature/PAPER_ga_thinfilm_strategies_v3.md` (IEEEtran,
26-row ledger table, `10⁻⁵`/`X⁽¹⁾` prose, `∂`, `n̂` in display math).

- **Panic fixed**: `mathwidth` sliced by byte and panicked inside a
  multi-byte char (`start byte index 64 is not a char boundary; it is
  inside 'ẑ'`). All scans now step on char boundaries.
- **Tables fit vertically** (`[layout] auto_adapt`): the ladder had a
  width test and a pin-height test but no page-height test, so a prose
  table with no long token could not fit any page and LaTeX reported
  `Float too large for page by 520pt`. New estimate (wrapped lines ×
  real `\baselineskip` per level) picks `\small`/`\footnotesize`/
  `\scriptsize`, promotes to `table*` when the text width is the only
  way to fit, and splits into page-sized floats with the header
  repeated and the number continued (`\addtocounter{table}{-1}`) when
  even that is too tall. Every decision lands in `BuildResult.notes`.
- **Cells that no column can hold go wide** instead of printing on top
  of the next column; the width ruler now measures the longest
  hyphen/dash-separated fragment (TeX breaks there) with a 3% guard.
- **Superscripts, `∂`, and friends**: `⁰⁴⁵⁶⁷⁸⁹ⁿ⁺⁻⁼⁽⁾` collapse into
  one span (`10⁻⁵` → `10$^{-5}$`, `[0,1)ⁿ` → `[0,1)$^{n}$`); `∂ ∇ ∏ ∀
  ∃ ∈ ⊂ ∪ ∩ ⊗ ⊕ ⊥ ∼ ∝` map to their math commands, all under the one
  aggregated `unicode fallbacks` note.
- **Combining accents fold in math**: `n̂`/`ẑ`/`ñ` inside `$$…$$` and
  `$…$` become `\hat{n}`/`\hat{z}`/`\tilde{n}`. A mark with no atom to
  accent still fails with the accent hint — no silent `\hat{+}`.
- **Estimator calibration**: row pitch from the class's real
  baselineskip (0.40/0.35/0.30cm) and a prose-accurate ruler; the old
  padded pitch over-predicted height ~25% and shrank tables a level
  too far.
- **Showcase paper**: regenerated `paper-2026-10-05.tex` — 58 → 1
  overfull box, page count unchanged (24), 212 cargo + 144 pytest.

## v0.13.5 — 2026-11-09

MCP parity + skill audit (agents see adaptations too).

- `weave_document` returns `notes`: auto-adapt fixes, fallbacks,
  embedded figures reach MCP agents, not just CLI stderr
- All four skill packs audited: warn-and-render doctrine in
  `ikat` + `ikat-api`, notes channel in `ikat-cli` + `ikat-mcp`
  (the general + API doctrine still described fail-fast)
- No weave-behavior change (206 cargo + 139 pytest)

## v0.13.4 — 2026-11-09

Local-figure auto-embed (host verifies, core stays pure).

- Local `![alt](path)` embeds as a real float when host-verified:
  exists, PDF/PNG/JPG, single-page PDF (stdlib page scan) or
  `#page=N` fragment (explicit intent, pdfTeX `page=` option);
  caption from alt (`Figure N` fallback), `fig:localN` labels
  collision-checked, picture span, height cap
- Missing/wrong-format (GIF/SVG hint conversion)/multi-page/
  unverifiable targets degrade with precise notes, never TeX-log
  failures; remote hrefs unchanged (bridge downloads register
  via pre-fillable `local_figures`)
- Rust core still never touches the filesystem (explicit design
  rule, now documented)
- `tests/test_local_figures.py` pins it (206 cargo + 139 pytest)

## v0.13.3 — 2026-11-09

Warn-and-render compatibility (JATS-shaped manuscripts weave).

- Lists render as paragraphs (bullets strip, ordered numbers
  stay), one note per run — no more `lists are not in the subset`
- Unicode fallback table (smart quotes, U+2212 minus, legend
  symbols, subscripts ₄–₉): applications aggregate into one
  `unicode fallbacks:` note; only unrepresentable characters fail
- Reference definitions drop with a note; captionless tables take
  `Table N`; remote figures render as alt-text (alt-less omit);
  `[^l]` footnotes become `\footnote`; `<sub>`/`<sup>` become
  chemistry math — every adaptation in `BuildResult.notes`
- Baselines hold: showcase + frozen paper byte-identical;
  `tests/test_jats_compat.py` pins the new behavior (204 cargo +
  131 pytest)

## v0.13.2 — 2026-11-09

Figure auto-adapt: less warning, more fixing (probe report II).

- Weave-time auto-adaptation for inline mermaid diagrams: measured
  geometry fills un-set span/pos/width (narrow goes column, tall
  takes a dedicated page, column overflow shrinks above the
  label-crowding floor); explicit attrs always win
- Picture-mode height cap (`[width,height=0.85\textheight,
  keepaspectratio]`, `[floats] figure_max_height`): tall standalone
  PDFs scale instead of clipping; kill-switch `[layout]
  auto_adapt = false`
- Cluster boxes expand to fit long labels; routing clearance widens
  past the default for them (short labels route byte-identically)
- Every applied adaptation reports into `BuildResult.notes`
  (stderr on the CLI); plots/tables untouched
- Baselines hold: showcase `.tex` byte-identical before/after (7 pages, 0 overfulls),
  frozen paper's only delta is the cap string (MediaBox-proven
  no-op on all four PDFs); `tests/test_figure_baseline.py` pins it

## v0.13.1 — 2026-11-09

Combining diacritics fold (needle-math follow-up, one minor feature).

- Base+mark pairs (`n` + U+0302, `z` + U+030C, …) weave clean: the
  gate skips foldable pairs and every text emitter folds them to
  text-mode accents; precomposed Ẑ/ẑ map alongside (`322dec7`)
- Inside `$…$` math and display-math spans (verbatim math) combining
  marks fail with the exact math accent (`$\hat{n}$`) instead —
  text accents would break math mode; stacking, lone marks and
  non-alnum bases fail loud with U+ codes
- Plot titles/legends/ticks, the scalar author and preset footnotes
  render the same folds (they bypassed the transliteration tables)
- Proven end to end: folded accents compile under pdflatex
- Greek auto-map (external-transform follow-up): full alphabet +
  ς/ϵ/ϑ/ϕ/ϱ map to `$…$`-wrapped commands in text, bare in math
  (omicron → plain `o`; ε/ς follow the hint vocabulary); AMS-only
  ϰ/ϖ and other symbols still fail with exact hints

## v0.13.0 — 2026-11-08

External probe-report hardening batch: fail-fast instead of TeX-log
mysteries, plus a flowchart subset expansion.

- Weave-time unicode gate (`492380f`) — any non-ASCII outside the
  transliteration table + Latin pass-through fails with `file:line:`,
  caret, U+ code and replacement hint (Greek hints like the lambda
  one); wired into body, headings, captions, cells, display math,
  author names, plot labels/footnotes and diagram labels; the label
  emitter expanded to the full table; precompiled fences exempt
  (their labels never reach TeX)
- Bullet/ordered list markers rejected with the line instead of
  silently flattening (`492380f`)
- Math-aware emphasis (`492380f`) — emphasis spanning dollar-math
  emits textbf/textit around verbatim math instead of literal stars
- Flowchart `<-->` bidirectional edges + `&` fan-in/fan-out with
  all-pairs semantics (`b1642f0`); quoted edge labels verified and
  locked; short linear chains locked with a regression test
- Placeholder-author stderr warning on `build`/`weave` (`c414852`)
- Docs: manuscript-subset section (README), unicode gate + tag
  numbering + matrix-only rule (QUICKREF), strictness catalog
  (ARCHITECTURE), skill boundaries (ikat, ikat-api, ikat-cli)

## v0.12.0 — 2026-10-27

Docs + site engine-story sync (no code change over 0.11.2).

- Docs sync: the engine story across README/ARCHITECTURE/QUICKREF
  (`2f80d83`); LaTeX requirements scoped to the pdflatex engine
- site: the PDF story reflects the engine options (`daf66d5`);
  the TeX-boundary note covers all three engines (`591d622`)
- Pages: gate deploys on absolute-link check —
  `site/check_links.py` GETs every absolute href/src before the
  artifact upload (the skills-404 drift class) (`67f4006`);
  site skill links follow the M7.9 move (`4901a6c`)
- Installation hints: PyPI wheel as the primary path +
  TeX-tier guidance; the "not on PATH" CompileErrors carry the
  remedy (TinyTeX, `--no-pdf`, tectonic/texres) (`8c5e6c5`)
- README Layout section: complete module map (all 19 Rust
  modules, skills/ nested, site/ + workflows mapped) (`0e1ad02`)
- ROADMAP: 0.11.0 shipped; TeXres watch item added (`7a21066`);
  phase headings reflect completion (`95e0700`); document split
  into ROADMAP (planning) + CHANGELOG (this file)

## v0.11.2 — 2026-10-27

- texres engine: cascade slot + `--engine texres`
  (`3db4e6f`) — the texres one-binary Rust TeX distribution
  (LaTeX, packages, fonts, BibTeX bundled; nothing to install):
  `compile_pdf(engine="texres")`, stdout transcript kept beside
  the PDF for the CI gate, `ensure_packages` a no-op; example
  builders' choices updated; proven end-to-end on the demo, the
  showcase (7 pages, References), and the CLI

## v0.11.1 — 2026-10-27

- tectonic feature is Linux-gated; CI exercises the embed
  (`95a808d`) — the optional dep moved under
  `cfg(target_os = "linux")`, so `--features tectonic` resolves
  on every target (no-op off Linux) instead of failing the
  build; ubuntu CI compiles the embedded engine
  (`cargo test --features tectonic`); Windows keeps the binary
  cascade

## v0.11.0 — 2026-10-26

First release from merged `main`: tag `v0.11.0` pushed, PyPI
wheels (3.10–3.15 + PyPy, Trusted Publishing) and the crates.io
crate published.

- load_preset: POSIX long-string fix (`a070802`) —
  `Path.is_file()` on a >NAME_MAX string raises ENAMETOOLONG on
  POSIX (Windows answers False); regression test added
- handwoven showcase ports the engine's winning attrs →
  hand == auto byte-identical (`6e469e4`); site asset = the
  auto-layout paper (`e9bb1cd`); auto-proof provenance honest
  (`332bb50`); examples cleanup — bench cache downloadable,
  never committed (`0cb7a12`, `bench_fetch.py` + manifest)
- Docs + README sync to 0.11.0 (`baa79ba`)

## v0.10.15 — 2026-10-26

- M7.10b opt-in author collapse (`--authors-max`)
  (`7da192d`) — first N marked names + ", et al." (IEEE style),
  full affiliation block stays, 0 never collapses, negative
  fails fast; MCP/API via spec; ikat-mcp skill row updated
  (`8acdfba`)

## v0.10.14 — 2026-10-26

- M7.10 full author front matter (`aa14f35`) —
  `BuildSpec.authors/affiliations/author_affils` composed into
  one wrapped `\parbox` with numeric superscript marks
  (IEEEtran-verified); `&` escaped via `esc_text`; out-of-range
  marks fail fast; legacy specs byte-identical; exporter reads
  every contributor + affiliation with xref marks

## v0.10.13 — 2026-10-26

- M7.9c `ikat help [COMMAND]` (`bbe1092`, `56c4037`) —
  exit-0 help verb, bare-invocation help, `--json` registry
  dump (all 14 MCP tools); flag-complete skill drift tests
  (`_flags_taught`/`_real_flags`) pin SKILL.md to the parser

## v0.10.12 — 2026-10-26

- M7.9b tool registry + skill installer (gossamer transfer,
  tranche 2) (`d14549b`) — `registry.py` one source of truth
  for CLI/MCP/API tools; `ikat skills install` bundles the
  skill packs (wheel + MCP resources)

## v0.10.11 — 2026-10-26

- M7.9 MCP schema fidelity + bundled skills (gossamer-audit
  transfer) (`a9bd718`) — per-param descriptions and enums in
  MCP schemas, instructions payload, `skills/__init__` +
  drift tests pinning skill files to the code

## v0.10.10 — 2026-10-25

- M7.8b calibrated display-math width: probe TeX, don't guess
  (`7b7a094`) — `mathwidth.rs` ships TeX-calibrated estimator
  constants; display equations sized by measurement, not
  character counts

## v0.10.9 — 2026-10-25

- M7.8 aligned breaks: relations open continuations, left edge
  holds (`50389fb`); corpus REPORT refreshed — math 0 hbox

## v0.10.8 — 2026-10-25

- M7.8 honest math: MathML rebuild + auto-stretch displays
  (`306500c`) — inline math from MathML semantics, display
  equations stretch to measured widths

## v0.10.7 — 2026-10-25

- M7.7 honest portrait limits: Tiny rung, pin height,
  hyphenpenalty truth (`1928e8e`)

## v0.10.6 — 2026-10-25

- M7.6 cell stacking (PLOS-original style): econ corpus to
  zero overfulls (`ca43524`)

## v0.10.5 — 2026-10-25

- M7.5 table compaction ladder (opt-in): dense tables stop
  overlapping (`c688bf1`)

## v0.10.4 — 2026-10-25

- M7.4 tail page: no empty columns in multi-column layouts
  (`73d16cc`)

## v0.10.3 — 2026-10-25

- M7.3 refs barrier (opt-in): floats stay out of References
  (`8f3069b`)

## v0.10.2 — 2026-10-25

- M7.2 top-fit + queue pressure: wide floats land near their
  text (`70def0a`); full-content md export of the 10 bench
  papers + pictures (`2872a1d`); auto-proof cleaned (`f687dac`)

## v0.10.1 — 2026-10-25

- Late wide-table rule + Table 4 takes the p7 top (`bbe252d`)

## v0.10.0 — 2026-10-25

- Phase H gate (`1fee150`): M7.1 auto-layout done — 136 cargo +
  86 pytest green

## v0.9.0 — 2026-10-08

Phase G gate (`aaa34cb`): M4.10 done, all phases complete.

- M7.1 auto-layout (`ikat layout`): measure floats, suggest
  span/pos (`3822c5d`, bumped 0.9.2); showcase layout pass —
  shared float page, force-pinned tables and plots (`e82532f`)
- Showcase refresh (0.9.1): new title, anchored figures,
  sequence box-label fix (`f40c408`); runpy argv isolation fix
  (`4e06bcb`)

## v0.8.0 — 2026-10-08

Phase F gate (`1d6ffcf`): M4.1 done, 118 cargo + 75 pytest.

- G.1 tectonic CI (0.8.1) (`931d2b3`): pinned 0.17.0 binary by
  checksum, engine passthrough, `--keep-logs` undefined-citation
  gate
- G.2 paper verification (0.8.2) (`4846128`): engine deltas
  ledgered, README note

## v0.7.0 — 2026-10-08

Phase E gate (`a917832`): parser switch done, 98 cargo + 69
pytest.

- F.1 threaded lines (0.7.1) (`3a47f2d`): `Error { msg, line,
  col, echo }` at every fail-fast site; file:line: wrappers
- F.2 carets (0.7.2) (`b7e7277`): column rendering,
  indent-exact columns

## v0.6.0 — 2026-10-08

Phase D gate (`6f43ad3`): layout + guards done, 96 cargo + 69
pytest.

- E.1 parser switch (0.6.1) (`0ed56c4`): `md.rs` production
  mapping on pulldown-cmark, golden identical
- E harness (`869f0cf`): hand vs pulldown block parity, corpus
  empty-diff

## v0.5.0 — 2026-10-08

Phase C gate (`8ff9e99`): M3.2/M3.3 done, 81 cargo + 62 pytest.

- C.1 sequence subset (0.4.1) (`d0c6331`): `emit.rs` shared
  vocabulary, grammar, dispatch, showcase fig 2
- C.2 state subset (0.4.2) (`a650ba3`): shared placer,
  composites, showcase fig 3, subset tables

## v0.4.0 — 2026-10-08

Phase B gate (`cc8dbc8`): M3.1 done, CI proofs step, docs.

- B.1 standalone emitter (0.3.1) (`112cae7`): `tikz_needed`/
  `plots_needed` predicates, wrap + compile, CLI/MCP surface,
  proofs + ledger

## v0.3.0 — 2026-10-08

Phase A gate (`3703a10`): presets + regen done, 67 cargo + 52
pytest.

- A.1 preset loader (0.2.2) (`9c3e9a0`): benchmark JSON in,
  tikzpicture out
- A.2 preset surface wiring (0.2.3) (`ec2287a`): CLI `--preset`,
  MCP `preset_json`, skills + docs
- A.3 regen harness (0.2.4) (`6d4755b`): 4 paper plots via
  presets, snapshots, ledger, CI step

## v0.2.0 — 2026-10-08

From the first tagged release through 0.2.1 (PyPI via trusted
publishing, `e91c8ed`).

- Showcase paper: ikat about ikat, every feature exercised
  (`dbe0ad7`) + review polish (`59bc8bb`, `048b7d3`)
- Legends below the axis, never over data (`c6141b8`); legend
  position keyword (`4c6c9f8`); auto legend placement —
  collision-tested corners first (`cff99e8`); plot error-bar
  fix (`9e15ad6`)
- Surface gaps closed: CLI plots + skeletons, MCP
  `list_skeletons` (`d7d88cd`); CI + release workflows
  (`8a49db0`)
- GitHub Pages product site (`4a2ae19`) + design-system notes
  (`7870453`); badges (`ab5f260`, `8103968`)
- Agent skills: ikat-api, ikat-cli, ikat-mcp (`8299a19`) +
  agent-surface docs (`5030a30`)
- QUICKREF (`5497deb`); ARCHITECTURE full expansion
  (`1fa48a3`); docs refresh (`c3890ae`)
- M4.9 tectonic prototype: engine cascade proven end-to-end
  (`1d96d3b`)

## v0.1.0 — 2026-10-07

First tagged release: the pipeline works and self-hosts.

- Phase 0+1: md-to-tex/pdf pipeline with Rust core (`e2b3d09`);
  crate renamed to ikat, auto-detected TeX requirements
  (`cf3936a`)
- M4.7 template library: 9 compile-proven publisher/layout
  heads (`d2e4ed8`); M4.6 user templates (`62f4aa4`); M4.3
  ensure-packages helper — the texliveonfly trick (`4723746`)
- Unified CLI/MCP/API surface (M4.2 + M4.8) (`0c90c49`)
- M5.1 float formatting: pos/width/captionpos attrs (`b9f2050`);
  M5.2 level-3 skeleton (`f535ffe`); M5.3 pulldown-cmark spike
  (`5249675`); FORMAT-DRAFT + Phase 5 roadmap (`7d9f8d4`)
- M4.4 self-hosting: paper builds with ikat itself (`4bc174e`)
- M4.9 tectonic prototype: engine cascade proven end-to-end
  (`1d96d3b`)
- Publish prep: license files, cargo description/repository
  (`8ba8f00`)
