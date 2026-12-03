"""Preset markup: benchmark JSON -> tikzpicture.

Thin wrapper over the Rust core (`ikat._core.preset_to_tikz`,
`src/preset.rs`). The file probe, the read and the parse live there
since stage R3: a string that is an existing file path is read as a
file, anything else is parsed as raw JSON, and the errors name the
origin either way.
"""

from __future__ import annotations

from ._core import load_preset as _load_preset

__all__ = ["load_preset"]


def load_preset(path_or_src: str) -> str:
    """Render a preset (file path or raw JSON string) to TikZ.

    `Path` is accepted for the history of the name (`regen.py` passes
    one); the core takes the string.
    """
    return _load_preset(str(path_or_src))
