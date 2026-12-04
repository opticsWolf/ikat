"""ikat command line: the console-script shim over the Rust CLI.

The argument tree, the 15 subcommand bodies and their output all live
in `src/cli.rs` (stage R4 of `docs/PORT-TO-RUST.md`); `_core.cli_main`
is the *same* `cli::run` the native `ikat` binary calls, so the wheel
and the binary cannot drift. What is left here is the `pip install`
console script's stdio fix, the text half of `ikat help` (argparse's
wording, which the pip CLI has always printed), and `build_parser()`,
the argparse *view* of the Rust tree.

`build_parser()` declares nothing: it renders `_core.cli_spec()` — the
same clap tree, dumped as data — into argparse objects, because two
consumers read argparse internals and must not be edited to move:

* `tests/fixtures/port/generate.py` (stage R0) formats every command's
  `--help`, byte for byte, so argparse's own wrapping must render the
  text;
* the skill drift tests in `tests/test_surface.py` walk
  `_subparsers`/`_actions` to pin every taught flag to the live CLI.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

from . import _core

__all__ = ["build_parser", "main"]


def _spec() -> dict:
    """The Rust argument tree, parsed once per process."""
    return json.loads(_core.cli_spec())


def _add_arguments(parser: argparse.ArgumentParser, command: dict) -> None:
    """Attach one command's positionals and options to `parser`."""
    for positional in command["positionals"]:
        if positional["required"]:
            parser.add_argument(positional["name"], help=positional.get("help"))
        else:
            parser.add_argument(
                positional["name"], nargs="?", default=None, help=positional.get("help")
            )
    for option in command["options"]:
        flag = "--" + option["long"]
        metavar = option.get("metavar")
        help_text = option.get("help")
        if option["kind"] == "flag":
            parser.add_argument(flag, action="store_true", help=help_text)
        elif option["kind"] == "append":
            parser.add_argument(
                flag, action="append", default=None, metavar=metavar, help=help_text
            )
        else:
            parser.add_argument(flag, metavar=metavar, help=help_text)


def _add_commands(parser: argparse.ArgumentParser, command: dict) -> None:
    """Attach one command's subcommands (only `skills` has any)."""
    if not command.get("subcommands"):
        return
    sub = parser.add_subparsers(dest=command["name"] + "_command", required=True)
    for child in command["subcommands"]:
        child_parser = sub.add_parser(child["name"], help=child.get("help"))
        _add_arguments(child_parser, child)
        _add_commands(child_parser, child)


def build_parser() -> argparse.ArgumentParser:
    """The argparse view of the Rust CLI tree.

    Display only — `_core.cli_main` does the parsing. It exists so the
    R0 help fixture and the skill drift tests keep reading the surface
    the way they always did, and it is generated from `_core.cli_spec()`
    so a flag can never be taught in one host and missing in the other.
    """
    spec = _spec()
    parser = argparse.ArgumentParser(prog="ikat", description=spec.get("help"))
    sub = parser.add_subparsers(dest="cmd")
    for command in spec["subcommands"]:
        child = sub.add_parser(command["name"], help=command.get("help"))
        _add_arguments(child, command)
        _add_commands(child, command)
    return parser


def _apply_authors(spec, a) -> None:
    """`--author` / `--affiliation` / `--author-affil` accumulate onto
    the spec's front-matter lists (M7.10).

    Marks are 1-based and human-shaped: `--author-affil 1:1,2` marks
    author 1 with affiliations 1 and 2. The parse and the checks live
    in `_core.cli_apply_authors` (`src/cli.rs`); this is the argument
    shape `ikat.cli._apply_authors` has always taken.
    """
    _core.cli_apply_authors(
        spec,
        list(a.author or []),
        list(a.affiliation or []),
        list(a.author_affil or []),
        int(a.authors_max),
    )


def _run_help(argv: list[str]) -> int:
    """`ikat help` / `ikat help CMD` / `ikat help --json`.

    The JSON is `src/registry.rs` (the same bytes the native binary
    prints). The text help is this module's argparse view, exactly what
    `ikat help` printed before the port; the native binary prints clap's.
    """
    args = build_parser().parse_args(["help", *argv])
    if args.json:
        print(_core.llm_tool_definitions())
        return 0
    parser = build_parser()
    subs = parser._subparsers._group_actions[0].choices
    if args.command is None:
        parser.print_help()
        return 0
    target = subs.get(args.command)
    if target is None:
        print(f"ikat help: unknown command {args.command!r}; valid: "
              + ", ".join(sorted(subs)), file=sys.stderr)
        return 1
    target.print_help()
    return 0


def _configure_utf8_stdio() -> None:
    """Prefer UTF-8 CLI output without breaking captured streams.

    Error echoes carry manuscript text (and tikz output can carry
    unicode through passthrough math), which mojibakes or crashes a
    cp1252 console. Reconfigure when the stream allows it; leave
    wrapped/closed streams alone. (The native binary does the same job
    in `src/main.rs` with `WriteConsoleW`.)
    """
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is None:
            continue
        try:
            reconfigure(encoding="utf-8", errors="backslashreplace")
        except (OSError, TypeError, ValueError):
            continue


#: The installed package directory: a wheel keeps its pdfium copy here.
PACKAGE_DIR = Path(__file__).resolve().parent


def _bundled_library(package_dir: Path) -> str | None:
    """The bundled pdfium in `package_dir`, or `None` when there is none."""
    library = package_dir / _core.pdfium_library_name()
    return str(library) if library.is_file() else None


def _bundled_pdfium(package_dir: Path | None = None) -> None:
    """Hand the wheel's own pdfium to the Rust lookup, as `IKAT_PDFIUM`.

    `src/render.rs` searches, in order: `--pdfium`, `IKAT_PDFIUM`, the
    executable's directory, the *installed `ikat` package directory* — where a
    wheel keeps the library it bundles — then in debug builds the source
    checkout's `vendor/pdfium/<platform>/`. `ikat.render` passes that package
    directory explicitly (it is the Python API's own call); the console script
    is the other host of the same `cli::run`, and `IKAT_PDFIUM` is the one seam
    a Python host has into the Rust lookup. The current directory is never
    searched, so none of this can be satisfied by wherever the user happens to
    be standing.

    An environment that already names a library wins, and an editable or sdist
    install (no bundled copy) leaves it alone.
    """
    if os.environ.get("IKAT_PDFIUM"):
        return
    library = _bundled_library(package_dir or PACKAGE_DIR)
    if library is not None:
        os.environ["IKAT_PDFIUM"] = library


def main(argv: list[str] | None = None) -> int:
    """Run the CLI; the exit code is `cli::run`'s (0/1/2)."""
    _configure_utf8_stdio()
    _bundled_pdfium()
    args = list(sys.argv[1:] if argv is None else argv)
    # `help` text stays argparse-worded for pip users (the R0 fixture).
    if args and args[0] == "help":
        return _run_help(args[1:])
    return _core.cli_main(args)


if __name__ == "__main__":
    raise SystemExit(main())
