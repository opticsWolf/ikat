//! ikat core: Rust compute and host I/O for the md→tex/pdf pipeline,
//! exposed to Python through PyO3. Thin wrappers live in `python/ikat/`;
//! parsing, layout, code generation, paths and subprocesses live here.

// Without the `python` feature this crate is a plain rlib: `cargo test`
// links it, and the public `build_paths` entry (stage R3) is what the
// native binary (stage R4) will call.
#![cfg_attr(not(feature = "python"), allow(dead_code))]

#[cfg(feature = "python")]
use pyo3::prelude::*;

mod autolayout;
// Stage R4: the command line. `main.rs` and `_core.cli_main` are both
// this module's `run`, so the binary and the console script cannot
// drift apart.
#[cfg(feature = "cli")]
pub mod cli;
// The native binary's Windows console writers (stage R4): UTF-8 text on
// a code-page terminal.
#[cfg(all(feature = "cli", windows))]
mod console;
mod compile;
mod config;
mod doc;
mod document;
mod error;
/// The in-memory host API (stage B0 of `docs/PLAN-BACKEND.md`):
/// Markdown + TOML + a spec in, PDF bytes out, over a temp work dir.
/// Always compiled — no feature gate, no TeX-only dependency.
mod export;
// Stage B1a: the block-level document IR. One backend-neutral block
// per decision a backend takes, lowered from `md` and walked by the
// LaTeX emitter in `doc`.
mod ir;
mod md;
mod emit;
mod esc;
mod mathwidth;
mod md_spike;
mod mermaid;
mod model;
mod notes;
mod pipeline;
mod plot;
mod layout;
mod preset;
mod registry;
/// PDF page export and overview sheets (stage P1 of `docs/PLAN-RENDER.md`):
/// the pdfium-backed core the `render`/`overview` verbs and the Python API
/// wrap in P2. Compiled without the `render` feature too — the page-spec
/// parser, the option types and the lookup order are pure and tested there;
/// only the pdfium calls need the feature.
pub mod render;
/// The optional Rust MCP server (`mcp` feature): the registry over
/// stdio, no Python or MCP SDK. `serve_stdio` is the entry point.
#[cfg(feature = "mcp")]
pub mod mcp;
mod sequence;
mod standalone;
mod skills;
mod state;
mod table;
mod templates;
mod unicode;
#[cfg(all(feature = "tectonic", target_os = "linux"))]
mod tectonic;
/// The Typst backend (stage B2 of `docs/PLAN-BACKEND.md`): the IR walked a
/// second time into Typst markup, and an in-memory compile against the
/// bundled fonts. Behind `typst`; the default build links none of it.
#[cfg(feature = "typst")]
pub mod typst_backend;
mod texenv;

/// Whole builds from files on disk, no Python in the loop: the native
/// binary (stage R4) calls this directly, `ikat.document.build_from_paths`
/// is its PyO3 name. The spec and result are the same Rust models the
/// `#[pyclass]` layer wraps.
pub use document::build_paths;
/// The host API (stage B0): one call from manuscript text to PDF bytes.
/// `markdown_to_pdf` is the entry point; the input/output/error types are
/// public so a host can build them without importing a submodule.
pub use export::{markdown_to_pdf, ExportError, ExportInput, ExportOutput};
pub use model::{BuildResult, BuildSpec, DiagramEntry};

/// Rendered error helper: the Display string crosses the boundary and
/// the class is `ErrorKind::Data` (`ValueError`).
#[cfg(feature = "python")]
fn verr(e: crate::error::Error) -> pyo3::PyErr {
    crate::error::ErrorKind::Data.to_pyerr(e.to_string())
}

/// Map a host-layer failure to the Python exception it always was.
/// The class choice is the failure's own ([`crate::document::HostError::kind`]),
/// so `CompileError`/`SkillNotFound` come from `src/error.rs` directly
/// instead of being re-raised by a Python wrapper (stage R6).
#[cfg(feature = "python")]
fn host_err(e: crate::document::HostError) -> pyo3::PyErr {
    e.kind().to_pyerr(e.to_string())
}

/// Convert a mermaid flowchart block to a standalone `tikzpicture`.
///
/// Raises `ValueError` on empty input, unknown directions, or
/// unparsable edges. Errors carry snippet-relative line numbers
/// (base 1 — bare snippets have no file).
///
/// `width` (cm, optional) is the space the picture has to live in:
/// when the diagram would be wider, its labels are wrapped at word
/// boundaries onto balanced lines (one `<br/>` break per line) until
/// it fits. Omit it (the default) for the natural size, unchanged.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (src, width=None))]
fn flowchart_to_tikz(src: &str, width: Option<f64>) -> PyResult<String> {
    // N-3: the string API takes whatever a caller pasted, including the
    // leading U+FEFF a PowerShell pipe adds.
    mermaid::flowchart_to_tikz_fit(unicode::strip_bom(src), 1, width).map_err(verr)
}

