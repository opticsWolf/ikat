"""MCP transport smoke test (stage R5): real stdio, real client.

Starts ``python -m ikat.mcp_server`` as a subprocess and talks JSON-RPC
to it, so the FastMCP glue, the Rust-rendered schemas and
``_core.call_tool`` are exercised on the wire instead of in-process.
Skipped when the `mcp` extra is absent.
"""

from __future__ import annotations

import asyncio
import sys

import pytest

pytest.importorskip("mcp", reason="mcp extra absent")

from mcp import ClientSession, StdioServerParameters  # noqa: E402
from mcp.client.stdio import stdio_client  # noqa: E402

from ikat import __version__  # noqa: E402
from ikat.registry import TOOL_REGISTRY  # noqa: E402

TIMEOUT = 90


def test_stdio_lists_the_registry_and_calls_tools() -> None:
    """One session: initialize, list tools, call two tools, read a resource."""

    async def session_body() -> None:
        params = StdioServerParameters(
            command=sys.executable, args=["-m", "ikat.mcp_server"]
        )
        async with stdio_client(params) as (read, write):
            async with ClientSession(read, write) as session:
                await session.initialize()

                tools = (await session.list_tools()).tools
                names = sorted(tool.name for tool in tools)
                assert names == sorted(spec.name for spec in TOOL_REGISTRY)
                assert len(names) == 14

                # The schemas are the Rust ones: descriptions + the
                # legend enum, annotations straight from the spec table.
                by_name = {tool.name: tool for tool in tools}
                legend = by_name["barchart_to_tikz"].inputSchema["properties"]["legend"]
                assert legend["enum"] == [
                    "auto", "below", "top-left", "top-right",
                    "bottom-left", "bottom-right", "outside-right",
                ]
                assert legend["description"]
                install = by_name["ensure_tex_packages"].annotations
                assert install.readOnlyHint is False
                assert install.openWorldHint is True
                assert by_name["weave_document"].annotations.readOnlyHint is True
                assert by_name["weave_document"].inputSchema["required"] == [
                    "md_text", "toml_text", "spec_json",
                ]

                # A str result and a dict result, through call_tool.
                version = await session.call_tool("version", {})
                assert version.content[0].text.strip('"') == __version__

                template = await session.call_tool("get_template", {"name": "aps"})
                text = " ".join(block.text for block in template.content if block.text)
                assert "apsrev4-2" in text

                skill = await session.read_resource("skill://ikat-mcp")
                assert "ikat-mcp" in skill.contents[0].text

    asyncio.run(asyncio.wait_for(session_body(), timeout=TIMEOUT))
