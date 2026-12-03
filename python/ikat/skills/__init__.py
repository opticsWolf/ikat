"""Agent skill packs bundled with ikat (ikat, ikat-api, ikat-cli, ikat-mcp).

The SKILL.md text, its frontmatter parsing and the install copy loop
live in Rust (`src/skills.rs`, embedded with `include_str!`). This
module keeps the names, the destinations policy and the `InstallResult`
shape. `mcp_server` serves each pack as a `skill://ikat*` resource, so an
MCP-only host can read the guides without a repo checkout. The drift
tests in tests/test_surface.py read them through the same path an
installed release uses — and pin every taught tool/command to the live
surfaces.

`SkillNotFound` — a `KeyError`, created by pyo3 in `src/error.rs`
(stage R6) — is what the core raises for an unknown name; the CLI asks
`default_destinations` at run time, so that name stays Python.
"""

from __future__ import annotations

from collections.abc import Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path

from .._core import SkillNotFound, skill_description, skill_text
from .._core import skill_destinations as _skill_destinations
from .._core import skill_names as _skill_names
from .._core import skills_install as _skills_install

#: Every skill shipped in the wheel, sorted for stable CLI/resource order.
SKILL_NAMES = tuple(_skill_names())

__all__ = [
    "SKILL_NAMES",
    "InstallResult",
    "SkillNotFound",
    "default_destinations",
    "install",
    "iter_skills",
    "skill_description",
    "skill_names",
    "skill_text",
]


def skill_names() -> tuple[str, ...]:
    """Names of the skill packs this distribution ships."""
    return SKILL_NAMES


def iter_skills() -> Iterator[tuple[str, str]]:
    """Yield ``(name, description)`` for every bundled skill."""
    for name in SKILL_NAMES:
        yield name, skill_description(name)


@dataclass(frozen=True)
class InstallResult:
    """One skill copy attempt."""

    path: Path
    status: str  # "installed", "updated" or "skipped"


def default_destinations(*, project: bool = False) -> tuple[Path, ...]:
    """Harness skill directories used when the caller names none.

    Personal installs go to Claude Code, OpenCode, pi's user skills
    directory, and the portable Agent Skills location; ``project=True``
    targets the project-local equivalents. The policy lives in
    `src/skills.rs` (the native binary needs it too); this name stays
    Python so callers — and the CLI, which asks it at run time — keep
    the seam. Anything else (a custom harness) takes an explicit
    ``--dest``.
    """
    return tuple(Path(p) for p in _skill_destinations(project))


def install(
    destination: str | Path,
    *,
    names: Iterable[str] | None = None,
    force: bool = False,
) -> list[InstallResult]:
    """Copy bundled skills into ``destination``.

    Existing skill directories are left alone unless ``force`` is set,
    so a re-run never clobbers local edits by accident.
    """
    selected = list(names) if names else None
    copied = _skills_install(str(destination), selected, force)
    return [InstallResult(Path(path), status) for path, status in copied]