/// Grouped bar chart with min/max whiskers → `tikzpicture` (pgfplots).
///
/// `values/mins/maxs` are per-series lists over groups:
/// `values[s][i]` is series `s` at group `i`. `legend` is a position
/// keyword (`auto` default: first collision-free corner at the
/// legend's own size, else below; `below`, `top-left`, `top-right`,
/// `bottom-left`, `bottom-right`, `outside-right`). `width` is the
/// axis width as a fraction of `\linewidth` (`None` = fill the space
/// given; labels are reserved inside it). Bars, whiskers, the legend
/// and a refline label are boxes that never overlap.
#[cfg(feature = "python")]
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (title, ylabel, log_y, group_labels, series_names, values, mins, maxs, refline, legend="auto", width=None))]
fn barchart_to_tikz(
    title: &str,
    ylabel: &str,
    log_y: bool,
    group_labels: Vec<String>,
    series_names: Vec<String>,
    values: Vec<Vec<f64>>,
    mins: Vec<Vec<f64>>,
    maxs: Vec<Vec<f64>>,
    refline: Option<(f64, f64, f64, String)>,
    legend: &str,
    width: Option<f64>,
) -> PyResult<String> {
    let legend = plot::LegendPos::parse(legend).map_err(verr)?;
    let width = match width {
        Some(f) => plot::PlotWidth::from_frac(f).map_err(verr)?,
        None => plot::PlotWidth::FILL,
    };
    plot::barchart(
        title,
        ylabel,
        log_y,
        &group_labels,
        &series_names,
        &values,
        &mins,
        &maxs,
        refline,
        legend,
        width,
    )
    .map_err(verr)
}

/// Line plot with symmetric error bars → `tikzpicture` (pgfplots).
/// `legend`/`width` are the bar chart's (`width` = fraction of
/// `\linewidth`, `None` = fill).
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (title, xlabel, ylabel, xs, names, yss, errs, legend="auto", width=None))]
fn lineplot_to_tikz(
    title: &str,
    xlabel: &str,
    ylabel: &str,
    xs: Vec<f64>,
    names: Vec<String>,
    yss: Vec<Vec<f64>>,
    errs: Vec<Vec<f64>>,
    legend: &str,
    width: Option<f64>,
) -> PyResult<String> {
    let legend = plot::LegendPos::parse(legend).map_err(verr)?;
    let width = match width {
        Some(f) => plot::PlotWidth::from_frac(f).map_err(verr)?,
        None => plot::PlotWidth::FILL,
    };
    let series = plot::lineplot_series(&names, yss, errs).map_err(verr)?;
    plot::lineplot(title, xlabel, ylabel, &xs, &series, legend, width).map_err(verr)
}

/// Benchmark-JSON preset → `tikzpicture` (see `plot` for emitters).
/// `legend`/`footnote` ride inside the JSON; errors name keys.
#[cfg(feature = "python")]
#[pyfunction]
fn preset_to_tikz(src: &str) -> PyResult<String> {
    preset::preset_to_tikz(src).map_err(verr)
}

/// Parse an `ikat.toml` document config. Returns the resolved
/// per-kind spans plus document settings as a dict.
#[cfg(feature = "python")]
#[pyfunction]
fn parse_config(src: &str) -> PyResult<std::collections::HashMap<String, String>> {
    pipeline::config_spans(src).map_err(pyo3::exceptions::PyValueError::new_err)
}

/// Full document build: Markdown + ikat.toml + a `BuildSpec` → a
/// `BuildResult`. This is the only document entry point: the spec is the
/// `#[pyclass]` model itself, so there is no second schema to keep in
/// step. Local figures resolve here (stage R3): the host stat and the
/// PDF page count are part of the build, not a Python pre-pass.
#[cfg(feature = "python")]
#[pyfunction]
fn build_document(
    py: Python<'_>,
    md_text: &str,
    toml_src: &str,
    spec: &model::BuildSpec,
) -> PyResult<Py<model::BuildResult>> {
    let r = document::build_document(md_text, toml_src, spec).map_err(host_err)?;
    Py::new(py, r)
}

/// Path-based build: read md + toml, resolve `[template]` files relative
/// to the toml, verify local figures, weave. `ikat.document
/// .build_from_paths` is this call.
#[cfg(feature = "python")]
#[pyfunction]
fn build_from_paths(
    py: Python<'_>,
    md_path: &str,
    toml_path: &str,
    spec: &model::BuildSpec,
) -> PyResult<Py<model::BuildResult>> {
    let r = document::build_paths(
        std::path::Path::new(md_path),
        std::path::Path::new(toml_path),
        spec,
    )
    .map_err(host_err)?;
    Py::new(py, r)
}

/// `[template]` keys resolved against the toml directory:
/// `(preamble_file content, preamble_append lines)`.
#[cfg(feature = "python")]
#[pyfunction]
fn read_template(toml_dir: &str, toml_src: &str) -> PyResult<(String, Vec<String>)> {
    document::read_template(std::path::Path::new(toml_dir), toml_src).map_err(host_err)
}

/// `[template] skeleton` content, read relative to the toml directory.
#[cfg(feature = "python")]
#[pyfunction]
fn read_skeleton(toml_dir: &str, toml_src: &str) -> PyResult<String> {
    document::read_skeleton(std::path::Path::new(toml_dir), toml_src).map_err(host_err)
}

/// Compile `main_tex` in `workdir`; returns the PDF path. Raises
/// `CompileError` (`RuntimeError`) with the log tail — the class
/// `python/ikat/compile.py` has always exposed, created in
/// `src/error.rs` since stage R6.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (workdir, main_tex, ensure_packages=false, engine="pdflatex"))]
fn compile_pdf(
    workdir: &str,
    main_tex: &str,
    ensure_packages: bool,
    engine: &str,
) -> PyResult<String> {
    compile::compile_pdf(
        std::path::Path::new(workdir),
        main_tex,
        ensure_packages,
        engine,
    )
    .map(|pdf| pdf.to_string_lossy().into_owned())
    .map_err(|e| crate::error::ErrorKind::Compile.to_pyerr(e.0))
}

