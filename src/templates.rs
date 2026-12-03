//! The shipped template library: nine preamble heads and one
//! whole-document skeleton, embedded in the binary.
//!
//! Before R2 these lived in `python/ikat/templates/` and were found
//! through `importlib.resources`; a native build cannot read its own
//! package data, so the files moved to `templates/` at the repo root and
//! `include_str!` puts them in the crate. Lookup order for a name is
//! the explicit `--template-dir` / `template_dir=` argument, then
//! `IKAT_TEMPLATE_DIR`, then the embedded copy — per name, so one
//! overridden head does not delete the other eight.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// `(name, text)`: the nine heads, verbatim from `templates/`.
pub const HEADS: [(&str, &str); 9] = [
    ("acm-sigconf", include_str!("../templates/acm-sigconf-head.tex")),
    ("aps", include_str!("../templates/aps-head.tex")),
    ("article-1col", include_str!("../templates/article-1col-head.tex")),
    ("article-2col", include_str!("../templates/article-2col-head.tex")),
    ("article-3col", include_str!("../templates/article-3col-head.tex")),
    ("arxiv", include_str!("../templates/arxiv-head.tex")),
    ("elsevier", include_str!("../templates/elsevier-head.tex")),
    ("ieee-conference", include_str!("../templates/ieee-conference-head.tex")),
    ("springer-llncs", include_str!("../templates/springer-llncs-head.tex")),
];

/// `(name, text)`: the shipped skeletons (`skeleton-plain`).
pub const SKELETONS: [(&str, &str); 1] = [(
    "skeleton-plain",
    include_str!("../templates/skeleton-plain.tex"),
)];

/// `(name, bib_style, toml)`: per-head companion settings. The comments
/// each head carries document the same snippet.
pub const PRESETS: [(&str, &str, &str); 9] = [
    ("acm-sigconf", "ACM-Reference-Format", "[template]\nabstract_before_maketitle = true\n"),
    ("aps", "apsrev4-2", "[template]\nabstract_before_maketitle = true\n"),
    ("article-1col", "IEEEtran", ""),
    ("article-2col", "IEEEtran", ""),
    (
        "article-3col",
        "IEEEtran",
        "[spans]\ndiagram = \"column\"\nplot = \"column\"\ntable = \"column\"\ndefault = \"column\"\n",
    ),
    ("arxiv", "IEEEtran", ""),
    ("elsevier", "elsarticle-num", "[template]\nabstract_before_maketitle = true\n"),
    ("ieee-conference", "IEEEtran", ""),
    ("springer-llncs", "splncs04", ""),
];

/// `--template-dir` / `IKAT_TEMPLATE_DIR`: an override library. Empty or
/// blank values mean "not set".
pub fn parse_env_dir(raw: Option<&str>) -> Option<PathBuf> {
    let raw = raw?.trim();
    if raw.is_empty() {
        None
    } else {
        Some(PathBuf::from(raw))
    }
}

/// `IKAT_TEMPLATE_DIR`, checked after the explicit argument.
pub fn env_template_dir() -> Option<PathBuf> {
    parse_env_dir(std::env::var("IKAT_TEMPLATE_DIR").ok().as_deref())
}

/// The file a name means inside a library: `arxiv` is `arxiv-head.tex`,
/// a skeleton keeps its own file name.
fn filename(name: &str) -> String {
    if name.starts_with("skeleton-") {
        format!("{name}.tex")
    } else {
        format!("{name}-head.tex")
    }
}

/// The embedded text for `name`, if this build ships it.
pub fn embedded(name: &str) -> Option<(String, &'static str)> {
    if let Some((_, text)) = HEADS.iter().find(|(n, _)| *n == name) {
        return Some((filename(name), text));
    }
    if let Some((_, text)) = SKELETONS.iter().find(|(n, _)| *n == name) {
        return Some((filename(name), text));
    }
    None
}

/// The preset for `name`: `(bib_style, toml)`.
pub fn preset(name: &str) -> Option<(&'static str, &'static str)> {
    PRESETS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, style, toml)| (*style, *toml))
}

/// The override file for `name` in one directory. A head is
/// `{name}-head.tex`; a skeleton is `{name}.tex` (and only for names
/// that say `skeleton-`, exactly as `template_path` always required).
fn find_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let head = dir.join(filename(name));
    if head.is_file() {
        return Some(head);
    }
    None
}

