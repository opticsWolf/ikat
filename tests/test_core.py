"""End-to-end tests for the thin layer (run against maturin develop)."""

import math

import ikat
from ikat import (
    barchart_to_tikz,
    config_spans,
    figure_env,
    flowchart_to_tikz,
    resolve_span,
    weave_fragment,
)

READ_Q = """graph TD
%% caption: The three read operations answer different questions by construction.
%% label: fig:read-questions
q{"Which question?"}
q -->|"true at v"| av["as_of_valid(v)<br/>L's current state"]
av -->|compose| both["both instants"]
"""


def test_mermaid_end_to_end():
    tikz = flowchart_to_tikz(READ_Q)
    assert "\\begin{tikzpicture}" in tikz
    assert tikz.count("\\node") == 3
    assert "as\\_of\\_valid(v)" in tikz
    assert "[dia]" in tikz


def test_barchart_end_to_end():
    tikz = barchart_to_tikz(
        "t",
        "latency (ms)",
        True,
        ["R1", "Q3"],
        ["trunk", "branch"],
        [[7.4, 0.47], [28.0, 66.0]],
        [[6.9, 0.46], [25.0, 60.0]],
        [[8.1, 0.48], [31.0, 72.0]],
        (2.8, 3.2, 66.0, "zero-write fork"),
    )
    assert "ymode=log" in tikz
    assert "\\addlegendentry{branch}" in tikz
    assert "\\draw[dashed]" in tikz


def test_config_defaults_and_override():
    spans = config_spans("")
    assert spans["span_diagram"] == "figure*"
    assert spans["span_plot"] == "figure"
    assert resolve_span("diagram", None, spans) == "wide"
    assert resolve_span("plot", "wide", spans) == "wide"
    assert resolve_span("plot", None, spans) == "column"


def test_figure_env_widths():
    wide = figure_env("figs/a.pdf", "C", "fig:x", "wide")
    assert "\\begin{figure*}" in wide and "\\textwidth" in wide
    col = figure_env("figs/a.pdf", "C", "fig:a", "column")
    assert "\\begin{figure}" in col and "\\includegraphics[width=\\columnwidth]{figs/a.pdf}" in col
    tikz = figure_env(flowchart_to_tikz("graph TD\na[x]-->b[y]"), "C", "fig:t", "wide")
    assert "tikzpicture" in tikz and "includegraphics" not in tikz


def test_weave_fragment():
    md = "text\n\n```mermaid {span=column}\n" + READ_Q + "```\n"
    (el,) = weave_fragment(md)
    assert el.kind == "diagram"
    assert el.span == "column"  # local override beats wide default
    assert el.label == "fig:read-questions"
    assert el.body_tex.startswith("\\begin{tikzpicture}")
    (el2,) = weave_fragment("```mermaid\n" + READ_Q + "```\n")
    assert el2.span == "wide"  # configured kind default


# ── the shared diagram box model (0.13.8) ────────────────────────
#
# The paper's two defect figures, through the public surface: sibling
# boxes keep a real gap on one row (fig-read-questions), and a
# two-line node owns a two-line box, a dark node light text, and a
# group frame room for its own title (fig-stratum).

READ_QUESTIONS_FIG = """graph TD
    q{"Which question?"}
    q -->|"true at v"| av["as_of_valid(v)<br/>L's current state"]
    q -->|"believed at r"| ar["as_of_recorded(r)<br/>fold the log to r"]
    q -->|"believed by L"| rc["reconstruct_on(r, L)<br/>fold with ancestry"]
    av -->|compose| both["both instants<br/>believed at r about true at v"]
    ar -->|compose| both
"""

STRATUM_FIG = """graph TD
    subgraph ours["Macrame implementation: above the interface, project code"]
        api["API: as_of_valid, as_of_recorded, reconstruct_on"]
        logic["Temporal and lineage logic: single-writer Write Actor"]
        ddl["Schema generation, trigger DDL, query compilation"]
    end
    boundary{{"the libSQL connection: Doctrine I boundary"}}
    subgraph engine["Unmodified libSQL: never patched, never forked"]
        store["SQLite storage engine, WAL"]
    end
    api --> logic --> ddl --> boundary --> store
"""

