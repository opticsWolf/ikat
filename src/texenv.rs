//! Preamble scan → TeX Live package needs (the texliveonfly trick).
//!
//! `used_packages` parses `\usepackage` / `\documentclass` out of any
//! `.tex` source (comments stripped, TikZ/pgfplots use inferred), and
//! `package_needs` maps LaTeX names to `(probe file, tlmgr package)`
//! pairs. Touching the disk (kpsewhich) and installing (tlmgr) stays
//! in Python (`texenv.py`), which owns subprocesses; everything here
//! is pure and unit-tested.

/// Cut a line at the first `%` not preceded by a backslash.
fn uncomment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && (i == 0 || bytes[i - 1] != b'\\') {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// Read `[opt]{arg}` at `s`: returns `(options, argument, rest)`.
/// Brackets/braces are assumed un-nested (true for preambles).
fn read_cmd(s: &str) -> Option<(String, &str)> {
    let mut rest = s.trim_start();
    if rest.starts_with('[') {
        let end = rest.find(']')?;
        rest = rest[end + 1..].trim_start();
    }
    let body = rest.strip_prefix('{')?;
    let end = body.find('}')?;
    Some((body[..end].to_string(), &body[end + 1..]))
}

/// All `\usepackage` names in a `.tex` source, in order, no duplicates.
/// `\usetikzlibrary` / pgfplots use imply their packages when the
/// corresponding `\usepackage` line is absent (generated preambles
/// sometimes carry use without declaration — be liberal).
pub fn used_packages(tex: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        let name = name.trim();
        if !name.is_empty() && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    };
    let mut saw_tikzlib = false;
    let mut saw_plots = false;
    for line in tex.lines() {
        let mut rest = uncomment(line);
        loop {
            let pu = rest.find("\\usepackage");
            let dc = rest.find("\\documentclass");
            let (i, tok, is_pkg) = match (pu, dc) {
                (Some(a), Some(b)) => {
                    if a <= b {
                        (a, "\\usepackage", true)
                    } else {
                        (b, "\\documentclass", false)
                    }
                }
                (Some(a), None) => (a, "\\usepackage", true),
                (None, Some(b)) => (b, "\\documentclass", false),
                (None, None) => break,
            };
            // Both commands take `[opt]{arg}`, so one parser serves;
            // the class name is not a package, so only push for
            // `\usepackage` (the class is handled separately).
            let after = &rest[i + tok.len()..];
            match read_cmd(after) {
                Some((arg, tail)) => {
                    if is_pkg {
                        for name in arg.split(',') {
                            push(name);
                        }
                    }
                    rest = tail;
                }
                None => break,
            }
        }
        if rest.contains("\\usetikzlibrary") {
            saw_tikzlib = true;
        }
        if rest.contains("\\pgfplotsset") || rest.contains("\\begin{axis}") {
            saw_plots = true;
        }
    }
    if saw_tikzlib && !out.iter().any(|n| n == "tikz") {
        out.push("tikz".to_string());
    }
    if saw_plots && !out.iter().any(|n| n == "pgfplots") {
        out.push("pgfplots".to_string());
    }
    // pdflscape loads lscape, so a head with pdflscape provides lscape.
    if out.iter().any(|n| n == "pdflscape") && !out.iter().any(|n| n == "lscape") {
        out.push("lscape".to_string());
    }
    // Behind the LANDSCAPE_PREAMBLE fallback, pdflscape is optional:
    // lscape (graphics bundle) stands in, so it is not a requirement.
    if tex.lines().any(|l| uncomment(l).contains(LANDSCAPE_GUARD)) {
        out.retain(|n| n != "pdflscape");
    }
    out
}

const LANDSCAPE_GUARD: &str = "\\IfFileExists{pdflscape.sty}";

/// Preamble line for landscape tables: pdflscape when installed (the
/// page shows upright in a PDF viewer), else lscape from the graphics
/// bundle (same typeset page, shown sideways on screen).
pub const LANDSCAPE_PREAMBLE: &str =
    "\\IfFileExists{pdflscape.sty}{\\usepackage{pdflscape}}{\\usepackage{lscape}}";

/// The `\documentclass` name, if any.
pub fn document_class(tex: &str) -> Option<String> {
    for line in tex.lines() {
        let mut rest = uncomment(line);
        loop {
            let Some(i) = rest.find("\\documentclass") else {
                break;
            };
            let after = &rest[i + "\\documentclass".len()..];
            match read_cmd(after) {
                Some((arg, tail)) => {
                    let cls = arg.split(',').next().unwrap_or("").trim();
                    if !cls.is_empty() {
                        return Some(cls.to_string());
                    }
                    rest = tail;
                }
                None => break,
            }
        }
    }
    None
}

