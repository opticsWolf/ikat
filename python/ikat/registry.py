"""The ikat agent-tool registry: one source of truth for every surface.

The table is Rust now (`src/registry.rs`, stage R5): the fourteen tool
specs, the `schemars` JSON Schemas of their arguments, the argument
validation (unknown keys, types, enums, the plot-width rule, the
"exactly one mermaid/chart fence" rule) and the dispatch. This module
keeps the Python names and delegates:

* :func:`execute_tool` → ``_core.call_tool`` (validate, run, return).
* ``TOOL_REGISTRY`` → a read-only view of ``_core.registry_json()``:
  the same ``ToolSpec``/``ToolParam`` objects with the same attributes.
* :func:`llm_tool_definitions` → the definitions Rust renders.
* ``LEGEND_KEYWORDS`` → ``plot::LegendPos::KEYWORDS``; no Python copy.

Each tool still has a Python callable (:func:`weave_document`,
:func:`suggest_layout`, :func:`lineplot_tool`, …) because MCP and the
tests reach for them by name; every body is one ``call_tool``.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from typing import Any, Callable

from ikat import __version__, _core

_MISSING = object()

#: The registry as Rust renders it: specs, parameter specs, schemas.
_REGISTRY: dict = json.loads(_core.registry_json())

_JSON_TYPES = {"string": str, "integer": int, "number": float,
               "boolean": bool, "array": list}
_RETURNS = {"str": str, "dict": dict, "list": list}

#: The legend keywords (also the CLI `--legend` choices); ``plot.rs``'s
#: ``LegendPos`` owns them, an unknown word is a build error naming this set.
LEGEND_KEYWORDS = tuple(_REGISTRY["legend_keywords"])


class ToolParam:
    """One parameter of a registry tool (a view of the Rust spec)."""

    __slots__ = ("name", "type", "default", "description", "enum")

    def __init__(self, name, type, default=_MISSING, description="", enum=None):
        self.name = name
        self.type = type  # Python annotation: str / int / bool / list[...]
        self.default = default  # _MISSING when required
        self.description = description
        self.enum = enum  # tuple of allowed values (str-typed params)

    @property
    def required(self) -> bool:
        return self.default is _MISSING

    def __repr__(self) -> str:
        shape = "" if self.required else f"={self.default!r}"
        return f"ToolParam({self.name!r}, {self.type.__name__}{shape})"


@dataclass(frozen=True)
class ToolSpec:
    """One registry tool: description, callable, params, MCP hints."""

    name: str
    description: str
    method: Callable
    params: tuple[ToolParam, ...]
    returns: type = str
    readonly: bool = True
    destructive: bool = False
    idempotent: bool = True
    openworld: bool = False

    def kwargs(self, arguments: dict | None = None) -> dict:
        """Registry defaults plus caller-supplied arguments."""
        merged = {p.name: p.default for p in self.params if not p.required}
        merged.update(arguments or {})
        return merged

    def llm_definition(self) -> dict:
        """Function-calling definition for LLM consumers."""
        for definition in llm_tool_definitions():
            if definition["function"]["name"] == self.name:
                return definition
        raise KeyError(self.name)


def _call(tool_name: str, /, **arguments: Any) -> Any:
    """Dispatch one tool call in Rust; return its natural result."""
    return json.loads(_core.call_tool(tool_name, json.dumps(arguments)))


def weave_document(md_text: str, toml_text: str, spec_json: str) -> dict:
    """Weave Markdown + ikat.toml + spec JSON into LaTeX (no TeX needed)."""
    return _call("weave_document", md_text=md_text, toml_text=toml_text,
                 spec_json=spec_json)


def flowchart_to_tikz(src: str) -> str:
    """Mermaid flowchart/sequence/state block -> standalone tikzpicture."""
    return _call("flowchart_to_tikz", src=src)


def barchart_tool(title: str, ylabel: str, log_y: bool,
                  group_labels: list, series_names: list, values: list,
                  mins: list, maxs: list, legend: str = "auto",
                  width: str = "fill", preset_json: str = "") -> str:
    """Grouped bar chart with min/max whiskers -> tikzpicture (pgfplots)."""
    return _call("barchart_to_tikz", title=title, ylabel=ylabel, log_y=log_y,
                 group_labels=group_labels, series_names=series_names,
                 values=values, mins=mins, maxs=maxs, legend=legend,
                 width=width, preset_json=preset_json)


def lineplot_tool(title: str, xlabel: str, ylabel: str, xs: list,
                  names: list, yss: list, errs: list, legend: str = "auto",
                  width: str = "fill", preset_json: str = "") -> str:
    """Line plot with symmetric error bars -> tikzpicture (pgfplots)."""
    return _call("lineplot_to_tikz", title=title, xlabel=xlabel, ylabel=ylabel,
                 xs=xs, names=names, yss=yss, errs=errs, legend=legend,
                 width=width, preset_json=preset_json)


def standalone_figure(md_text: str) -> dict:
    """One mermaid/chart fence -> wrapped standalone `fig.tex` source."""
    return _call("standalone_figure", md_text=md_text)


def suggest_layout(md_text: str, toml_text: str = "",
                   spec_json: str = "{}") -> dict:
    """Measure floats, suggest span/pos/width per fence (advisory only)."""
    return _call("suggest_layout", md_text=md_text, toml_text=toml_text,
                 spec_json=spec_json)


def check_tex_packages(tex_source: str) -> dict:
    """Which TeX packages a .tex source needs / misses (kpsewhich probe)."""
    return _call("check_tex_packages", tex_source=tex_source)


def ensure_tex_packages(tex_source: str, install: bool = True) -> dict:
    """Probe and tlmgr-install missing TeX packages; report + fix-it hint."""
    return _call("ensure_tex_packages", tex_source=tex_source, install=install)


def float_packages(tex_source: str) -> list:
    """Extra packages for hand-written floats."""
    return _call("float_packages", tex_source=tex_source)


def list_templates() -> list:
    """Shipped heads (arxiv, acm-sigconf, ...) plus skeletons."""
    return _call("list_templates")


def get_template(name: str) -> dict:
    """A shipped head + its bib_style/toml preset."""
    return _call("get_template", name=name)


def list_skeletons() -> list:
    """Shipped whole-document skeletons (level 3, `{{body}}` contract)."""
    return _call("list_skeletons")


def get_skeleton(name: str) -> dict:
    """A shipped whole-document skeleton's content (level 3)."""
    return _call("get_skeleton", name=name)


