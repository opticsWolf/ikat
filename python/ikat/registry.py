"""The ikat agent-tool registry: one source of truth for every surface.

The table is Rust (`src/registry.rs`, stage R5): the fourteen tool specs,
the `schemars` JSON Schemas of their arguments, the argument validation
(unknown keys, types, enums, the plot-width rule, the "exactly one
mermaid/chart fence" rule) and the dispatch. This module is the Python
view and nothing else:

* :func:`execute_tool` → ``_core.call_tool`` (validate, run, return).
* ``TOOL_REGISTRY`` → a read-only view of ``_core.registry_json()``:
  the same ``ToolSpec``/``ToolParam`` objects with the same attributes.
* :func:`llm_tool_definitions` → the definitions Rust renders.
* ``LEGEND_KEYWORDS`` → ``plot::LegendPos::KEYWORDS``; no Python copy.

The 15 tool callables (`weave_document`, `lineplot_to_tikz`, …) are one
factory over the same specs (stage R6), because MCP and the tests reach
for them by name. Each one still accepts positional or keyword
arguments, so ``mcp_server.weave_document(md, toml, spec_json)`` and
``weave_document(md_text=…)`` are both what they always were.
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


def _bind(tool: dict) -> Callable:
    """One registry tool as a Python callable.

    Positional or keyword arguments, mapped onto the Rust spec's
    parameter order; ``__name__``/``__doc__`` are the spec's, so the
    name a caller sees is the tool name.
    """
    name = tool["name"]
    order = [param["name"] for param in tool["params"]]

    def call(*args, **kwargs):
        if len(args) > len(order):
            raise TypeError(f"{name}() takes at most {len(order)} positional arguments")
        arguments = dict(zip(order, args))
        arguments.update(kwargs)
        return _call(name, **arguments)

    call.__name__ = name
    call.__qualname__ = name
    call.__doc__ = tool["description"]
    return call


#: One callable per tool, by tool name; also the module's attributes
#: (`ikat.registry.weave_document`, …), which MCP re-exports.
_METHODS: dict[str, Callable] = {tool["name"]: _bind(tool) for tool in _REGISTRY["tools"]}
globals().update(_METHODS)

#: The API spellings that predate the tool names, kept for
#: `ikat.mcp_server`'s re-exports and for `ikat.mcp_server.check_tex_env`.
barchart_tool = _METHODS["barchart_to_tikz"]
lineplot_tool = _METHODS["lineplot_to_tikz"]
check_tex_env = _METHODS["check_tex_packages"]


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
