"""Port oracle (stage R0): the Python layer's current output, on disk.

Run with the dev venv to (re)write every fixture in this directory:

    .venv/Scripts/python tests/fixtures/port/generate.py
    .venv/Scripts/python tests/fixtures/port/generate.py --check

`tests/test_port_oracle.py` calls :func:`render` and compares the
result to the checked-in files byte for byte, so a stage that changes
behaviour fails here first — before anyone deletes the Python copy.

Rules this file follows (see `README.md`):

* Every case is a call into the *shipped* code; nothing is normalised,
  prettified or hand-written except the inputs.
* Inputs are inline strings and repo-relative names. No absolute
  paths, no timestamps, no temp-dir names, no environment text: the
  same fixtures must regenerate on any machine.
* Where the shipped code reads a dict built by Rust's `HashMap`
  (`config_spans`), keys are sorted on the way out — iteration order
  there is per-process random, not behaviour.
* Argparse help wraps at `COLUMNS`; the generator pins it to 80.
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
from contextlib import contextmanager
from pathlib import Path

import ikat
from ikat import document, layout, pipeline, standalone, texenv
from ikat.cli import build_parser

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]

SHOWCASE_MD = ROOT / "examples" / "ikat-paper" / "ikat-paper.md"
SHOWCASE_TOML = ROOT / "examples" / "ikat-paper" / "ikat.toml"

#: Fixture files, in the order `render()` produces them.
FIXTURE_ORDER = (
    "pipeline_attrs.txt",
    "pipeline_span_pos.txt",
    "pipeline_figure_env.txt",
    "pipeline_extract_fences.txt",
    "standalone.txt",
    "layout_showcase.txt",
    "document_with_file.txt",
    "document_spec.txt",
    "texenv_needs.txt",
    "registry_llm_tool_definitions.txt",
    "cli_help.txt",
)


# ────────────────────────────────────────────────────────────────
# helpers
# ────────────────────────────────────────────────────────────────

def _block(label: str, text: str = "") -> str:
    """One `=== label` section; sections are joined by the caller."""
    body = text if text.endswith("\n") else text + "\n"
    return f"=== {label}\n{body}"


def _render_call(fn) -> str:
    """`ValueError: …` / `ok: …` for one call — exceptions are data."""
    try:
        value = fn()
    except ValueError as exc:
        return f"ValueError: {exc}"
    return f"ok: {value}"


def _write(path: Path, text: str) -> None:
    # LF on disk: `core.autocrlf` would otherwise make the fixture's
    # bytes depend on the checkout. The oracle test reads in text mode,
    # so a CRLF checkout still compares equal.
    path.write_text(text, encoding="utf-8", newline="\n")


@contextmanager
def _cwd(path: Path):
    old = os.getcwd()
    os.chdir(path)
    try:
        yield
    finally:
        os.chdir(old)


@contextmanager
def _columns(width: int = 80):
    """Pin the argparse wrap width (it reads COLUMNS)."""
    saved = {k: os.environ.get(k) for k in ("COLUMNS", "LINES")}
    os.environ["COLUMNS"] = str(width)
    os.environ.pop("LINES", None)
    try:
        yield
    finally:
        for key, value in saved.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value


def _pairs(pairs) -> str:
    return "\n".join(f"({a!r}, {b!r})" for a, b in pairs)


# ────────────────────────────────────────────────────────────────
# pipeline.py: fence attributes
# ────────────────────────────────────────────────────────────────

ATTR_BODY = "graph TD\na[x]-->b[y]"
COLUMN_DEFAULT_TOML = '[spans]\ndiagram = "column"\n'

# Every branch of `_attr` / `_width_attr` / `_span_attr` through the
# public entry point: the valid values, then each error, then the
# precedence when two attrs are wrong at once.
ATTR_CASES = (
    "",                                # bare ```mermaid (no braces)
    "{span=column}",
    "{span=wide}",
    "{pos=top}",
    "{pos=bottom}",
    "{pos=both}",
    "{pos=page}",
    "{pos=here}",
    "{pos=force}",
    "{pos=barrier}",
    "{width=0.54}",
    "{width=1}",
    "{width=2}",
    "{width=12pt}",
    "{width=0.5in}",
    r"{width=\textwidth}",
    r"{width=\linewidth}",
    "{captionpos=top}",
    "{captionpos=bottom}",
    "{span=column pos=here width=0.54 captionpos=top}",
    "{span=wide pos=page width=12pt captionpos=bottom}",
    # errors
    "{span=full}",
    "{span=Wide}",
    "{pos=middle}",
    "{captionpos=middle}",
    "{width=3}",
    "{width=0}",
    "{width=abc}",
    "{width=12zz}",
    r"{width=0.5\linewidth}",
    # precedence: span is read before pos, pos before width, width
    # before captionpos
    "{span=full pos=middle width=3 captionpos=middle}",
    "{pos=middle width=3 captionpos=middle}",
    "{width=3 captionpos=middle}",
)


def _fence_info(attrs: str) -> str:
    return "```mermaid" + (f" {attrs}" if attrs else "")


def _weave_attrs(attrs: str, toml_src: str = "") -> str:
    md = f"{_fence_info(attrs)}\n{ATTR_BODY}\n```\n"
    try:
        (element,) = pipeline.weave_fragment(md, toml_src)
    except ValueError as exc:
        return f"ValueError: {exc}"
    return (f"kind={element.kind} span={element.span} pos={element.pos} "
            f"width={element.width} captionpos={element.captionpos}")


def render_pipeline_attrs() -> str:
    parts = [_block(
        f"weave_fragment attrs (toml: empty; [spans] diagram = \"wide\")",
        "\n".join(f"--- {_fence_info(a)}\n{_weave_attrs(a)}" for a in ATTR_CASES),
    )]
    parts.append(_block(
        "weave_fragment attrs with [spans] diagram = \"column\"",
        "\n".join(f"--- {_fence_info(a)}\n{_weave_attrs(a, COLUMN_DEFAULT_TOML)}"
                  for a in ("", "{width=0.54}", "{span=wide}", "{span=wide pos=here}")),
    ))
    return "\n".join(parts)


# ────────────────────────────────────────────────────────────────
# pipeline.py: span / pos resolution
# ────────────────────────────────────────────────────────────────

def _spans_variants() -> list[tuple[str, dict]]:
    return [
        ("empty", {}),
        ("toml: empty", pipeline.config_spans("")),
        ("toml: showcase", pipeline.config_spans(SHOWCASE_TOML.read_text(encoding="utf-8"))),
        ("mixed", {"span_diagram": "figure*", "span_plot": "figure",
                   "span_table": "figure*", "span_default": "figure"}),
        ("only default", {"span_default": "figure*"}),
    ]


def render_pipeline_span_pos() -> str:
    parts = []
    empty = pipeline.config_spans("")
    parts.append(_block(
        "config_spans(\"\") — sorted (Rust HashMap order is per-process)",
        "\n".join(f"{k}={empty[k]}" for k in sorted(empty)),
    ))
    showcase = pipeline.config_spans(SHOWCASE_TOML.read_text(encoding="utf-8"))
    parts.append(_block(
        "config_spans(examples/ikat-paper/ikat.toml) — sorted",
        "\n".join(f"{k}={showcase[k]}" for k in sorted(showcase)),
    ))
    spans_lines = []
    for name, spans in _spans_variants():
        for kind in ("diagram", "plot", "table", "picture", "unknown"):
            for local in (None, "column", "wide", "bogus"):
                spans_lines.append(
                    f"spans={name} kind={kind} local={local!r} "
                    f"-> {pipeline.resolve_span(kind, local, spans)}")
    parts.append(_block("resolve_span grid", "\n".join(spans_lines)))
    pos_lines = []
    floats_variants = [
        ("None", None),
        ("empty", {}),
        ("top", {"float_pos_default": "top"}),
        ("bottom", {"float_pos_default": "bottom"}),
        ("page", {"float_pos_default": "page"}),
        ("bogus", {"float_pos_default": "middle"}),
    ]
    for name, floats in floats_variants:
        for kind in ("diagram", "plot", "table"):
            for local in (None, "top", "bottom", "both", "page", "here",
                          "force", "barrier", "bogus"):
                pos_lines.append(
                    f"floats={name} kind={kind} local={local!r} "
                    f"-> {pipeline.resolve_pos(kind, local, floats)}")
    parts.append(_block("resolve_pos grid", "\n".join(pos_lines)))
    return "\n".join(parts)


# ────────────────────────────────────────────────────────────────
# pipeline.py: float wrapper
# ────────────────────────────────────────────────────────────────

TIKZ_BODY = "\\begin{tikzpicture}\n\\draw (0,0)--(1,1);\n\\end{tikzpicture}"
TIKZ_OPTS = "\\begin{tikzpicture}[>=Stealth]\n\\draw (0,0)--(1,1);\n\\end{tikzpicture}"
TIKZ_PADDED = "\n" + TIKZ_BODY
GRAPHIC = "figs/plot.pdf"

#: `figure_env` bodies by fixture name, so a case line stays readable.
FIGURE_BODIES = {"TIKZ": TIKZ_BODY, "TIKZ_OPTS": TIKZ_OPTS,
                 "TIKZ_PADDED": TIKZ_PADDED, "GRAPHIC": GRAPHIC}

FIGURE_ENV_CASES = (
    ("tikz column top", "TIKZ", dict(caption="Cap.", label="fig-a",
                                     span="column", pos="top")),
    ("tikz wide top", "TIKZ", dict(caption="Cap.", label="fig-a",
                                   span="wide", pos="top")),
    ("tikz wide page", "TIKZ", dict(caption="Cap.", label="fig-a",
                                    span="wide", pos="page")),
    ("tikz column here", "TIKZ", dict(caption="Cap.", label="fig-a",
                                      span="column", pos="here")),
    ("tikz column force", "TIKZ", dict(caption="Cap.", label="fig-a",
                                       span="column", pos="force")),
    ("tikz column barrier (FloatBarrier prefix)", "TIKZ",
     dict(caption="Cap.", label="fig-a", span="column", pos="barrier")),
    ("tikz column bottom", "TIKZ", dict(caption="Cap.", label="fig-a",
                                        span="column", pos="bottom")),
    ("tikz column both", "TIKZ", dict(caption="Cap.", label="fig-a",
                                      span="column", pos="both")),
    ("tikz unknown pos falls back to [t]", "TIKZ",
     dict(caption="Cap.", label="fig-a", span="column", pos="bogus")),
    ("tikz column width=0.54 (scale injected)", "TIKZ",
     dict(caption="Cap.", label="fig-a", span="column", pos="top", width="0.54")),
    ("tikz column width=0.5 on a body that already has options", "TIKZ_OPTS",
     dict(caption="Cap.", label="fig-a", span="column", pos="top", width="0.5")),
    ("tikz column width=12pt (TeX length: no scale, no width option)", "TIKZ",
     dict(caption="Cap.", label="fig-a", span="column", pos="top", width="12pt")),
    ("tikz captionpos=top", "TIKZ", dict(caption="Cap.", label="fig-a",
                                         span="column", pos="top", captionpos="top")),
    ("tikz captionpos=bottom width=0.8", "TIKZ",
     dict(caption="Cap.", label="fig-a", span="column", pos="top",
          width="0.8", captionpos="bottom")),
    ("tikz with leading blank line (lstrip decides the branch)", "TIKZ_PADDED",
     dict(caption="Cap.", label="fig-a", span="column", pos="top")),
    ("graphic column fill", "GRAPHIC", dict(caption="Cap.", label="fig-b",
                                            span="column")),
    ("graphic column width=0.5", "GRAPHIC", dict(caption="Cap.", label="fig-b",
                                                 span="column", width="0.5")),
    ("graphic wide width=12pt", "GRAPHIC", dict(caption="Cap.", label="fig-b",
                                                span="wide", width="12pt")),
    ("caption with braces and a percent", "TIKZ",
     dict(caption="A {nested} 50% cap.", label="fig-a", span="column")),
    ("wide + here is illegal", "TIKZ", dict(caption="Cap.", label="fig-a",
                                            span="wide", pos="here")),
    ("wide + force is illegal", "TIKZ", dict(caption="Cap.", label="fig-a",
                                             span="wide", pos="force")),
)


def render_pipeline_figure_env() -> str:
    lines = []
    for label, body_name, kwargs in FIGURE_ENV_CASES:
        args = ", ".join(f"{k}={v!r}" for k, v in kwargs.items())
        lines.append(
            f"--- [{label}] figure_env(body_tex={body_name}, {args})\n"
            + _render_call(lambda b=body_name, kw=kwargs:
                           pipeline.figure_env(FIGURE_BODIES[b], **kw)))
    return _block("figure_env matrix", "\n".join(lines))


# ────────────────────────────────────────────────────────────────
# pipeline.py: fence extraction
# ────────────────────────────────────────────────────────────────

SYNTH_FENCES_MD = (
    "# T\n\n"
    "```mermaid {span=column}\ngraph TD\na-->b\n```\n\n"
    "```chart\n{\"kind\": \"bar\"}\n```\n\n"
    "```python\nprint(1)\n```\n\n"
    "```mermaid\ngraph LR\nx-->y\n```\n"
)
FENCE_MARK = "--- fence #"


def _render_fences(md: str) -> str:
    fences = pipeline.extract_fences(md)
    out = [f"fence count: {len(fences)}"]
    for i, (lang, attr, body) in enumerate(fences):
        assert FENCE_MARK not in body, "body would collide with the section marker"
        out.append(f"{FENCE_MARK}{i} lang={lang} attr={attr!r} "
                   f"body_lines={len(body.splitlines())}")
        out.append(body if body.endswith("\n") else body + "\n")
    return "\n".join(out).rstrip("\n") + "\n"


def render_pipeline_extract_fences() -> str:
    parts = [
        _block("extract_fences(synthetic)", _render_fences(SYNTH_FENCES_MD)),
        _block("extract_fences(examples/ikat-paper/ikat-paper.md)",
               _render_fences(SHOWCASE_MD.read_text(encoding="utf-8"))),
    ]
    return "\n".join(parts)


# ────────────────────────────────────────────────────────────────
# standalone.py
# ────────────────────────────────────────────────────────────────

CHART_FENCE = ('{"kind": "bar", "title": "t", "ylabel": "y", '
               '"group_labels": ["a", "b"], "series_names": ["s"], '
               '"values": [[1, 2]], "mins": [[1, 2]], "maxs": [[1, 2]]}')


def _showcase_fence(index: int) -> str:
    fences = pipeline.extract_fences(SHOWCASE_MD.read_text(encoding="utf-8"))
    return fences[index][2]


def render_standalone() -> str:
    mermaid_tikz = standalone.fence_to_tikz("mermaid", _showcase_fence(0))
    chart_tikz = standalone.fence_to_tikz("chart", CHART_FENCE)
    plot_tikz = ikat.lineplot_to_tikz("t", "x", "y", [1, 2], ["s"],
                                      [[1, 2]], [[0.1, 0.1]])
    parts = [
        _block("fence_to_tikz(mermaid, examples/ikat-paper fence #0)",
               mermaid_tikz),
        _block("wrap_standalone(fence_to_tikz(mermaid, …))",
               standalone.wrap_standalone(mermaid_tikz)),
        _block("fence_to_tikz(chart, preset JSON)", chart_tikz),
        _block("wrap_standalone(fence_to_tikz(chart, …))",
               standalone.wrap_standalone(chart_tikz)),
        _block("wrap_standalone(lineplot_to_tikz(…)) — pgfplots branch",
               standalone.wrap_standalone(plot_tikz)),
        _block("fence_to_tikz errors", "\n".join([
            "fence_to_tikz('python', 'x') -> "
            + _render_call(lambda: standalone.fence_to_tikz("python", "x")),
            "fence_to_tikz('mermaid', 'bogus !!') -> "
            + _render_call(lambda: standalone.fence_to_tikz("mermaid", "bogus !!")),
            "fence_to_tikz('chart', '{oops') -> "
            + _render_call(lambda: standalone.fence_to_tikz("chart", "{oops")),
            "wrap_standalone('no picture here') -> "
            + _render_call(lambda: standalone.wrap_standalone("no picture here")),
        ])),
    ]
    return "\n".join(parts)


# ────────────────────────────────────────────────────────────────
# layout.py over the showcase
# ────────────────────────────────────────────────────────────────

def _paper_spec() -> document.BuildSpec:
    """The showcase's registry entries (same shape examples/ uses)."""
    return document.BuildSpec(
        diagrams=[
            document.DiagramEntry(key="fig-pipeline", caption="Pipeline.", mode="inline"),
            document.DiagramEntry(key="fig-sequence", caption="Sequence.", mode="inline"),
            document.DiagramEntry(key="fig-states", caption="States.", mode="inline"),
            document.DiagramEntry(key="fig-floats", caption="Floats.", mode="inline"),
        ],
        plots=[("fig-loc", "Loc."), ("fig-tests", "Tests.")],
        table_captions=["Per-element float attributes.",
                        "Test suites and what they guard.",
                        "Skeleton token contract.",
                        "Compile engines compared."],
        table_specs={"2": "XXl"},
    )


