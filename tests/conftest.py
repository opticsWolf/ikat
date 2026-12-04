"""What the PDF tests need before they run.

pdfium is a run-time dependency (`src/render.rs`), and since the P2 lookup
hardening a *release* build searches only `--pdfium`, `IKAT_PDFIUM`, the
executable's directory, the installed `ikat` package directory and — on Linux
— the system library path. A `maturin develop --release` checkout is none of
those (the checkout's `vendor/pdfium/<platform>/` is a debug-build step only),
so this hook points `IKAT_PDFIUM` at it when the environment does not already
name a library.

The directory and library names come from the Rust core
(`_core.pdfium_platform_dir()`, `_core.pdfium_library_name()`), the same
functions `scripts/fetch_pdfium.py`'s vocabulary mirrors, so they cannot drift.

A missing library is an error, not a skip: `pytest -q` must be green, and a
"0 skipped" gate that quietly skipped every PDF test would be a lie.
"""

from __future__ import annotations

import os
from pathlib import Path

import pytest

from ikat import _core

ROOT = Path(__file__).resolve().parents[1]
VENDOR = ROOT / "vendor" / "pdfium"


def vendor_library() -> Path:
    """`vendor/pdfium/<platform>/<library file>`, named by the core."""
    return VENDOR / _core.pdfium_platform_dir() / _core.pdfium_library_name()


def pytest_configure(config):
    """Give the tests a library through `IKAT_PDFIUM`, or stop with a hint."""
    configured = os.environ.get("IKAT_PDFIUM")
    if configured:
        if not Path(configured).exists():
            raise pytest.UsageError(
                f"IKAT_PDFIUM is set to {configured!r}, which does not exist; point it "
                "at a pdfium library file or the directory holding one"
            )
        return
    library = vendor_library()
    if library.is_file():
        os.environ["IKAT_PDFIUM"] = str(library.parent)
        return
    raise pytest.UsageError(
        "the PDF tests need the pdfium library and none was found:\n"
        f"  {library} is missing and IKAT_PDFIUM is unset.\n"
        "Fetch it once with\n"
        "  python scripts/fetch_pdfium.py\n"
        "or point IKAT_PDFIUM at a pdfium library file or the directory holding one."
    )
