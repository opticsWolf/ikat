"""One version, one place: `Cargo.toml` (PORT-TO-RUST.md §10).

The Python package and the tool registry read `_core.__version__`,
which the extension module exports as `env!("CARGO_PKG_VERSION")`.
These tests pin the shipped literals to each other and to the built
module, so the 0.13.6-against-0.13.7 drift cannot come back.
"""

import re
from pathlib import Path

import ikat
import ikat._core
from ikat import registry

ROOT = Path(__file__).resolve().parent.parent


def _first_version(path: Path) -> str:
    """`version = "x.y.z"` of the file's first table."""
    m = re.search(r'^version\s*=\s*"([^"]+)"', path.read_text(encoding="utf-8"),
                  re.MULTILINE)
    assert m, f"no version line in {path.name}"
    return m.group(1)


def _lock_version(path: Path) -> str:
    """The `ikat` package entry of Cargo.lock."""
    m = re.search(r'\[\[package\]\]\nname = "ikat"\nversion = "([^"]+)"',
                  path.read_text(encoding="utf-8"))
    assert m, "no ikat entry in Cargo.lock"
    return m.group(1)


def test_core_version_is_the_cargo_version():
    assert ikat._core.__version__ == _first_version(ROOT / "Cargo.toml")


def test_package_version_matches_the_core():
    assert ikat.__version__ == ikat._core.__version__


def test_registry_version_matches_the_core():
    assert registry.version() == ikat._core.__version__


def test_pyproject_version_matches_the_crate():
    assert (_first_version(ROOT / "pyproject.toml")
            == _first_version(ROOT / "Cargo.toml"))


def test_lockfile_follows_the_crate():
    assert (_lock_version(ROOT / "Cargo.lock")
            == _first_version(ROOT / "Cargo.toml"))


def test_quickref_header_names_the_crate_version():
    """`docs/QUICKREF.md` opens with `**vX.Y.Z · …**` (I-10).

    The header said v0.13.6 through three releases; the release step
    that bumps Cargo.toml now has to touch it too.
    """
    text = (ROOT / "docs" / "QUICKREF.md").read_text(encoding="utf-8")
    m = re.search(r"^\*\*v(\d+\.\d+\.\d+) · ", text, re.MULTILINE)
    assert m, "docs/QUICKREF.md has no '**vX.Y.Z · …**' header"
    assert m.group(1) == _first_version(ROOT / "Cargo.toml")