def version() -> str:
    """ikat version — `_core.__version__`, i.e. Cargo.toml's."""
    return __version__


#: The ikat API name for the same probe (the registry used it as the
#: `check_tex_packages` tool before the dispatch moved into Rust).
check_tex_env = check_tex_packages

_METHODS = {
    "weave_document": weave_document,
    "flowchart_to_tikz": flowchart_to_tikz,
    "barchart_to_tikz": barchart_tool,
    "lineplot_to_tikz": lineplot_tool,
    "standalone_figure": standalone_figure,
    "suggest_layout": suggest_layout,
    "check_tex_packages": check_tex_packages,
    "ensure_tex_packages": ensure_tex_packages,
    "float_packages": float_packages,
    "list_templates": list_templates,
    "get_template": get_template,
    "list_skeletons": list_skeletons,
    "get_skeleton": get_skeleton,
    "version": version,
}


def _tool_spec(entry: dict) -> ToolSpec:
    """One JSON spec entry as the dataclass the surfaces iterate."""
    params = []
    for p in entry["params"]:
        params.append(ToolParam(
            p["name"],
            _JSON_TYPES[p["type"]],
            _MISSING if p["required"] else p["default"],
            p["description"],
            tuple(p["enum"]) if "enum" in p else None,
        ))
    return ToolSpec(
        name=entry["name"],
        description=entry["description"],
        method=_METHODS[entry["name"]],
        params=tuple(params),
        returns=_RETURNS[entry["returns"]],
        readonly=entry["readonly"],
        destructive=entry["destructive"],
        idempotent=entry["idempotent"],
        openworld=entry["openworld"],
    )


TOOL_REGISTRY = tuple(_tool_spec(entry) for entry in _REGISTRY["tools"])


def execute_tool(name: str, arguments: dict | None = None) -> Any:
    """Dispatch a tool call by name — the shared executor.

    Single dispatcher for every surface: LLM function-calling consumers
    and scripted automation drive the whole surface with a
    ``(name, arguments)`` pair and get the tool's natural result
    (dict / str / list), no MCP installed. Validation lives in Rust
    (`_core.call_tool`), which raises ValueError naming the valid
    tools for an unknown name.
    """
    return json.loads(_core.call_tool(name, json.dumps(arguments or {})))


def llm_tool_definitions() -> list[dict]:
    """Function-calling definitions derived from the registry.

    Same data the MCP schemas render — parameter descriptions, enums
    (legend keywords), defaults, required lists — so the LLM surface
    cannot drift from the MCP surface. Rendered by the Rust registry,
    so ``ikat help --json`` and this function print the same JSON.
    """
    return json.loads(_core.llm_tool_definitions())


__all__ = [
    "LEGEND_KEYWORDS",
    "TOOL_REGISTRY",
    "ToolParam",
    "ToolSpec",
    "execute_tool",
    "llm_tool_definitions",
]
