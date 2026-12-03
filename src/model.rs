//! The document data model: `BuildSpec`, `BuildResult`, `DiagramEntry`
//! and `LocalFigure`.
//!
//! One schema, two faces. The `serde` derives are the JSON that crosses
//! the PyO3 boundary (and what `BuildSpec::to_json` emits); the `python`
//! feature adds the `#[pyclass]` face the Python layer uses, so there is
//! no second description of the model in `python/ikat/`.
//!
//! Rust owns the defaults. The field order below is the JSON key order —
//! `tests/fixtures/port/document_spec.txt` (stage R0) pins it, so keep
//! new fields at the end.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[cfg(feature = "python")]
use pyo3::prelude::*;
#[cfg(feature = "python")]
use pyo3::types::{PyAny, PyDict, PyList, PyType};

// ── defaults (shared by serde, `Default` and the Python constructor) ──

fn d_mode() -> String {
    "precompiled".to_string()
}
fn d_prefix() -> String {
    "figs/tikz/".to_string()
}
fn d_plot_dir() -> String {
    "figs/".to_string()
}
fn d_author() -> String {
    "opticsWolf".to_string()
}
fn d_bib_style() -> String {
    "IEEEtran".to_string()
}
fn d_bib_name() -> String {
    "refs-paper".to_string()
}
fn d_paths() -> Vec<String> {
    ["./", "figs/", "figs/tikz/"].iter().map(|s| s.to_string()).collect()
}

/// The validated `.bib` keyset.
///
/// The old dataclass field took any collection of keys (a `set`, the
/// `list` that `ikat.bib_keys()` returns, a JSON array), in the
/// constructor *and* by assignment. A newtype keeps that leniency in one
/// `FromPyObject`, so the constructor, the setter and `from_dict` agree;
/// Python reads it back as a `set`. It serializes sorted: a set has no
/// order, and the JSON is compared byte-for-byte against R0's fixture.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct KeySet(pub HashSet<String>);

impl Serialize for KeySet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sorted: Vec<&str> = self.0.iter().map(String::as_str).collect();
        sorted.sort();
        sorted.serialize(serializer)
    }
}

