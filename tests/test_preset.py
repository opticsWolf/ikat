"""Preset loader: benchmark JSON in, tikzpicture out (Phase A.1).

TeX fragments are compared as raw strings (`r"..."`): one backslash in
the source is one backslash in the emitted TeX.
"""

import json

import pytest

from ikat import barchart_to_tikz, lineplot_to_tikz
from ikat.preset import load_preset

REGEN = "examples/regen"
LOC = "examples/ikat-paper/fig-loc.json"
TESTS = "examples/ikat-paper/fig-tests.json"


def test_file_and_string_agree():
    from pathlib import Path

    raw = Path(LOC).read_text(encoding="utf-8")
    assert load_preset(LOC) == load_preset(raw)


def test_long_json_string_is_source_not_path():
    """POSIX CI regression: a >255-char JSON probes as a path longer
    than NAME_MAX and `is_file()` raises ENAMETOOLONG there (Windows
    just answers False). load_preset must treat it as source."""
    from ikat.preset import load_preset

    raw = (
        '{"kind": "bar", "title": "' + "t" * 300 + '", "ylabel": "y", '
        '"group_labels": ["a", "b"], "series_names": ["s"], '
        '"values": [[1, 2]], "mins": [[1, 2]], "maxs": [[1, 2]]}'
    )
    assert "tikzpicture" in load_preset(raw)


def test_error_names_origin():
    # raw string: origin is <preset>, kind set is named
    with pytest.raises(ValueError, match=r"preset <preset>.*bar\|line"):
        load_preset('{"kind": "pie", "title": "t", "ylabel": "y"}')
    # unknown kind through a real file path names the file
    import tempfile, pathlib

    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump({"kind": "pie", "title": "t", "ylabel": "y"}, f)
        name = f.name
    try:
        with pytest.raises(ValueError, match="pie") as exc:
            load_preset(name)
        assert name in str(exc.value)
    finally:
        pathlib.Path(name).unlink()


def test_loc_parity_with_hand_assembled():
    data = json.loads(open(LOC, encoding="utf-8").read())
    hand = barchart_to_tikz(
        data["title"], data["ylabel"], data["log_y"],
        data["group_labels"], data["series_names"],
        data["values"], data["mins"], data["maxs"], None,
    )
    assert load_preset(LOC) == hand


def test_regen_fixtures_parse_and_match_snaps():
    import pathlib

    for name in ("fig-fork-flat", "fig-t6-asymmetry", "fig-trunk-branch", "fig-chain-depth"):
        tikz = load_preset(f"examples/regen/{name}.json")
        assert r"\begin{tikzpicture}" in tikz
        snap = pathlib.Path(f"examples/regen/snap/{name}.tex")
        assert snap.exists(), f"missing snapshot for {name}"
        assert snap.read_text(encoding="utf-8") == tikz, f"snapshot drift: {name}"


def test_plot_fills_the_width_it_is_given():
    r"""The axis fills the space (`width=\linewidth`) unless a fraction
    is pinned — no fixed 240pt leaving empty room beside the plot."""
    data = json.loads(open(LOC, encoding="utf-8").read())
    args = (
        data["title"], data["ylabel"], data["log_y"],
        data["group_labels"], data["series_names"],
        data["values"], data["mins"], data["maxs"], None,
    )
    fill = barchart_to_tikz(*args)
    assert r"width=\linewidth," in fill
    narrow = barchart_to_tikz(*args, width=0.75)
    assert r"width=0.75\linewidth," in narrow
    with pytest.raises(ValueError) as exc:
        barchart_to_tikz(*args, width=1.5)
    assert "fraction of" in str(exc.value) and r"\linewidth" in str(exc.value), exc.value
    line = json.loads(open(TESTS, encoding="utf-8").read())
    lk = lineplot_to_tikz(
        line["title"], line["xlabel"], line["ylabel"],
        [float(x) for x in line["xs"]], line["series_names"],
        line["yss"], line["errs"], "below", 0.6,
    )
    assert r"width=0.6\linewidth," in lk


def test_note_rides_inside_the_picture_at_caption_size():
    r"""A note appended after `\end{tikzpicture}` is cropped by the
    standalone build and lands a paragraph below the axis: it is a node
    inside the picture now, footnotesize, near-black, 3pt gap."""
    tikz = load_preset(f"{REGEN}/fig-trunk-branch.json")
    inside = tikz.split(r"\end{tikzpicture}")[0]
    note = [ln for ln in inside.splitlines() if "PRELIMINARY" in ln]
    assert note, tikz
    node = note[0]
    assert r"font=\footnotesize" in node and "text=black!85" in node, node
    assert "yshift=-3pt" in node and r"text width=\linewidth" in node, node
    assert "black!50" not in node and "scriptsize" not in node, node


def test_refline_label_is_placed_clear_of_the_bars():
    """The paper's defect: "zero-write fork" ran over the Q3 bars and
    into the clip edge. It is a node above the bar band now."""
    tikz = load_preset(f"{REGEN}/fig-trunk-branch.json")
    assert r"\draw[dashed] (axis cs:3.8,59.627) -- (axis cs:4.2,59.627);" in tikz
    label = [ln for ln in tikz.splitlines() if "zero-write fork" in ln]
    assert len(label) == 1, label
    node = label[0]
    assert r"\node[anchor=south east" in node, node
    # ... and it sits above the tallest Q3 whisker (74.437 ms).
    assert "axis cs:4.2," in node, node
    height = float(node.split("axis cs:4.2,")[1].split(")")[0])
    assert height > 74.437, node


def test_growth_parity_with_hand_assembled():
    data = json.loads(open(TESTS, encoding="utf-8").read())
    hand = lineplot_to_tikz(
        data["title"], data["xlabel"], data["ylabel"],
        [float(x) for x in data["xs"]],
        data["series_names"],
        [[float(v) for v in row] for row in data["yss"]],
        [[float(v) for v in row] for row in data["errs"]],
    )
    assert load_preset(TESTS) == hand
