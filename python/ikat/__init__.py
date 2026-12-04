"""ikat: weave Markdown into camera-ready LaTeX.

The Rust core (`ikat._core`, built with maturin) owns the model, the
text layer, host I/O, the CLI, the tool registry and the MCP server;
this package is the binding — a re-export list plus the four pieces
that are genuinely Python's: the console-script shim (`ikat.cli`), the
FastMCP transport glue (`ikat.mcp_server`), the harness directories the
skill installer writes into (`ikat.skills.default_destinations`) and the
PDF render signatures with their pdfium search directory (`ikat.render`).

Import paths that predate the port (`ikat.compile`, `ikat.document`,
`ikat.layout`, `ikat.pipeline`, `ikat.preset`, `ikat.standalone`,
`ikat.registry`, `ikat.skills`, `ikat.texenv`) are kept: they are the
supported spelling in `tests/`, `examples/` and the SKILL.md packs, and
they now delegate into `_core` instead of reimplementing it.
"""

from ._core import (
    # One source of truth: `env!("CARGO_PKG_VERSION")`, exported by the
    # extension module. `registry.version()` and `ikat version` read it
    # from here, so no Python literal can drift from Cargo.toml.
    __version__,
    barchart_to_tikz,
    bib_keys,
    bib_safe,
    document_class,
    flowchart_to_tikz,
    lineplot_to_tikz,
    package_needs,
    parse_config,
    plots_needed,
    preset_to_tikz,
    tex_extra_packages,
    tex_requirements,
    tikz_needed,
    used_packages,
)
from .compile import compile_pdf
from .document import BuildResult, BuildSpec, DiagramEntry, build_document
from .document import build_from_paths, list_skeletons, list_templates, read_skeleton, read_template, template_path, template_preset
from .document import spec_from_dict
from .layout import apply as apply_layout
from .layout import report as layout_report
from .layout import suggest as suggest_layout
from .preset import load_preset
from .render import PdfiumNotFound, parse_page_spec, render_overview, render_pages
from .standalone import compile_standalone, fence_to_tikz, wrap_standalone
from .pipeline import (
    Element,
    config_spans,
    extract_fences,
    figure_env,
    resolve_span,
    weave_fragment,
)
from .texenv import check as check_tex_env
from .texenv import ensure as ensure_tex_packages
from .texenv import needs as tex_package_needs

__all__ = [
    "BuildResult",
    "BuildSpec",
    "DiagramEntry",
    "Element",
    "PdfiumNotFound",
    "barchart_to_tikz",
    "bib_keys",
    "bib_safe",
    "build_document",
    "build_from_paths",
    "compile_standalone",
    "fence_to_tikz",
    "list_skeletons",
    "list_templates",
    "compile_pdf",
    "config_spans",
    "check_tex_env",
    "document_class",
    "ensure_tex_packages",
    "extract_fences",
    "figure_env",
    "apply_layout",
    "flowchart_to_tikz",
    "layout_report",
    "lineplot_to_tikz",
    "suggest_layout",
    "load_preset",
    "package_needs",
    "parse_config",
    "parse_page_spec",
    "preset_to_tikz",
    "plots_needed",
    "read_skeleton",
    "read_template",
    "render_overview",
    "render_pages",
    "resolve_span",
    "spec_from_dict",
    "template_path",
    "template_preset",
    "tex_extra_packages",
    "tikz_needed",
    "tex_package_needs",
    "tex_requirements",
    "used_packages",
    "weave_fragment",
    "wrap_standalone",
]
