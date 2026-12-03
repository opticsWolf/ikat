"""BuildSpec as a Rust #[pyclass] still takes what the dataclass took.

`tests/test_paper.py` builds its spec from plain JSON (dicts for
diagrams, a list from `ikat.bib_keys()`), but it skips when the paper
tree is absent, so the compatibility is pinned here too.
"""

import ikat
from ikat import BuildSpec, DiagramEntry


def test_diagram_dicts_are_accepted():
    spec = BuildSpec(diagrams=[{"key": "fig-a", "caption": "A."}])
    assert spec.diagrams == [DiagramEntry(key="fig-a", caption="A.")]


def test_bib_keys_take_any_collection_and_read_back_as_set():
    keys = ikat.bib_keys("@a{k1,}\n@a{k2,}")
    spec = BuildSpec(bib_keys=keys)
    assert spec.bib_keys == {"k1", "k2"}
    spec.bib_keys = ["x"]
    assert spec.bib_keys == {"x"}
    spec.bib_keys = ("y", "z")
    assert spec.bib_keys == {"y", "z"}


def test_bib_keys_refuse_a_bare_string():
    try:
        BuildSpec(bib_keys="abc")
    except TypeError as e:
        assert "not a string" in str(e)
    else:
        raise AssertionError("a bare string must not become {'a', 'b', 'c'}")
