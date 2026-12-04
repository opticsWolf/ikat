# Plan: PDF page export and overview sheets (pdfium)

Status: planned on branch `dev_render` (from `dev` @ 467e211, v0.20.0).
Target release: **0.21.0**.

## 1. What it does

Two new verbs, available in the native `ikat` binary, the pip console
script and the Python API:

| verb | does | example |
|---|---|---|
| `ikat render` | each selected page → one image file | `ikat render paper.pdf` (all pages) · `ikat render paper.pdf --pages 1,3-5 --format webp --dpi 200` |
| `ikat overview` | selected pages tiled onto overview sheets, N pages per sheet | `ikat overview paper.pdf --pages 2-9 --per-sheet 4 --cols 2 --format webp` · `ikat overview paper.pdf --format pdf` |

- **Export all pages** is `ikat render PDF` with no `--pages` (or
  `--pages all`).
- **Single / selected pages in an overview**: `--pages` takes the same
  spec in both verbs.
- **Pages per overview picture**: `--per-sheet N` splits the selection
  into sheets of N pages each (`paper-overview-01.webp`,
  `-02.webp`, …); default is all selected pages on one sheet.

Out of scope for 0.21.0 (later, if wanted): page-number captions on
the overview (needs font rasterising), lossy WebP (needs libwebp; the
pure-Rust encoder is lossless only), MCP tool (the registry rule keeps
workdir-bound file output out of MCP, like `compile_pdf`).

## 2. Interface

### Page spec (shared)

`--pages SPEC`, 1-based, comma-separated items, order kept:
`N` · `N-M` · `N-` (to the last page) · `-M` (from page 1) · `all`.
Examples: `1`, `1,3-5`, `8-`, `all`. Whitespace around items is
ignored. Errors (one message each, exit 1 / `ValueError`):
`page 12 out of range: the PDF has 9 pages`, `bad page range '5-3'`,
`bad page spec 'x'`, empty selection. Duplicates are allowed and
rendered twice (deliberate: an overview may repeat a page).

### `ikat render PDF [options]`

| option | default | meaning |
|---|---|---|
| `--pages SPEC` | all | pages to export |
| `--format png\|webp\|jpg` | `png` | WebP is lossless; jpg uses `--quality` |
| `--dpi N` | 150 | raster resolution |
| `--width PX` | – | fixed pixel width instead of `--dpi` (height keeps the aspect); mutually exclusive with `--dpi` |
| `--quality N` | 90 | jpg only, 1-100 |
| `-o, --out DIR` | `<pdf dir>/<stem>-pages/` | output directory (created) |
| `--pdfium PATH` | see §4 | pdfium library file or its directory |

Files: `<stem>-p<NN>.<ext>`, `NN` zero-padded to the digit count of
the PDF's page count (`paper-p01.png` … `paper-p12.png`). Prints one
written path per line.

### `ikat overview PDF [options]`

| option | default | meaning |
|---|---|---|
| `--pages SPEC` | all | pages to place, in this order |
| `--per-sheet N` | all selected | pages per overview sheet; more pages → more sheets |
| `--cols C` | `ceil(sqrt(per_sheet))` | columns; rows follow |
| `--format png\|webp\|jpg\|pdf` | `png` | `pdf` = vector N-up PDF, one sheet per PDF page |
| `--tile-width PX` | 400 | width of one page tile (raster formats) |
| `--gap PX` | 16 | gap between tiles and around the border (raster); PDF uses the equivalent in pt |
| `--background COLOR` | `white` | `white`, `transparent` (png/webp only) or `#rrggbb` |
| `--quality N` | 90 | jpg only |
| `-o, --out FILE` | `<pdf dir>/<stem>-overview.<ext>` | output; with several sheets the stem gets `-01`, `-02`, … (raster) — a PDF overview is always one file with one sheet per page |
| `--pdfium PATH` | see §4 | |

Tiles keep each page's aspect ratio and are centred in a cell sized
to the largest page on that sheet; the last sheet may be partly empty
(cells left blank, sheet not shrunk, so all sheets share one size).

### Python API (re-exported from `ikat`, added to `__all__`)

```python
ikat.render_pages(pdf, out_dir=None, pages=None, fmt="png", dpi=150,
                  width=None, quality=90, pdfium=None) -> list[Path]
ikat.render_overview(pdf, out=None, pages=None, per_sheet=None, cols=None,
                     fmt="png", tile_width=400, gap=16,
                     background="white", quality=90, pdfium=None) -> list[Path]
ikat.parse_page_spec(spec: str, page_count: int) -> list[int]   # 1-based
```

`pages` accepts a spec string or an iterable of ints. Errors:
`ValueError` (spec, options), `FileNotFoundError` (PDF missing),
`RuntimeError` subclass `PdfiumNotFound` (library missing, message says
how to get it).

## 3. Implementation (Rust)

- New module **`src/render.rs`** behind a cargo feature
  `render = ["dep:pdfium-render", "dep:image"]`.
  - `pdfium-render` (MIT/Apache) with **dynamic loading** only (no
    static link; nothing is needed at build time).
  - `image` (MIT/Apache) with `default-features = false` and only
    `png`, `jpeg`, `webp` encoders.
