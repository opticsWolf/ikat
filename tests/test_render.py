"""The Python face of `ikat render` / `ikat overview` (stage P2 of
`docs/PLAN-RENDER.md` §2).

The rendering itself is `src/render.rs`; what is pinned here is the Python
contract — `pathlib.Path` results, the `--pages` spec accepted as a string or
as ints, the error texts and the error classes. pdfium binds once per process,
so every case that must *fail* the lookup runs in a subprocess: a library the
parent test already bound would answer for it otherwise.
"""

import os
import struct
import subprocess
import sys
from pathlib import Path

import pytest

import ikat
from ikat import _core

HERE = Path(__file__).resolve().parent
FIXTURE = HERE / "fixtures" / "render" / "three-pages.pdf"

#: Letter paper at the default 150 dpi: points * 150/72.
PAGE = (1275, 1650)

#: What `scripts/fetch_pdfium.py` calls the library on this platform.
LIBRARY = (
    "pdfium.dll"
    if sys.platform == "win32"
    else "libpdfium.dylib" if sys.platform == "darwin" else "libpdfium.so"
)


def png_size(path):
    """The width and height in a PNG's IHDR chunk."""
    data = Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", f"{path} is not a png"
    return struct.unpack(">II", data[16:24])


def test_render_pages_writes_one_path_per_page(tmp_path):
    written = ikat.render_pages(FIXTURE, out_dir=tmp_path / "pages")
    assert all(isinstance(path, Path) for path in written), written
    assert [path.name for path in written] == [
        "three-pages-p1.png",
        "three-pages-p2.png",
        "three-pages-p3.png",
    ]
    assert all(path.is_file() for path in written)
    assert png_size(written[0]) == PAGE


def test_pages_takes_a_spec_string_or_an_iterable_of_ints(tmp_path):
    # A spec string: order kept, 1-based, rendered into that order.
    written = ikat.render_pages(FIXTURE, out_dir=tmp_path / "spec", pages="3,1")
    assert [path.name for path in written] == ["three-pages-p3.png", "three-pages-p1.png"]

    # An iterable of ints, duplicates included (an overview may repeat a page).
    written = ikat.render_pages(
        FIXTURE, out_dir=tmp_path / "list", pages=[2, 2], fmt="webp"
    )
    assert [path.name for path in written] == [
        "three-pages-p2.webp",
        "three-pages-p2.webp",
    ]


def test_width_replaces_the_default_dpi(tmp_path):
    written = ikat.render_pages(FIXTURE, out_dir=tmp_path, pages=[1], width=600)
    # 600 px wide, height from the page's aspect ratio (792/612).
    assert png_size(written[0]) == (600, 776)


def test_value_errors_keep_the_plans_texts(tmp_path):
    for spec, text in [
        ("x", "bad page spec 'x'"),
        ("5-3", "bad page range '5-3'"),
        ("12", "page 12 out of range: the PDF has 3 pages"),
        ("", "empty page selection"),
    ]:
        with pytest.raises(ValueError) as raised:
            ikat.render_pages(FIXTURE, out_dir=tmp_path, pages=spec)
        assert str(raised.value) == text

    with pytest.raises(ValueError, match="--dpi and --width are mutually exclusive"):
        ikat.render_pages(FIXTURE, out_dir=tmp_path, dpi=100, width=400)
    with pytest.raises(ValueError, match="bad format 'gif'"):
        ikat.render_pages(FIXTURE, out_dir=tmp_path, fmt="gif")
    with pytest.raises(ValueError, match="bad background 'mauve'"):
        ikat.render_overview(FIXTURE, out=tmp_path / "o.png", background="mauve")
    with pytest.raises(ValueError, match="transparent background needs --format png"):
        ikat.render_overview(FIXTURE, out=tmp_path / "o.pdf", fmt="pdf", background="transparent")


def test_a_missing_pdf_is_file_not_found(tmp_path):
    with pytest.raises(FileNotFoundError) as raised:
        ikat.render_pages(tmp_path / "no-such-paper.pdf", out_dir=tmp_path)
    assert "no such file" in str(raised.value)


def test_overview_splits_sheets_and_writes_a_pdf(tmp_path):
    sheets = ikat.render_overview(FIXTURE, out=tmp_path / "sheet.png", per_sheet=2)
    assert [path.name for path in sheets] == ["sheet-01.png", "sheet-02.png"]
    assert all(isinstance(path, Path) and path.is_file() for path in sheets)

    # A PDF overview is always one file, one sheet per PDF page.
    written = ikat.render_overview(FIXTURE, out=tmp_path / "sheet.pdf", fmt="pdf")
    assert [path.name for path in written] == ["sheet.pdf"]
    assert written[0].read_bytes().startswith(b"%PDF")


