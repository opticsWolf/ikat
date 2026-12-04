"""The review benchmark: docs/PLAN-LAYOUT.md issues, pinned end to end.

`tests/fixtures/layout/review/` is a stand-in review manuscript (enzyme
assays in plant tissue) with the element mix that exposed the layout
issues: a wide 3-route mermaid diagram with long labels, a 4-column
table whose cells carry inline math, two authors with affiliations, a
citation, and `article` in 1-column (`one.toml`) and 2-column
(`two.toml`) geometry.

Every test names the PLAN-LAYOUT issue it pins. A test starts as
`xfail(strict=True)`; the stage that fixes the issue removes the marker
(strict: an unexpected pass fails the run, so a fix cannot land silently
without its pin). Tests needing pdflatex skip without it.
"""

from __future__ import annotations

import re
import shutil
from pathlib import Path

import pytest

import ikat
from ikat.cli import main

FIX = Path(__file__).parent / "fixtures" / "layout" / "review"
AUTHORS = [
    "--author", "A. One", "--author", "B. Two",
    "--affiliation", "Uni X", "--affiliation", "Lab Y",
    "--author-affil", "1:1", "--author-affil", "2:2",
]
needs_tex = pytest.mark.skipif(shutil.which("pdflatex") is None, reason="pdflatex not on PATH")


def _copy_fixture(tmp: Path) -> Path:
    src = tmp / "src"
    shutil.copytree(FIX, src)
    return src


def build(tmp: Path, mode: str, *, pdf: bool, authors: bool = False, md: str = "review.md"):
    """Run `ikat build` on the fixture; return (exit, outdir, stderr)."""
    src = _copy_fixture(tmp) if not (tmp / "src").exists() else tmp / "src"
    out = tmp / f"out-{mode}"
    argv = [
        "build", str(src / md), "--toml", str(src / f"{mode}.toml"),
        "--spec", str(src / "spec.json"), "--bib", str(src / "refs.bib"),
        "--outdir", str(out),
    ]
    if authors:
        argv += AUTHORS
    if not pdf:
        argv.append("--no-pdf")
    code = main(argv)
    return code, out


def layout_report(tmp: Path, mode: str, capsys) -> str:
    src = _copy_fixture(tmp) if not (tmp / "src").exists() else tmp / "src"
    capsys.readouterr()
    main(["layout", str(src / "review.md"), "--toml", str(src / f"{mode}.toml"),
          "--spec", str(src / "spec.json")])
    return capsys.readouterr().out


def overfull_pts(log: Path) -> list[float]:
    text = log.read_text(encoding="latin-1")
    return [float(m) for m in re.findall(r"Overfull \\hbox \(([\d.]+)pt too wide\)", text)]


def pdf_pages(log: Path) -> int:
    m = re.search(r"Output written on .*?\((\d+) pages?", log.read_text(encoding="latin-1"), re.S)
    assert m, "no PDF written"
    return int(m.group(1))


# --- L1: correctness -------------------------------------------------------

@pytest.mark.xfail(strict=True, reason="N2: --bib does not reach \\bibliography")
def test_n2_bib_option_names_the_bibliography(tmp_path):
    code, out = build(tmp_path, "one", pdf=False)
    assert code == 0
    tex = (out / "review.tex").read_text(encoding="utf-8")
    assert "\\bibliography{refs}" in tex
    assert (out / "refs.bib").is_file()


@needs_tex
@pytest.mark.xfail(strict=True, reason="N2: --bib does not reach \\bibliography")
def test_n2_citations_resolve_in_the_pdf(tmp_path):
    code, out = build(tmp_path, "two", pdf=True)
    assert code == 0
    log = (out / "review.log").read_text(encoding="latin-1")
    assert "undefined" not in log.lower() or "Citation" not in log
    assert (out / "review.bbl").is_file()


@needs_tex
@pytest.mark.xfail(strict=True, reason="I-08: \\par inside non-long \\author")
@pytest.mark.parametrize("mode", ["one", "two"])
def test_i08_author_block_compiles_under_article(tmp_path, mode):
    code, out = build(tmp_path, mode, pdf=True, authors=True)
    assert code == 0
    assert (out / "review.pdf").is_file()


@pytest.mark.xfail(strict=True, reason="N3: leading BOM rejected")
def test_n3_leading_bom_is_ignored(tmp_path):
    src = _copy_fixture(tmp_path)
    body = (src / "review.md").read_text(encoding="utf-8")
    (src / "bom.md").write_text("\ufeff" + body, encoding="utf-8")
    code, _ = build(tmp_path, "one", pdf=False, md="bom.md")
    assert code == 0
    tikz = ikat.flowchart_to_tikz("\ufeffgraph TD\na[x] --> b[y]")
    assert "tikzpicture" in tikz


@pytest.mark.xfail(strict=True, reason="N4: captionless table prints 'Table 1: Table 1'")
def test_n4_captionless_table_caption_not_doubled(tmp_path):
    code, out = build(tmp_path, "one", pdf=False)
    assert code == 0
    tex = (out / "review.tex").read_text(encoding="utf-8")
    assert "\\caption{Table 1}" not in tex


# --- L1b: diagrams ---------------------------------------------------------