def _json(value) -> str:
    return json.dumps(value, indent=2, sort_keys=True)


SYNTH_LAYOUT_MD = (
    "# T\n\n## 1. A\n\n"
    "```mermaid\n" + "graph TD\n" + "".join(f"n{i}[x]-->n{i+1}[y]\n" for i in range(12)) + "```\n\n"
    "| A | B |\n|--|--|\n| 1 | 2 |\n"
)

CAPTIONPOS_MD = (
    "# T\n\n```mermaid {span=column pos=here captionpos=top}\n"
    "graph TD\na[x]-->b[y]\n```\n"
)
DIRECTIVE_MD = (
    "# T\n\n%% table {span=column pos=force captionpos=bottom}\n"
    "| A | B |\n|--|--|\n| 1 | 2 |\n"
)
NO_DIRECTIVE_MD = "# T\n\n| A | B |\n|--|--|\n| 1 | 2 |\n"
TWO_TABLES_MD = (
    "# T\n\n%% table {span=column pos=force}\n| A | B |\n|--|--|\n| 1 | 2 |\n\n"
    "| C | D |\n|--|--|\n| 3 | 4 |\n"
)

HAND_DIAGRAM_SUGGESTION = {"kind": "diagram", "index": 0, "action": "change",
                           "span": "wide", "pos": "page", "width": None}