/// Write `fig.tex` in `workdir`, compile it, return the PDF path.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (tikz_src, workdir, engine="pdflatex"))]
fn compile_standalone(tikz_src: &str, workdir: &str, engine: &str) -> PyResult<String> {
    standalone::compile_standalone(tikz_src, std::path::Path::new(workdir), engine)
        .map(|pdf| pdf.to_string_lossy().into_owned())
        .map_err(host_err)
}

/// Preset markup from a file path or raw JSON (the path probe is Rust's
/// now); errors name the origin the way `preset.load_preset` did.
#[cfg(feature = "python")]
#[pyfunction]
fn load_preset(path_or_src: &str) -> PyResult<String> {
    preset::load_preset(path_or_src).map_err(pyo3::exceptions::PyValueError::new_err)
}

/// The Tectonic/XeTeX variant of a woven document (no `inputenc` line).
#[cfg(feature = "python")]
#[pyfunction]
fn tex_for_tectonic(tex: &str) -> String {
    doc::tex_for_tectonic(tex)
}

/// Copy bundled skills into `destination`: `[(path, status)]`.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (destination, names=None, force=false))]
fn skills_install(
    destination: &str,
    names: Option<Vec<String>>,
    force: bool,
) -> PyResult<Vec<(String, String)>> {
    skills::install(std::path::Path::new(destination), names.as_deref(), force)
        .map(|results| {
            results
                .into_iter()
                .map(|r| (document::path_str(&r.path), r.status))
                .collect()
        })
        .map_err(host_err)
}

/// `(probe file, tlmgr package)` pairs a `.tex` source requires.
#[cfg(feature = "python")]
#[pyfunction]
fn texenv_needs(tex: &str) -> Vec<(String, String)> {
    compile::needs(tex)
}

/// `kpsewhich` verdict per file: `True`/`False`, `None` when unprobable.
#[cfg(feature = "python")]
#[pyfunction]
fn texenv_probe(files: Vec<String>) -> Vec<(String, Option<bool>)> {
    compile::probe(&files)
}

#[cfg(feature = "python")]
fn report_dict<'py>(
    py: Python<'py>,
    report: &compile::Report,
    with_install: bool,
) -> PyResult<pyo3::Bound<'py, pyo3::types::PyDict>> {
    let dict = pyo3::types::PyDict::new(py);
    dict.set_item("needs", report.needs.clone())?;
    dict.set_item("missing", report.missing.clone())?;
    dict.set_item("unprobed", report.unprobed.clone())?;
    dict.set_item("ok", report.ok)?;
    if with_install {
        dict.set_item("installed_now", report.installed_now.clone())?;
        dict.set_item("hint", report.hint.clone())?;
    }
    Ok(dict)
}

/// Probe the preamble: what is needed, missing, or unprobable.
#[cfg(feature = "python")]
#[pyfunction]
fn texenv_check<'py>(py: Python<'py>, tex: &str) -> PyResult<pyo3::Bound<'py, pyo3::types::PyDict>> {
    report_dict(py, &compile::check(tex), false)
}

/// Probe, and `tlmgr install` what is missing (never raises for missing
/// packages; `ok: False` plus a `hint` instead).
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (tex, install=true))]
fn texenv_ensure<'py>(
    py: Python<'py>,
    tex: &str,
    install: bool,
) -> PyResult<pyo3::Bound<'py, pyo3::types::PyDict>> {
    report_dict(py, &compile::ensure(tex, install), true)
}

/// Auto-layout (M7.1): measure every floatable fence in `md_text`
/// and suggest `span`/`pos`/`width` per fence (`spec_json` is the
/// same `BuildSpec` JSON `build_document` takes; `toml_src` may
/// carry `[layout]` knobs). Returns a JSON list of suggestions —
/// advisory only, nothing is rewritten. Raises `ValueError` on
/// strict-subset or registry errors, with file lines.
#[cfg(feature = "python")]
#[pyfunction]
fn suggest_layout(md_text: &str, toml_src: &str, spec_json: &str) -> PyResult<String> {
    let spec: doc::BuildSpec = serde_json::from_str(spec_json)
        .map_err(|e| pyo3::exceptions::PyValueError::new_err(format!("spec: {e}")))?;
    autolayout::suggest_layout_json(md_text, toml_src, &spec).map_err(verr)
}

/// BibTeX-safe derivative of a `.bib` source (brace bare authors,
/// escape specials outside author/url/doi fields).
#[cfg(feature = "python")]
#[pyfunction]
fn bib_safe(bib_src: &str) -> String {
    table::bib_safe(bib_src)
}

/// Every `@type{key,` entry key in a `.bib` source.
#[cfg(feature = "python")]
#[pyfunction]
fn bib_keys(bib_src: &str) -> Vec<String> {
    let mut v: Vec<String> = table::bib_keys_of(bib_src).into_iter().collect();
    v.sort();
    v
}

/// Does this `.tex` fragment contain a `tikzpicture`? (standalone builder)
#[cfg(feature = "python")]
#[pyfunction]
fn tikz_needed(tex: &str) -> bool {
    doc::tikz_needed(tex)
}

/// Does this `.tex` fragment contain a pgfplots `axis`?
#[cfg(feature = "python")]
#[pyfunction]
fn plots_needed(tex: &str) -> bool {
    doc::plots_needed(tex)
}

/// LaTeX packages a woven body needs: TikZ for inline diagrams,
/// pgfplots for data plots. Precompiled PDFs need neither.
#[cfg(feature = "python")]
#[pyfunction]
fn tex_requirements(has_tikz: bool, has_plots: bool) -> Vec<String> {
    doc::tex_requirements(has_tikz, has_plots)
}