def test_parse_page_spec_is_one_based_and_keeps_order():
    assert ikat.parse_page_spec("1,3-4", 4) == [1, 3, 4]
    assert ikat.parse_page_spec("3-", 4) == [3, 4]
    assert ikat.parse_page_spec("-2", 4) == [1, 2]
    assert ikat.parse_page_spec("all", 3) == [1, 2, 3]
    assert ikat.parse_page_spec(" 2 , 2 ", 3) == [2, 2]
    with pytest.raises(ValueError, match="page 0 out of range: the PDF has 3 pages"):
        ikat.parse_page_spec("0", 3)


def test_the_console_script_hands_its_bundled_library_over(tmp_path, monkeypatch):
    """`ikat render` from a wheel finds the copy the wheel bundles.

    The Rust lookup's step 4 is the installed package directory, which
    `ikat.render` passes explicitly; the console script is the other host of
    the same `cli::run` and hands the same directory over as `IKAT_PDFIUM`.
    """
    from ikat import cli

    library = tmp_path / _core.pdfium_library_name()
    library.write_bytes(b"placeholder")
    monkeypatch.delenv("IKAT_PDFIUM", raising=False)

    assert cli._bundled_library(tmp_path) == str(library)
    cli._bundled_pdfium(tmp_path)
    assert os.environ["IKAT_PDFIUM"] == str(library)

    # An environment that already names a library wins.
    monkeypatch.setenv("IKAT_PDFIUM", "/already/decided")
    cli._bundled_pdfium(tmp_path)
    assert os.environ["IKAT_PDFIUM"] == "/already/decided"

    # No bundled copy (an editable or sdist install): leave it alone.
    monkeypatch.delenv("IKAT_PDFIUM")
    empty = tmp_path / "no-library"
    empty.mkdir()
    assert cli._bundled_library(empty) is None
    cli._bundled_pdfium(empty)
    assert "IKAT_PDFIUM" not in os.environ


def test_pdfium_not_found_is_importable_from_both_names():
    from ikat import _core, render

    assert ikat.PdfiumNotFound is render.PdfiumNotFound
    assert ikat.PdfiumNotFound is _core.PdfiumNotFound
    assert issubclass(ikat.PdfiumNotFound, RuntimeError)
    assert ikat.PdfiumNotFound is not _core.CompileError


def run_isolated(code, cwd):
    """Run `code` in a fresh interpreter that names no pdfium at all.

    A subprocess is the only way to see a *failed* lookup: this process has
    already bound the library and pdfium binds once per process. `IKAT_PDFIUM`
    is dropped from the child's environment, which is what the suite's
    `conftest.py` sets for the tests that *do* want a library; nothing else has
    to be hidden, because since the P2 hardening the lookup has no
    source-checkout step in a release build and never looks at the working
    directory.
    """
    env = {name: value for name, value in os.environ.items() if name != "IKAT_PDFIUM"}
    return subprocess.run(
        [sys.executable, "-c", code], cwd=cwd, env=env, capture_output=True, text=True
    )


def test_an_empty_pdfium_directory_is_pdfium_not_found(tmp_path):
    """Nothing else has to be hidden: the lookup has no cwd step.

    Runs in a subprocess with `IKAT_PDFIUM` dropped from its environment (the
    suite's `conftest.py` sets it for this process), so the only implicit
    candidates left are the executable's directory and this package directory.
    A *wheel build* fetches pdfium into `python/ikat/`, so run the suite from a
    tree that has `vendor/pdfium/` only.
    """
    empty = tmp_path / "no-library-here"
    empty.mkdir()
    code = f"""
import ikat

try:
    ikat.render_pages({str(FIXTURE)!r}, out_dir={str(tmp_path / 'out')!r},
                      pages='1', pdfium={str(empty)!r})
except ikat.PdfiumNotFound as exc:
    assert isinstance(exc, RuntimeError), type(exc).__name__
    print(str(exc))
else:
    raise SystemExit('a pdfium was found after all')
"""
    result = run_isolated(code, tmp_path)
    assert result.returncode == 0, result.stderr
    assert "pdfium library not found (looked in:" in result.stdout
    assert str(empty) in result.stdout, "the empty directory was not among the places tried"


def test_a_library_that_will_not_load_is_pdfium_not_found(tmp_path):
    """The other half of the class: the file is there, pdfium is not in it."""
    broken = tmp_path / LIBRARY
    broken.write_bytes(b"this is not a shared library\n")
    code = f"""
import ikat

try:
    ikat.render_pages({str(FIXTURE)!r}, out_dir={str(tmp_path / 'out')!r},
                      pages='1', pdfium={str(broken)!r})
except ikat.PdfiumNotFound as exc:
    print(str(exc))
else:
    raise SystemExit('a broken library was accepted')
"""
    result = run_isolated(code, tmp_path)
    assert result.returncode == 0, result.stderr
    assert "could not be loaded" in result.stdout, result.stdout