impl std::ops::Deref for KeySet {
    type Target = HashSet<String>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<HashSet<String>> for KeySet {
    fn from(keys: HashSet<String>) -> Self {
        Self(keys)
    }
}

impl FromIterator<String> for KeySet {
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

// ── entries ──────────────────────────────────────────────────────────

/// One mermaid fence, in source order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "python", pyclass(module = "ikat._core", eq, from_py_object, get_all, set_all))]
pub struct DiagramEntry {
    /// Registry key (`fig-pipeline`).
    pub key: String,
    /// Figure caption.
    pub caption: String,
    /// `inline` (woven into the body) or `precompiled` (a PDF path).
    #[serde(default = "d_mode")]
    pub mode: String,
    /// Directory the precompiled PDF lives in.
    #[serde(default = "d_prefix")]
    pub path_prefix: String,
}

impl Default for DiagramEntry {
    fn default() -> Self {
        Self {
            key: String::new(),
            caption: String::new(),
            mode: d_mode(),
            path_prefix: d_prefix(),
        }
    }
}

/// One host-verified local figure candidate (0.13.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "python", pyclass(module = "ikat._core", eq, from_py_object, get_all, set_all))]
pub struct LocalFigure {
    /// Raw `(...)` target as written (match key, fragment included).
    pub target: String,
    /// Resolved path to embed (absolute or graphicspath-relative).
    #[serde(default)]
    pub path: String,
    /// `#page=N` fragment (0 = none; explicit user intent).
    #[serde(default)]
    pub page: i64,
    /// Host verdict: embed as a float, or leave for alt-text.
    #[serde(default)]
    pub embed: bool,
    /// Human reason when `embed` is false (noted verbatim once).
    #[serde(default)]
    pub note: String,
}

impl Default for LocalFigure {
    fn default() -> Self {
        Self {
            target: String::new(),
            path: String::new(),
            page: 0,
            embed: false,
            note: String::new(),
        }
    }
}

// ── table specs ──────────────────────────────────────────────────────

/// `%% table` column specs by table ordinal (`"2" → "XXl"`).
///
/// The keys are table indices, and a Python dict may spell them `2` or
/// `"2"`: both mean the same table, so extraction normalises them to
/// decimal strings, which are also the JSON keys `doc.rs` looks up. Being
/// a newtype rather than a bare map keeps that rule in one place — the
/// constructor, the setter and `from_dict` all get it for free — and
/// `Deref` keeps `spec.table_specs.get("2")` working for the weaver.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TableSpecs(pub BTreeMap<String, String>);

impl TableSpecs {
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }
}

impl std::ops::Deref for TableSpecs {
    type Target = BTreeMap<String, String>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for TableSpecs {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl From<BTreeMap<String, String>> for TableSpecs {
    fn from(specs: BTreeMap<String, String>) -> Self {
        Self(specs)
    }
}

impl FromIterator<(String, String)> for TableSpecs {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

// ── the spec ─────────────────────────────────────────────────────────

/// Everything document-specific that `ikat.toml` doesn't cover.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "python", pyclass(module = "ikat._core", eq, from_py_object, get_all, set_all))]
pub struct BuildSpec {
    /// Registered mermaid diagrams, in fence order.
    #[serde(default)]
    pub diagrams: Vec<DiagramEntry>,
    /// `(plot key, caption)` pairs, in insertion order.
    #[serde(default)]
    pub plots: Vec<(String, String)>,
    /// Directory the plot JSON/PDFs live in.
    #[serde(default = "d_plot_dir")]
    pub plot_dir: String,
    /// Table captions in block order.
    #[serde(default)]
    pub table_captions: Vec<String>,
    /// `%% table` column spec by table ordinal (`"2" → "XXl"`).
    #[serde(default)]
    pub table_specs: TableSpecs,
    /// Insert the plot section before the heading that starts with this.
    #[serde(default)]
    pub plot_insert_before: String,
    /// `\thanks{}` line under the title.
    #[serde(default)]
    pub title_thanks: String,
    /// Legacy scalar author (used when `authors` is empty).
    #[serde(default = "d_author")]
    pub author: String,
    /// Full author display names in order; non-empty replaces `author`
    /// in the front matter (M7.10).
    #[serde(default)]
    pub authors: Vec<String>,
    /// Institutes in display order; 1-based rendered marks index into
    /// this list.
    #[serde(default)]
    pub affiliations: Vec<String>,
    /// `author_affils[i]` = 0-based affiliation indices for author `i`;
    /// shorter than `authors` = trailing authors unmarked.
    #[serde(default)]
    pub author_affils: Vec<Vec<i64>>,
    /// Opt-in collapse (M7.10b): when > 0 and the author list is
    /// longer, compose the first `authors_max` names + ", et al."
    /// (IEEE style). 0 = never collapse; full list always honest.
    #[serde(default)]
    pub authors_max: i64,
    /// `\bibliography{}` name (without `.bib`).
    #[serde(default = "d_bib_name")]
    pub bib_name: String,
    /// `\graphicspath{{...}}` entries.
    #[serde(default = "d_paths")]
    pub graphicspaths: Vec<String>,
    /// The validated `.bib` keyset: `\cite` of anything else is an error.
    #[serde(default)]
    pub bib_keys: KeySet,
    /// Literal `.tex` head replacing the generated preamble (file
    /// *content* of `[template] preamble_file`; empty = none).
    #[serde(default)]
    pub preamble_override: String,
    /// Extra preamble lines, appended just before `\begin{document}`.
    #[serde(default)]
    pub preamble_append: Vec<String>,
    /// Whole-document skeleton (file *content* of `[template]`
    /// `skeleton`); mutually exclusive with `preamble_override`.
    /// Empty = level 0/1 path.
    #[serde(default)]
    pub skeleton: String,
    /// `\bibliographystyle` name (publisher templates override it).
    #[serde(default = "d_bib_style")]
    pub bib_style: String,
    /// Per-plot `{k=v}` attrs by plot key (serde default: none).
    #[serde(default)]
    pub plot_attrs: BTreeMap<String, String>,
    /// Local-figure policy (0.13.4): explicit base dir for
    /// `![alt](path)` resolution (default: the md file's parent).
    #[serde(default)]
    pub figure_dir: String,
    /// Host-verified local figures (bridge downloads go here).
    #[serde(default)]
    pub local_figures: Vec<LocalFigure>,
}

impl Default for BuildSpec {
    fn default() -> Self {
        Self {
            diagrams: Vec::new(),
            plots: Vec::new(),
            plot_dir: d_plot_dir(),
            table_captions: Vec::new(),
            table_specs: TableSpecs::new(),
            plot_insert_before: String::new(),
            title_thanks: String::new(),
            author: d_author(),
            authors: Vec::new(),
            affiliations: Vec::new(),
            author_affils: Vec::new(),
            authors_max: 0,
            bib_name: d_bib_name(),
            graphicspaths: d_paths(),
            bib_keys: KeySet::default(),
            preamble_override: String::new(),
            preamble_append: Vec::new(),
            skeleton: String::new(),
            bib_style: d_bib_style(),
            plot_attrs: BTreeMap::new(),
            figure_dir: String::new(),
            local_figures: Vec::new(),
        }
    }
}

impl BuildSpec {
    /// The JSON the Python layer used to build with `json.dumps`: default
    /// separators (`", "` / `": "`), no indentation, keys in field order.
    /// Non-ASCII rides as UTF-8 rather than `\uXXXX` — the only reader is
    /// serde, and `to_dict()` is the lossless Python view.
    pub fn to_json_text(&self) -> String {
        let mut out: Vec<u8> = Vec::new();
        let mut ser = serde_json::Serializer::with_formatter(&mut out, PyJsonFormatter);
        self.serialize(&mut ser)
            .expect("BuildSpec serializes: every field is plain data");
        String::from_utf8(out).expect("serde_json emits UTF-8")
    }
}

/// `json.dumps` default separators, without the indentation.
struct PyJsonFormatter;

impl serde_json::ser::Formatter for PyJsonFormatter {
    fn begin_array_value<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_key<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_value<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
    ) -> std::io::Result<()> {
        writer.write_all(b": ")
    }
}

// ── the result ───────────────────────────────────────────────────────

/// A woven document: the pieces plus the counts the CLI reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "python", pyclass(module = "ikat._core", eq, from_py_object, get_all, set_all))]
pub struct BuildResult {
    pub title: String,
    /// The woven body (before head/front matter).
    pub body: String,
    /// The whole `.tex` document.
    pub tex: String,
    pub n_diagrams: usize,
    pub n_tables: usize,
    /// Weave-time figure auto-adaptations, in fence order (empty when
    /// the manuscript needed nothing or `[layout] auto_adapt = false`).
    /// Notes describe bytes already emitted — reporting never changes
    /// the `.tex`; the CLI prints these to stderr.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Default for BuildResult {
    fn default() -> Self {
        Self {
            title: String::new(),
            body: String::new(),
            tex: String::new(),
            n_diagrams: 0,
            n_tables: 0,
            notes: Vec::new(),
        }
    }
}

// ── validation shared by the Python entry points ─────────────────────

/// `table_specs` keys: the weaver looks a table up by its ordinal as a
/// decimal string. `--spec` JSON and Python dicts may spell it `2` or
/// `"2"`; anything else is a typo, not a key.
pub fn parse_table_key(raw: &str) -> Result<String, String> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "table_specs: key must be a table index, got {raw:?}"
        ));
    }
    raw.parse::<u64>()
        .map(|n| n.to_string())
        .map_err(|_| format!("table_specs: key {raw:?} is out of range"))
}