HAND_TABLE_SUGGESTION = {"kind": "table", "index": 0, "action": "change",
                         "span": "wide", "pos": "top", "width": 0.8}
HAND_PLOT_SUGGESTION = {"kind": "plot", "index": 0, "action": "change",
                        "span": "wide", "pos": "page", "width": None}


def _apply_block(label: str, md: str, suggestions: list[dict],
                 show_input: bool = True) -> str:
    new_md, n = layout.apply(md, suggestions)
    text = []
    if show_input:
        text.append(f"--- input md\n{md if md.endswith(chr(10)) else md + chr(10)}"
                    f"--- suggestions\n{_json(suggestions)}")
    text.append(f"--- result n_changed={n}\n{new_md}")
    return _block(label, "\n".join(text))


def render_layout() -> str:
    md = SHOWCASE_MD.read_text(encoding="utf-8")
    toml_src = SHOWCASE_TOML.read_text(encoding="utf-8")
    suggestions = layout.suggest(md, toml_src, _paper_spec())
    new_md, n_changed = layout.apply(md, suggestions)
    empty_md, empty_n = layout.apply(md, [])
    synth = layout.suggest(SYNTH_LAYOUT_MD, "", {
        "diagrams": [{"key": "d0", "caption": "Tall.", "mode": "inline"}],
        "table_captions": ["Small."],
    })
    parts = [
        _block("suggest(showcase, showcase toml, paper spec)", _json(suggestions)),
        _block("report(showcase suggestions)", layout.report(suggestions)),
        _block(f"apply(showcase) n_changed={n_changed}", new_md),
        _block("suggest(synthetic: tall diagram + small table)", _json(synth)),
        _block("report(synthetic)", layout.report(synth)),
        _apply_block("apply(synthetic)", SYNTH_LAYOUT_MD, synth),
        _block("apply(empty suggestions)",
               f"n_changed={empty_n} identical_to_input={empty_md == md}"),
        _apply_block("apply(hand-built: fence rewritten, captionpos kept)",
                     CAPTIONPOS_MD, [HAND_DIAGRAM_SUGGESTION]),
        _apply_block("apply(hand-built: existing directive rewritten, captionpos kept)",
                     DIRECTIVE_MD, [HAND_TABLE_SUGGESTION]),
        _apply_block("apply(hand-built: missing directive inserted)",
                     NO_DIRECTIVE_MD, [HAND_TABLE_SUGGESTION]),
        _apply_block("apply(hand-built: two tables, only the first changes)",
                     TWO_TABLES_MD, [HAND_TABLE_SUGGESTION]),
        _apply_block("apply(hand-built: plot suggestions are report-only)",
                     CAPTIONPOS_MD, [HAND_PLOT_SUGGESTION]),
    ]
    return "\n".join(parts)


