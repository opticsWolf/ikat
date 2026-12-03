# Port oracle (stage R0)

The `*.txt` files here are the **current behaviour of the Python
layer**, recorded by calling it — nothing is hand-written or prettified.
They exist so every later stage of `docs/PORT-TO-RUST.md` can be
diffed against bytes instead of against a description, per the
byte-parity rule in that plan (§8).

Regenerate / verify:

```
.venv/Scripts/python tests/fixtures/port/generate.py           # write
.venv/Scripts/python tests/fixtures/port/generate.py --check   # compare
.venv/Scripts/python -m pytest -q tests/test_port_oracle.py    # CI half
```

`tests/test_port_oracle.py` regenerates everything in memory and fails
on any difference, so a stage that changes behaviour fails here before
it can delete the Python copy. Never edit a fixture by hand: change
`generate.py` (or the behaviour that it records) and regenerate.

| file | captures |
|---|---|
| `pipeline_attrs.txt` | fence attribute lines through `weave_fragment`: every valid `span`/`pos`/`width`/`captionpos` value, every error, and the order the attrs are read in |
| `pipeline_span_pos.txt` | `config_spans`, plus the `resolve_span` / `resolve_pos` grids (kind × local attr × toml default) |
| `pipeline_figure_env.txt` | `figure_env` strings for the span/pos/width/captionpos matrix, tikz bodies and external graphics, and the illegal `figure*` placements |
| `pipeline_extract_fences.txt` | `extract_fences` on a synthetic manuscript and on `examples/ikat-paper/ikat-paper.md` |
| `standalone.txt` | `fence_to_tikz` (mermaid + chart), `wrap_standalone` (TikZ-only and pgfplots bodies) and their errors |
| `layout_showcase.txt` | `suggest`/`report`/`apply` over the showcase, plus hand-built suggestions for the fence rewrite, directive rewrite/insert and the report-only plot path |
| `document_with_file.txt` | `with_file` error renderings: md- vs head-file attribution, caret echoes, and the `line == 0` (no line part) omission |
| `document_spec.txt` | `BuildSpec.to_json` for a full spec and for the defaults, `spec_from_dict` round-trip, unknown-key tolerance, entry-dict coercion |
| `texenv_needs.txt` | `texenv.needs(tex)` → `(probe file, tlmgr package)` pairs |
| `registry_llm_tool_definitions.txt` | `registry.llm_tool_definitions()` as JSON |
| `cli_help.txt` | `--help` for the top-level parser and every subcommand |

Determinism rules `generate.py` follows (and `test_port_oracle.py`
guards): inline strings and repo-relative names only, no absolute
paths, no temp-dir names, no timestamps; sorted keys where the value
came out of a Rust `HashMap`; `COLUMNS=80` pinned for argparse; LF on
disk.