/// Entry-dict schemas: a misspelt `path_prefix` must not vanish, which
/// is what the dataclass constructor's keyword check used to prevent.
pub const DIAGRAM_KEYS: [&str; 4] = ["key", "caption", "mode", "path_prefix"];
pub const LOCAL_FIGURE_KEYS: [&str; 5] = ["target", "path", "page", "embed", "note"];

/// Keys of an entry dict that the entry type does not know.
pub fn unknown_entry_keys<'a, I>(known: &[&str], given: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    given
        .into_iter()
        .filter(|k| !known.contains(k))
        .map(str::to_string)
        .collect()
}

// ── the PyO3 face ──────────────────────────────────────────────────

// Every field is read and written from Python through
// `#[pyclass(get_all, set_all)]` — the same property surface as the
// per-field `#[pyo3(get, set)]` the dataclasses had, without field
// attributes (a field-level `cfg_attr(feature = "python", pyo3(...))`
// cannot work: the compiler expands it only after `#[pyclass]` has run).
// `table_specs` normalises int/str keys in its `FromPyObject`, so one rule
// covers the constructor, the setter and `from_dict`.

/// `BuildSpec(...)` as the dataclass printed it. Built from `to_dict`, so
/// a field can never be in the repr and missing from the JSON.
#[cfg(feature = "python")]
fn class_repr(class: &str, dict: &Bound<'_, PyDict>) -> PyResult<String> {
    let mut parts: Vec<String> = Vec::with_capacity(dict.len());
    for (key, value) in dict.iter() {
        let key: String = key.extract()?;
        let rendered = value.repr()?;
        parts.push(format!("{key}={}", rendered.to_str()?));
    }
    Ok(format!("{class}({})", parts.join(", ")))
}

/// The keys of a dict, refusing non-string ones (an entry dict is JSON).
#[cfg(feature = "python")]
fn string_keys(dict: &Bound<'_, PyDict>) -> PyResult<Vec<String>> {
    let mut keys = Vec::with_capacity(dict.len());
    for (key, _) in dict.iter() {
        keys.push(
            key.extract::<String>()
                .map_err(|_| pyo3::exceptions::PyTypeError::new_err("entry keys must be strings"))?,
        );
    }
    Ok(keys)
}

#[cfg(feature = "python")]
fn refuse_unknown_keys(
    what: &str,
    known: &[&str],
    dict: &Bound<'_, PyDict>,
) -> PyResult<()> {
    let keys = string_keys(dict)?;
    let unknown = unknown_entry_keys(known, keys.iter().map(String::as_str));
    if unknown.is_empty() {
        return Ok(());
    }
    Err(pyo3::exceptions::PyTypeError::new_err(format!(
        "{what}: unexpected keyword argument {:?}",
        unknown[0]
    )))
}

#[cfg(feature = "python")]
impl<'a, 'py> FromPyObject<'a, 'py> for TableSpecs {
    type Error = PyErr;

    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        let any = obj.to_owned();
        let dict = any.cast::<PyDict>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err(
                "table_specs: expected a dict of table index -> column spec",
            )
        })?;
        let mut specs = TableSpecs::new();
        for (key, spec) in dict.iter() {
            let key = match key.extract::<i64>() {
                Ok(n) => n.to_string(),
                Err(_) => match key.extract::<String>() {
                    Ok(s) => parse_table_key(&s)
                        .map_err(pyo3::exceptions::PyValueError::new_err)?,
                    Err(_) => {
                        return Err(pyo3::exceptions::PyTypeError::new_err(
                            "table_specs: keys are table indices (int or str)",
                        ))
                    }
                },
            };
            specs.insert(key, spec.extract::<String>()?);
        }
        Ok(specs)
    }
}

#[cfg(feature = "python")]
impl<'py> IntoPyObject<'py> for &TableSpecs {
    type Target = PyDict;
    type Output = Bound<'py, PyDict>;
    type Error = PyErr;

    fn into_pyobject(self, py: Python<'py>) -> Result<Self::Output, Self::Error> {
        let dict = PyDict::new(py);
        for (key, spec) in &self.0 {
            dict.set_item(key, spec)?;
        }
        Ok(dict)
    }
}