# ────────────────────────────────────────────────────────────────
# document.py: with_file attribution
# ────────────────────────────────────────────────────────────────

SEQUENCE_ERROR_MD = (
    "# T\n\n```mermaid {inline}\nsequenceDiagram\nparticipant A\n"
    "participant B\nloop x\n```\n"
)
CARET_MD = "# T\n\n```mermaid { span=wide bogus=1}\ngraph TD\na[x]\n```\n"
CITATION_MD = "# T\n\nSee [`nope`] here.\n"
PLAIN_MD = "# T\n\nBody.\n"
HEAD_TEX = (
    "\\documentclass[conference]{IEEEtran}\n"
    "\\usepackage[nobottomtitles]{titlesec}\n"
    "\\begin{document}\n"
)
BAD_PRESET = ('{"kind": "bar", "title": "t", "ylabel": "y", "legend": "middle", '
              '"group_labels": ["g"], "series_names": ["s"], '
              '"values": [[1]], "mins": [[1]], "maxs": [[1]]}')


def render_document_with_file() -> str:
    """Real errors from the Rust core, rendered by `with_file`.

    Everything happens inside a throwaway cwd with relative file
    names, so the renderings carry `doc.md:` / `head.tex:` and never a
    temp path.
    """
    tmp = Path(tempfile.mkdtemp(prefix="ikat-port-oracle-"))
    _write(tmp / "doc.md", SEQUENCE_ERROR_MD)
    _write(tmp / "ikat.toml", "")
    _write(tmp / "caret.md", CARET_MD)
    _write(tmp / "cite.md", CITATION_MD)
    _write(tmp / "plain.md", PLAIN_MD)
    _write(tmp / "head.toml", '[template]\npreamble_file = "head.tex"\n')
    _write(tmp / "head.tex", HEAD_TEX)

    def inline(key: str = "x") -> document.BuildSpec:
        return document.BuildSpec(
            diagrams=[document.DiagramEntry(key=key, caption="C.", mode="inline")])

    cited = inline()
    cited.bib_keys = {"a"}

    cases = [
        ("md attribution: fence error with a statement echo",
         lambda: document.build_from_paths(Path("doc.md"), Path("ikat.toml"), inline())),
        ("md attribution: caret under an indented attribute",
         lambda: document.build_from_paths(Path("caret.md"), Path("ikat.toml"), inline())),
        ("md attribution: dangling citation key",
         lambda: document.build_from_paths(Path("cite.md"), Path("ikat.toml"), cited)),
        ("head attribution: template error (titlesec) names the head file",
         lambda: document.build_from_paths(Path("plain.md"), Path("head.toml"),
                                           document.BuildSpec())),
        ("path=None keeps the Rust rendering verbatim (no line part)",
         lambda: document.with_file(None, None, ikat.preset_to_tikz, BAD_PRESET)),
        ("data error: no line part, so `path: message`",
         lambda: document.with_file(Path("doc.md"), None, ikat.preset_to_tikz,
                                    BAD_PRESET)),
        ("data error: head_path is ignored without a head message",
         lambda: document.with_file(Path("doc.md"), Path("head.tex"),
                                    ikat.preset_to_tikz, BAD_PRESET)),
    ]
    with _cwd(tmp):
        lines = [f"--- {label}\n{_render_call(fn)}" for label, fn in cases]
    return _block("with_file renderings (relative names, thrown-away cwd)",
                  "\n".join(lines))