/// The override file for `name`, first directory wins.
pub fn find_in_dirs(name: &str, dirs: &[&Path]) -> Option<PathBuf> {
    dirs.iter().find_map(|dir| find_in(dir, name))
}

fn names_in(dir: &Path, glob_heads: bool) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().and_then(|e| e.to_str()) != Some("tex") {
            continue;
        }
        if glob_heads {
            if let Some(name) = stem.strip_suffix("-head") {
                names.push(name.to_string());
            }
        } else if stem.starts_with("skeleton-") {
            names.push(stem.to_string());
        }
    }
    names.sort();
    names
}

/// Override directories in lookup order for this call.
fn dirs(explicit: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = explicit {
        out.push(dir.to_path_buf());
    }
    if let Some(dir) = env_template_dir() {
        out.push(dir);
    }
    out
}

/// Names of shipped preamble heads: embedded plus whatever the override
/// directories add, sorted.
pub fn list_templates(explicit: Option<&Path>) -> Vec<String> {
    let mut names: Vec<String> = HEADS.iter().map(|(n, _)| (*n).to_string()).collect();
    for dir in dirs(explicit) {
        names.extend(names_in(&dir, true));
    }
    names.sort();
    names.dedup();
    names
}

/// Names of shipped skeletons, sorted.
pub fn list_skeletons(explicit: Option<&Path>) -> Vec<String> {
    let mut names: Vec<String> = SKELETONS.iter().map(|(n, _)| (*n).to_string()).collect();
    for dir in dirs(explicit) {
        names.extend(names_in(&dir, false));
    }
    names.sort();
    names.dedup();
    names
}

/// Where the embedded copy is written so `template_path()` can keep
/// returning a `Path`. Versioned: a released template change never reads
/// a stale file from an older build.
fn cache_dir() -> PathBuf {
    std::env::temp_dir().join(format!("ikat-templates-{}", env!("CARGO_PKG_VERSION")))
}

/// Write every embedded template into `dir` (idempotent) and return the
/// files, in `HEADS` then `SKELETONS` order.
pub fn materialise(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    for (name, text) in HEADS.iter().chain(SKELETONS.iter()) {
        let path = dir.join(filename(name));
        write_if_changed(&path, lf(text).as_bytes())?;
        out.push(path);
    }
    Ok(out)
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).map(|have| have == bytes).unwrap_or(false) {
        return Ok(());
    }
    std::fs::write(path, bytes)
}

/// The path `template_path(name)` hands back: an override file when one
/// is configured, the materialised embedded copy otherwise.
pub fn template_path(name: &str, explicit: Option<&str>) -> Option<PathBuf> {
    let explicit = explicit.map(Path::new);
    let overrides = dirs(explicit);
    let dirs: Vec<&Path> = overrides.iter().map(PathBuf::as_path).collect();
    if let Some(path) = find_in_dirs(name, &dirs) {
        return Some(path);
    }
    let (file, _) = embedded(name)?;
    let dir = cache_dir();
    materialise(&dir).ok()?;
    Some(dir.join(file))
}

