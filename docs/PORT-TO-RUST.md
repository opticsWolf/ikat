# Porting ikat to one Rust crate with a thin Python wrapper

Basis: `dev` @ `5d0d187`, version 0.13.7, `cargo test` 272 passed /
1 ignored, `pytest tests/` 155 passed. Findings measured from the
tree at that commit; every `file:line` below is from that tree.
Report and plan only — no code was changed to produce this.

---

## 0. Verdict

**Done.** Stages R0–R6 (§7) have shipped; this document is the record
of how. Final sizes at R6: `src/*.rs` **26,001 lines**,
`python/ikat/` **1,002 lines** (from 2,611 at the basis commit; R0–R5
had already cut it to 1,136, R6 removed the last 134). Every name in
the inventory below either moved into `src/` or stayed as a
re-export, and the parts that stayed are a binding rather than a
layer — the re-export list, the console-script/argparse view, the
FastMCP transport glue and the exception classes
(`docs/ARCHITECTURE.md` §4 lists what and why). Nothing in the
plan's non-goals (§11) was touched: output bytes, error text, the
CLI's flag vocabulary, `md_spike.rs`, the tectonic gating and the
paper tree are unchanged, and
`tests/fixtures/port/generate.py --check` is still 11/11 `ok` with no
fixture re-recorded.

Python was **2,611 lines** of the **19,157-line** implementation
(`src/*.rs` 16,546 + `python/ikat/` 2,611) — **13.6 %**. Sorted by
what it is:

| bucket | lines | share of Python | outcome |
|---|---|---|---|
| logic that belongs in Rust | ~1,505 | 57 % | ported |
| scaffolding Rust replaces | ~285 | 11 % | deleted |
| must stay Python | ~380 | 15 % | kept, ~half of it the MCP SDK adapter |
| docstrings, imports, decorators | ~440 | 17 % | mostly move or vanish |

After a complete port the Python package is **~250 lines (~1 % of
the codebase)**: a re-export surface, the console-script shim and
~70 lines of FastMCP transport glue. The data classes move to Rust
as `#[pyclass]`, and a native `ikat` binary runs without Python
(decisions in §9: **full Rust**).

Two things make this worth doing beyond tidiness:

1. **The repo already maintains two implementations of the same
   rules** (span/pos/attrs/figure-env, texenv needs, plot width,
   legend keywords, error rendering) and pins them to each other
   with shared vectors. The port deletes the Python copy instead of
   pinning it.