/// Scan any `.tex` preamble for `\usepackage` names (comments
/// stripped, TikZ/pgfplots use inferred). Pure scan; probing the
/// disk stays in `texenv.py`.
#[cfg(feature = "python")]
#[pyfunction]
fn used_packages(tex: &str) -> Vec<String> {
    texenv::used_packages(tex)
}

/// The `\documentclass` name in a `.tex` source, if any.
#[cfg(feature = "python")]
#[pyfunction]
fn document_class(tex: &str) -> Option<String> {
    texenv::document_class(tex)
}

/// Map LaTeX names + optional class to `(probe file, tlmgr package)`
/// pairs, deduplicated in first-use order.
#[cfg(feature = "python")]
#[pyfunction]
fn package_needs(names: Vec<String>, class: Option<String>) -> Vec<(String, String)> {
    texenv::package_needs(&names, class.as_deref())
}

/// Heuristic package scan for arbitrary `.tex`: `[H]` and
/// `\FloatBarrier` map to their packages.
#[cfg(feature = "python")]
#[pyfunction]
fn tex_extra_packages(tex: &str) -> Vec<String> {
    doc::tex_extra_packages(tex)
}

/// Tectonic engine (feature `tectonic`, Linux builds only): full
/// `.tex` in, PDF bytes out. Absent elsewhere — the Python cascade
/// in `compile.py` falls back to the `tectonic` binary.
#[cfg(all(feature = "tectonic", target_os = "linux"))]
#[cfg(feature = "python")]
#[pyfunction]
fn compile_tectonic_pdf(tex: &str) -> PyResult<Vec<u8>> {
    crate::tectonic::compile_tectonic(tex).map_err(pyo3::exceptions::PyRuntimeError::new_err)
}

// ── stage R1: the pure text layer (`docs/PORT-TO-RUST.md` §7) ──────
//
// Every function below used to be Python (`pipeline.py`, `layout.py`,
// `standalone.py`, `document.with_file`). The Python names survive as
// one-line delegations so 22 example scripts and the test suite keep
// working while the rules live in one place.

/// All fenced blocks: `(language, `{attr}` string, body)`.
#[cfg(feature = "python")]
#[pyfunction]
fn extract_fences(md: &str) -> Vec<(String, String, String)> {
    pipeline::extract_fences(md)
}

/// Wrap a TikZ/figure body in a float of the right width and place.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (body_tex, caption, label, span, pos="top", width=None, captionpos=None))]
fn figure_env(
    body_tex: &str,
    caption: &str,
    label: &str,
    span: &str,
    pos: &str,
    width: Option<&str>,
    captionpos: Option<&str>,
) -> PyResult<String> {
    pipeline::figure_env(body_tex, caption, label, span, pos, width, captionpos)
        .map_err(pyo3::exceptions::PyValueError::new_err)
}

/// Final span name (`"column"` / `"wide"`) for one element.
#[cfg(feature = "python")]
#[pyfunction]
fn resolve_span(
    kind: &str,
    local: Option<&str>,
    spans: std::collections::HashMap<String, String>,
) -> String {
    pipeline::resolve_span(kind, local, &spans)
}

/// Final pos name for one element (toml default, else per-kind map).
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (kind, local, floats=None))]
fn resolve_pos(
    kind: &str,
    local: Option<&str>,
    floats: Option<std::collections::HashMap<String, String>>,
) -> String {
    pipeline::resolve_pos(kind, local, floats.as_ref())
}

/// Convert every `mermaid` fence in `md` to a spanned `Element`.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (md, toml_src=""))]
fn weave_fragment(md: &str, toml_src: &str) -> PyResult<Vec<pipeline::Element>> {
    pipeline::weave_fragment(md, toml_src)
        .map_err(pyo3::exceptions::PyValueError::new_err)
}

/// Rewrite fence/directive attrs for `change` suggestions:
/// `(new_md, n_changed)`.
#[cfg(feature = "python")]
#[pyfunction]
fn apply_layout(md_text: &str, suggestions_json: &str) -> PyResult<(String, usize)> {
    autolayout::apply_layout(md_text, suggestions_json).map_err(verr)
}

/// One human-readable line per suggestion.
#[cfg(feature = "python")]
#[pyfunction]
fn layout_report(suggestions_json: &str) -> PyResult<String> {
    autolayout::layout_report(suggestions_json).map_err(verr)
}

/// Render one fence body by language: `mermaid` or `chart` (JSON).
#[cfg(feature = "python")]
#[pyfunction]
fn fence_to_tikz(lang: &str, body: &str) -> PyResult<String> {
    standalone::fence_to_tikz(lang, body).map_err(pyo3::exceptions::PyValueError::new_err)
}

/// Wrap one `tikzpicture` in the minimal standalone document.
#[cfg(feature = "python")]
#[pyfunction]
fn wrap_standalone(tikz_src: &str) -> PyResult<String> {
    standalone::wrap_standalone(tikz_src).map_err(pyo3::exceptions::PyValueError::new_err)
}

/// `file:line: message` (+ echo) for a Rust error Display: the host is
/// the only layer that sees paths, so attribution happens here.
#[cfg(feature = "python")]
#[pyfunction]
fn error_with_file(path: &str, head_path: Option<&str>, text: &str) -> String {
    error::with_file(path, head_path, text)
}

/// Shipped preamble heads (`arxiv`, `acm-sigconf`, …), sorted.
/// `template_dir` (the `--template-dir` / `template_dir=` override) adds
/// whatever `*-head.tex` files it holds; the embedded nine stay listed.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (template_dir=None))]
fn list_templates(template_dir: Option<String>) -> Vec<String> {
    templates::list_templates(template_dir.as_deref().map(std::path::Path::new))
}