/// CRLF → LF. The templates and skills are embedded as the bytes in the
/// checkout, and a Windows checkout has CRLF; the Python layer always
/// saw LF (`Path.read_text` translates), so both faces of the embedded
/// copy say LF and no output depends on how git checked the repo out.
pub(crate) fn lf(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    /// A throwaway directory; `Drop` removes it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "ikat-templates-test-{}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                tag
            ));
            std::fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_nine_heads_and_the_skeleton_are_embedded() {
        assert_eq!(HEADS.len(), 9);
        assert_eq!(SKELETONS.len(), 1);
        for (name, text) in HEADS {
            assert!(text.contains("\\documentclass"), "{name}");
            // Whatever the checkout's line endings, the embedded copy is
            // published and materialised with LF.
            assert!(!lf(text).contains('\r'), "{name} must read with LF");
        }
        let (_, skeleton) = SKELETONS[0];
        for token in ["{{title}}", "{{body}}", "{{bibliography}}", "{{abstract}}"] {
            assert!(skeleton.contains(token), "{token} missing from the skeleton");
        }
        assert_eq!(list_templates(None).len(), 9);
        assert_eq!(list_skeletons(None), vec!["skeleton-plain".to_string()]);
    }

    #[test]
    fn presets_cover_the_library() {
        let mut preset_names: Vec<&str> = PRESETS.iter().map(|(n, _, _)| *n).collect();
        preset_names.sort();
        let mut head_names: Vec<&str> = HEADS.iter().map(|(n, _)| *n).collect();
        head_names.sort();
        assert_eq!(preset_names, head_names);
        assert_eq!(preset("arxiv"), Some(("IEEEtran", "")));
        assert_eq!(
            preset("acm-sigconf"),
            Some(("ACM-Reference-Format", "[template]\nabstract_before_maketitle = true\n"))
        );
        assert!(preset("article-3col").unwrap().1.starts_with("[spans]"));
        assert_eq!(preset("nope"), None);
    }

    #[test]
    fn an_explicit_dir_wins_over_the_env_dir() {
        let first = Scratch::new("first");
        let second = Scratch::new("second");
        std::fs::write(first.path().join("arxiv-head.tex"), "% first\n").unwrap();
        std::fs::write(first.path().join("custom-head.tex"), "% mine\n").unwrap();
        std::fs::write(second.path().join("arxiv-head.tex"), "% second\n").unwrap();
        std::fs::write(second.path().join("aps-head.tex"), "% aps second\n").unwrap();

        let dirs = [first.path(), second.path()];
        // Argument beats env: `first` has the name, so it is used.
        assert_eq!(
            find_in_dirs("arxiv", &dirs),
            Some(first.path().join("arxiv-head.tex"))
        );
        // Per-name fallback: `first` has no `aps`, so `second` answers.
        assert_eq!(
            find_in_dirs("aps", &dirs),
            Some(second.path().join("aps-head.tex"))
        );
        // No override anywhere: the embedded copy answers instead.
        assert_eq!(find_in_dirs("elsevier", &dirs), None);
        assert!(embedded("elsevier").is_some());

        // The listing is the union, so overriding one head keeps the rest.
        let listed = list_templates(Some(first.path()));
        assert_eq!(listed.len(), 10, "{listed:?}");
        assert!(listed.contains(&"custom".to_string()) && listed.contains(&"elsevier".to_string()));
        assert_eq!(list_skeletons(Some(first.path())).len(), 1);
    }

    #[test]
    fn a_skeleton_override_is_found_by_its_own_file_name() {
        let dir = Scratch::new("skel");
        std::fs::write(dir.path().join("skeleton-plain.tex"), "% mine\n").unwrap();
        assert_eq!(
            find_in_dirs("skeleton-plain", &[dir.path()]),
            Some(dir.path().join("skeleton-plain.tex"))
        );
        assert_eq!(list_skeletons(Some(dir.path())).len(), 1);
    }

    #[test]
    fn materialise_writes_lf_text_and_is_idempotent() {
        let dir = Scratch::new("materialise");
        let first = materialise(dir.path()).unwrap();
        assert_eq!(first.len(), 10);
        for (path, (name, text)) in first.iter().zip(HEADS.iter()) {
            assert_eq!(
                std::fs::read_to_string(path).unwrap(),
                lf(text),
                "{name} materialised differently"
            );
        }
        assert_eq!(materialise(dir.path()).unwrap(), first);
    }

    #[test]
    fn template_path_falls_back_to_the_materialised_copy() {
        let path = template_path("arxiv", None).expect("embedded arxiv");
        assert!(path.is_file());
        assert!(path.to_string_lossy().contains("ikat-templates-"));
        assert!(path.starts_with(std::env::temp_dir()));
        assert!(std::fs::read_to_string(&path).unwrap().contains("\\documentclass"));
        assert!(template_path("nope", None).is_none());
    }

    #[test]
    fn a_blank_env_var_means_not_set() {
        assert_eq!(parse_env_dir(None), None);
        assert_eq!(parse_env_dir(Some("")), None);
        assert_eq!(parse_env_dir(Some("   ")), None);
        assert_eq!(parse_env_dir(Some(" /tmp/tpl ")), Some(PathBuf::from("/tmp/tpl")));
    }
}