# The box model's constants, mirrored (cm): 0.21 per char, 1.7 floor,
# 0.39 per label line, 0.15 padding, 0.45 one-line floor.
CHAR_CM, HALF_W_FLOOR = 0.21, 1.7
LINE_CM, PAD_CM, HALF_H_FLOOR = 0.39, 0.15, 0.45
MIN_GAP = 0.4


def _glyphs(seg):
    """`\\X` escapes count as one glyph (the emitter's own estimate)."""
    n, i = 0, 0
    while i < len(seg):
        i += 2 if seg[i] == "\\" else 1
        n += 1
    return n


def _node_box(tikz, node_id):
    """(x0, y0, x1, y1) of one emitted node, from its own label."""
    line = next(l for l in tikz.splitlines() if f"({node_id}) at (" in l)
    x, rest = line.split(" at (", 1)[1].split(",", 1)
    cy = float(rest.split(")")[0])
    text = line[line.rindex("] {") + 3 :].rstrip().rstrip(";").rstrip("}")
    segs = text.split("\\\\")
    half_w = max(max(_glyphs(s) for s in segs) * CHAR_CM / 2 + 0.3, HALF_W_FLOOR)
    half_h = max(len(segs) * LINE_CM / 2 + PAD_CM, HALF_H_FLOOR)
    cx = float(x)
    return (cx - half_w, cy - half_h, cx + half_w, cy + half_h)


def _overlap(a, b):
    return a[0] < b[2] and a[2] > b[0] and a[1] < b[3] and a[3] > b[1]


def test_read_questions_children_share_one_row_and_keep_the_gap():
    tikz = flowchart_to_tikz(READ_QUESTIONS_FIG)
    av, ar, rc = (_node_box(tikz, i) for i in ("av", "ar", "rc"))
    # One row: the three children share a centre line.
    assert av[1] + av[3] == ar[1] + ar[3] == rc[1] + rc[3], (av, ar, rc)
    # Source order, and the promised air — not "just not overlapping".
    assert av[2] < ar[0] and ar[2] < rc[0], (av, ar, rc)
    assert ar[0] - av[2] >= MIN_GAP - 0.06, (av, ar)
    assert rc[0] - ar[2] >= MIN_GAP - 0.06, (ar, rc)
    for a, b in ((av, ar), (ar, rc), (av, rc)):
        assert not _overlap(a, b), (a, b)


def test_two_line_node_box_covers_both_lines():
    tikz = flowchart_to_tikz(READ_QUESTIONS_FIG)
    ar = _node_box(tikz, "ar")  # two lines
    q = _node_box(tikz, "q")  # one line
    assert ar[3] - ar[1] >= 2 * LINE_CM, ar
    assert abs((q[3] - q[1]) - 2 * HALF_H_FLOOR) < 1e-9, q


def test_dark_bar_takes_light_text_for_every_line():
    tikz = flowchart_to_tikz(STRATUM_FIG)
    bar = next(l for l in tikz.splitlines() if "(boundary) at (" in l)
    assert "[hex]" in bar, bar
    head = next(l for l in tikz.splitlines() if "hex/.style" in l)
    assert "fill=black" in head and "text=white" in head, head
    assert "text=gray" not in tikz
    # A `{{...}}` node is the dark bar; `{...}` is still the diamond.
    assert "[dia]" in flowchart_to_tikz('graph TD\nx{decide}-->y[out]')