/// Shipped whole-document skeletons (`skeleton-plain`), sorted.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (template_dir=None))]
fn list_skeletons(template_dir: Option<String>) -> Vec<String> {
    templates::list_skeletons(template_dir.as_deref().map(std::path::Path::new))
}

/// Path of one shipped head or skeleton: the override directory when it
/// has the file, the materialised embedded copy otherwise. `None` means
/// "no such template" — the Python layer formats that error, because the
/// available-names list is a Python-shaped message.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (name, template_dir=None))]
fn template_path(name: &str, template_dir: Option<String>) -> Option<String> {
    templates::template_path(name, template_dir.as_deref()).map(|p| p.to_string_lossy().into_owned())
}

/// Write every embedded template into `dir` and return the file paths
/// (idempotent; existing identical files are left alone).
#[cfg(feature = "python")]
#[pyfunction]
fn template_materialise(dir: &str) -> PyResult<Vec<String>> {
    let files = templates::materialise(std::path::Path::new(dir)).map_err(|e| {
        pyo3::exceptions::PyOSError::new_err(format!("template_materialise({dir}): {e}"))
    })?;
    Ok(files
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

/// Every per-template preset: `{name: {"bib_style": …, "toml": …}}`.
#[cfg(feature = "python")]
#[pyfunction]
fn template_presets() -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>> {
    templates::PRESETS
        .iter()
        .map(|(name, style, toml)| {
            let mut entry = std::collections::BTreeMap::new();
            entry.insert("bib_style".to_string(), (*style).to_string());
            entry.insert("toml".to_string(), (*toml).to_string());
            ((*name).to_string(), entry)
        })
        .collect()
}

/// Companion settings for one template, or `None` for an unknown name.
#[cfg(feature = "python")]
#[pyfunction]
fn template_preset(name: &str) -> Option<std::collections::BTreeMap<String, String>> {
    templates::preset(name).map(|(style, toml)| {
        let mut entry = std::collections::BTreeMap::new();
        entry.insert("bib_style".to_string(), style.to_string());
        entry.insert("toml".to_string(), toml.to_string());
        entry
    })
}

/// Names of the bundled skill packs, in CLI/resource order.
#[cfg(feature = "python")]
#[pyfunction]
fn skill_names() -> Vec<String> {
    skills::skill_names()
}

/// One bundled `SKILL.md` verbatim (LF endings), or `SkillNotFound`
/// (a `KeyError`) naming the packs that exist.
#[cfg(feature = "python")]
#[pyfunction]
fn skill_text(name: &str) -> PyResult<String> {
    skills::skill_text(name).map_err(|e| crate::error::ErrorKind::Skill.to_pyerr(e))
}

/// The frontmatter trigger description for one skill.
#[cfg(feature = "python")]
#[pyfunction]
fn skill_description(name: &str) -> PyResult<String> {
    skills::skill_description(name).map_err(pyo3::exceptions::PyValueError::new_err)
}

/// `skills install` destinations when the caller names none.
///
/// The policy lives in `src/skills.rs` (the native binary needs it
/// too); `ikat.skills.default_destinations` is this list of `Path`s,
/// and the CLI asks *that* name at call time so tests can still
/// monkeypatch it.
#[cfg(feature = "python")]
#[pyfunction]
fn skill_destinations(project: bool) -> Vec<String> {
    skills::default_destinations(project)
        .into_iter()
        .map(|path| document::path_str(&path))
        .collect()
}

// ── stage R4: the CLI under the Python host ────────────────────────
//
// `_core.cli_main` is the *same* `cli::run` the native binary calls;
// only the stdio differs. Output goes through `sys.stdout`/
// `sys.stderr` and stdin through `sys.stdin` (looked up per call), so
// pytest's `capsys` and a monkeypatched `sys.stdin` keep working —
// tests/test_surface.py's CLI half is unmodified by this stage.

/// Python's stdio as a [`cli::CliIo`].
#[cfg(all(feature = "python", feature = "cli"))]
struct PyIo;

#[cfg(all(feature = "python", feature = "cli"))]
impl PyIo {
    /// One `sys.<name>.write(text)`; errors are swallowed the way a
    /// failing `print` inside a closed stream would end the process.
    fn write(name: &str, text: &str) {
        Python::attach(|py| {
            let Ok(sys) = py.import("sys") else { return };
            let Ok(stream) = sys.getattr(name) else { return };
            let _ = stream.call_method1("write", (text,));
        });
    }
}

#[cfg(all(feature = "python", feature = "cli"))]
impl cli::CliIo for PyIo {
    fn out(&mut self, text: &str) {
        Self::write("stdout", text);
    }

    fn err(&mut self, text: &str) {
        Self::write("stderr", text);
    }

    fn read_stdin(&mut self) -> Result<String, String> {
        Python::attach(|py| {
            let sys = py.import("sys").map_err(|e| e.to_string())?;
            let stdin = sys.getattr("stdin").map_err(|e| e.to_string())?;
            let text = stdin.call_method0("read").map_err(|e| e.to_string())?;
            text.extract::<String>().map_err(|e| e.to_string())
        })
    }

    fn skill_destinations(&mut self, project: bool) -> Vec<std::path::PathBuf> {
        Python::attach(|py| {
            let fallback = crate::skills::default_destinations(project);
            let Ok(module) = py.import("ikat.skills") else {
                return fallback;
            };
            let kwargs = pyo3::types::PyDict::new(py);
            if kwargs.set_item("project", project).is_err() {
                return fallback;
            }
            let Ok(found) = module.call_method("default_destinations", (), Some(&kwargs)) else {
                return fallback;
            };
            match found.extract::<Vec<std::path::PathBuf>>() {
                Ok(paths) => paths,
                Err(_) => fallback,
            }
        })
    }
}

/// `ikat`'s command line, for the `pip install` console script.
///
/// Returns the process exit code; `python/ikat/cli.py` is
/// `sys.exit(_core.cli_main(sys.argv[1:]))`.
#[cfg(all(feature = "python", feature = "cli"))]
#[pyfunction]
fn cli_main(argv: Vec<String>) -> i32 {
    cli::run_with(argv, &mut PyIo)
}

/// The pdfium library's file name on this platform (`pdfium.dll`,
/// `libpdfium.so`, `libpdfium.dylib`).
///
/// For the two Python hosts that wire the bundled copy into the lookup
/// (`ikat.render` passes its package directory; `ikat.cli` hands the same
/// directory over as `IKAT_PDFIUM`), so neither has to keep its own copy of
/// the platform vocabulary.
#[cfg(feature = "python")]
#[pyfunction]
fn pdfium_library_name() -> &'static str {
    render::library_file_name()
}

/// The `vendor/pdfium/<platform>/` directory name on this platform
/// (`win-x64`, `linux-arm64`, …), for the same hosts.
#[cfg(feature = "python")]
#[pyfunction]
fn pdfium_platform_dir() -> &'static str {
    render::platform_dir()
}

