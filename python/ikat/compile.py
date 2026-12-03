"""PDF driver: run pdflatex/bibtex over a woven tree, like arXiv does.

arXiv recompiles TeX source with its own TeX Live; this driver does
the same locally so what-you-see is what-they-build: `pdflatex`,
`bibtex` (only when a `.bib` is staged next to the main file),
`pdflatex`, `pdflatex`.

The ladder is Rust (`src/compile.rs`): engine dispatch,
`PATH`/`PATHEXT` executable resolution, the 600/120/900 s timeouts and
the one PDF-exists check. `CompileError` — a `RuntimeError`, created by
pyo3 in `src/error.rs` since stage R6 — is the class the core raises,
so this module only re-exports it (no re-wrap, no second class).
"""

from __future__ import annotations

from pathlib import Path

from ._core import CompileError
from ._core import compile_pdf as _compile_pdf
from ._core import tex_for_tectonic

__all__ = ["CompileError", "compile_pdf", "tex_for_tectonic"]


def compile_pdf(workdir: str | Path, main_tex: str, ensure_packages: bool = False,
                engine: str = "pdflatex") -> Path:
    """Compile `main_tex` inside `workdir`; return the PDF path.

    With `ensure_packages=True`, probe the preamble first and `tlmgr
    install` what's missing (the texliveonfly trick); raises
    `CompileError` with a fix-it hint if packages are still missing.

    `engine="tectonic"` routes through the embedded XeTeX engine
    (prototype: needs an ikat built with the `tectonic` cargo
    feature; inputenc line dropped automatically, no `.bib` run).
    """
    return Path(_compile_pdf(str(workdir), main_tex, ensure_packages, engine))