def test_stratum_frames_wrap_members_and_clear_the_bar():
    tikz = flowchart_to_tikz(STRATUM_FIG)
    frames = []
    for line in tikz.splitlines():
        if " rectangle " in line:
            a, b = (tok for tok in line.split("(")[1:3])
            (x0, y0), (x1, y1) = (
                tuple(float(v) for v in tok.split(")")[0].split(",")) for tok in (a, b)
            )
            frames.append((min(x0, x1), min(y0, y1), max(x0, x1), max(y0, y1)))
    assert len(frames) == 2, frames
    engine = min(frames, key=lambda r: r[1])
    boundary = _node_box(tikz, "boundary")
    store = _node_box(tikz, "store")
    # The bar clears the engine frame; the frame contains its member.
    assert boundary[1] - engine[3] >= MIN_GAP - 1e-9, (boundary, engine)
    assert engine[0] < store[0] and store[2] < engine[2], (store, engine)
    assert engine[1] < store[1] and store[3] < engine[3], (store, engine)


TITLE_H = 0.3


def _title_box(tikz, needle):
    """(x0, y0, x1, y1) of a frame title, from its corner anchor."""
    line = next(l for l in tikz.splitlines() if needle in l and "anchor=" in l)
    x, y = (float(v) for v in line.split(" at (")[1].split(")")[0].split(","))
    text = line[line.rindex("{") + 1 : line.rindex("}")]
    w = max(_glyphs(seg) for seg in text.split("\\\\")) * CHAR_CM
    anchor = line.split("anchor=")[1].split(",")[0]
    x0, x1 = (x, x + w) if "west" in anchor else (x - w, x)
    y0, y1 = (y - TITLE_H, y) if "north" in anchor else (y, y + TITLE_H)
    return (x0, y0, x1, y1)


def _segments(tikz):
    """Straight edge segments: node ids resolved to their centres."""
    centres = {}
    for line in tikz.splitlines():
        tok = line.strip()
        if tok.startswith("\\node (") and " at (" in tok:
            node_id = tok.split("(", 1)[1].split(")", 1)[0]
            x, y = (float(v) for v in tok.split(" at (")[1].split(")")[0].split(","))
            centres[node_id] = (x, y)
    out = []
    for line in tikz.splitlines():
        tok = line.strip()
        if not tok.startswith("\\draw[") or " rectangle " in tok:
            continue
        path = tok.split("] ", 1)[1]
        pts = []
        for raw in path.split("node[")[0].split("(")[1:]:
            name = raw.split(")")[0]
            if name in centres:
                pts.append(centres[name])
            elif "," in name:
                pts.append(tuple(float(v) for v in name.split(",")))
        out.extend(zip(pts, pts[1:]))
    return out


def _seg_hits_rect(r, a, b):
    def orient(p, q, s):
        return (q[0] - p[0]) * (s[1] - p[1]) - (q[1] - p[1]) * (s[0] - p[0])

    def on_seg(p, q, s):
        return (min(p[0], q[0]) <= s[0] <= max(p[0], q[0])
                and min(p[1], q[1]) <= s[1] <= max(p[1], q[1]))

    corners = [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])]
    for p in (a, b):
        if r[0] <= p[0] <= r[2] and r[1] <= p[1] <= r[3]:
            return True
    for u, v in zip(corners, corners[1:] + corners[:1]):
        o1, o2 = orient(a, b, u), orient(a, b, v)
        o3, o4 = orient(u, v, a), orient(u, v, b)
        if (o1 > 0) != (o2 > 0) and (o3 > 0) != (o4 > 0):
            return True
        if o1 == 0 and on_seg(a, b, u):
            return True
    return False


def test_frame_title_takes_a_corner_no_edge_enters():
    # The stratum defect: the arrow into the engine frame ran straight
    # through that frame's title. A title is an obstacle, so it moves to
    # the frame side no edge enters from, and no segment strikes it.
    tikz = flowchart_to_tikz(STRATUM_FIG)
    title = _title_box(tikz, "Unmodified libSQL")
    segs = _segments(tikz)
    assert segs, "the figure draws edges"
    for a, b in segs:
        assert not _seg_hits_rect(title, a, b), (title, a, b)
    line = next(l for l in tikz.splitlines() if "Unmodified libSQL" in l)
    assert "anchor=north west" not in line, line
    # The edge enters the frame from above, so the title took the
    # bottom band: below the store box it names the frame for.
    store = _node_box(tikz, "store")
    assert title[3] <= store[1], (title, store)