#[cfg(feature = "python")]
/// `(plot key, caption)` pairs: Python tuples from the API, two-element
/// lists from `--spec` JSON. Both mean the same pair.
fn plot_pairs_from_any(value: &Bound<'_, PyAny>) -> PyResult<Vec<(String, String)>> {
    let mut out = Vec::new();
    for item in value.try_iter()? {
        let item = item?;
        if let Ok(pair) = item.extract::<(String, String)>() {
            out.push(pair);
            continue;
        }
        if let Ok(pair) = item.extract::<Vec<String>>() {
            if let [key, caption] = pair.as_slice() {
                out.push((key.clone(), caption.clone()));
                continue;
            }
        }
        return Err(pyo3::exceptions::PyTypeError::new_err(
            "plots: expected (key, caption) pairs",
        ));
    }
    Ok(out)
}

/// `bib_keys` from any iterable of strings: the old dataclass took a
/// `set`, a `list` (what `ikat.bib_keys()` returns) or a JSON array alike.
/// A bare string is refused rather than split into characters.
#[cfg(feature = "python")]
impl<'a, 'py> FromPyObject<'a, 'py> for KeySet {
    type Error = PyErr;

    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        let any = obj.to_owned();
        if any.is_instance_of::<pyo3::types::PyString>() {
            return Err(pyo3::exceptions::PyTypeError::new_err(
                "bib_keys: expected an iterable of keys, not a string",
            ));
        }
        any.try_iter()?.map(|k| k?.extract::<String>()).collect()
    }
}

/// Read back as a Python `set`, as the dataclass field was.
#[cfg(feature = "python")]
impl<'py> IntoPyObject<'py> for &KeySet {
    type Target = pyo3::types::PySet;
    type Output = Bound<'py, pyo3::types::PySet>;
    type Error = PyErr;

    fn into_pyobject(self, py: Python<'py>) -> Result<Self::Output, Self::Error> {
        pyo3::types::PySet::new(py, self.0.iter())
    }
}

#[cfg(feature = "python")]
fn diagram_entries_from_any(value: &Bound<'_, PyAny>) -> PyResult<Vec<DiagramEntry>> {
    let mut out = Vec::new();
    for item in value.try_iter()? {
        let item = item?;
        if let Ok(entry) = item.extract::<DiagramEntry>() {
            out.push(entry);
        } else if let Ok(dict) = item.cast::<PyDict>() {
            out.push(diagram_entry_from_dict(dict)?);
        } else {
            return Err(pyo3::exceptions::PyTypeError::new_err(
                "diagrams: expected DiagramEntry or dict entries",
            ));
        }
    }
    Ok(out)
}

#[cfg(feature = "python")]
fn diagram_entry_from_dict(dict: &Bound<'_, PyDict>) -> PyResult<DiagramEntry> {
    refuse_unknown_keys("DiagramEntry", &DIAGRAM_KEYS, dict)?;
    let required = |field: &str| -> PyResult<String> {
        dict.get_item(field)?
            .ok_or_else(|| {
                pyo3::exceptions::PyTypeError::new_err(format!(
                    "DiagramEntry: missing required field {field:?}"
                ))
            })?
            .extract()
    };
    let mut entry = DiagramEntry {
        key: required("key")?,
        caption: required("caption")?,
        ..DiagramEntry::default()
    };
    if let Some(v) = dict.get_item("mode")? {
        entry.mode = v.extract()?;
    }
    if let Some(v) = dict.get_item("path_prefix")? {
        entry.path_prefix = v.extract()?;
    }
    Ok(entry)
}

#[cfg(feature = "python")]
fn local_figures_from_any(value: &Bound<'_, PyAny>) -> PyResult<Vec<LocalFigure>> {
    let mut out = Vec::new();
    for item in value.try_iter()? {
        let item = item?;
        if let Ok(figure) = item.extract::<LocalFigure>() {
            out.push(figure);
        } else if let Ok(dict) = item.cast::<PyDict>() {
            out.push(local_figure_from_dict(dict)?);
        } else {
            return Err(pyo3::exceptions::PyTypeError::new_err(
                "local_figures: expected LocalFigure or dict entries",
            ));
        }
    }
    Ok(out)
}

#[cfg(feature = "python")]
fn local_figure_from_dict(dict: &Bound<'_, PyDict>) -> PyResult<LocalFigure> {
    refuse_unknown_keys("LocalFigure", &LOCAL_FIGURE_KEYS, dict)?;
    let mut figure = LocalFigure {
        target: dict
            .get_item("target")?
            .ok_or_else(|| {
                pyo3::exceptions::PyTypeError::new_err(
                    "LocalFigure: missing required field \"target\"",
                )
            })?
            .extract()?,
        ..LocalFigure::default()
    };
    if let Some(v) = dict.get_item("path")? {
        figure.path = v.extract()?;
    }
    if let Some(v) = dict.get_item("page")? {
        figure.page = v.extract()?;
    }
    if let Some(v) = dict.get_item("embed")? {
        figure.embed = v.extract()?;
    }
    if let Some(v) = dict.get_item("note")? {
        figure.note = v.extract()?;
    }
    Ok(figure)
}

#[cfg(feature = "python")]
#[pymethods]
impl DiagramEntry {
    #[new]
    #[pyo3(signature = (key, caption, mode=None, path_prefix=None))]
    fn new(key: String, caption: String, mode: Option<String>, path_prefix: Option<String>) -> Self {
        Self {
            key,
            caption,
            mode: mode.unwrap_or_else(d_mode),
            path_prefix: path_prefix.unwrap_or_else(d_prefix),
        }
    }