# ────────────────────────────────────────────────────────────────
# document.py: BuildSpec JSON
# ────────────────────────────────────────────────────────────────

def _full_spec() -> document.BuildSpec:
    return document.BuildSpec(
        diagrams=[document.DiagramEntry("fig-a", "A caption.", "inline", "figs/tikz/"),
                  document.DiagramEntry("fig-b", "B caption.")],
        plots=[("fig-p", "P caption.")],
        plot_dir="figs/plots/",
        table_captions=["T one.", "T two."],
        table_specs={0: "l", 2: "XXl"},
        plot_insert_before="%% plots here",
        title_thanks="Thanks to the reviewers.",
        author="A. Author",
        authors=["A. Author", "B. Author"],
        affiliations=["Inst A", "Inst B"],
        author_affils=[[1], [2]],
        authors_max=2,
        bib_name="refs-demo",
        graphicspaths=("./", "figs/"),
        bib_keys={"zkey", "akey"},
        preamble_override="% override head",
        preamble_append=["% one", "% two"],
        skeleton="",
        bib_style="plain",
        plot_attrs={"fig-p": "span=wide"},
        figure_dir="figs",
        local_figures=[
            document.LocalFigure("x.pdf", "figs/x.pdf", 2, True, ""),
            document.LocalFigure("gone.png", note="not found"),
        ],
    )


