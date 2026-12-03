"""Stage R6: the exception classes live in Rust and keep their bases.

`CompileError` was `class CompileError(RuntimeError)` in
`python/ikat/compile.py` and `SkillNotFound` was
`class SkillNotFound(KeyError)` in `python/ikat/skills/__init__.py`, each
re-raising a Rust marker. They are `create_exception!` types in
`src/error.rs` now, exported from `_core` and re-exported at their old
import paths, so `except CompileError` / `pytest.raises(...)` clauses and
the message text are unchanged.
"""

import pytest

import ikat
import ikat._core
from ikat.compile import CompileError, compile_pdf
from ikat.skills import SkillNotFound, install, skill_text


def test_compile_error_is_the_core_class():
    assert CompileError is ikat._core.CompileError
    assert issubclass(CompileError, RuntimeError)
    assert not issubclass(CompileError, ValueError)


def test_skill_not_found_is_the_core_class():
    assert SkillNotFound is ikat._core.SkillNotFound
    assert issubclass(SkillNotFound, KeyError)


def test_compile_pdf_raises_the_class_with_the_same_text(tmp_path):
    (tmp_path / "t.tex").write_text("\\documentclass{article}\n", encoding="utf-8")
    with pytest.raises(CompileError, match="pdflatex|tectonic|texres") as caught:
        compile_pdf(tmp_path, "t.tex", engine="luatex")
    # The base class the Python docstring promised still catches it.
    assert isinstance(caught.value, RuntimeError)
    assert not isinstance(caught.value, ValueError)


def test_skill_text_raises_the_class_for_an_unknown_name():
    with pytest.raises(SkillNotFound, match="unknown skill 'nope'") as caught:
        skill_text("nope")
    assert isinstance(caught.value, KeyError)
    assert "ikat-api" in caught.value.args[0]


def test_install_raises_the_class_for_an_unknown_name(tmp_path):
    with pytest.raises(SkillNotFound, match="unknown skill 'nope'"):
        install(tmp_path / "skills", names=["nope"])
    assert not (tmp_path / "skills").exists()
