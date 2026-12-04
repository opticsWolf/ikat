"""Tests for the texliveonfly-style ensure-packages helper.

Pure scan/map tests run against the Rust core with no TeX needed;
subprocess behavior is faked with a small executable first on PATH
(stage R3: the probe and the install are Rust, so patching
`shutil.which`/`subprocess.run` no longer reaches them). One live test
probes the real environment, skipped when no TeX is installed.
"""

import shutil

import pytest

import ikat
from ikat import (
    check_tex_env,
    document_class,
    ensure_tex_packages,
    package_needs,
    tex_package_needs,
    used_packages,
)
from ikat import texenv

PREAMBLE = """% \\usepackage{commented-out}
\\documentclass[10pt,conference]{IEEEtran}
\\usepackage[utf8]{inputenc}
\\usepackage{lmodern,textcomp}
\\usepackage{amsmath,amssymb}
\\usepackage{tabularx}
\\usepackage{graphicx}
\\usepackage{tikz}
\\usetikzlibrary{shapes.geometric,arrows.meta}
\\usepackage{pgfplots}
\\pgfplotsset{compat=1.18}
\\usepackage[hidelinks]{hyperref}
"""


def test_scan_lists_packages_not_class():
    pkgs = used_packages(PREAMBLE)
    assert pkgs == ["inputenc", "lmodern", "textcomp", "amsmath", "amssymb",
                    "tabularx", "graphicx", "tikz", "pgfplots", "hyperref"]
    assert document_class(PREAMBLE) == "IEEEtran"


def test_needs_maps_to_probe_files_and_tlmgr():
    req = tex_package_needs(PREAMBLE)
    by_file = dict(req)
    assert by_file["tikz.sty"] == "pgf"
    assert by_file["pgfplots.sty"] == "pgfplots"
    assert by_file["tabularx.sty"] == "tools"
    assert by_file["IEEEtran.cls"] == "IEEEtran"


def test_package_needs_falls_back_to_name_convention():
    assert package_needs(["obscure"], None) == [("obscure.sty", "obscure")]


def test_check_reports_missing(tmp_path, monkeypatch):
    from fake_tex import install_fake, on_path

    bindir = tmp_path / "bin"
    # What the real kpsewhich does: one path per file it finds.
    install_fake(bindir, "kpsewhich", 'print("/tex/latex/pgf/tikz.sty")')
    on_path(monkeypatch, bindir)
    rep = check_tex_env("\\usepackage{tikz,pgfplots}\n")
    assert rep["missing"] == ["pgfplots.sty"]
    assert not rep["ok"]


def test_check_unprobed_without_kpsewhich(tmp_path, monkeypatch):
    from fake_tex import only_path

    only_path(monkeypatch, tmp_path / "empty")
    rep = check_tex_env("\\usepackage{tikz}\n")
    assert rep["unprobed"] == ["tikz.sty"]
    assert not rep["ok"]


def test_ensure_installs_then_reprobes(tmp_path, monkeypatch):
    from fake_tex import install_fake, on_path

    bindir = tmp_path / "bin"
    record = tmp_path / "ran.txt"
    found = tmp_path / "found.txt"
    # kpsewhich echoes whatever has been "installed" so far.
    install_fake(
        bindir, "kpsewhich",
        'import os\n'
        f'p = {str(found)!r}\n'
        'if os.path.exists(p):\n'
        '    print(open(p, encoding="utf-8").read(), end="")\n')
    # tlmgr installs the package: from now on kpsewhich finds it.
    install_fake(
        bindir, "tlmgr",
        f'open({str(found)!r}, "w", encoding="utf-8")'
        '.write("/tex/latex/pgfplots/pgfplots.sty\\n")\n')
    on_path(monkeypatch, bindir)
    monkeypatch.setenv("FAKE_RECORD", str(record))
    rep = ensure_tex_packages("\\usepackage{pgfplots}\n")
    assert rep["ok"]
    assert rep["installed_now"] == ["pgfplots.sty"]
    assert "install pgfplots" in record.read_text(encoding="utf-8").splitlines()


def test_ensure_no_tlmgr_gives_hint(tmp_path, monkeypatch):
    from fake_tex import install_fake, only_path

    bindir = tmp_path / "bin"
    install_fake(bindir, "kpsewhich", "pass\n")
    only_path(monkeypatch, bindir)
    rep = ensure_tex_packages("\\usepackage{pgfplots}\n")
    assert not rep["ok"]
    assert "tlmgr not on PATH" in rep["hint"]


@pytest.mark.skipif(shutil.which("kpsewhich") is None, reason="no TeX installed")
def test_live_probe_sees_base_files():
    assert texenv.probe(["article.cls", "graphicx.sty"]) == {
        "article.cls": True, "graphicx.sty": True}


def test_compile_pdf_engine_passthrough(monkeypatch, tmp_path):
    # G.2: `engine=` is honored — tectonic/texres route to their
    # paths, anything else names the options. The path is a fake
    # binary on PATH that leaves the PDF the caller checks for.
    from fake_tex import install_fake, on_path
    from ikat.compile import CompileError, compile_pdf

    bindir = tmp_path / "bin"
    record = tmp_path / "ran.txt"
    install_fake(bindir, "tectonic",
                 'open("doc-tectonic.pdf", "wb").write(b"%PDF-1.4\\n")\n')
    install_fake(bindir, "texres",
                 'open("doc.pdf", "wb").write(b"%PDF-1.4\\n")\n')
    on_path(monkeypatch, bindir)
    monkeypatch.setenv("FAKE_RECORD", str(record))
    monkeypatch.delenv("TECTONIC_EXE", raising=False)
    monkeypatch.delenv("TEXRES_EXE", raising=False)
    (tmp_path / "doc.tex").write_text(
        "\\documentclass{article}\\n\\usepackage[utf8]{inputenc}\\n", encoding="utf-8")

    assert compile_pdf(tmp_path, "doc.tex", engine="tectonic") == tmp_path / "doc-tectonic.pdf"
    assert compile_pdf(tmp_path, "doc.tex", engine="texres") == tmp_path / "doc.pdf"
    ran = record.read_text(encoding="utf-8").split()
    assert ran[0].endswith("--keep-logs") and ran[1] == "doc-tectonic.tex", ran
    assert "doc.tex" in ran, ran
    with pytest.raises(CompileError, match="pdflatex\\|tectonic\\|texres"):
        compile_pdf(tmp_path, "doc.tex", engine="luatex")