def render_document_spec() -> str:
    spec = _full_spec()
    spec_json = spec.to_json()
    roundtrip = document.spec_from_dict(json.loads(spec_json)).to_json()
    unknown = dict(json.loads(spec_json), bogus_key=1, another=2)
    entry_dicts = {
        "diagrams": [{"key": "k", "caption": "C."}],
        "local_figures": [{"target": "t.png", "embed": False}],
        "table_specs": {"3": "ll"},
        "authors": ["Only Author"],
    }
    parts = [
        _block("BuildSpec(to_json) — every field non-default", spec_json),
        _block("spec_from_dict(to_json).to_json()", roundtrip),
        _block("spec_from_dict ignores unknown keys",
               document.spec_from_dict(unknown).to_json()),
        _block("spec_from_dict: entry dicts for diagrams/local_figures",
               document.spec_from_dict(entry_dicts).to_json()),
        _block("BuildSpec() defaults", document.BuildSpec().to_json()),
        _block("spec_from_dict({}) defaults", document.spec_from_dict({}).to_json()),
    ]
    return "\n".join(parts)


# ────────────────────────────────────────────────────────────────
# texenv.py
# ────────────────────────────────────────────────────────────────

TEXENV_SOURCES = (
    ("article + pgfplots + tikz",
     "\\documentclass{article}\n\\usepackage{pgfplots}\n\\usepackage{tikz}\n"),
    ("IEEEtran + float + [H] table",
     "\\documentclass[journal]{IEEEtran}\n\\usepackage{float}\n"
     "\\begin{tabular}{H}\n\\end{tabular}\n"),
    ("placeins + FloatBarrier",
     "\\documentclass{article}\n\\usepackage[section]{placeins}\n\\FloatBarrier\n"),
    ("options and comments are stripped",
     "\\documentclass[twocolumn,10pt]{article}\n%\\usepackage{subcaption}\n"
     "\\usepackage[margin=1in]{geometry}\n\\begin{document}\n"),
    ("no preamble at all", ""),
)


