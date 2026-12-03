"""Benchmark-JSON preset loader: JSON in, tikzpicture out.

Thin wrapper over the Rust core (`ikat._core.preset_to_tikz`,
`src/preset.rs`). Stage R3 moved the file probe and the read there too:
a string that is an existing file path is read as a file, anything else
is parsed as raw JSON, and the errors name the origin either way.
"""

from __future__ import annotations

from ._core import load_preset as _load_preset


def load_preset(path_or_src: str) -> str:
    """Render a preset (file path or raw JSON string) to TikZ."""
    return _load_preset(str(path_or_src))