2. The layer contract in `docs/ARCHITECTURE.md:34-42` ("Rust owns
   everything computable", "Python owns documents and tools") is a
   boundary *policy*, and it is already being violated in both
   directions (§5). The port makes the boundary mechanical rather
   than aspirational.

The parts of this that are genuinely new work, not mechanically
portable, are listed in §8 (risks) and §9 (decisions).

---

## 1. Method

- Line counts: `wc -l` per file; function bodies counted per
  definition, so a module's movable share is measured on bodies,
  not on file length.
- Classification per definition: PURE (no I/O, no subprocess, no
  Python-only API), FILEIO, SUBPROC, PYONLY, THIN (already a
  delegation), SCAFFOLD (dataclass/argparse plumbing Rust replaces).
- Duplication claims were checked by reading both sides, not
  inferred from docstrings.
- Consumer blast radius measured on `examples/` + `site/` (22
  scripts, 3,238 lines, importing 17 of the public names).

---

## 2. Inventory

`M` = logic that ports, `S` = scaffolding Rust replaces, `P` =
stays Python, `O` = docstrings/imports. Rounded to 5 lines.

| module | LOC | M | S | P | what is actually left after the port |
|---|---|---|---|---|---|
| `cli.py` | 655 | 355 | 165 | 0 | nothing — `main` becomes `_core.cli_main(argv)` |
| `registry.py` | 444 | 330 | 30 | 20 | `version()`; the 15 callables MCP needs |
| `mcp_server.py` | 187 | 0 | 0 | 185 | the whole module (FastMCP) |
| `skills/__init__.py` | 179 | 90 | 0 | 15 | `SkillNotFound`; nothing else |
| `document.py` | 382 | 220 | 75 | 40 | four data classes |
| `pipeline.py` | 159 | 105 | 15 | 10 | `Element` only |
| `layout.py` | 165 | 125 | 0 | 10 | `suggest` (3-line delegation) |
| `compile.py` | 161 | 130 | 0 | 0 | `CompileError` alias (2 lines) |
| `texenv.py` | 95 | 85 | 0 | 10 | `MANUAL_HINT` text |
| `standalone.py` | 58 | 45 | 0 | 0 | nothing |
| `preset.py` | 35 | 20 | 0 | 0 | nothing |
| `__init__.py` | 91 | 0 | 0 | 90 | the import list |
| **total** | **2,611** | **1,505** | **285** | **380** | |

Notes per module, shortest first:

- **`preset.py` (35)** — `load_preset` (`:16`) probes the file, then
  calls `_core.preset_to_tikz`. Path probe + errno guard move to
  `preset.rs`; nothing Python-specific.
- **`standalone.py` (58)** — `fence_to_tikz` (`:17`) and
  `wrap_standalone` (`:36`) are pure string work around two `_core`
  calls; `wrap_standalone` hardcodes the package list that
  `doc.rs:950 tex_requirements` already computes. `compile_standalone`
  (`:50`) is mkdir + write + `compile_pdf`.
- **`texenv.py` (95)** — `needs` (`:27`) re-derives the
  `(X.sty, X)` mapping that `texenv.rs:145-147` already owns;
  `probe`/`ensure` (`:40`, `:65`) are one `kpsewhich` and one
  `tlmgr install`, i.e. `std::process::Command` plus a PATH walk.
- **`compile.py` (161)** — engine dispatch and four `subprocess.run`
  calls with 600/120/900 s timeouts, then the PDF-exists check
  copy-pasted three times (`:83`, `:111`, `:159`).
  `tex_for_tectonic` (`:41`) strips a line that `doc.rs:1693` emits
  — a Python post-pass over Rust output.
- **`pipeline.py` (159)** — pure text. `extract_fences` (`:99`),
  `_attr`/`_width_attr`/`_span_attr` (`:107`), `resolve_span`
  (`:52`), `resolve_pos` (`:60`), `figure_env` (`:67`) all mirror
  Rust functions that already exist (see §3).
- **`layout.py` (165)** — `report` (`:49`) and `apply` (`:67`) are
  pure Markdown rewriting: parse suggestions, splice `{span=…}`
  into fence info lines and `%% table …` directives. No I/O beyond
  the file the CLI hands it.
- **`document.py` (382)** — `with_file` (`:32`) parses the Rust
  error Display string back into `file:line:` prefixes;
  `_pdf_page_count` (`:170`) inflates PDF streams with `zlib`;
  `_resolve_local_figures` (`:198`) stats and validates images;
  `build_from_paths` (`:277`) does all path resolution;
  `TEMPLATE_PRESETS` (`:347`) is 25 lines of per-head data.
- **`skills/__init__.py` (179)** — a minimal YAML frontmatter
  reader (`skill_description`, `:44`), `Path.home()` destinations
  (`:117`), and a recursive copy with a marker check (`:144`).
- **`registry.py` (444)** — 153 lines of `TOOL_REGISTRY` literals
  (`:251`), 79 lines of schema/annotation rendering (`:43`, `:81`),
  and 15 callables that each marshal arguments into a `_core` call.
  All data; `llm_tool_definitions` (`:427`) is a pure function of it.
- **`cli.py` (655)** — 15 subcommands, of which 13 bodies are
  marshalling; `build_parser` (`:408`) alone is 133 lines of
  argparse, `_run_help` (`:545`) pokes argparse internals to print
  registry JSON, `_configure_utf8_stdio` (`:568`) is a Windows
  console workaround.
- **`mcp_server.py` (187)** — `_mcp_tool_for` (`:105`) builds
  `inspect.Signature` objects and `Annotated`/`Literal` types for
  the MCP SDK; `build_server` (`:144`) wires resources. This is SDK
  binding, not compute: it stays.

---

## 3. Duplication ledger

Every row is one rule implemented twice today, with the Python copy
to be deleted. This is the load-bearing argument for the port: it
removes a class of drift bugs, not just lines.

| rule | Rust (owner) | Python (mirror) |
|---|---|---|
| fence attribute parsing (`span`, `pos`, `width`, `captionpos`, unknown-key errors) | `doc.rs:179 parse_width`, `:197 parse_attrs` | `pipeline.py:107 _attr`, `:116 _width_attr`, `:130 _span_attr` |
| span resolution (toml default ← fence ← call site) | `config.rs:275 Span::for_kind`, `doc.rs:281` | `pipeline.py:52 resolve_span` |
| pos resolution + LaTeX spec table | `config.rs:124` | `pipeline.py:41 _POS_SPEC`, `:60 resolve_pos` |
| float wrapper (`figure` vs `figure*`, width, wide+`here` rejection) | `doc.rs:268 figure_block` | `pipeline.py:67 figure_env` |
| fence extraction | `md.rs:232 blocks`, `:65 LocalFigure` | `pipeline.py:99 extract_fences` |
| plot width validation (0.2..=1.0 / fill) | `plot.rs:78 MIN_W`, `:93 from_frac` | `cli.py:33 _plot_width`, `registry.py:174 plot_width` |
| legend keywords | `plot.rs:283 LegendPos::parse` | `registry.py:248 LEGEND_KEYWORDS` |
| package → tlmgr mapping | `texenv.rs:145-147` | `texenv.py:31-37` |
| `BuildSpec` shape (22 fields) | `doc.rs:36-101` (serde) | `document.py:84` (dataclass), `:115 to_json`, `:135 spec_from_dict` |
| error rendering (`path:line: msg` + echo + caret) | `error.rs` Display | `document.py:24 _LINE_RE`, `:29 _HEAD_MSGS`, `:32 with_file` |
| needed-package set for standalone | `doc.rs:950 tex_requirements` | `standalone.py:36 wrap_standalone` |
| "exactly one mermaid fence" | — | `cli.py:354` **and** `registry.py:146` |

`docs/ARCHITECTURE.md:481-483` already admits rows 1-4 ("A Rust
mirror of the span/pos logic exists for the document path; the two
are pinned to each other by shared test vectors") and
`ARCHITECTURE.md:37` states the rule that row 10 and
`compile.py:41` break ("Python never post-processes Rust output,
only embeds it").

---

## 4. The boundary today

17 `#[pyfunction]`s in `src/lib.rs` (16 always, 1 Linux-gated
`compile_tectonic_pdf` at `:265`/`:292`). The shape is
string-in/string-out with one JSON struct (`build_document`,
`suggest_layout`): `src/lib.rs:180-184` deserialises the same
`BuildSpec` that `document.py:115 to_json` serialises.

What crosses is fine. What is wrong is the *volume of decisions*
still made on the Python side that Rust already knows how to make
(span, pos, width, attrs, needs, engine choice, error rendering).

---

## 5. What actually blocks "one crate, thin wrapper"

1. **`[lib] crate-type = ["cdylib"]` only** (`Cargo.toml:13`), and
   `pyo3` is a non-optional dependency (`:16`) with
   `extension-module` on by default. There is no way to build a
   pure-Rust binary, a `cargo test` without pyo3, or a downstream
   Rust user today.
2. **Package data lives in Python**: 9 heads + 1 skeleton in
   `python/ikat/templates/`, 4 skill packs in
   `python/ikat/skills/`, both found through `importlib.resources`
   (`document.py:308`, `skills/__init__.py:35`). Rust cannot read
   its own shipped templates.
3. **"Rust never touches the filesystem"** (`ARCHITECTURE.md:43`)
   is an explicit invariant. Every remaining Python line is
   downstream of it: paths, `stat`, `zlib` page counts, `kpsewhich`,
   `tlmgr`, `pdflatex`. The port *is* a decision to revoke it.
4. **Exception classes are Python-defined**: `CompileError`
   (`compile.py:16`, a `RuntimeError`) and `SkillNotFound`
   (`skills/__init__.py:26`, a `KeyError`) are caught by callers
   and by tests. `src/error.rs` maps everything to `ValueError`.
5. **Public API is 43 names** (`__init__.py:47`) consumed by 22
   example scripts (3,238 lines) and 155 tests. Whatever moves must
   keep the names and the return shapes.
6. **Console entry point is Python**: `ikat = "ikat.cli:main"`
   (`pyproject.toml:20-21`) and `main` also reconfigures stdio to
   UTF-8 (`cli.py:568`) for cp1252 Windows consoles. A `cdylib`
   writing straight to its own stdout would bypass that.
7. **Tests pin Python internals**: `shutil.which` is monkeypatched
   (`test_core.py:317`, `test_surface.py:61`, `test_texenv.py:67`),
   `texenv.subprocess.run` is faked (`test_texenv.py:68`), and
   `compile_pdf` is patched as a module attribute
   (`test_standalone.py:71`). Those seams move with the code.

---

## 6. Target shape

One crate, one lib, feature-gated artefacts:

```
Cargo.toml
  [lib] name = "_core", crate-type = ["cdylib", "rlib"]   # rlib for cargo test / future bin
  [features]
    default = []
    python  = ["dep:pyo3"]        # maturin builds with this
    cli     = ["dep:clap"]        # the native [[bin]] (and _core.cli_main)
    mcp     = ["dep:rmcp"]        # optional Rust MCP server, after R5
    tectonic = ["dep:tectonic"]   # unchanged, linux-gated
  [[bin]] name = "ikat", path = "src/main.rs", required-features = ["cli"]   # stage R4
```

Module map — every new module has one owner and no Python twin:

| new/changed | takes over |
|---|---|
| `src/pipeline.rs` | `pipeline.py` (fences, attrs, span/pos, float wrapper) — reuses `md.rs`, `config.rs`, `doc.rs` |
| `src/templates.rs` | `TEMPLATE_PRESETS`, head/skeleton lookup, `include_str!` embedding |
| `src/skills.rs` | skill frontmatter parse, destinations, install copy |
| `src/registry.rs` | the 15 tool specs as serde data, `schemars` JSON Schemas, argument validation, `llm_tool_definitions` |
| `src/model.rs` | `BuildSpec`/`BuildResult`/`DiagramEntry`/`LocalFigure` as `#[pyclass]` + serde |
| `src/main.rs` | the `[[bin]] ikat`, a one-line call into `cli::run` |
| `src/compile.rs` | `compile.py` engine ladder, `texenv.py` probe/ensure |
| `src/cli.rs` | `cli.py` argument tree (clap) behind `_core.cli_main` |
| `src/errors.rs` extension | `ErrorKind` (`Data`/`Compile`/`Skill`), `with_file` rendering |
| `src/doc.rs` gains | local-figure verification, PDF page count (`flate2`) |
| `src/standalone.rs` | `standalone.py` |

Boundary contract after the port: **names stay, bodies delegate.**
`python/ikat/pipeline.py` keeps `extract_fences`, `weave_fragment`,
`Element`, `figure_env` — as one-line calls into `_core` that return
the same dataclasses. 22 consumer scripts and 155 tests keep working
while the logic lives in one place. That is also the cheapest way to
stay inside the repo's own rule "every bump is its own commit, CI
green" (`docs/PLAN-dev.md:11-17`).

What stays Python, with the reason:

- `mcp_server.py` → ~70 lines of FastMCP transport glue. The
  schemas and argument validation come from `_core.registry_json()`
  (§9 decision 1); a Rust `rmcp` server can replace it later.
- `__init__.py` — the re-export list, shrinking from 43 to ~30 names.
  `BuildSpec` and friends are re-exported from `_core` (`#[pyclass]`,
  §9 decision 3); there is no Python copy of the data model.
- `cli.py` → 5 lines: `sys.exit(_core.cli_main(sys.argv[1:]))` for
  the `pip install` console script. The native `ikat` binary calls
  the same `cli::run` without Python (§9 decision 2).

---

## 7. Stages

Each stage is one phase by the repo's version rule (+0.1.0 per
completed phase → 0.14.0 … 0.20.0), one branch, one merge into
`dev_rustify` per stage, and ends with the standard gate: `cargo test`,
`pytest tests/`, `maturin develop` warning-free, demo + showcase
build, `examples/auto-proof/full/REPORT.md` deltas reviewed.

**R0 — freeze the oracle (0.14.0, ~150 lines of test code, no
behaviour change).**
Capture Python's current output as fixtures before deleting
anything: a matrix of fence attr lines (valid + every error), the
span/pos/width resolution grid, `figure_env` strings, standalone
wrappers, `apply_layout` rewrites over the showcase, and
`with_file` error renderings. Store as `tests/fixtures/port/*.txt`
checked into the repo. Every later stage diffs against it. Gate:
fixtures generated by the shipped Python code, byte-identical on
regeneration.

R0 also makes pyo3 optional (`python` feature, `default = []`,
`crate-type = ["cdylib", "rlib"]`), proves that `cargo test` and
`maturin develop` both still work, and fixes the version drift
(§10). Every later stage builds on that.

All work happens on the integration branch **`dev_rustify`**
(branched from `dev` @ `5d0d187`). Each stage is its own worker
branch off `dev_rustify` and merges back into it, not into `main`;
`dev_rustify` goes to `dev` once R6 is green.

Stage dependencies: R0 → {R1, R2} (parallel) → R3 → {R4, R5}
(parallel) → R6.

Status of every stage (merged into `dev_rustify`):

| stage | planned version | status |
|---|---|---|
| R0 freeze the oracle | 0.14.0 | done — 11 fixtures in `tests/fixtures/port/`, `--check` green |
| R1 pure text layer | 0.15.0 | done — `pipeline`, `layout`, `standalone`, `with_file` in Rust |
| R2 data models and assets | 0.16.0 | done — `#[pyclass]` model, `include_str!` templates/skills |
| R3 host I/O | 0.17.0 | done — documents, compiler, texenv in Rust |
| R4 native CLI binary | 0.18.0 | done — `src/cli.rs`, `[[bin]] ikat`, `_core.cli_main` |
| R5 MCP schema pipeline | 0.19.0 | done — registry, schemas, `_core.call_tool`, `src/mcp.rs` |
| R6 errors and leftovers | 0.20.0 | done — `ErrorKind`, Python 1,136 → 1,002 lines, `ikat mcp` |

The tree is at **0.19.0**; the 0.20.0 bump is the release step, not
part of the R6 change (`docs/CHANGELOG.md`, "Unreleased").

**R1 — pure text layer (0.15.0, ~300 lines ported, ~30 deleted).**
`pipeline.py` + `layout.py` + `standalone.py` string work into
`src/pipeline.rs`, `src/layout` (extend `autolayout.rs`),
`src/standalone.rs`, plus `document.with_file` (`:32`) into
`src/errors.rs` (the risk in §8 argues for moving it first).
Deletes duplication rows 1-5, 10 and 11 of §3.
Risk: `Element` attribute names (`captionpos`, `width`) are public;
keep them.

**R2 — data models and assets (0.16.0, ~400 ported).**
`BuildSpec` (and `BuildResult`, `DiagramEntry`, `LocalFigure`)
become `#[pyclass]` structs with `#[derive(Serialize, Deserialize)]`
in Rust, with `#[pyo3(get, set)]` fields, `__repr__`, `__eq__`,
`.to_dict()` and a `from_dict` constructor; the Python dataclasses
and `to_json`/`spec_from_dict` are deleted. Rust owns defaults and
validation. Heads, skeleton and SKILL.md packs are embedded with
`include_str!` in `src/templates.rs` / `src/skills.rs`; lookup order
is `--template-dir` / `template_dir=` argument, then
`IKAT_TEMPLATE_DIR`, then the embedded copy. `list_templates`,
`template_path`, `template_preset`, `skill_text`, `install` call
`_core`; a `materialise(dir)` helper keeps `template_path()`
returning a `Path` where tests need one. `importlib.resources` is
gone. Gate: `test_template`, `test_skeleton`, `headsproof`
unchanged; `examples/*/build.py` updated only where attribute
access genuinely changed.

**R3 — host I/O (0.17.0, ~320 ported).** `document.py` path
build, local-figure verification, PDF page count (`flate2`);
`compile.py` + `texenv.py` engine ladder as `std::process::Command`
(explicit `.bat`/PATHEXT handling on Windows). The Python functions
stay as one-line PyO3 wrappers. This is the stage that revokes
`ARCHITECTURE.md:43`; the doc rewrite belongs in the same commit.
Gate: `floatsproof`, `tectproof`, `test_texenv` rewritten against a
fake executable on disk instead of monkeypatched `subprocess`;
showcase byte-identical.

**R4 — native CLI binary (0.18.0, ~355 ported, ~165 deleted).**
`src/cli.rs` holds the clap tree and one `pub fn run(args) -> i32`
library entry. `src/main.rs` (`[[bin]] ikat`, `required-features =
["cli"]`) calls it; `_core.cli_main(argv)` is a `#[pyfunction]`
calling the same `run`, and `cli.py` becomes the 5-line shim for
the `pip install` console script. UTF-8 console output on Windows
is handled in Rust for the binary. Keep the argparse quirks the
surface tests pin: bare `ikat` prints help and exits 0,
`--author-affil A:N,N` parsing, `skills --project` gating, exit
code 1 on `ValueError`/`FileNotFoundError`; add `--template-dir`.
`release.yml` gains a binary lane (Linux, Windows, macOS) next to
the wheels. Gate: `test_surface.py` CLI half passes unmodified;
`cargo run --features cli -- build …` produces the showcase
without Python installed.

**R5 — MCP schema pipeline (0.19.0, ~400 ported).** The 15 tool
specs as serde data in `src/registry.rs`, JSON Schemas generated
with `schemars` and arguments validated with `serde_json` in Rust,
exposed as `_core.registry_json()` / `_core.call_tool(name, json)`.
`registry.py` and `llm_tool_definitions` collapse into it;
`mcp_server.py` shrinks to ~70 lines of FastMCP transport glue that
renders the Rust schemas. A Rust MCP server (`rmcp`, behind an
`mcp` feature, `ikat mcp` subcommand) is the follow-up once the
schemas live in Rust. Gate: `test_surface.py` schema-fidelity
assertions unchanged.

**R6 — errors and leftovers (0.20.0).** `ErrorKind` in
`src/errors.rs`, `CompileError`/`SkillNotFound` created by pyo3 so
`except CompileError` still works; delete empty Python modules;
shrink `__init__.py`; rewrite `ARCHITECTURE.md` for the new
boundary. Merge `dev_rustify` → `dev`.

End state (measured at R6): `src/*.rs` **26,001 lines** and
`python/ikat/` **1,002**, 413 cargo tests (`--features cli,mcp`) and
183 pytest. The estimates above were low on both sides for the same
reason: a stage adds code as well as moving it (the `mcp` server, the
registry's schemas, the CLI tree), and three Python pieces could not
shrink the way the plan assumed — `cli.py` keeps `build_parser()` and
`ikat help` because `tests/test_surface.py` and the R0 `cli_help.txt`
fixture read argparse internals, `registry.py` keeps the
`ToolSpec`/`ToolParam` view those same tests iterate, and the
`ikat.<module>` import paths stay because `tests/`, `examples/` and
`tests/fixtures/port/generate.py` import them by name.


---

## 8. Risks

| risk | why it bites here | mitigation |
|---|---|---|
| **Byte parity** | the repo's quality method is byte comparison (golden paper, `probe` tests, `REPORT.md` bench deltas). A port that changes one space in a `figure_env` string is a regression, not a refactor. | R0 fixtures; diff every stage; keep the showcase and `auto-proof` builds in each gate |
| **Error text is a documented contract** | `ARCHITECTURE.md` §7 specifies `line`/`col`/`echo`/caret and `line == 0` omission; `with_file` implements the file-prefix half. Moving it to Rust risks losing the head-file vs md-file attribution. | port `with_file` first inside R1, fixture-covered; keep the Python `ValueError` type |
| **fs invariant** | `ARCHITECTURE.md:43` forbids Rust I/O; R4 breaks it deliberately | make R4 the doc-rewrite commit; state the new rule ("Rust owns the filesystem it was given") in the same PR |
| **Windows** | `tlmgr.bat`/PATHEXT, `shutil.which`, cp1252 console, `timeout=` on subprocess | Rust `Command` with explicit `.bat` handling; keep stdio in Python for CLI output; test on the CI windows lane |
| **API churn** | 22 scripts + 155 tests + 43 exported names | names stay, bodies delegate (§6); `__all__` shrinks only in R6 |
| **Wheel size / build time** | clap + flate2 + walkdir-ish deps on top of the current 6 | stage the features (`cli` off by default); no new heavy deps; `flate2` is the only unavoidable one |
| **pyo3 optionalisation** | `cargo test` currently links with `extension-module`; making pyo3 optional changes the dev loop | do it in R0 behind `python` feature with `default = []`, prove `cargo test` and `maturin develop` both still work before moving logic |
| **Test seams** | monkeypatched `subprocess`/`shutil.which` in 4 test files | rewrite those seams in the stage that moves the code (R4), not before |

---

## 9. Decisions (decided: going full Rust)

The goal is **full Rust**: a standalone Rust binary/crate first,
with Python as a thin binding layer rather than the primary runtime.

| Decision | "Full Rust" choice | Why & tradeoff |
| --- | --- | --- |
| **1. MCP layer** | **Push the schema pipeline to Rust (~70 lines of Python left)** | Move JSON-Schema generation and validation into Rust (`schemars` + `serde_json`). Keep only the transport/stdio glue in Python if an external Python MCP SDK requires it, or drop Python entirely with a Rust MCP crate (`rmcp`). |
| **2. CLI entrypoint** | **Real `[[bin]]` target** | A true Rust tool runs without a Python interpreter installed. Use `clap` for the binary and keep `_core.cli_main` only as a thin wrapper (a `#[pyfunction]` calling the same `run(args)` library entry), so `pip install` users still get a console script. |
| **3. `BuildSpec`** | **`#[pyclass]` with `#[derive(Serialize, Deserialize)]`** | Rust becomes the single source of truth for validation and defaults. Implement `__repr__`, getters/setters (`#[pyo3(get, set)]`) and `.to_dict()` in PyO3 to minimise friction for `examples/*/build.py`. This accepts a one-time migration cost instead of maintaining two schemas. |
| **4. Templates** | **Embed via `include_str!`, plus an optional `--template-dir` override** | Embedding makes the binary and the wheel self-contained, with no runtime path or packaging bugs. Power users keep customisation through an override flag or environment variable (`IKAT_TEMPLATE_DIR`), checked before falling back to the embedded defaults. |
| **5. Host I/O scope** | **Execute it** (old R4, now R3) | Stopping at the pure-compute layer keeps a split-brain architecture where CLI users still depend on Python for I/O. Moving I/O into Rust unlocks the `[[bin]]` target and parallel file processing (`rayon`), and removes Python from the runtime path. |

### Execution order

1. **Promote `BuildSpec` to `#[pyclass]`** and embed templates with
   `include_str!` (with the `--template-dir` fallback), so Rust owns
   all data models and assets.
2. **Move host I/O** (filesystem, compile, texenv) into the Rust
   library crate (`lib.rs`), leaving Python functions as thin PyO3
   wrappers.
3. **Add `src/main.rs` (`[[bin]]`)**, backed by the same `lib.rs`
   entrypoint, and update `release.yml` to build standalone binaries
   alongside wheels.
4. **Push MCP schema generation into Rust**, trimming the Python
   layer to the minimum glue (or replacing it with a Rust MCP server).

§7 is renumbered to this order; §6 and §11 are updated to match.

---

## 10. Side findings

- **Version drift**: `python/ikat/__init__.py:45` says `"0.13.6"`;
  `Cargo.toml:3`, `pyproject.toml:7`, `Cargo.lock` say `0.13.7`.
  `registry.py:241 version` returns the stale one, so the MCP
  `version` tool lies by one release. Fix independent of this plan:
  `_core.__version__` from `env!("CARGO_PKG_VERSION")`.
- `docs/ARCHITECTURE.md:481-483` documents the span/pos mirror as
  intentional; the port makes that paragraph false and it should be
  rewritten in R1.
- `docs/ARCHITECTURE.md:37` ("Python never post-processes Rust
  output") is already false at `compile.py:41`
  (`tex_for_tectonic`). R4 removes it.
- The fragment path (`weave_fragment`) and the document path
  (`convert`) are two pipelines with two attribute parsers. R1
  collapses them into one — the largest structural win in the plan.
- `python/ikat/registry.py:174 plot_width` and `cli.py:33
  _plot_width` are the same 13 lines twice; both restate
  `plot.rs:78-108`.

---

## 11. Non-goals

- Not porting `tests/` wholesale: unit tests move with their
  module; the pytest surface suite stays as the API contract.
- Not touching `md_spike.rs` (deliberate frozen oracle), the
  `tectonic` feature's Linux gating, or the golden-paper test.
- Not changing the Markdown/LaTeX output, the CLI's flag
  vocabulary (beyond adding `--template-dir`), or any error message
  text.
- Not adding a Python fallback path: after a stage, the Python copy
  is deleted, not kept as a shim.