def render_texenv_needs() -> str:
    lines = []
    for label, source in TEXENV_SOURCES:
        shown = source if source else "(empty)\n"
        pairs = _pairs(texenv.needs(source)) or "(none)"
        lines.append(f"--- {label}\n--- source\n{shown}--- needs\n{pairs}")
    return _block("texenv.needs(tex) — (probe file, tlmgr package) pairs",
                  "\n".join(lines))


# ────────────────────────────────────────────────────────────────
# registry.py / cli.py surfaces
# ────────────────────────────────────────────────────────────────

def render_registry() -> str:
    from ikat.registry import llm_tool_definitions

    return json.dumps(llm_tool_definitions(), indent=2) + "\n"


def _subparsers(parser):
    group = parser._subparsers
    return group._group_actions[0].choices if group is not None else {}


def render_cli_help() -> str:
    with _columns(80):
        parser = build_parser()
        parts = [_block("ikat --help", parser.format_help())]
        for name, sub in _subparsers(parser).items():
            parts.append(_block(f"ikat {name} --help", sub.format_help()))
            for sub_name, sub_sub in _subparsers(sub).items():
                parts.append(_block(f"ikat {name} {sub_name} --help",
                                    sub_sub.format_help()))
    return "\n".join(parts)


# ────────────────────────────────────────────────────────────────
# entry points
# ────────────────────────────────────────────────────────────────

