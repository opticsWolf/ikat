"""ikat MCP server: the registry's tools over the MCP transport.

Run:  python -m ikat.mcp_server        (stdio transport)
Requires the `mcp` extra:  pip install ikat[mcp]   (pins mcp>=1,<2)

Transport glue only (stage R5): the specs, the argument JSON Schemas,
their validation and the dispatch live in Rust (`src/registry.rs`),
reached through `_core.registry_json()` and `_core.call_tool()`. FastMCP
needs a Python callable with a typed signature per tool, so each
signature is rebuilt from the Rust parameter specs (type, description,
enum, default). Names, docstrings, annotations, instructions and the
skill resources are unchanged; `compile_pdf` stays out (workdir-bound and
slow — drive it from `ikat build`).
"""

from __future__ import annotations

import inspect
import json
from typing import Annotated, Literal

from pydantic import Field

try:
    from mcp.server.fastmcp import FastMCP
    from mcp.types import ToolAnnotations
except ImportError as e:  # pragma: no cover
    raise SystemExit("ikat MCP needs the mcp extra: pip install ikat[mcp]") from e

from ikat import _core, flowchart_to_tikz  # noqa: F401  (the API name)
from ikat.registry import (  # re-exported: the callables live in the registry
    barchart_tool as barchart_to_tikz, float_packages, get_skeleton,
    get_template, lineplot_tool as lineplot_to_tikz, list_skeletons,
    list_templates, standalone_figure, suggest_layout, version, weave_document,
)
from ikat.skills import skill_description, skill_names, skill_text

_REGISTRY = json.loads(_core.registry_json())
INSTRUCTIONS = _REGISTRY["instructions"]
_TYPES = {"string": str, "integer": int, "number": float, "boolean": bool,
          "array": list, "str": str, "dict": dict, "list": list}


def _tool_for(tool: dict):
    """One FastMCP tool: the Rust spec's name, docstring and signature."""
    parameters = []
    for p in tool["params"]:
        base = Literal[tuple(p["enum"])] if "enum" in p else _TYPES[p["type"]]
        optional = {} if p["required"] else {"default": p["default"]}
        parameters.append(inspect.Parameter(
            p["name"], inspect.Parameter.POSITIONAL_OR_KEYWORD,
            default=optional.get("default", inspect.Parameter.empty),
            annotation=Annotated[base, Field(description=p["description"], **optional)]))

    def wrapper(**kwargs):
        return json.loads(_core.call_tool(tool["name"], json.dumps(kwargs)))

    wrapper.__name__ = tool["name"]
    wrapper.__doc__ = tool["description"]
    wrapper.__signature__ = inspect.Signature(parameters=parameters)
    wrapper.__annotations__ = {p.name: p.annotation for p in parameters}
    wrapper.__annotations__["return"] = _TYPES[tool["returns"]]
    return wrapper


def build_server() -> FastMCP:
    """Build a fully-wired FastMCP instance (no I/O)."""
    server = FastMCP("ikat", instructions=INSTRUCTIONS)
    for tool in _REGISTRY["tools"]:
        hints = ToolAnnotations(
            readOnlyHint=tool["readonly"], destructiveHint=tool["destructive"],
            idempotentHint=tool["idempotent"], openWorldHint=tool["openworld"])
        server.tool(annotations=hints)(_tool_for(tool))
    for name in skill_names():
        _register_skill_resource(server, name)
    return server


def _register_skill_resource(server: FastMCP, name: str) -> None:
    """Serve one bundled skill pack as a resource."""

    @server.resource(f"skill://{name}", name=name,
                     description=skill_description(name),
                     mime_type="text/markdown")
    def _read_skill() -> str:
        """The bundled SKILL.md, verbatim."""
        return skill_text(name)


mcp = build_server()


def main() -> None:
    mcp.run()


if __name__ == "__main__":
    main()
