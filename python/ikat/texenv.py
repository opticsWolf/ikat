"""TeX environment: probe installed packages, install what's missing.

The texliveonfly trick, split cleanly: Rust (`_core`) scans any
`.tex` preamble into `(probe file, tlmgr package)` needs, probes it with
one `kpsewhich` call and fixes gaps with one `tlmgr install` — all of it
in `src/compile.rs` since stage R3. Reports come back instead of raising,
so callers decide how fatal a missing package is; this module keeps the
names and the report shape.
"""

from __future__ import annotations

from ._core import texenv_check as _check
from ._core import texenv_ensure as _ensure
from ._core import texenv_needs as _needs
from ._core import texenv_probe as _probe


def needs(tex_source: str) -> list[tuple[str, str]]:
    """`(probe file, tlmgr package)` pairs a `.tex` source requires."""
    return _needs(tex_source)


def probe(files: list[str]) -> dict[str, bool | None]:
    """Map each file to True/False via `kpsewhich`, None if unprobable.

    One subprocess for the whole list: kpsewhich prints a path per
    file it finds, so anything not echoed back is missing.
    """
    return dict(_probe(list(files)))


def check(tex_source: str) -> dict:
    """Report what's needed, missing, or unprobable (no installing)."""
    return _check(tex_source)


def ensure(tex_source: str, install: bool = True) -> dict:
    """Probe, and `tlmgr install` what's missing. Returns a report.

    Never raises for missing packages (returns `ok: False` + `hint`).
    """
    return _ensure(tex_source, install)
