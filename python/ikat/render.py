"""PDF page export and overview sheets: the Python face of `ikat render` and
`ikat overview` (stage P2 of `docs/PLAN-RENDER.md`).

Both verbs are the Rust core's (`src/render.rs`), reached through
`_core.render_pages` / `_core.render_overview`; this module only spells the
documented signatures and hands the installed `ikat` package directory to the
pdfium lookup. That directory is where a wheel keeps the library it bundles
(§4 step 4): the native binary gets the same job from its own executable's
directory.

pdfium is a run-time dependency and **binds once per process**: the first call
resolves a library and every later call in the same process reuses it, so point
at another one in a fresh process. The order is `docs/PLAN-RENDER.md` §4's: the
`pdfium` argument, `IKAT_PDFIUM`, the executable's directory, this package
directory, then — debug builds only — the source checkout's
`vendor/pdfium/<platform>/`, and on Linux only pdfium's own system search. The
current directory is never searched, in any build: neither `ikat render x.pdf`
nor `render_pages("x.pdf")` loads a library that happens to sit where the
process was started.

Errors are the classes the rest of the API raises: `ValueError` for a bad page
spec or option, `FileNotFoundError` for a missing PDF, and
`ikat.render.PdfiumNotFound` (a `RuntimeError`) when the library cannot be found
or loaded — its message lists every place that was looked at.
"""

from __future__ import annotations

from pathlib import Path

from . import _core
from ._core import PdfiumNotFound, parse_page_spec

__all__ = ["PdfiumNotFound", "parse_page_spec", "render_overview", "render_pages"]

#: `docs/PLAN-RENDER.md` §2's default raster resolution.
DEFAULT_DPI = 150

#: The installed package directory: a wheel puts the pdfium library it bundles
#: next to `_core`, i.e. here.
_PACKAGE_DIR = str(Path(__file__).resolve().parent)


def render_pages(
    pdf,
    out_dir=None,
    pages=None,
    fmt: str = "png",
    dpi: int = DEFAULT_DPI,
    width=None,
    quality: int = 90,
    pdfium=None,
) -> list[Path]:
    """One image file per selected page, `<stem>-p<NN>.<ext>`, in page order.

    Args:
        pdf: the PDF to export.
        out_dir: output directory (created). Default:
            `<pdf dir>/<stem>-pages/`.
        pages: a `--pages` spec (`"1"`, `"1,3-5"`, `"8-"`, `"-3"`, `"all"`) or
            an iterable of 1-based page numbers; `None` means every page.
            Duplicates are kept — a page may be exported twice.
        fmt: `png` (default), `webp` (lossless) or `jpg` (lossy, `quality`).
        dpi: raster resolution in dots per inch (default 150).
        width: a fixed pixel width instead; the height keeps the page's aspect
            ratio. Mutually exclusive with `dpi` — passing both is a
            `ValueError`, and passing `width` alone replaces the default `dpi`.
        quality: jpg quality, 1-100.
        pdfium: pdfium library file or the directory holding it.

    Returns:
        The written paths, in page order.

    pdfium binds once per process: the first library found wins, so a later
    call with a different `pdfium` still renders with the first.
    """
    if width is not None and dpi == DEFAULT_DPI:
        # `width` is the other way to pick the pixel size: leaving the default
        # dpi in place would be the "both" case, which is an error.
        dpi = None
    written = _core.render_pages(
        _path(pdf),
        out_dir=None if out_dir is None else _path(out_dir),
        pages=pages,
        fmt=fmt,
        dpi=dpi,
        width=width,
        quality=quality,
        pdfium=None if pdfium is None else _path(pdfium),
        pdfium_dirs=[_PACKAGE_DIR],
    )
    return [Path(path) for path in written]


def render_overview(
    pdf,
    out=None,
    pages=None,
    per_sheet=None,
    cols=None,
    fmt: str = "png",
    tile_width: int = 400,
    gap: int = 16,
    background: str = "white",
    quality: int = 90,
    pdfium=None,
) -> list[Path]:
    """The selected pages tiled onto overview sheets, one file per sheet.

    Args:
        pdf: the PDF to place.
        out: output file. Default: `<pdf dir>/<stem>-overview.<ext>`; with
            several raster sheets the stem gains `-01`, `-02`, … A PDF overview
            is always one file with one sheet per PDF page.
        pages: a `--pages` spec or an iterable of 1-based page numbers, in tile
            order; `None` means every page.
        per_sheet: pages per sheet; `None` puts every selected page on one
            sheet, and more pages than that means more sheets.
        cols: columns per sheet; `None` means `ceil(sqrt(per_sheet))`, rows
            follow.
        fmt: `png` (default), `webp`, `jpg`, or `pdf` for a vector N-up sheet.
        tile_width: width of one page tile, in pixels.
        gap: gap between tiles and around the border, in pixels (pt for pdf).
        background: `white` (default), `transparent` (png/webp only) or
            `#rrggbb`.
        quality: jpg quality, 1-100.
        pdfium: pdfium library file or the directory holding it.

    Returns:
        The written paths, one per sheet.

    pdfium binds once per process: the first library found wins.
    """
    written = _core.render_overview(
        _path(pdf),
        out=None if out is None else _path(out),
        pages=pages,
        per_sheet=per_sheet,
        cols=cols,
        fmt=fmt,
        tile_width=tile_width,
        gap=gap,
        background=background,
        quality=quality,
        pdfium=None if pdfium is None else _path(pdfium),
        pdfium_dirs=[_PACKAGE_DIR],
    )
    return [Path(path) for path in written]


def _path(value) -> str:
    """`os.fspath` as text: this module's arguments take str or Path."""
    return str(Path(value))