LONG = {
    "B": "Spectrophotometric NADH coupling",
    "C": "Radiolabel incorporation over time",
    "D": "Fluorescent substrate cleavage",
    "E": "Mass spectrometry of reaction product",
    "F": "Coupling enzyme limits the rate",
    "G": "Isotope dilution skews the slope",
    "H": "Leaf pigments quench the signal",
    "I": "Ion suppression hides low turnover",
}


def _fan(kids: str, grand: bool) -> str:
    lines = ["graph TD", 'A["Enzyme activity assay routes"]']
    lines += [f'A --> {k}["{LONG[k]}"]' for k in kids]
    if grand:
        lines += [f'{k} --> {g}["{LONG[g]}"]' for k, g in zip(kids, "FGHI")]
    return "\n".join(lines)


@pytest.mark.parametrize("grand", [False, True])
def test_n1_four_long_siblings_route(grand):
    assert "tikzpicture" in ikat.flowchart_to_tikz(_fan("BCDE", grand))


def test_i01_long_labels_wrap_onto_lines():
    # The weaver passes the width it places the diagram in (the review's
    # `[spans] diagram = "wide"` text width); the picture wraps to it
    # instead of overflowing.
    tikz = ikat.flowchart_to_tikz(_fan("BCD", True), width=17.8)
    # every 30+ character label is set on more than one line
    for label in ("Spectrophotometric NADH coupling", "Radiolabel incorporation over time"):
        assert label not in tikz, f"{label!r} left on one line"
    # and the break is TikZ's line break inside the node, at a word edge
    assert "Spectrophotometric\\\\NADH" in tikz, tikz
    # Without a width the picture keeps its natural size, byte for byte.
    assert ikat.flowchart_to_tikz(_fan("BCD", True)) == ikat.flowchart_to_tikz(
        _fan("BCD", True), width=None
    )
    # A width the picture already fits changes nothing either.
    assert ikat.flowchart_to_tikz(_fan("BCD", True), width=100.0) == ikat.flowchart_to_tikz(
        _fan("BCD", True)
    )


# --- L2: geometry and diagram placement ------------------------------------

@pytest.mark.xfail(strict=True, reason="I-02: 1-column layout measures an 8.9cm column")
def test_i02_one_column_measures_the_text_width(tmp_path, capsys):
    report = layout_report(tmp_path, "one", capsys)
    assert "8.9cm column" not in report
    code, out = build(tmp_path, "one", pdf=False)
    assert code == 0
    tex = (out / "review.tex").read_text(encoding="utf-8")
    assert "figure*" not in tex and "table*" not in tex, "1-column documents have no wide floats"


@needs_tex
@pytest.mark.xfail(strict=True, reason="I-01b: scaled TikZ overflows (text not scaled)")
@pytest.mark.parametrize("mode", ["one", "two"])
def test_i01_diagram_fits_its_span(tmp_path, mode):
    code, out = build(tmp_path, mode, pdf=True)
    assert code == 0
    tex = (out / "review.tex").read_text(encoding="utf-8")
    fig = tex[tex.index("\\begin{tikzpicture}"): tex.index("\\end{tikzpicture}")]
    if "scale=" in fig.split("]", 1)[0]:
        assert "transform shape" in fig.split("]", 1)[0]
    # figure overflow measured by TeX: nothing more than 1pt anywhere
    assert max(overfull_pts(out / "review.log"), default=0.0) <= 1.0


# --- L3: tables ------------------------------------------------------------

@pytest.mark.xfail(strict=True, reason="I-04: math cells measured as one unbreakable token")
@pytest.mark.parametrize("mode", ["one", "two"])
def test_i04_math_table_stays_upright(tmp_path, mode):
    code, out = build(tmp_path, mode, pdf=False)
    assert code == 0
    tex = (out / "review.tex").read_text(encoding="utf-8")
    assert "\\begin{landscape}" not in tex


@pytest.mark.xfail(strict=True, reason="I-05: notes claim landscape is off while emitting it")
def test_i05_notes_match_the_output(tmp_path, capsys):
    capsys.readouterr()
    code, out = build(tmp_path, "one", pdf=False)
    err = capsys.readouterr().err
    tex = (out / "review.tex").read_text(encoding="utf-8")
    if "\\begin{landscape}" in tex:
        assert "landscape pages are off" not in err
    report = layout_report(tmp_path, "one", capsys)
    assert "compact_tables = true to take a landscape page" not in report


@pytest.mark.xfail(strict=True, reason="I-07: equal X columns, justified cells")
def test_i07_table_columns_are_weighted_and_ragged(tmp_path):
    code, out = build(tmp_path, "one", pdf=False)
    assert code == 0
    tex = (out / "review.tex").read_text(encoding="utf-8")
    spec = re.search(r"\\begin\{tabularx\}\{[^}]*\}\{(.*)\}\s*$", tex, re.M)
    assert spec, "no tabularx"
    assert "raggedright" in spec.group(1)
    cols = spec.group(1)
    assert "hsize" in cols or cols.count("X") < 4, f"all columns equal X: {cols}"


# --- integration -----------------------------------------------------------

@needs_tex
@pytest.mark.xfail(strict=True, reason="I-06: landscape/float pages strand text")
@pytest.mark.parametrize("mode", ["one", "two"])
def test_i06_review_sets_on_two_pages(tmp_path, mode):
    code, out = build(tmp_path, mode, pdf=True, authors=True)
    assert code == 0
    assert pdf_pages(out / "review.log") <= 2
    assert max(overfull_pts(out / "review.log"), default=0.0) <= 1.0