def _centre(tikz, node_id):
    """Placed centre of one emitted node."""
    line = next(l for l in tikz.splitlines() if f"({node_id}) at (" in l)
    x, rest = line.split(" at (", 1)[1].split(",", 1)
    return (float(x), float(rest.split(")")[0]))


def test_rank_pitch_is_compact_and_grows_only_for_labels():
    # No edge labels: the pitch is the node height plus the gap.
    tight = 2 * HALF_H_FLOOR + MIN_GAP
    tikz = flowchart_to_tikz("graph TD\na[alpha]-->b[beta]-->c[gamma]")
    (_, ay), (_, by), (_, cy) = (_centre(tikz, i) for i in ("a", "b", "c"))
    assert abs(ay - by - tight) < 1e-9 and abs(by - cy - tight) < 1e-9, (ay, by, cy)
    # A labelled edge needs its label's room, and only that pair pays.
    labelled = 2 * (HALF_H_FLOOR + 0.32 + 0.21 + MIN_GAP)
    want = math.ceil(labelled / 0.1 - 1e-9) * 0.1  # rows snap outward
    tikz = flowchart_to_tikz("graph TD\na[alpha]-->|go| b[beta]\nb-->c[gamma]")
    (_, ay), (_, by), (_, cy) = (_centre(tikz, i) for i in ("a", "b", "c"))
    assert abs(ay - by - want) < 1e-9, (ay, by, want)
    assert abs(by - cy - tight) < 1e-9, (by, cy)


def test_empty_bib_name_omits_bibliography():
    from ikat import BuildSpec, build_document

    r = build_document("# T\n\n## 1. I\n\nHi.\n", "", BuildSpec(bib_name=""))
    assert "bibliography" not in r.tex
    r = build_document("# T\n\n## 1. I\n\nHi.\n", "", BuildSpec())
    assert r"\bibliography{refs-paper}" in r.tex


def test_tex_for_tectonic_drops_inputenc():
    from ikat.compile import tex_for_tectonic

    tex = ('\\documentclass{article}' + '\n' + '\\usepackage[utf8]{inputenc}' + '\n' + '\\usepackage{tikz}' + '\n')
    out = tex_for_tectonic(tex)
    assert "inputenc" not in out
    assert r"\usepackage{tikz}" in out


def test_tectonic_engine_errors_helpfully_without_backend(monkeypatch, tmp_path):
    from fake_tex import only_path
    from ikat.compile import CompileError, compile_pdf

    monkeypatch.delenv("TECTONIC_EXE", raising=False)
    # Stage R3: the cascade resolves the binary itself, so the seam is an
    # empty PATH, not a patched `shutil.which`.
    only_path(monkeypatch, tmp_path / "empty")
    (tmp_path / "t.tex").write_text("\\documentclass{article}\n", encoding="utf-8")
    try:
        compile_pdf(tmp_path, "t.tex", engine="tectonic")
    except CompileError as e:
        assert "tectonic" in str(e).lower()
    else:  # pragma: no cover - embedded binding present (feature build)
        pass


def test_legend_keyword_positions():
    from ikat import lineplot_to_tikz

    base = dict(title="t", xlabel="x", ylabel="y", xs=[1.0, 2.0],
                names=["s"], yss=[[2.0, 3.0]], errs=[[0.1, 0.1]])
    # Default is auto: rising stub leaves top-left free.
    assert "anchor=north west" in lineplot_to_tikz(**base)
    assert "anchor=north,legend columns=-1" in lineplot_to_tikz(**base, legend="below")
    assert "anchor=north east" in lineplot_to_tikz(**base, legend="top-right")
    assert "outer north east" in lineplot_to_tikz(**base, legend="outside-right")
    try:
        lineplot_to_tikz(**base, legend="center")
    except ValueError as e:
        assert "below|" in str(e)
    else:  # pragma: no cover
        raise AssertionError("bad legend keyword accepted")