    /// Plain-data view: exactly what `to_json` would encode for this entry.
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        dict.set_item("key", &self.key)?;
        dict.set_item("caption", &self.caption)?;
        dict.set_item("mode", &self.mode)?;
        dict.set_item("path_prefix", &self.path_prefix)?;
        Ok(dict)
    }

    #[classmethod]
    #[pyo3(name = "from_dict")]
    fn from_dict_py(_cls: &Bound<'_, PyType>, raw: &Bound<'_, PyAny>) -> PyResult<Self> {
        let dict = raw.cast::<PyDict>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err("DiagramEntry.from_dict: expected a dict")
        })?;
        diagram_entry_from_dict(dict)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        class_repr("DiagramEntry", &self.to_dict(py)?)
    }
}

#[cfg(feature = "python")]
#[pymethods]
impl LocalFigure {
    #[new]
    #[pyo3(signature = (target, path=None, page=None, embed=None, note=None))]
    fn new(
        target: String,
        path: Option<String>,
        page: Option<i64>,
        embed: Option<bool>,
        note: Option<String>,
    ) -> Self {
        let defaults = LocalFigure::default();
        Self {
            target,
            path: path.unwrap_or(defaults.path),
            page: page.unwrap_or(defaults.page),
            embed: embed.unwrap_or(defaults.embed),
            note: note.unwrap_or(defaults.note),
        }
    }

    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        dict.set_item("target", &self.target)?;
        dict.set_item("path", &self.path)?;
        dict.set_item("page", self.page)?;
        dict.set_item("embed", self.embed)?;
        dict.set_item("note", &self.note)?;
        Ok(dict)
    }

    #[classmethod]
    #[pyo3(name = "from_dict")]
    fn from_dict_py(_cls: &Bound<'_, PyType>, raw: &Bound<'_, PyAny>) -> PyResult<Self> {
        let dict = raw.cast::<PyDict>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err("LocalFigure.from_dict: expected a dict")
        })?;
        local_figure_from_dict(dict)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        class_repr("LocalFigure", &self.to_dict(py)?)
    }
}

#[cfg(feature = "python")]
#[pymethods]
impl BuildResult {
    #[new]
    #[pyo3(signature = (title, body, tex, n_diagrams, n_tables, notes=None))]
    fn new(
        title: String,
        body: String,
        tex: String,
        n_diagrams: usize,
        n_tables: usize,
        notes: Option<Vec<String>>,
    ) -> Self {
        Self {
            title,
            body,
            tex,
            n_diagrams,
            n_tables,
            notes: notes.unwrap_or_default(),
        }
    }

    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        dict.set_item("title", &self.title)?;
        dict.set_item("body", &self.body)?;
        dict.set_item("tex", &self.tex)?;
        dict.set_item("n_diagrams", self.n_diagrams)?;
        dict.set_item("n_tables", self.n_tables)?;
        dict.set_item("notes", &self.notes)?;
        Ok(dict)
    }

    #[classmethod]
    #[pyo3(name = "from_dict")]
    fn from_dict_py(_cls: &Bound<'_, PyType>, raw: &Bound<'_, PyAny>) -> PyResult<Self> {
        let dict = raw.cast::<PyDict>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err("BuildResult.from_dict: expected a dict")
        })?;
        let required = |field: &str| -> PyResult<Bound<'_, PyAny>> {
            dict.get_item(field)?.ok_or_else(|| {
                pyo3::exceptions::PyTypeError::new_err(format!(
                    "BuildResult: missing required field {field:?}"
                ))
            })
        };
        let mut result = BuildResult {
            title: required("title")?.extract()?,
            body: required("body")?.extract()?,
            tex: required("tex")?.extract()?,
            n_diagrams: required("n_diagrams")?.extract()?,
            n_tables: required("n_tables")?.extract()?,
            notes: Vec::new(),
        };
        if let Some(v) = dict.get_item("notes")? {
            result.notes = v.extract()?;
        }
        Ok(result)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        class_repr("BuildResult", &self.to_dict(py)?)
    }
}

