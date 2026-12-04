"""The package namespace the Rust port promised to keep (PORT-TO-RUST.md §8:
"names stay, bodies delegate").

`PRE_PORT_ALL` is `ikat.__all__` as of v0.13.7, the last release before
the port. Every name must stay importable from `ikat` and listed in
`__all__`; new names may be added, none may silently disappear.
"""

import ikat

PRE_PORT_ALL = [
    "BuildResult", "BuildSpec", "DiagramEntry", "Element", "apply_layout",
    "barchart_to_tikz", "bib_keys", "bib_safe", "build_document",
    "build_from_paths", "check_tex_env", "compile_pdf", "compile_standalone",
    "config_spans", "document_class", "ensure_tex_packages", "extract_fences",
    "fence_to_tikz", "figure_env", "flowchart_to_tikz", "layout_report",
    "lineplot_to_tikz", "list_skeletons", "list_templates", "load_preset",
    "package_needs", "parse_config", "plots_needed", "preset_to_tikz",
    "read_skeleton", "read_template", "resolve_span", "spec_from_dict",
    "suggest_layout", "template_path", "template_preset",
    "tex_extra_packages", "tex_package_needs", "tex_requirements",
    "tikz_needed", "used_packages", "weave_fragment", "wrap_standalone",
]


def test_pre_port_names_are_all_still_exported():
    missing = [n for n in PRE_PORT_ALL if n not in ikat.__all__]
    assert not missing, f"dropped from ikat.__all__: {missing}"


def test_pre_port_names_are_importable_from_the_package():
    absent = [n for n in PRE_PORT_ALL if not hasattr(ikat, n)]
    assert not absent, f"not importable from ikat: {absent}"


def test_restored_names_are_the_module_objects():
    from ikat import _core, document

    assert ikat.parse_config is _core.parse_config
    assert ikat.read_template is document.read_template
    assert ikat.read_skeleton is document.read_skeleton


# Stage P2 of docs/PLAN-RENDER.md: the render surface joined the namespace.
POST_P2_ALL = [
    "PdfiumNotFound",
    "parse_page_spec",
    "render_overview",
    "render_pages",
]


def test_render_names_are_exported():
    missing = [n for n in POST_P2_ALL if n not in ikat.__all__]
    assert not missing, f"missing from ikat.__all__: {missing}"
    absent = [n for n in POST_P2_ALL if not hasattr(ikat, n)]
    assert not absent, f"not importable from ikat: {absent}"


def test_render_names_are_the_render_module_objects():
    from ikat import _core, render

    assert ikat.render_pages is render.render_pages
    assert ikat.render_overview is render.render_overview
    assert ikat.parse_page_spec is render.parse_page_spec
    assert ikat.parse_page_spec is _core.parse_page_spec
    # Same class object under both spellings, and a RuntimeError like
    # `CompileError` (not one of it: a missing library is fetchable).
    assert ikat.PdfiumNotFound is render.PdfiumNotFound
    assert ikat.PdfiumNotFound is _core.PdfiumNotFound
    assert issubclass(ikat.PdfiumNotFound, RuntimeError)
    assert not issubclass(ikat.PdfiumNotFound, _core.CompileError)
