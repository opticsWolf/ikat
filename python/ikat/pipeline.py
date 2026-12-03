"""Document pipeline: Markdown fences → floated LaTeX elements.

Every name here is a delegation into `_core` (`src/pipeline.rs`,
stage R1 of `docs/PORT-TO-RUST.md`): fence extraction, attribute
parsing, span/pos resolution and the float wrapper are Rust rules
now, pinned byte-for-byte by `tests/fixtures/port/pipeline_*.txt`.
The module survives as the public Python surface — `Element` is the
same object graph (`_core.Element`, attribute names unchanged), and
`weave_fragment` returns a list of it.

An `Element` is one floatable unit (diagram, plot, table). Its
column span resolves from three levels, weakest first:

1. `ikat.toml [spans]` default for the element kind
   (`diagram = "wide"`, `plot/table = "column"`);
2. per-element override on the fence info line,
   e.g. ```` ```mermaid {span=column} ````;
3. explicit `span=` argument at the call site.

`figure` spans one column, `figure*` spans both — the same vocabulary
the paper build already uses, now configurable instead of hardcoded.
"""

from __future__ import annotations

from ._core import Element
from ._core import config_spans
from ._core import extract_fences
from ._core import figure_env
from ._core import resolve_pos
from ._core import resolve_span
from ._core import weave_fragment

__all__ = [
    "Element",
    "config_spans",
    "extract_fences",
    "figure_env",
    "resolve_pos",
    "resolve_span",
    "weave_fragment",
]
