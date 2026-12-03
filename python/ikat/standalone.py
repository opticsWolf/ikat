"""Standalone figures: one fence's TikZ -> arXiv-safe figure PDF.

A standalone figure is a picture, not a float: no caption, no label,
no bibliography — `\\documentclass[tikz,border=5pt]{standalone}`
(the house style the staged paper figures already use) plus the
minimal detected packages (TikZ comes with the class option;
pgfplots only when the body has an `axis`).

Everything lives in `_core` since stage R3: `fence_to_tikz` and
`wrap_standalone` (`src/standalone.rs`) and `compile_standalone` (mkdir,
write, compile) with the rest of the host I/O. The `chart` fence accepts
a preset path again — the rule R1 dropped lives in `preset::load_preset`.
"""

from __future__ import annotations

from pathlib import Path

from ._core import CompileFailed
from ._core import compile_standalone as _compile_standalone
from ._core import fence_to_tikz, wrap_standalone
from .compile import CompileError

__all__ = ["compile_standalone", "fence_to_tikz", "wrap_standalone"]


def compile_standalone(tikz_src: str, workdir: str | Path,
                       engine: str = "pdflatex") -> Path:
    """Write `fig.tex` in `workdir`, compile it, return the PDF path."""
    try:
        return Path(_compile_standalone(tikz_src, str(workdir), engine))
    except CompileFailed as e:
        raise CompileError(str(e)) from None
