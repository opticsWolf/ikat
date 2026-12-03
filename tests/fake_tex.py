"""A fake TeX binary on disk: the test seam after stage R3.

The host I/O moved into Rust, so `monkeypatch.setattr(shutil, "which",
...)` and `monkeypatch.setattr(subprocess, "run", ...)` no longer reach
anything. What a test can still do is put a small executable first on
`PATH` — which is also what a real `kpsewhich`, `pdflatex` or `tlmgr`
is. `install_fake` writes that executable (a `.bat` shim on Windows,
a `#!/bin/sh` shim elsewhere) around a Python body, so a test spells
the tool's behaviour once instead of mocking a library call.

`on_path` prepends the directory; every fake appends its argv to
`FAKE_RECORD` when that is set, which is how a test sees *which* binary
ran without patching `subprocess`.
"""

from __future__ import annotations

import os
import stat
import sys
from pathlib import Path

WINDOWS = os.name == "nt"

#: Prepended to every fake: record the invocation, then run the body.
_PREAMBLE = """\
import os
import sys

_record = os.environ.get("FAKE_RECORD")
if _record:
    with open(_record, "a", encoding="utf-8") as fh:
        fh.write(" ".join(sys.argv[1:]) + "\\n")
"""


def install_fake(bindir: Path, name: str, body: str = "") -> Path:
    """Put an executable `name` in `bindir`; `body` is its Python source."""
    bindir.mkdir(parents=True, exist_ok=True)
    script = bindir / f"{name}-fake.py"
    script.write_text(_PREAMBLE + body + "\n", encoding="utf-8")
    if WINDOWS:
        shim = bindir / f"{name}.bat"
        shim.write_text(
            f'@echo off\r\n"{sys.executable}" "%~dp0{script.name}" %*\r\n',
            encoding="utf-8",
        )
    else:
        shim = bindir / name
        shim.write_text(
            f'#!/bin/sh\nexec "{sys.executable}" "{script}" "$@"\n',
            encoding="utf-8",
        )
        shim.chmod(shim.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return shim


def on_path(monkeypatch, bindir: Path) -> None:
    """Make `bindir` the first PATH entry (and keep it there)."""
    monkeypatch.setenv("PATH", str(bindir) + os.pathsep + os.environ.get("PATH", ""))
    if WINDOWS:
        # `tlmgr`/`latexmk` are `.bat` wrappers: PATHEXT is what finds them.
        pathext = os.environ.get("PATHEXT", "")
        if ".BAT" not in pathext.upper():
            monkeypatch.setenv("PATHEXT", (pathext + ";.BAT").lstrip(";"))


def only_path(monkeypatch, bindir: Path) -> None:
    """Make `bindir` the *only* PATH entry (nothing else resolvable)."""
    bindir.mkdir(parents=True, exist_ok=True)
    monkeypatch.setenv("PATH", str(bindir))
