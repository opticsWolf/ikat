"""Agent skill packs bundled with ikat (ikat, ikat-api, ikat-cli, ikat-mcp).

The SKILL.md text, its frontmatter parsing and — since stage R3 — the
install copy loop live in Rust (`src/skills.rs`, embedded with
`include_str!`). This module keeps the names, the `SkillNotFound` class
and the destinations policy. `mcp_server` serves each pack as a
`skill://ikat*` resource, so an MCP-only host can read the guides
without a repo checkout. The drift tests in tests/test_surface.py read
them through the same path an installed release uses — and pin every
taught tool/command to the live surfaces.
"""

from __future__ import annotations

from collections.abc import Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path

from .._core import skill_description as _skill_description
from .._core import skill_names as _skill_names
from .._core import skill_text as _skill_text
from .._core import skills_install as _skills_install

#: Every skill shipped in the wheel, sorted for stable CLI/resource order.
SKILL_NAMES = tuple(_skill_names())


class SkillNotFound(KeyError):
    """Raised when a name does not identify a bundled skill."""


def skill_names() -> tuple[str, ...]:
    """Names of the skill packs this distribution ships."""
    return SKILL_NAMES


def skill_text(name: str) -> str:
    """Return one bundled SKILL.md verbatim."""
    try:
        return _skill_text(name)
    except KeyError as e:
        raise SkillNotFound(e.args[0]) from None


def skill_description(name: str) -> str:
    """Frontmatter trigger description for one skill.

    The description is what a harness reads before loading the full
    file, so a missing one is a packaging bug rather than an empty
    string. A frontmatter `name` that disagrees with the directory is
    likewise a packaging bug. Both are `ValueError`s from the core.
    """
    return _skill_description(name)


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
    targets the project-local equivalents. Anything else (a custom
    harness) takes an explicit ``--dest``.
    """
    home = Path.home()
    if project:
        root = Path.cwd()
        return (root / ".claude" / "skills", root / ".opencode" / "skills",
                root / ".agents" / "skills")
    return (home / ".claude" / "skills", home / ".config" / "opencode" / "skills",
            home / ".pi" / "agent" / "skills", home / ".agents" / "skills")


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
    try:
        copied = _skills_install(str(destination), selected, force)
    except KeyError as e:
        raise SkillNotFound(e.args[0]) from None
    return [InstallResult(Path(path), status) for path, status in copied]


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
