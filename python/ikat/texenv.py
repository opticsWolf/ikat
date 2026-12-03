"""TeX environment: probe installed packages, install what's missing.

The texliveonfly trick, split cleanly: Rust (`_core`) scans any
`.tex` preamble into `(probe file, tlmgr package)` needs, probes it with
one `kpsewhich` call and fixes gaps with one `tlmgr install` — all of it
in `src/compile.rs` since stage R3. Reports come back instead of raising,
so callers decide how fatal a missing package is; this module keeps the
names and the report shape.
"""

from __future__ import annotations

from ._core import texenv_check as check
from ._core import texenv_ensure as ensure
from ._core import texenv_needs as needs
from ._core import texenv_probe as _probe

__all__ = ["check", "ensure", "needs", "probe"]


def probe(files: list[str]) -> dict[str, bool | None]:
    """Map each file to True/False via `kpsewhich`, None if unprobable.

    One subprocess for the whole list: kpsewhich prints a path per
    file it finds, so anything not echoed back is missing.
    """
    return dict(_probe(list(files)))