/// The clap argument tree as JSON: what `ikat.cli.build_parser()`
/// renders into its argparse view (the R0 help fixture and the skill
/// drift tests read argparse internals, so the shape has to match).
#[cfg(all(feature = "python", feature = "cli"))]
#[pyfunction]
fn cli_spec() -> String {
    cli::spec_json()
}

/// `ikat.cli._apply_authors`: the `--author`/`--affiliation`/
/// `--author-affil` accumulation, which lives in `src/cli.rs` now.
#[cfg(all(feature = "python", feature = "cli"))]
#[pyfunction]
fn cli_apply_authors(
    spec: &mut model::BuildSpec,
    author: Vec<String>,
    affiliation: Vec<String>,
    author_affil: Vec<String>,
    authors_max: i64,
) -> PyResult<()> {
    cli::apply_authors(spec, &author, &affiliation, &author_affil, authors_max)
        .map_err(pyo3::exceptions::PyValueError::new_err)
}

/// Every agent tool: name, description, argument specs and JSON Schemas,
/// as JSON. `ikat.registry` and `ikat.mcp_server` render from this.
#[cfg(feature = "python")]
#[pyfunction]
fn registry_json() -> String {
    registry::registry_json()
}

/// The function-calling definitions, byte-identical to the Python
/// registry's `json.dumps(llm_tool_definitions(), indent=1)`.
#[cfg(feature = "python")]
#[pyfunction]
fn llm_tool_definitions() -> String {
    registry::llm_tool_definitions_json()
}

/// Validate `args_json` for one tool and dispatch it in Rust; returns
/// the result JSON. `ikat.registry.execute_tool` is `json.loads` of it.
#[cfg(feature = "python")]
#[pyfunction]
fn call_tool(name: &str, args_json: &str) -> PyResult<String> {
    registry::call_tool(name, args_json)
        .map_err(|error| error.kind().to_pyerr(error.text()))
}

// ────────────────────────────────────────────────────────────────
// PDF render surface (stage P2 of docs/PLAN-RENDER.md)
// ────────────────────────────────────────────────────────────────

#[cfg(all(feature = "python", feature = "render"))]
use std::path::{Path, PathBuf};

/// `render::RenderError` as the Python class [`crate::error::ErrorKind`] names
/// for it, message intact.
#[cfg(all(feature = "python", feature = "render"))]
fn render_err(error: render::RenderError) -> PyErr {
    error.kind().to_pyerr(error.to_string())
}

/// A `ValueError` carrying the renderer's own text.
#[cfg(all(feature = "python", feature = "render"))]
fn render_data_err(message: String) -> PyErr {
    crate::error::ErrorKind::Data.to_pyerr(message)
}

/// `pages` as 1-based numbers: a `--pages` spec string, resolved against the
/// PDF's own page count (which needs pdfium), or an iterable of ints passed
/// through — the renderer checks the range and keeps duplicates.
#[cfg(all(feature = "python", feature = "render"))]
fn pages_argument(
    pdf: &Path,
    pages: Option<&Bound<'_, PyAny>>,
    pdfium: Option<&Path>,
    extra_dirs: &[&Path],
) -> PyResult<Option<Vec<u16>>> {
    let Some(pages) = pages.filter(|value| !value.is_none()) else {
        return Ok(None);
    };
    if let Ok(spec) = pages.extract::<String>() {
        if spec.trim().eq_ignore_ascii_case("all") {
            return Ok(None);
        }
        let page_count =
            render::document_page_count(pdf, pdfium, extra_dirs).map_err(render_err)?;
        return render::parse_page_spec(&spec, page_count)
            .map(Some)
            .map_err(render_data_err);
    }
    let mut numbers = Vec::new();
    for item in pages.try_iter().map_err(|_| {
        pyo3::exceptions::PyTypeError::new_err(
            "pages must be a spec string ('1,3-5', 'all') or an iterable of page numbers",
        )
    })? {
        let number = item?.extract::<u16>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err("page numbers must be ints, 1-based")
        })?;
        numbers.push(number);
    }
    Ok(Some(numbers))
}

