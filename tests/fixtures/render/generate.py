"""The render tests' PDF fixture (stage P1): build it, or check it.

``three-pages.pdf`` is the one input the pdfium tests share: three pages of
visibly different content (dense prose, a quotation and a numbered sequence, a
run of short paragraphs), made by ikat itself from ``three-pages.md`` so the
text path and the render path meet on disk in a committed file.

Run with the dev venv:

    .venv/Scripts/python tests/fixtures/render/generate.py           # rebuild
    .venv/Scripts/python tests/fixtures/render/generate.py --check   # verify only

``--check`` needs no TeX: it reads the committed PDF and asserts the
invariants the tests rely on — a PDF header, three pages, under 100 KB. The
build path does the same checks on what it just produced, then copies it into
place; a change in the source markdown that moves the page count fails here
rather than silently changing what the tests measure.

The PDF is not byte-stable across runs (pdflatex stamps a creation date), so
``--check`` verifies invariants instead of comparing bytes.
"""

from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
MARKDOWN = HERE / "three-pages.md"
PDF = HERE / "three-pages.pdf"

PAGES = 3
MAX_BYTES = 100 * 1024


def pdf_page_count(path: Path) -> int:
    """Page dicts in the raw file plus those inside compressed object streams."""
    data = path.read_bytes()
    count = len(re.findall(rb"/Type\s*/Page[^s]", data))
    for blob in re.finditer(rb"stream\r?\n", data):
        end = data.find(b"endstream", blob.end())
        if end < 0:
            continue
        try:
            inflated = zlib.decompress(data[blob.end():end])
        except zlib.error:
            continue
        count += len(re.findall(rb"/Type\s*/Page[^s]", inflated))
    return count


def check(path: Path) -> None:
    """The invariants the render tests rely on, or SystemExit."""
    size = path.stat().st_size
    if not path.read_bytes().startswith(b"%PDF"):
        raise SystemExit(f"{path.name}: not a PDF")
    if size >= MAX_BYTES:
        raise SystemExit(f"{path.name}: {size} bytes, over the {MAX_BYTES}-byte budget")
    pages = pdf_page_count(path)
    if pages != PAGES:
        raise SystemExit(f"{path.name}: {pages} pages, expected {PAGES}")
    print(f"{path.name}: {pages} pages, {size} bytes — ok")


def build() -> None:
    """Build the fixture from the markdown and install it next to this script."""
    with tempfile.TemporaryDirectory() as scratch:
        outdir = Path(scratch)
        command = [
            sys.executable,
            "-m",
            "ikat.cli",
            "build",
            str(MARKDOWN),
            "--outdir",
            str(outdir),
        ]
        result = subprocess.run(command, capture_output=True, text=True)
        if result.returncode != 0:
            sys.stderr.write(result.stdout + result.stderr)
            raise SystemExit(f"ikat build failed ({result.returncode})")
        built = outdir / (MARKDOWN.stem + ".pdf")
        if not built.is_file():
            sys.stderr.write(result.stdout + result.stderr)
            raise SystemExit(f"ikat build wrote no {built.name}")
        check(built)
        shutil.copyfile(built, PDF)
        print(f"wrote {PDF.relative_to(ROOT)}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--check",
        action="store_true",
        help="verify the committed PDF instead of rebuilding it",
    )
    args = parser.parse_args(argv)
    if args.check:
        check(PDF)
    else:
        build()
    return 0


if __name__ == "__main__":
    sys.exit(main())
