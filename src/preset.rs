//! Benchmark-JSON preset loader: JSON in, `tikzpicture` out.
//!
//! The schema wraps what `examples/ikat-paper/build.py` already
//! assembles by hand (series names, values, min/max whiskers,
//! optional refline, footnote) — no new schema invented, so the
//! showcase figures must round-trip byte-identical through here.
//! Since stage R3 the file probe and the read live here too
//! (`load_preset`): a preset path is host I/O like any other.

use serde::Deserialize;

use crate::plot::{self, LegendPos, PlotWidth};

/// One preset document. Kind-specific fields are all optional at
/// the type level so a missing one yields a serde error naming the
/// key; semantic checks (rectangular, ordered, non-empty) run in
/// `validate` with file-agnostic messages (the caller prepends the
/// origin — Rust never sees paths).
#[derive(Deserialize)]
struct Preset {
    kind: String,
    title: String,
    ylabel: String,
    #[serde(default)]
    legend: String,
    /// Axis width as a fraction of `\linewidth` (absent = fill the
    /// space the float gives, label room reserved inside it).
    #[serde(default)]
    width: Option<f64>,
    #[serde(default)]
    footnote: Option<String>,
    // bar
    #[serde(default)]
    log_y: bool,
    #[serde(default)]
    group_labels: Vec<String>,
    #[serde(default)]
    series_names: Vec<String>,
    #[serde(default)]
    values: Vec<Vec<f64>>,
    #[serde(default)]
    mins: Vec<Vec<f64>>,
    #[serde(default)]
    maxs: Vec<Vec<f64>>,
    #[serde(default)]
    refline: Option<(f64, f64, f64, String)>,
    // line
    #[serde(default)]
    xlabel: String,
    #[serde(default)]
    xs: Vec<f64>,
    #[serde(default)]
    yss: Vec<Vec<f64>>,
    #[serde(default)]
    errs: Vec<Vec<f64>>,
}

fn esc_prose(s: &str) -> String {
    s.replace('&', "\\&")
        .replace('%', "\\%")
        .replace('#', "\\#")
        .replace('_', "\\_")
}

fn with_footnote(
    mut tikz: String,
    footnote: &Option<String>,
    width: PlotWidth,
) -> Result<String, crate::error::Error> {
    let Some(f) = footnote else { return Ok(tikz) };
    // Unicode gate (probe #2): footnotes reach TeX verbatim.
    crate::unicode::check_data(f)?;
    // Combining folds + precomposed extras (probe follow-up).
    let prose = crate::unicode::transliterate_extra(&esc_prose(f)).into_owned();
    // Inside the picture, as a node: a note appended after
    // `\end{tikzpicture}` is cropped away by the standalone
    // `preview` build every plot goes through, and when it survives
    // it lands a whole paragraph below the axis instead of a gap
    // under the tick labels (`plot::note_node`).
    let close = tikz
        .rfind("\\end{tikzpicture}")
        .ok_or_else(|| crate::error::Error::data("preset: emitter output has no tikzpicture", String::new()))?;
    tikz.insert_str(close, &plot::note_node(width, &prose));
    Ok(tikz)
}

