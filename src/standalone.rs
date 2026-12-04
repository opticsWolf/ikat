//! Standalone figures (stage R1): one fence's TikZ → the minimal
//! arXiv-safe document.
//!
//! A standalone figure is a picture, not a float: no caption, no
//! label, no bibliography — `\documentclass[tikz,border=5pt]{standalone}`
//! (the house style the staged paper figures already use) plus the
//! packages `doc::tex_requirements` computes. The `tikz` class option
//! loads TikZ itself, so only its library line survives from the
//! TikZ pair; pgfplots is added when the body has an `axis`.
//!
//! `compile_standalone` (mkdir + write + compile) is host file I/O and
//! moved here in stage R3 with the rest of the compiler driver.

/// Render one fence body by language: `mermaid` or `chart` (preset
/// JSON, or a path to a preset file).
///
/// R1 dropped the path branch by mistake: `preset.load_preset` reads a
/// body that names an existing file, and a `chart` fence has always
/// taken the same input. `preset::load_preset` owns that rule, so this
/// is one call, not a second copy.
pub fn fence_to_tikz(lang: &str, body: &str) -> Result<String, String> {
    match lang {
        "mermaid" => crate::mermaid::flowchart_to_tikz(body, 1)
            .map_err(|e| format!("mermaid fence: {e}")),
        "chart" => crate::preset::load_preset(body).map_err(|e| format!("chart fence: {e}")),
        _ => Err(format!(
            "standalone needs a mermaid|chart fence, got {}",
            crate::error::py_repr(lang)
        )),
    }
}

/// Wrap one `tikzpicture` in the minimal standalone document.
pub fn wrap_standalone(tikz_src: &str) -> Result<String, String> {
    if !crate::doc::tikz_needed(tikz_src) {
        return Err("standalone needs a tikzpicture body".to_string());
    }
    let mut lines = vec!["\\documentclass[tikz,border=5pt]{standalone}".to_string()];
    // The class option loads TikZ; `tex_requirements` names the
    // package line anyway (the woven preamble needs it), so drop just
    // that one line and keep the libraries.
    lines.extend(
        crate::doc::tex_requirements(true, crate::doc::plots_needed(tikz_src))
            .into_iter()
            .filter(|line| line != "\\usepackage{tikz}"),
    );
    lines.push("\\begin{document}".to_string());
    lines.push(tikz_src.trim_end().to_string());
    lines.push("\\end{document}".to_string());
    Ok(lines.join("\n"))
}

/// Write `fig.tex` in `workdir`, compile it, return the PDF path.
///
/// Moved here from `python/ikat/standalone.py` in stage R3: the mkdir,
/// the write and the compile are host I/O.
pub fn compile_standalone(
    tikz_src: &str,
    workdir: &std::path::Path,
    engine: &str,
) -> Result<std::path::PathBuf, crate::document::HostError> {
    std::fs::create_dir_all(workdir)
        .map_err(|e| crate::document::HostError::io(&e, workdir))?;
    let tex = wrap_standalone(tikz_src).map_err(crate::document::HostError::Value)?;
    let path = workdir.join("fig.tex");
    // `Path.write_text`, as `standalone.py` wrote it: CRLF on Windows.
    crate::document::write_text(&path, &tex)?;
    crate::compile::compile_pdf(workdir, "fig.tex", false, engine)
        .map_err(crate::document::HostError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOW: &str = "graph TD\na[x]-->b[y]\n";

    #[test]
    fn fence_to_tikz_dispatches_mermaid() {
        let tikz = fence_to_tikz("mermaid", FLOW).unwrap();
        assert!(tikz.starts_with("\\begin{tikzpicture}"), "{tikz}");
    }

    #[test]
    fn fence_to_tikz_prefixes_mermaid_errors() {
        let err = fence_to_tikz("mermaid", "bogus !!").unwrap_err();
        assert_eq!(err, "mermaid fence: first line must be `graph TD/LR/...`\n --> line 1\nbogus !!");
    }

    #[test]
    fn fence_to_tikz_reads_chart_json() {
        let json = r#"{"kind": "bar", "title": "t", "ylabel": "y", "group_labels": ["a"],
            "series_names": ["s"], "values": [[1]], "mins": [[1]], "maxs": [[1]]}"#;
        let tikz = fence_to_tikz("chart", json).unwrap();
        assert!(tikz.contains("\\begin{axis}"), "{tikz}");
        let err = fence_to_tikz("chart", "{oops").unwrap_err();
        assert!(err.starts_with("chart fence: preset <preset>: preset: "), "{err}");
    }

    #[test]
    fn fence_to_tikz_rejects_other_languages() {
        assert_eq!(
            fence_to_tikz("python", "x = 1").unwrap_err(),
            "standalone needs a mermaid|chart fence, got 'python'"
        );
    }

    #[test]
    fn wrap_standalone_names_tikz_libraries_but_not_the_package() {
        let tikz = fence_to_tikz("mermaid", FLOW).unwrap();
        let tex = wrap_standalone(&tikz).unwrap();
        assert_eq!(
            tex.lines().take(3).collect::<Vec<_>>(),
            vec![
                "\\documentclass[tikz,border=5pt]{standalone}",
                "\\usetikzlibrary{shapes.geometric,arrows.meta,positioning}",
                "\\begin{document}",
            ]
        );
        assert!(!tex.contains("\\usepackage{tikz}"), "{tex}");
        assert!(tex.ends_with("\\end{tikzpicture}\n\\end{document}"), "{tex}");
    }

    #[test]
    fn wrap_standalone_adds_pgfplots_for_an_axis() {
        let json = r#"{"kind": "line", "title": "t", "xlabel": "x", "ylabel": "y",
            "xs": [1, 2], "series_names": ["s"], "yss": [[1, 2]], "errs": [[0, 0]]}"#;
        let tikz = fence_to_tikz("chart", json).unwrap();
        let tex = wrap_standalone(&tikz).unwrap();
        assert!(tex.contains("\n\\usepackage{pgfplots}\n"), "{tex}");
        assert!(tex.contains("\n\\pgfplotsset{compat=1.18}\n"), "{tex}");
    }

    #[test]
    fn wrap_standalone_refuses_a_non_picture() {
        assert_eq!(
            wrap_standalone("no picture here").unwrap_err(),
            "standalone needs a tikzpicture body"
        );
    }

    #[test]
    fn wrap_standalone_strips_trailing_whitespace_only() {
        let tikz = "\\begin{tikzpicture}\n\\end{tikzpicture}\n\n  ";
        let tex = wrap_standalone(tikz).unwrap();
        assert!(tex.contains("\\end{tikzpicture}\n\\end{document}"), "{tex}");
    }
}