- `pub fn parse_page_spec(spec, page_count) -> Result<Vec<u16>, String>`
  (pure, no pdfium; unit-tested exhaustively).
- `pub struct RenderOpts`, `pub struct OverviewOpts`,
  `pub fn render_pages(...) -> Result<Vec<PathBuf>, RenderError>`,
  `pub fn render_overview(...) -> Result<Vec<PathBuf>, RenderError>`.
- Raster overview: render each page at tile width, compose onto an
  `RgbaImage` canvas (gap, background), encode once per sheet.
- PDF overview: build a new pdfium document, import the selected pages,
  place them N-up (pdfium's `FPDF_ImportNPagesToOne` / pdfium-render
  `tile_into_new_document`, or page objects as XObjects; keep vector
  content, no rasterising).
- `RenderError` maps into `src/error.rs`'s `ErrorKind`
  (Data → `ValueError`, NotFound → `FileNotFoundError`, new
  `Pdfium` → `PdfiumNotFound`, created with `create_exception!` like
  `CompileError`).
- Output writes are binary (`std::fs::write` of encoder bytes) — no
  newline translation concerns.

## 4. Getting pdfium

pdfium is a C++ library; ikat loads it at run time. Binaries come from
**bblanchon/pdfium-binaries** (Apache-2.0 / BSD-3), one pinned release
for all platforms (`PDFIUM_VERSION` in `scripts/fetch_pdfium.py`, with
the per-archive sha256).

Lookup order (first hit wins):
1. `--pdfium PATH` / `pdfium=` argument (file or directory)
2. `IKAT_PDFIUM` environment variable (file or directory)
3. the directory of the running executable (native binary release zip)
4. the installed `ikat` package directory (wheels bundle it there)
5. `vendor/pdfium/<platform>/` in a source checkout
6. the system library search path

Not found → `PdfiumNotFound`: "pdfium library not found (looked in:
…); set IKAT_PDFIUM or pass --pdfium, or run `python
scripts/fetch_pdfium.py` in a source checkout".

- **`scripts/fetch_pdfium.py`**: downloads + verifies the pinned
  archive for this (or a given) platform into `vendor/pdfium/<plat>/`
  (gitignored). Used by devs, CI and the release jobs.
- **Wheels** (`release.yml`): each wheel job fetches its platform's
  library into `python/ikat/` before `maturin build`, so it ships
  inside the wheel together with pdfium's LICENSE file. Wheel size
  grows by about 5 MB per platform.
- **Native binary assets**: the release zip/tarball carries the
  library next to `ikat(.exe)` plus the LICENSE.
- `maturin develop` (local): `features = ["python", "cli", "render"]`;
  the dev runs `fetch_pdfium.py` once, lookup step 5 finds it.

## 5. Stages (Vibe workers, sequential)

**P1: render core (library only).** `src/render.rs`, the `render`
feature, deps, `parse_page_spec`, `render_pages`, `render_overview`
(raster + PDF), pdfium lookup + `PdfiumNotFound`, `scripts/
fetch_pdfium.py`, `.gitignore` entry. Rust tests: spec parser
(table-driven), lookup order (fake dirs), and end-to-end render tests on
a small PDF committed under `tests/fixtures/render/` (generated once by
ikat from a 3-page document) checking file count, names, pixel size,
format magic bytes, overview grid geometry, sheet splitting, PDF
overview page count. Tests needing pdfium skip with a printed reason
only when it is absent, and the gate runs with it present.

**P2: surface.** clap subcommands `render` and `overview` in
`src/cli.rs` (`#[cfg(feature = "render")]`, wheel and release binary
build with it), `#[pyfunction]`s + `ikat.render` Python module +
re-exports, maturin features, `release.yml` pdfium bundling for wheels
and binaries, `tests/fixtures/port/cli_help.txt` regenerated (the only
allowed change: the two new subcommands), `ikat-cli` SKILL.md +
`docs/QUICKREF.md` + `docs/ARCHITECTURE.md` + CHANGELOG. Tests: CLI
parsing quirks, binary test running `ikat render`/`ikat overview`,
pytest for the Python API and error classes.

Merge P1 then P2 into `dev_render`, version **0.21.0**, then
`dev_render` → `dev`.

## 6. Gates (every stage)

- `cargo test` with no features, `cli`, `python`, `render`,
  `cli,render`, `cli,mcp`.
- `maturin develop --release`: only the 9 known warnings.
- `pytest -q` green, 0 skips (pdfium fetched).
- `tests/fixtures/port/generate.py --check` 11/11 (P2: `cli_help.txt`
  regenerated, diff = only the new subcommands).
- Example builds unchanged: all 36 `.tex` byte-identical, PDF pages
  unchanged (render is additive; nothing in the text path changes).
- Licences: no AGPL/GPL crate enters `Cargo.lock` (`cargo tree` check);
  pdfium's LICENSE ships next to every bundled copy.