# ── the bibliography style is bibtex's own input ────────────────────

BIB_TEX = (
    r"\documentclass{article}" "\n"
    r"\bibliographystyle{IEEEtran}" "\n"
    r"\bibliography{refs}" "\n"
    r"\begin{document}see \cite{k}\end{document}" "\n"
)


def test_bst_style_is_a_package_need(tmp_path, monkeypatch):
    """A `.bst` the install lacks is reported like a missing `.sty`."""
    from fake_tex import install_fake, on_path

    bindir = tmp_path / "bin"
    install_fake(bindir, "kpsewhich", 'print("/tex/latex/base/article.cls")')
    on_path(monkeypatch, bindir)
    rep = check_tex_env(BIB_TEX)
    assert rep["missing"] == ["IEEEtran.bst"], rep
    assert not rep["ok"]
    # `\bibliographystyle` without `\bibliography{}` never runs bibtex.
    assert check_tex_env(r"\bibliographystyle{IEEEtran}" "\n")["missing"] == []
    assert "IEEEtran.bst" in dict(tex_package_needs(BIB_TEX)), tex_package_needs(BIB_TEX)


def test_ensure_installs_the_bst_package(tmp_path, monkeypatch):
    """`--ensure-packages` installs the style's tlmgr package."""
    from fake_tex import install_fake, on_path

    bindir = tmp_path / "bin"
    record = tmp_path / "ran.txt"
    found = tmp_path / "found.txt"
    install_fake(
        bindir, "kpsewhich",
        'import os\n'
        'p = ' + repr(str(found)) + '\n'
        'print("/tex/latex/base/article.cls")\n'
        'if os.path.exists(p):\n'
        '    print(open(p, encoding="utf-8").read(), end="")\n')
    install_fake(
        bindir, "tlmgr",
        'open(' + repr(str(found)) + ', "w", encoding="utf-8")'
        '.write("/tex/latex/ieeetran/IEEEtran.bst\\n")\n')
    on_path(monkeypatch, bindir)
    monkeypatch.setenv("FAKE_RECORD", str(record))
    rep = ensure_tex_packages(BIB_TEX)
    assert rep["ok"], rep
    assert rep["installed_now"] == ["IEEEtran.bst"]
    assert "install ieeetran" in record.read_text(encoding="utf-8").splitlines()


def test_a_missing_bst_fails_the_build_with_both_fixes(tmp_path, monkeypatch, capsys):
    """No silent `[?]`: exit 1, naming the file, the package, both fixes."""
    from fake_tex import install_fake, on_path

    from ikat.cli import main

    bindir = tmp_path / "bin"
    # Everything probed is missing; pdflatex exists but must not run.
    install_fake(bindir, "kpsewhich", "pass\n")
    install_fake(bindir, "pdflatex", "raise SystemExit(9)\n")
    on_path(monkeypatch, bindir)
    (tmp_path / "d.md").write_text("# T\n\nBody [`k1`].\n", encoding="utf-8")
    (tmp_path / "refs.bib").write_text("@article{k1, title = {A}}\n", encoding="utf-8")
    out = tmp_path / "out"
    code = main(["build", str(tmp_path / "d.md"), "--bib",
                 str(tmp_path / "refs.bib"), "--outdir", str(out)])
    err = capsys.readouterr().err
    assert code == 1, err
    assert "IEEEtran.bst" in err, err
    assert "ieeetran" in err, err
    assert "--ensure-packages" in err, err
    assert "--bib-style" in err, err
    assert not (out / "d.pdf").exists()


def test_a_staged_bst_next_to_the_tex_is_enough(tmp_path, monkeypatch):
    """bibtex reads the working directory first: a staged `.bst` passes."""
    from fake_tex import install_fake, on_path

    from ikat.compile import CompileError, compile_pdf

    bindir = tmp_path / "bin"
    install_fake(bindir, "kpsewhich", "pass\n")
    # A pass that leaves the PDF and the `.aux` bibtex reads; bibtex
    # itself is faked too, so the case needs no TeX install at all.
    install_fake(
        bindir, "pdflatex",
        'open("d.pdf", "wb").write(b"%PDF-1.4\\n")\n'
        'open("d.aux", "w", encoding="utf-8").write("\\\\bibdata{d}\\n")\n')
    install_fake(bindir, "bibtex",
                 'open("d.bbl", "w", encoding="utf-8").write("% bbl\\n")\n')
    on_path(monkeypatch, bindir)
    (tmp_path / "d.tex").write_text(BIB_TEX, encoding="utf-8")
    (tmp_path / "d.bib").write_text("@article{k, title = {A}}\n", encoding="utf-8")
    with pytest.raises(CompileError, match="IEEEtran.bst"):
        compile_pdf(tmp_path, "d.tex")
    (tmp_path / "IEEEtran.bst").write_text("% local copy\n", encoding="utf-8")
    assert compile_pdf(tmp_path, "d.tex") == tmp_path / "d.pdf"
