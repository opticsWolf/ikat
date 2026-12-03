"""Phase 1: document assembly. Thin wrapper — all compute and host I/O
lives in Rust.

`BuildSpec` carries everything document-specific that `ikat.toml`
doesn't cover (diagram/plot/table registries, thanks, author,
bibliography name, the validated `.bib` keyset). Since stage R2 the
model itself is a `#[pyclass]` in `src/model.rs` — one serde schema, no
Python copy. Since stage R3 the path build (toml read, `[template]`
files, local-figure verification, PDF page counts) is `src/document.rs`
too; this module only re-exports the names and keeps `with_file`'s
value-level guard.
"""

from __future__ import annotations

from pathlib import Path

from ._core import BuildResult, BuildSpec, DiagramEntry, LocalFigure
from ._core import bib_keys as _bib_keys
from ._core import bib_safe as _bib_safe
from ._core import build_document as _build_document
from ._core import build_from_paths as _build_from_paths
from ._core import error_with_file as _error_with_file
from ._core import list_skeletons as _list_skeletons
from ._core import list_templates as _list_templates
from ._core import read_skeleton as _read_skeleton
from ._core import read_template as _read_template
from ._core import template_path as _template_path
from ._core import template_preset as _template_preset
from ._core import template_presets as _template_presets

__all__ = [
    "BuildResult",
    "BuildSpec",
    "DiagramEntry",
    "LocalFigure",
    "TEMPLATE_PRESETS",
    "bib_keys",
    "bib_safe",
    "build_document",
    "build_from_paths",
    "list_skeletons",
    "list_templates",
    "read_skeleton",
    "read_template",
    "spec_from_dict",
    "template_path",
    "template_preset",
    "with_file",
]


def with_file(path: str | Path | None, head_path: str | Path | None, fn, *args):
    """Call `fn(*args)`, upgrading a Rust `Error` Display into
    `file:line: message` (+ echo lines).

    Rust renders `{msg}\\n --> line {N}\\n{echo}` (no line part when
    no manuscript line applies); the host is the only layer that sees
    paths, so `_core.error_with_file` (`src/error.rs`) prepends the
    file: `md_path:N: msg` + echo. Template/skeleton errors resolve
    against the head file, so they get `head_path:N:` instead.
    Line-less errors become `path: msg` (+ echo). `path=None`
    (pure-string API) leaves the Rust rendering untouched.
    """
    try:
        return fn(*args)
    except ValueError as e:
        if path is None:
            raise
        owner = None if head_path is None else str(head_path)
        raise ValueError(_error_with_file(str(path), owner, str(e))) from e


def spec_from_dict(raw: dict) -> BuildSpec:
    """BuildSpec from a plain dict (CLI --spec JSON, MCP spec_json).
    Unknown keys are ignored; diagrams accept entry dicts."""
    return BuildSpec.from_dict(raw)


def build_document(md_text: str, toml_src: str, spec: BuildSpec) -> BuildResult:
    """Weave in memory; local figures resolve against `figure_dir` (or
    the working directory) inside the core."""
    return _build_document(md_text, toml_src, spec)


def read_template(toml_dir: str | Path, toml_src: str) -> tuple[str, list[str]]:
    """Resolve `[template]` keys: read `preamble_file` relative to the
    toml directory, split `preamble_append` lines. Returns
    `(override_content, append_lines)`; empty when unconfigured."""
    return _read_template(str(toml_dir), toml_src)


def read_skeleton(toml_dir: str | Path, toml_src: str) -> str:
    """Resolve `[template] skeleton` relative to the toml directory."""
    return _read_skeleton(str(toml_dir), toml_src)


def build_from_paths(md_path: str | Path, toml_path: str | Path, spec: BuildSpec) -> BuildResult:
    """Path-based build: reads md + toml, resolves `[template]` files
    relative to the toml, and weaves. `spec.preamble_*` already set
    take precedence over toml values."""
    return _build_from_paths(str(md_path), str(toml_path), spec)


def _dir_arg(template_dir: str | Path | None) -> str | None:
    """`--template-dir`/`template_dir=` as the string the core expects."""
    return None if template_dir is None else str(template_dir)


def list_templates(template_dir: str | Path | None = None) -> list[str]:
    """Names of shipped preamble heads (`arxiv`, `acm-sigconf`, …).

    `template_dir` is the override library: names it adds are listed
    next to the embedded nine, never instead of them.
    """
    return _list_templates(_dir_arg(template_dir))


def list_skeletons(template_dir: str | Path | None = None) -> list[str]:
    """Names of shipped whole-document skeletons (`skeleton-plain`)."""
    return _list_skeletons(_dir_arg(template_dir))


def template_path(name: str, template_dir: str | Path | None = None) -> Path:
    """Path to a shipped head, e.g. `template_path("arxiv")`, or a
    shipped skeleton (`template_path("skeleton-plain")`). Raises
    `FileNotFoundError` naming what is available.

    Override directories win; otherwise the embedded copy is written to
    a per-version cache directory and that path returned.
    """
    found = _template_path(name, _dir_arg(template_dir))
    if found is None:
        raise FileNotFoundError(
            f"no ikat template {name!r}; have: "
            f"{list_templates(template_dir) + list_skeletons(template_dir)}"
        )
    return Path(found)


#: Per-template companion settings: bibliography style plus the
#: `ikat.toml` snippet the head's comments also document. `spans`
#: notes where a head constrains float placement (3-column). The data
#: is Rust-owned (`src/templates.rs`); this is its dict view.
TEMPLATE_PRESETS: dict[str, dict[str, str]] = _template_presets()


def template_preset(name: str) -> dict[str, str]:
    """Companion settings for a shipped template (KeyError if unknown)."""
    preset = _template_preset(name)
    if preset is None:
        raise KeyError(name)
    return preset


def bib_keys(bib_src: str) -> set:
    return set(_bib_keys(bib_src))


def bib_safe(bib_src: str) -> str:
    return _bib_safe(bib_src)