/// Each selected page as its own image file (`ikat render`), in selection
/// order: `<stem>-p<NN>.<ext>` inside `out_dir` (created; default
/// `<pdf dir>/<stem>-pages/`).
///
/// `pages` is a `--pages` spec string or an iterable of 1-based ints, `fmt`
/// is `png`, `webp` or `jpg`, and `dpi`/`width` are mutually exclusive ways to
/// pick the pixel size. `pdfium` is a library file or the directory holding
/// it; `pdfium_dirs` are extra directories the lookup checks after
/// `IKAT_PDFIUM` and the executable's own directory — `ikat.render` passes the
/// installed package directory, which is where a wheel keeps its library.
///
/// pdfium binds **once per process** (the first library found wins), so later
/// calls cannot switch it.
#[cfg(all(feature = "python", feature = "render"))]
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (pdf, out_dir=None, pages=None, fmt="png", dpi=None, width=None, quality=90, pdfium=None, pdfium_dirs=None))]
fn render_pages(
    pdf: PathBuf,
    out_dir: Option<PathBuf>,
    pages: Option<&Bound<'_, PyAny>>,
    fmt: &str,
    dpi: Option<u32>,
    width: Option<u32>,
    quality: u8,
    pdfium: Option<PathBuf>,
    pdfium_dirs: Option<Vec<PathBuf>>,
) -> PyResult<Vec<PathBuf>> {
    let dirs = pdfium_dirs.unwrap_or_default();
    let dirs: Vec<&Path> = dirs.iter().map(|dir| dir.as_path()).collect();
    let format = render::Format::parse(fmt).map_err(render_data_err)?;
    let pages = pages_argument(&pdf, pages, pdfium.as_deref(), &dirs)?;
    let opts = render::RenderOpts {
        pages,
        format,
        // The documented default; a fixed width replaces it.
        dpi: dpi.or(if width.is_some() { None } else { Some(150) }),
        width,
        quality,
        out_dir,
        pdfium,
    };
    render::render_pages_with(&pdf, &opts, &dirs).map_err(render_err)
}

/// The selected pages tiled onto overview sheets (`ikat overview`), one file
/// per sheet — or one vector N-up PDF with a page per sheet for `fmt="pdf"`.
///
/// `pages`/`pdfium`/`pdfium_dirs` mean what they mean in [`render_pages`];
/// `per_sheet` splits the selection into sheets of that many pages (default:
/// all of them on one sheet) and `cols` fixes the grid width (default
/// `ceil(sqrt(per_sheet))`).
#[cfg(all(feature = "python", feature = "render"))]
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (pdf, out=None, pages=None, per_sheet=None, cols=None, fmt="png", tile_width=400, gap=16, background="white", quality=90, pdfium=None, pdfium_dirs=None))]
fn render_overview(
    pdf: PathBuf,
    out: Option<PathBuf>,
    pages: Option<&Bound<'_, PyAny>>,
    per_sheet: Option<u16>,
    cols: Option<u16>,
    fmt: &str,
    tile_width: u32,
    gap: u32,
    background: &str,
    quality: u8,
    pdfium: Option<PathBuf>,
    pdfium_dirs: Option<Vec<PathBuf>>,
) -> PyResult<Vec<PathBuf>> {
    let dirs = pdfium_dirs.unwrap_or_default();
    let dirs: Vec<&Path> = dirs.iter().map(|dir| dir.as_path()).collect();
    let format = render::Format::parse(fmt).map_err(render_data_err)?;
    let background = render::Background::parse(background).map_err(render_data_err)?;
    let pages = pages_argument(&pdf, pages, pdfium.as_deref(), &dirs)?;
    let opts = render::OverviewOpts {
        pages,
        per_sheet,
        cols,
        format,
        tile_width,
        gap,
        background,
        quality,
        out,
        pdfium,
    };
    render::render_overview_with(&pdf, &opts, &dirs).map_err(render_err)
}

/// The 1-based page numbers of a `--pages` spec, in the order given
/// (`ikat.parse_page_spec`). `page_count` is the PDF's own page count, which
/// decides `N-`, `-M` and the out-of-range check.
#[cfg(all(feature = "python", feature = "render"))]
#[pyfunction]
fn parse_page_spec(spec: &str, page_count: u16) -> PyResult<Vec<u16>> {
    render::parse_page_spec(spec, page_count).map_err(render_data_err)
}