/// The `\bibliographystyle{S}` name, if the document asks bibtex for a
/// style (bibtex needs `S.bst`, which a minimal TeX install often
/// lacks — the class alone does not bring it).
pub fn bibliography_style(tex: &str) -> Option<String> {
    for line in tex.lines() {
        let mut rest = uncomment(line);
        loop {
            let Some(i) = rest.find("\\bibliographystyle") else {
                break;
            };
            let after = &rest[i + "\\bibliographystyle".len()..];
            match read_cmd(after) {
                Some((arg, tail)) => {
                    let style = arg.trim();
                    if !style.is_empty() {
                        return Some(style.to_string());
                    }
                    rest = tail;
                }
                None => break,
            }
        }
    }
    None
}

/// The tlmgr package that ships `S.bst`, for the styles a `.tex` can
/// name. TeX Live's base styles need no install; the publisher styles
/// live in their class's package. Unknown names fall back to the tlmgr
/// convention that the package matches the style name.
pub fn bib_style_tlmgr(style: &str) -> String {
    match style {
        // TeX Live's bibtex "base": plain, abbrv, unsrt, alpha, ieeetr,
        // siam, apalike and friends ship with every distribution.
        "plain" | "abbrv" | "unsrt" | "alpha" | "ieeetr" | "siam" | "apalike" => {
            "latex".to_string()
        }
        // IEEEtran.bst ships in its own package, not with the class.
        "IEEEtran" => "ieeetran".to_string(),
        // The natbib family (`plainnat`, `abbrvnat`, `unsrtnat`).
        "plainnat" | "abbrvnat" | "unsrtnat" => "natbib".to_string(),
        // llncs ships its styles inside the class package, as does acmart.
        "splncs04" | "splncs04nat" => "llncs".to_string(),
        "ACM-Reference-Format" => "acmart".to_string(),
        _ => style.to_string(),
    }
}

/// `(file kpsewhich can probe, tlmgr package to install)` for a
/// LaTeX package/class name. Unknown names fall back to the tlmgr
/// convention that the package matches the main file stem.
pub fn probe_and_tlmgr(name: &str) -> (String, String) {
    let pair = match name {
        "tikz" => ("tikz.sty", "pgf"),
        "pgfplots" => ("pgfplots.sty", "pgfplots"),
        "amsmath" => ("amsmath.sty", "amsmath"),
        "amssymb" => ("amssymb.sty", "amsmath"),
        "amsthm" => ("amsthm.sty", "amsmath"),
        "tabularx" => ("tabularx.sty", "tools"),
        "array" => ("array.sty", "tools"),
        "graphicx" => ("graphicx.sty", "graphics"),
        "xcolor" => ("xcolor.sty", "graphics"),
        "hyperref" => ("hyperref.sty", "hyperref"),
        "url" => ("url.sty", "url"),
        "lmodern" => ("lmodern.sty", "lmodern"),
        "textcomp" | "inputenc" | "fontenc" => {
            return (format!("{name}.sty"), "latex".to_string());
        }
        "geometry" => ("geometry.sty", "geometry"),
        "booktabs" => ("booktabs.sty", "booktabs"),
        "caption" => ("caption.sty", "caption"),
        "subcaption" => ("subcaption.sty", "caption"),
        "natbib" => ("natbib.sty", "natbib"),
        // cuted.sty ships inside the sttools bundle, not a `cuted` package.
        "cuted" => ("cuted.sty", "sttools"),
        // lscape.sty ships inside the graphics bundle; pdflscape is
        // its own (tiny) package and is what landscape tables use.
        "lscape" => ("lscape.sty", "graphics"),
        "pdflscape" => ("pdflscape.sty", "pdflscape"),
        "article" | "report" | "book" | "letter" => {
            return (format!("{name}.cls"), "latex".to_string());
        }
        "IEEEtran" => ("IEEEtran.cls", "IEEEtran"),
        // Publisher classes: TeX Live package names follow the
        // class, except revtex4-2 which ships in package `revtex`.
        "acmart" => ("acmart.cls", "acmart"),
        "llncs" => ("llncs.cls", "llncs"),
        "elsarticle" => ("elsarticle.cls", "elsarticle"),
        "revtex4-2" => ("revtex4-2.cls", "revtex"),
        _ => return (format!("{name}.sty"), name.to_string()),
    };
    (pair.0.to_string(), pair.1.to_string())
}

