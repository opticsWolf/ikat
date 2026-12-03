"""PDF driver: run pdflatex/bibtex over a woven tree, like arXiv does.

arXiv recompiles TeX source with its own TeX Live; this driver does
the same locally so what-you-see is what-they-build: `pdflatex`,
`bibtex` (only when a `.bib` is staged next to the main file),
`pdflatex`, `pdflatex`.

Since stage R3 the ladder itself is Rust (`src/compile.rs`): engine
dispatch, `PATH`/`PATHEXT` executable resolution, the 600/120/900 s
timeouts and the one PDF-exists check. This module keeps the exception
class callers catch — `CompileError` stays a Python `RuntimeError`
until R6 — and re-raises it from the core's distinguishable failure.
"""

from __future__ import annotations

from pathlib import Path

from ._core import CompileFailed
from ._core import compile_pdf as _compile_pdf
from ._core import tex_for_tectonic as _tex_for_tectonic


class CompileError(RuntimeError):
    pass


def tex_for_tectonic(tex_source: str) -> str:
    """Adapt woven `.tex` for the Tectonic/XeTeX engine: drop
    `\\usepackage[utf8]{inputenc}` (XeTeX is UTF-8 native and
    errors on it); everything else passes through.

    The rule lives next to the line it removes (`src/doc.rs`), so the
    removal is Rust's, not a post-pass over Rust output.
    """
    return _tex_for_tectonic(tex_source)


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
    try:
        return Path(_compile_pdf(str(workdir), main_tex, ensure_packages, engine))
    except CompileFailed as e:
        raise CompileError(str(e)) from None