_RENDERERS = {
    "pipeline_attrs.txt": render_pipeline_attrs,
    "pipeline_span_pos.txt": render_pipeline_span_pos,
    "pipeline_figure_env.txt": render_pipeline_figure_env,
    "pipeline_extract_fences.txt": render_pipeline_extract_fences,
    "standalone.txt": render_standalone,
    "layout_showcase.txt": render_layout,
    "document_with_file.txt": render_document_with_file,
    "document_spec.txt": render_document_spec,
    "texenv_needs.txt": render_texenv_needs,
    "registry_llm_tool_definitions.txt": render_registry,
    "cli_help.txt": render_cli_help,
}


def render() -> dict[str, str]:
    """`{filename: text}` for every fixture, in `FIXTURE_ORDER`."""
    out = {}
    for name in FIXTURE_ORDER:
        text = _RENDERERS[name]()
        out[name] = text if text.endswith("\n") else text + "\n"
    return out


def main(argv: list[str]) -> int:
    check = "--check" in argv
    failures = 0
    for name, text in render().items():
        path = HERE / name
        if check:
            current = path.read_text(encoding="utf-8") if path.is_file() else None
            status = "ok" if current == text else "DIFFERS"
            failures += current != text
        else:
            _write(path, text)
            status = "written"
        print(f"{status:<8} {name:<40} {len(text.splitlines()):>4} lines")
    if check and failures:
        print(f"{failures} fixture(s) differ — regenerate with "
              f"tests/fixtures/port/generate.py", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