/// Parse preset JSON and emit the `tikzpicture`. Errors name the
/// offending key/value, never a bare serde dump.
pub fn preset_to_tikz(src: &str) -> Result<String, crate::error::Error> {
    use crate::error::Error;
    let p: Preset =
        serde_json::from_str(src).map_err(|e| Error::data(format!("preset: {e}"), String::new()))?;
    let legend_src = if p.legend.is_empty() { "auto" } else { &p.legend };
    let legend = LegendPos::parse(legend_src).map_err(|e| Error {
            msg: format!("preset legend: {}", e.msg),
            ..e
        })?;
    let width = match p.width {
        Some(f) => PlotWidth::from_frac(f).map_err(|e| Error {
            msg: format!("preset width: {}", e.msg),
            ..e
        })?,
        None => PlotWidth::FILL,
    };
    match p.kind.as_str() {
        "bar" => {
            if p.group_labels.is_empty() || p.series_names.is_empty() {
                return Err(Error::data("preset bar: no group_labels or no series_names", String::new()));
            }
            let (ng, ns) = (p.group_labels.len(), p.series_names.len());
            for (tag, t) in [("values", &p.values), ("mins", &p.mins), ("maxs", &p.maxs)] {
                if t.len() != ns || t.iter().any(|col| col.len() != ng) {
                    return Err(Error::data(
                    format!("preset bar: ragged {tag}"),
                    format!("{tag} shapes {:?}", t.iter().map(|c| c.len()).collect::<Vec<_>>()),
                ));
                }
            }
            for s in 0..ns {
                for i in 0..ng {
                    if !(p.mins[s][i] <= p.values[s][i] && p.values[s][i] <= p.maxs[s][i]) {
                        return Err(Error::data(
                            format!(
                                "preset bar: series {} group {i}: min > value or value > max",
                                p.series_names[s]
                            ),
                            format!(
                                "min={} value={} max={}",
                                p.mins[s][i], p.values[s][i], p.maxs[s][i]
                            ),
                        ));
                    }
                }
            }
            let tikz = plot::barchart(
                &p.title,
                &p.ylabel,
                p.log_y,
                &p.group_labels,
                &p.series_names,
                &p.values,
                &p.mins,
                &p.maxs,
                p.refline,
                legend,
                width,
            )?;
            Ok(with_footnote(tikz, &p.footnote, width)?)
        }
        "line" => {
            if p.xs.is_empty() || p.series_names.is_empty() {
                return Err(Error::data("preset line: no xs or no series_names", String::new()));
            }
            if p.series_names.len() != p.yss.len() || p.series_names.len() != p.errs.len() {
                return Err(Error::data(
                "preset line: series_names/yss/errs length mismatch",
                format!(
                    "names={} yss={} errs={}",
                    p.series_names.len(),
                    p.yss.len(),
                    p.errs.len()
                ),
            ));
            }
            for w in 1..p.xs.len() {
                if !(p.xs[w] > p.xs[w - 1]) {
                    return Err(Error::data(
                "preset line: xs not strictly increasing",
                format!("xs[{w}]={} <= xs[{}]={}", p.xs[w], w - 1, p.xs[w - 1]),
            ));
                }
            }
            let series: Vec<(&str, Vec<f64>, Vec<f64>)> = p
                .series_names
                .iter()
                .zip(p.yss.iter())
                .zip(p.errs.iter())
                .map(|((n, y), e)| (n.as_str(), y.clone(), e.clone()))
                .collect();
            for (name, ys, es) in &series {
                if ys.len() != p.xs.len() || es.len() != p.xs.len() {
                    return Err(Error::data(
                        format!("preset line: ragged series {name}"),
                        format!("ys={} es={} xs={}", ys.len(), es.len(), p.xs.len()),
                    ));
                }
            }
            let tikz =
                plot::lineplot(&p.title, &p.xlabel, &p.ylabel, &p.xs, &series, legend, width)?;
            Ok(with_footnote(tikz, &p.footnote, width)?)
        }
        other => Err(Error::data(
            format!("preset: kind must be bar|line, got {other:?}"),
            other.to_string(),
        )),
    }
}