/// ikat core (Rust): mermaid→TikZ, data→pgfplots, document config.
#[cfg(feature = "python")]
#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Version lives in Cargo.toml only: the Python package and the
    // registry read it from here instead of restating it.
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<pipeline::Element>()?;
    // The document data model (R2): BuildSpec and friends are pyclasses
    // defined in Rust; `python/ikat/` re-exports them.
    m.add_class::<model::BuildSpec>()?;
    m.add_class::<model::BuildResult>()?;
    m.add_class::<model::DiagramEntry>()?;
    m.add_class::<model::LocalFigure>()?;
    m.add_function(wrap_pyfunction!(flowchart_to_tikz, m)?)?;
    m.add_function(wrap_pyfunction!(barchart_to_tikz, m)?)?;
    m.add_function(wrap_pyfunction!(lineplot_to_tikz, m)?)?;
    m.add_function(wrap_pyfunction!(preset_to_tikz, m)?)?;
    m.add_function(wrap_pyfunction!(parse_config, m)?)?;
    // `config_spans` is `parse_config`'s other name (pipeline.py's
    // historical one); same function, same dict.
    m.add("config_spans", wrap_pyfunction!(parse_config, m)?)?;
    m.add_function(wrap_pyfunction!(build_document, m)?)?;
    m.add_function(wrap_pyfunction!(bib_safe, m)?)?;
    m.add_function(wrap_pyfunction!(bib_keys, m)?)?;
    m.add_function(wrap_pyfunction!(tex_requirements, m)?)?;
    m.add_function(wrap_pyfunction!(tikz_needed, m)?)?;
    m.add_function(wrap_pyfunction!(plots_needed, m)?)?;
    m.add_function(wrap_pyfunction!(tex_extra_packages, m)?)?;
    m.add_function(wrap_pyfunction!(used_packages, m)?)?;
    m.add_function(wrap_pyfunction!(document_class, m)?)?;
    m.add_function(wrap_pyfunction!(package_needs, m)?)?;
    m.add_function(wrap_pyfunction!(suggest_layout, m)?)?;
    // Stage R1: the pure text layer.
    m.add_function(wrap_pyfunction!(extract_fences, m)?)?;
    m.add_function(wrap_pyfunction!(figure_env, m)?)?;
    m.add_function(wrap_pyfunction!(resolve_span, m)?)?;
    m.add_function(wrap_pyfunction!(resolve_pos, m)?)?;
    m.add_function(wrap_pyfunction!(weave_fragment, m)?)?;
    m.add_function(wrap_pyfunction!(apply_layout, m)?)?;
    m.add_function(wrap_pyfunction!(layout_report, m)?)?;
    m.add_function(wrap_pyfunction!(fence_to_tikz, m)?)?;
    m.add_function(wrap_pyfunction!(wrap_standalone, m)?)?;
    m.add_function(wrap_pyfunction!(error_with_file, m)?)?;
    m.add_function(wrap_pyfunction!(list_templates, m)?)?;
    m.add_function(wrap_pyfunction!(list_skeletons, m)?)?;
    m.add_function(wrap_pyfunction!(template_path, m)?)?;
    m.add_function(wrap_pyfunction!(template_materialise, m)?)?;
    m.add_function(wrap_pyfunction!(template_presets, m)?)?;
    m.add_function(wrap_pyfunction!(template_preset, m)?)?;
    m.add_function(wrap_pyfunction!(skill_names, m)?)?;
    m.add_function(wrap_pyfunction!(skill_text, m)?)?;
    m.add_function(wrap_pyfunction!(skill_description, m)?)?;
    m.add_function(wrap_pyfunction!(skill_destinations, m)?)?;
    // Stage R3: host I/O — documents, compiler, texenv, presets, skills.
    // The error classes are the crate's (stage R6): `CompileError` and
    // `SkillNotFound` are `create_exception!` types from `src/error.rs`,
    // re-exported by `python/ikat/compile.py` and `python/ikat/skills/`.
    m.add("CompileError", m.py().get_type::<crate::error::CompileError>())?;
    m.add("SkillNotFound", m.py().get_type::<crate::error::SkillNotFound>())?;
    // Stage P2: pdfium's failure class and the three render entry points.
    m.add("PdfiumNotFound", m.py().get_type::<crate::error::PdfiumNotFound>())?;
    m.add_function(wrap_pyfunction!(build_from_paths, m)?)?;
    m.add_function(wrap_pyfunction!(read_template, m)?)?;
    m.add_function(wrap_pyfunction!(read_skeleton, m)?)?;
    m.add_function(wrap_pyfunction!(compile_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(compile_standalone, m)?)?;
    m.add_function(wrap_pyfunction!(load_preset, m)?)?;
    m.add_function(wrap_pyfunction!(tex_for_tectonic, m)?)?;
    m.add_function(wrap_pyfunction!(skills_install, m)?)?;
    m.add_function(wrap_pyfunction!(texenv_needs, m)?)?;
    m.add_function(wrap_pyfunction!(texenv_probe, m)?)?;
    m.add_function(wrap_pyfunction!(texenv_check, m)?)?;
    m.add_function(wrap_pyfunction!(texenv_ensure, m)?)?;
    // The platform's pdfium names, so the Python hosts wire the bundled
    // library into the lookup without a second copy of the vocabulary.
    m.add_function(wrap_pyfunction!(pdfium_library_name, m)?)?;
    m.add_function(wrap_pyfunction!(pdfium_platform_dir, m)?)?;
    // Stage P2: the pdfium render surface (`render` feature; the wheel and
    // `maturin develop` build it, a Python-only test build does not).
    #[cfg(feature = "render")]
    {
        m.add_function(wrap_pyfunction!(render_pages, m)?)?;
        m.add_function(wrap_pyfunction!(render_overview, m)?)?;
        m.add_function(wrap_pyfunction!(parse_page_spec, m)?)?;
    }
    // Stage R4: the CLI, the same `cli::run` the native binary calls.
    #[cfg(all(feature = "python", feature = "cli"))]
    {
        m.add_function(wrap_pyfunction!(cli_main, m)?)?;
        m.add_function(wrap_pyfunction!(cli_spec, m)?)?;
        m.add_function(wrap_pyfunction!(cli_apply_authors, m)?)?;
    }
    // Stage R5: the agent-tool registry — specs, schemas, dispatch.
    m.add_function(wrap_pyfunction!(registry_json, m)?)?;
    m.add_function(wrap_pyfunction!(llm_tool_definitions, m)?)?;
    m.add_function(wrap_pyfunction!(call_tool, m)?)?;
    #[cfg(all(feature = "tectonic", target_os = "linux"))]
    m.add_function(wrap_pyfunction!(compile_tectonic_pdf, m)?)?;
    Ok(())
}
