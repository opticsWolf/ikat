"""Standalone figures: one fence's TikZ -> arXiv-safe figure PDF.

A standalone figure is a picture, not a float: no caption, no label,
no bibliography — `\\documentclass[tikz,border=5pt]{standalone}`
(the house style the staged paper figures already use) plus the
minimal detected packages (TikZ comes with the class option;
pgfplots only when the body has an `axis`).

The string work lives in `_core` (`src/standalone.rs`, stage R1):
`fence_to_tikz` and `wrap_standalone` are delegations, and the
package set comes from the same `tex_requirements` the woven preamble
uses. `compile_standalone` stays here — writing `fig.tex` and running
an engine is host file I/O (stage R3).
"""

from __future__ import annotations

from pathlib import Path

from ._core import fence_to_tikz, wrap_standalone

__all__ = ["compile_standalone", "fence_to_tikz", "wrap_standalone"]


def compile_standalone(tikz_src: str, workdir: str | Path,
                       engine: str = "pdflatex") -> Path:
    """Write `fig.tex` in `workdir`, compile it, return the PDF path."""
    from .compile import compile_pdf

    workdir = Path(workdir)
    workdir.mkdir(parents=True, exist_ok=True)
    (workdir / "fig.tex").write_text(wrap_standalone(tikz_src), encoding="utf-8")
    return compile_pdf(workdir, "fig.tex", engine=engine)