/// Render a preset given as a file path or as raw JSON.
///
/// A string that names an existing file is read as a file; anything else
/// is parsed as JSON source. The probe never raises (a 300-char JSON
/// string is longer than `NAME_MAX`, so POSIX answers ENAMETOOLONG where
/// Windows just answers false — both mean "source"). Errors name the
/// origin: the normalised path, or `<preset>`.
pub fn load_preset(path_or_src: &str) -> Result<String, String> {
    let path = std::path::Path::new(path_or_src);
    let is_file = path.is_file();
    let (src, origin) = if is_file {
        let text = crate::document::read_text(path).map_err(|e| e.to_string())?;
        (text, crate::document::path_str(path))
    } else {
        (path_or_src.to_string(), "<preset>".to_string())
    };
    preset_to_tikz(&src).map_err(|e| format!("preset {origin}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar_src() -> String {
        serde_json::json!({
            "kind": "bar", "title": "t", "ylabel": "y",
            "group_labels": ["a", "b"], "series_names": ["s"],
            "values": [[1.0, 2.0]], "mins": [[0.5, 1.5]], "maxs": [[1.5, 2.5]],
        })
        .to_string()
    }

    #[test]
    fn bar_valid_golden() {
        let got = preset_to_tikz(&bar_src()).unwrap();
        assert!(got.contains("\\begin{axis}"));
        assert!(got.contains("(1,1 )"));
        assert!(got.contains("\\addlegendentry{s}"));
    }

    #[test]
    fn line_valid_golden() {
        let src = serde_json::json!({
            "kind": "line", "title": "t", "xlabel": "x", "ylabel": "y",
            "xs": [1.0, 2.0], "series_names": ["s"],
            "yss": [[3.0, 4.0]], "errs": [[0.1, 0.2]],
        })
        .to_string();
        let got = preset_to_tikz(&src).unwrap();
        assert!(got.contains("(2,4) +- (0,0.2)"));
    }

    #[test]
    fn bar_ragged_fails() {
        let mut v: serde_json::Value = serde_json::from_str(&bar_src()).unwrap();
        v["values"] = serde_json::json!([[1.0]]);
        let err = preset_to_tikz(&v.to_string()).unwrap_err();
        assert!(err.msg.contains("ragged values"), "{err}");
    }

    #[test]
    fn bar_min_above_value_fails() {
        let mut v: serde_json::Value = serde_json::from_str(&bar_src()).unwrap();
        v["mins"] = serde_json::json!([[5.0, 1.5]]);
        let err = preset_to_tikz(&v.to_string()).unwrap_err();
        assert!(err.msg.contains("min > value"), "{err}");
    }

    #[test]
    fn missing_key_names_it() {
        let mut v: serde_json::Value = serde_json::from_str(&bar_src()).unwrap();
        v.as_object_mut().unwrap().remove("title");
        let err = preset_to_tikz(&v.to_string()).unwrap_err();
        assert!(err.msg.contains("title"), "{err}");
    }

    #[test]
    fn bad_kind_names_set() {
        let mut v: serde_json::Value = serde_json::from_str(&bar_src()).unwrap();
        v["kind"] = serde_json::json!("pie");
        let err = preset_to_tikz(&v.to_string()).unwrap_err();
        assert!(err.msg.contains("bar|line"), "{err}");
    }

    #[test]
    fn empty_names_fail() {
        let mut v: serde_json::Value = serde_json::from_str(&bar_src()).unwrap();
        v["series_names"] = serde_json::json!([]);
        let err = preset_to_tikz(&v.to_string()).unwrap_err();
        assert!(err.msg.contains("no group_labels or no series_names"), "{err}");
    }

    #[test]
    fn footnote_lands_inside_the_picture() {
        let mut v: serde_json::Value = serde_json::from_str(&bar_src()).unwrap();
        v["footnote"] = serde_json::json!("source: build.py & grep");
        let got = preset_to_tikz(&v.to_string()).unwrap();
        // A note appended after `\end{tikzpicture}` is cropped away by
        // the standalone `preview` build and lands a paragraph below
        // the axis when it survives: it is a node inside the picture,
        // at the caption size, near-black, 3pt under the tick labels.
        assert!(
            got.contains("\\node[anchor=north west,align=left,font=\\footnotesize,text=black!85"),
            "{got}"
        );
        assert!(got.contains("yshift=-3pt"), "{got}");
        assert!(got.contains("{source: build.py \\& grep};"), "{got}");
        assert!(
            got.find("source: build.py").unwrap() < got.find("\\end{tikzpicture}").unwrap(),
            "note inside the picture: {got}"
        );
    }

    #[test]
    fn width_key_rides_the_axis_and_the_note() {
        let mut v: serde_json::Value = serde_json::from_str(&bar_src()).unwrap();
        v["footnote"] = serde_json::json!("note");
        let fill = preset_to_tikz(&v.to_string()).unwrap();
        assert!(fill.contains("width=\\linewidth, ymin="), "{fill}");
        assert!(fill.contains("text width=\\linewidth"), "{fill}");
        v["width"] = serde_json::json!(0.8);
        let narrow = preset_to_tikz(&v.to_string()).unwrap();
        assert!(narrow.contains("width=0.8\\linewidth,"), "{narrow}");
        assert!(narrow.contains("text width=0.8\\linewidth"), "{narrow}");
        v["width"] = serde_json::json!(1.4);
        let err = preset_to_tikz(&v.to_string()).unwrap_err();
        assert!(err.msg.contains("preset width"), "names the key: {err}");
        assert!(err.msg.contains("fraction of \\linewidth"), "{err}");
    }
}