/// Full need list: mapped packages in first-use order, then the
/// document class (standard classes probe the always-present base).
pub fn package_needs(names: &[String], class: Option<&str>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for name in names {
        let p = probe_and_tlmgr(name);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    if let Some(cls) = class {
        let p = probe_and_tlmgr(cls);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEX: &str = "% \\usepackage{commented}\n\\documentclass[10pt,conference]{IEEEtran}\n\\usepackage[utf8]{inputenc}\n\\usepackage{amsmath,amssymb}\n\\usepackage{tikz}\n\\usetikzlibrary{arrows.meta}\n\\begin{document}\nHello.\n\\end{document}\n";

    #[test]
    fn cuted_maps_to_sttools_bundle() {
        // cuted.sty has no standalone CTAN/TL package: it ships in sttools.
        assert_eq!(probe_and_tlmgr("cuted"), ("cuted.sty".to_string(), "sttools".to_string()));
    }

    #[test]
    fn scan_finds_packages_and_class() {
        let pkgs = used_packages(TEX);
        assert_eq!(pkgs, vec!["inputenc", "amsmath", "amssymb", "tikz"]);
        assert_eq!(document_class(TEX), Some("IEEEtran".to_string()));
    }

    #[test]
    fn comments_are_ignored() {
        assert!(!used_packages("% \\usepackage{tikz}\n\\begin{document}").contains(&"tikz".to_string()));
    }

    #[test]
    fn bibliography_style_is_read_and_mapped() {
        // The `.bst` is bibtex's input: ikat probes it like a package so
        // `check` and `--ensure-packages` cover a style this TeX install
        // never got.
        let tex = "\\bibliographystyle{IEEEtran}\n\\bibliography{refs}\n";
        assert_eq!(bibliography_style(tex), Some("IEEEtran".to_string()));
        assert_eq!(bib_style_tlmgr("IEEEtran"), "ieeetran");
        // A commented-out request is not a request.
        assert_eq!(
            bibliography_style("% \\bibliographystyle{plain}\n"),
            None
        );
        assert_eq!(bibliography_style("\\begin{document}x\\end{document}\n"), None);
        // Base styles ship with every distribution; the natbib and class
        // families map to their own packages; anything else falls back to
        // the tlmgr naming convention.
        for base in ["plain", "abbrv", "unsrt", "alpha", "ieeetr"] {
            assert_eq!(bib_style_tlmgr(base), "latex", "{base}");
        }
        assert_eq!(bib_style_tlmgr("plainnat"), "natbib");
        assert_eq!(bib_style_tlmgr("splncs04"), "llncs");
        assert_eq!(bib_style_tlmgr("acm-sigconf-x"), "acm-sigconf-x");
    }

    #[test]
    fn inference_adds_missing_parents() {
        let t = "\\usepackage{lmodern}\n\\usetikzlibrary{shapes}\n\\pgfplotsset{compat=1.18}\n";
        let pkgs = used_packages(t);
        assert!(pkgs.contains(&"tikz".to_string()));
        assert!(pkgs.contains(&"pgfplots".to_string()));
    }

    #[test]
    fn landscape_fallback_needs_only_lscape() {
        let pkgs = used_packages(&format!("{LANDSCAPE_PREAMBLE}\n"));
        assert_eq!(pkgs, vec!["lscape"], "pdflscape is optional behind the guard");
    }

    #[test]
    fn plain_pdflscape_stays_required_and_provides_lscape() {
        let pkgs = used_packages("\\usepackage{pdflscape}\n");
        assert_eq!(pkgs, vec!["pdflscape", "lscape"]);
    }

    #[test]
    fn no_double_inference_when_declared() {
        let t = "\\usepackage{tikz,pgfplots}\n\\usetikzlibrary{shapes}\n";
        assert_eq!(used_packages(t), vec!["tikz", "pgfplots"]);
    }

    #[test]
    fn mapping_table_spot_checks() {
        assert_eq!(
            probe_and_tlmgr("tikz"),
            ("tikz.sty".to_string(), "pgf".to_string())
        );
        assert_eq!(
            probe_and_tlmgr("tabularx"),
            ("tabularx.sty".to_string(), "tools".to_string())
        );
        assert_eq!(
            probe_and_tlmgr("IEEEtran"),
            ("IEEEtran.cls".to_string(), "IEEEtran".to_string())
        );
        assert_eq!(
            probe_and_tlmgr("article"),
            ("article.cls".to_string(), "latex".to_string())
        );
        assert_eq!(
            probe_and_tlmgr("llncs"),
            ("llncs.cls".to_string(), "llncs".to_string())
        );
        assert_eq!(
            probe_and_tlmgr("revtex4-2"),
            ("revtex4-2.cls".to_string(), "revtex".to_string())
        );
        assert_eq!(
            probe_and_tlmgr("obscurepkg"),
            ("obscurepkg.sty".to_string(), "obscurepkg".to_string())
        );
    }

    #[test]
    fn needs_dedupes_and_appends_class() {
        let names = vec!["tikz".to_string(), "tikz".to_string()];
        let needs = package_needs(&names, Some("IEEEtran"));
        assert_eq!(needs.len(), 2);
        assert_eq!(needs[1].0, "IEEEtran.cls");
    }
}