#[cfg(feature = "python")]
#[pymethods]
impl BuildSpec {
    #[new]
    #[pyo3(signature = (
        diagrams=None, plots=None, plot_dir=None, table_captions=None, table_specs=None,
        plot_insert_before=None, title_thanks=None, author=None, authors=None,
        affiliations=None, author_affils=None, authors_max=None, bib_name=None,
        graphicspaths=None, bib_keys=None, preamble_override=None, preamble_append=None,
        skeleton=None, bib_style=None, plot_attrs=None, figure_dir=None, local_figures=None
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        // `DiagramEntry`/`LocalFigure` objects *or* plain dicts, as the
        // old dataclass took them (`tests/test_paper.py` passes dicts
        // straight from `ikat-spec.json`).
        diagrams: Option<&Bound<'_, PyAny>>,
        plots: Option<&Bound<'_, PyAny>>,
        plot_dir: Option<String>,
        table_captions: Option<Vec<String>>,
        table_specs: Option<TableSpecs>,
        plot_insert_before: Option<String>,
        title_thanks: Option<String>,
        author: Option<String>,
        authors: Option<Vec<String>>,
        affiliations: Option<Vec<String>>,
        author_affils: Option<Vec<Vec<i64>>>,
        authors_max: Option<i64>,
        bib_name: Option<String>,
        graphicspaths: Option<Vec<String>>,
        bib_keys: Option<KeySet>,
        preamble_override: Option<String>,
        preamble_append: Option<Vec<String>>,
        skeleton: Option<String>,
        bib_style: Option<String>,
        plot_attrs: Option<BTreeMap<String, String>>,
        figure_dir: Option<String>,
        local_figures: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let defaults = BuildSpec::default();
        Ok(Self {
            diagrams: match diagrams {
                Some(value) => diagram_entries_from_any(value)?,
                None => Vec::new(),
            },
            plots: match plots {
                Some(value) => plot_pairs_from_any(value)?,
                None => Vec::new(),
            },
            plot_dir: plot_dir.unwrap_or(defaults.plot_dir),
            table_captions: table_captions.unwrap_or_default(),
            table_specs: table_specs.unwrap_or_default(),
            plot_insert_before: plot_insert_before.unwrap_or(defaults.plot_insert_before),
            title_thanks: title_thanks.unwrap_or(defaults.title_thanks),
            author: author.unwrap_or(defaults.author),
            authors: authors.unwrap_or_default(),
            affiliations: affiliations.unwrap_or_default(),
            author_affils: author_affils.unwrap_or_default(),
            authors_max: authors_max.unwrap_or(defaults.authors_max),
            bib_name: bib_name.unwrap_or(defaults.bib_name),
            graphicspaths: graphicspaths.unwrap_or(defaults.graphicspaths),
            bib_keys: bib_keys.unwrap_or_default(),
            preamble_override: preamble_override.unwrap_or(defaults.preamble_override),
            preamble_append: preamble_append.unwrap_or_default(),
            skeleton: skeleton.unwrap_or(defaults.skeleton),
            bib_style: bib_style.unwrap_or(defaults.bib_style),
            plot_attrs: plot_attrs.unwrap_or_default(),
            figure_dir: figure_dir.unwrap_or(defaults.figure_dir),
            local_figures: match local_figures {
                Some(value) => local_figures_from_any(value)?,
                None => Vec::new(),
            },
        })
    }

    /// Plain-data view: `json.loads(spec.to_json())`, in field order.
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        let diagrams = PyList::empty(py);
        for entry in &self.diagrams {
            diagrams.append(entry.to_dict(py)?)?;
        }
        dict.set_item("diagrams", diagrams)?;
        let plots = PyList::empty(py);
        for (key, caption) in &self.plots {
            plots.append((key, caption))?;
        }
        dict.set_item("plots", plots)?;
        dict.set_item("plot_dir", &self.plot_dir)?;
        dict.set_item("table_captions", &self.table_captions)?;
        dict.set_item("table_specs", &self.table_specs)?;
        dict.set_item("plot_insert_before", &self.plot_insert_before)?;
        dict.set_item("title_thanks", &self.title_thanks)?;
        dict.set_item("author", &self.author)?;
        dict.set_item("authors", &self.authors)?;
        dict.set_item("affiliations", &self.affiliations)?;
        dict.set_item("author_affils", &self.author_affils)?;
        dict.set_item("authors_max", self.authors_max)?;
        dict.set_item("bib_name", &self.bib_name)?;
        dict.set_item("graphicspaths", &self.graphicspaths)?;
        let keys = PyList::empty(py);
        let mut sorted: Vec<&str> = self.bib_keys.iter().map(String::as_str).collect();
        sorted.sort();
        for key in sorted {
            keys.append(key)?;
        }
        dict.set_item("bib_keys", keys)?;
        dict.set_item("preamble_override", &self.preamble_override)?;
        dict.set_item("preamble_append", &self.preamble_append)?;
        dict.set_item("skeleton", &self.skeleton)?;
        dict.set_item("bib_style", &self.bib_style)?;
        let attrs = PyDict::new(py);
        for (key, value) in &self.plot_attrs {
            attrs.set_item(key, value)?;
        }
        dict.set_item("plot_attrs", attrs)?;
        dict.set_item("figure_dir", &self.figure_dir)?;
        let figures = PyList::empty(py);
        for figure in &self.local_figures {
            figures.append(figure.to_dict(py)?)?;
        }
        dict.set_item("local_figures", figures)?;
        Ok(dict)
    }

    /// `BuildSpec` from a plain dict (`--spec` JSON, MCP `spec_json`).
    /// Unknown *top-level* keys are ignored (a spec may carry more than
    /// one consumer needs); unknown *entry* keys are refused, because a
    /// misspelt field would otherwise vanish without a word.
    #[classmethod]
    #[pyo3(name = "from_dict")]
    fn from_dict_py(_cls: &Bound<'_, PyType>, raw: &Bound<'_, PyAny>) -> PyResult<Self> {
        let dict = raw.cast::<PyDict>().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err("BuildSpec.from_dict: expected a dict")
        })?;
        let mut spec = BuildSpec::default();
        if let Some(v) = dict.get_item("diagrams")? {
            spec.diagrams = diagram_entries_from_any(&v)?;
        }
        if let Some(v) = dict.get_item("plots")? {
            spec.plots = plot_pairs_from_any(&v)?;
        }
        if let Some(v) = dict.get_item("plot_dir")? {
            spec.plot_dir = v.extract()?;
        }
        if let Some(v) = dict.get_item("table_captions")? {
            spec.table_captions = v.extract()?;
        }
        if let Some(v) = dict.get_item("table_specs")? {
            spec.table_specs = v.extract()?;
        }
        if let Some(v) = dict.get_item("plot_insert_before")? {
            spec.plot_insert_before = v.extract()?;
        }
        if let Some(v) = dict.get_item("title_thanks")? {
            spec.title_thanks = v.extract()?;
        }
        if let Some(v) = dict.get_item("author")? {
            spec.author = v.extract()?;
        }
        if let Some(v) = dict.get_item("authors")? {
            spec.authors = v.extract()?;
        }
        if let Some(v) = dict.get_item("affiliations")? {
            spec.affiliations = v.extract()?;
        }
        if let Some(v) = dict.get_item("author_affils")? {
            spec.author_affils = v.extract()?;
        }
        if let Some(v) = dict.get_item("authors_max")? {
            spec.authors_max = v.extract()?;
        }
        if let Some(v) = dict.get_item("bib_name")? {
            spec.bib_name = v.extract()?;
        }
        if let Some(v) = dict.get_item("graphicspaths")? {
            spec.graphicspaths = v.extract()?;
        }
        if let Some(v) = dict.get_item("bib_keys")? {
            // A JSON array (what `to_dict` and `--spec` carry) or a real
            // Python set (what the API hands over): both are the keyset.
            spec.bib_keys = v.extract()?;
        }
        if let Some(v) = dict.get_item("preamble_override")? {
            spec.preamble_override = v.extract()?;
        }
        if let Some(v) = dict.get_item("preamble_append")? {
            spec.preamble_append = v.extract()?;
        }
        if let Some(v) = dict.get_item("skeleton")? {
            spec.skeleton = v.extract()?;
        }
        if let Some(v) = dict.get_item("bib_style")? {
            spec.bib_style = v.extract()?;
        }
        if let Some(v) = dict.get_item("plot_attrs")? {
            spec.plot_attrs = v.extract()?;
        }
        if let Some(v) = dict.get_item("figure_dir")? {
            spec.figure_dir = v.extract()?;
        }
        if let Some(v) = dict.get_item("local_figures")? {
            spec.local_figures = local_figures_from_any(&v)?;
        }
        Ok(spec)
    }

    /// The JSON that crosses the PyO3 boundary (`json.dumps` shape).
    fn to_json(&self) -> String {
        self.to_json_text()
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let dict = self.to_dict(py)?;
        // Entries keep their class in the repr, the way the dataclasses
        // printed them.
        let diagrams = PyList::empty(py);
        for entry in &self.diagrams {
            diagrams.append(Py::new(py, entry.clone())?)?;
        }
        dict.set_item("diagrams", diagrams)?;
        let figures = PyList::empty(py);
        for figure in &self.local_figures {
            figures.append(Py::new(py, figure.clone())?)?;
        }
        dict.set_item("local_figures", figures)?;
        class_repr("BuildSpec", &dict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spec `tests/fixtures/port/generate.py` builds with every field
    /// non-default; its JSON is `document_spec.txt`'s first line.
    fn full_spec() -> BuildSpec {
        BuildSpec {
            diagrams: vec![
                DiagramEntry {
                    key: "fig-a".into(),
                    caption: "A caption.".into(),
                    mode: "inline".into(),
                    path_prefix: "figs/tikz/".into(),
                },
                DiagramEntry {
                    key: "fig-b".into(),
                    caption: "B caption.".into(),
                    ..DiagramEntry::default()
                },
            ],
            plots: vec![("fig-p".into(), "P caption.".into())],
            plot_dir: "figs/plots/".into(),
            table_captions: vec!["T one.".into(), "T two.".into()],
            table_specs: [("0", "l"), ("2", "XXl")]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            plot_insert_before: "%% plots here".into(),
            title_thanks: "Thanks to the reviewers.".into(),
            author: "A. Author".into(),
            authors: vec!["A. Author".into(), "B. Author".into()],
            affiliations: vec!["Inst A".into(), "Inst B".into()],
            author_affils: vec![vec![1], vec![2]],
            authors_max: 2,
            bib_name: "refs-demo".into(),
            graphicspaths: vec!["./".into(), "figs/".into()],
            bib_keys: ["zkey", "akey"].iter().map(|s| s.to_string()).collect(),
            preamble_override: "% override head".into(),
            preamble_append: vec!["% one".into(), "% two".into()],
            skeleton: String::new(),
            bib_style: "plain".into(),
            plot_attrs: [("fig-p", "span=wide")]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            figure_dir: "figs".into(),
            local_figures: vec![
                LocalFigure {
                    target: "x.pdf".into(),
                    path: "figs/x.pdf".into(),
                    page: 2,
                    embed: true,
                    note: String::new(),
                },
                LocalFigure {
                    target: "gone.png".into(),
                    note: "not found".into(),
                    ..LocalFigure::default()
                },
            ],
        }
    }

    /// `document_spec.txt`, line 1 — the Python dataclass's `to_json`.
    const FULL_SPEC_JSON: &str = concat!(
        r#"{"diagrams": [{"key": "fig-a", "caption": "A caption.", "mode": "inline", "path_prefix": "figs/tikz/"}, {"key": "fig-b", "caption": "B caption.", "mode": "precompiled", "path_prefix": "figs/tikz/"}], "plots": [["fig-p", "P caption."]], "plot_dir": "figs/plots/", "table_captions": ["T one.", "T two."], "table_specs": {"0": "l", "2": "XXl"}, "plot_insert_before": "%% plots here", "title_thanks": "Thanks to the reviewers.", "author": "A. Author", "authors": ["A. Author", "B. Author"], "affiliations": ["Inst A", "Inst B"], "author_affils": [[1], [2]], "authors_max": 2, "bib_name": "refs-demo", "graphicspaths": ["./", "figs/"], "bib_keys": ["akey", "zkey"], "preamble_override": "% override head", "preamble_append": ["% one", "% two"], "skeleton": "", "bib_style": "plain", "plot_attrs": {"fig-p": "span=wide"}, "figure_dir": "figs", "local_figures": [{"target": "x.pdf", "path": "figs/x.pdf", "page": 2, "embed": true, "note": ""}, {"target": "gone.png", "path": "", "page": 0, "embed": false, "note": "not found"}]}"#
    );

    /// `document_spec.txt`, last line — `BuildSpec()` defaults.
    const DEFAULT_SPEC_JSON: &str = concat!(
        r#"{"diagrams": [], "plots": [], "plot_dir": "figs/", "table_captions": [], "table_specs": {}, "plot_insert_before": "", "title_thanks": "", "author": "opticsWolf", "authors": [], "affiliations": [], "author_affils": [], "authors_max": 0, "bib_name": "refs-paper", "graphicspaths": ["./", "figs/", "figs/tikz/"], "bib_keys": [], "preamble_override": "", "preamble_append": [], "skeleton": "", "bib_style": "IEEEtran", "plot_attrs": {}, "figure_dir": "", "local_figures": []}"#
    );

    #[test]
    fn defaults_match_the_python_dataclass() {
        let spec = BuildSpec::default();
        assert_eq!(spec.plot_dir, "figs/");
        assert_eq!(spec.author, "opticsWolf");
        assert_eq!(spec.bib_name, "refs-paper");
        assert_eq!(spec.bib_style, "IEEEtran");
        assert_eq!(spec.graphicspaths, vec!["./", "figs/", "figs/tikz/"]);
        assert_eq!(spec.authors_max, 0);
        assert!(spec.diagrams.is_empty() && spec.local_figures.is_empty());
        assert!(spec.table_specs.is_empty() && spec.plot_attrs.is_empty());
        assert!(spec.bib_keys.is_empty());
        assert_eq!(spec.figure_dir, "");
        assert_eq!(spec.to_json_text(), DEFAULT_SPEC_JSON);
    }

    #[test]
    fn json_text_matches_the_frozen_oracle() {
        assert_eq!(full_spec().to_json_text(), FULL_SPEC_JSON);
    }

    #[test]
    fn serde_roundtrip_preserves_every_field() {
        let spec = full_spec();
        let back: BuildSpec = serde_json::from_str(&spec.to_json_text()).unwrap();
        assert_eq!(back, spec);
        assert_eq!(back.to_json_text(), spec.to_json_text());
    }

    #[test]
    fn missing_json_keys_take_defaults() {
        let spec: BuildSpec = serde_json::from_str(r#"{"diagrams": []}"#).unwrap();
        assert_eq!(spec, BuildSpec::default());
        // Entry defaults survive a partial entry, as serde always did.
        let entry: DiagramEntry =
            serde_json::from_str(r#"{"key": "k", "caption": "C."}"#).unwrap();
        assert_eq!(entry.mode, "precompiled");
        assert_eq!(entry.path_prefix, "figs/tikz/");
        let figure: LocalFigure = serde_json::from_str(r#"{"target": "t.png"}"#).unwrap();
        assert_eq!(figure.path, "");
        assert_eq!(figure.page, 0);
        assert!(!figure.embed);
        assert_eq!(figure.note, "");
    }

    #[test]
    fn unknown_json_keys_are_ignored() {
        // `spec_from_dict` always ignored top-level keys it did not own.
        let spec: BuildSpec =
            serde_json::from_str(r#"{"author": "A", "bogus": 1, "another": [2]}"#).unwrap();
        assert_eq!(spec.author, "A");
        assert_eq!(spec.bib_name, "refs-paper");
    }

    #[test]
    fn wrong_field_types_are_rejected() {
        assert!(serde_json::from_str::<BuildSpec>(r#"{"authors_max": "two"}"#).is_err());
        assert!(serde_json::from_str::<BuildSpec>(r#"{"diagrams": "fig-a"}"#).is_err());
        assert!(serde_json::from_str::<BuildSpec>(r#"{"bib_keys": {"a": 1}}"#).is_err());
    }

    #[test]
    fn table_keys_are_canonicalised_and_validated() {
        assert_eq!(parse_table_key("0").unwrap(), "0");
        assert_eq!(parse_table_key("12").unwrap(), "12");
        assert_eq!(parse_table_key("03").unwrap(), "3");
        for bad in ["", "x", "-1", "2.0", "1 "] {
            assert!(parse_table_key(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn unknown_entry_keys_are_reported_in_order() {
        let unknown = unknown_entry_keys(
            &DIAGRAM_KEYS,
            ["caption", "bogus", "key", "typo"].into_iter(),
        );
        assert_eq!(unknown, vec!["bogus".to_string(), "typo".to_string()]);
        assert!(unknown_entry_keys(&LOCAL_FIGURE_KEYS, ["target", "note"].into_iter()).is_empty());
    }
}
