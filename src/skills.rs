//! The bundled agent skill packs: four `SKILL.md` files, embedded.
//!
//! The text, its frontmatter and the frontmatter parser live here so
//! the MCP resources, the CLI and a future native binary all read the
//! same bytes. Since stage R3 the install copy loop is here too: the
//! Python layer keeps the `InstallResult` shape and the destinations
//! policy, not the file work.

use std::path::{Path, PathBuf};

use crate::document::HostError;
use crate::templates::lf;

/// Every skill shipped in the wheel, in CLI/resource order.
pub const SKILL_NAMES: [&str; 4] = ["ikat", "ikat-api", "ikat-cli", "ikat-mcp"];

const SKILLS: [(&str, &str); 4] = [
    ("ikat", include_str!("../python/ikat/skills/ikat/SKILL.md")),
    ("ikat-api", include_str!("../python/ikat/skills/ikat-api/SKILL.md")),
    ("ikat-cli", include_str!("../python/ikat/skills/ikat-cli/SKILL.md")),
    ("ikat-mcp", include_str!("../python/ikat/skills/ikat-mcp/SKILL.md")),
];

/// Names of the bundled packs (for the Python tuple of the same name).
pub fn skill_names() -> Vec<String> {
    SKILL_NAMES.iter().map(|n| (*n).to_string()).collect()
}

fn unknown(name: &str) -> String {
    format!("unknown skill '{name}'; available: {}", SKILL_NAMES.join(", "))
}

/// One bundled `SKILL.md` verbatim, with LF line endings (the Python
/// layer always saw LF: `Path.read_text` translates, and `install`
/// writes the text back out).
pub fn skill_text(name: &str) -> Result<String, String> {
    let (_, text) = SKILLS
        .iter()
        .find(|(n, _)| *n == name)
        .ok_or_else(|| unknown(name))?;
    Ok(lf(text).into_owned())
}

/// Frontmatter trigger description for one skill.
///
/// The description is what a harness reads before loading the full
/// file, so a missing one is a packaging bug rather than an empty
/// string. A frontmatter `name` that disagrees with the directory is
/// likewise a packaging bug.
pub fn skill_description(name: &str) -> Result<String, String> {
    describe(name, &skill_text(name)?)
}

/// The `---` block at the start of the file, without its fences.
fn frontmatter(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("---\n")?;
    let mut from = 0;
    while let Some(found) = rest[from..].find("\n---") {
        let start = from + found;
        // Everything after the closing fence on that line must be blank.
        let after = &rest[start + 4..];
        let tail = match after.find('\n') {
            Some(i) => &after[..i],
            None => after,
        };
        if tail.chars().all(|c| c == ' ' || c == '\t') {
            return Some(&rest[..start]);
        }
        from = start + 4;
    }
    None
}

/// `key: value`, the way the Python reader matched it.
fn split_field(line: &str) -> Option<(&str, String)> {
    let colon = line.find(':')?;
    let key = &line[..colon];
    let mut chars = key.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    let value = line[colon + 1..].trim_matches(|c| c == ' ' || c == '\t').to_string();
    Some((key, value))
}

fn unquote(value: &str) -> String {
    let first = value.chars().next();
    let last = value.chars().last();
    if value.chars().count() >= 2
        && (first == Some('\'') || first == Some('"'))
        && first == last
    {
        return value[1..value.len() - 1].to_string();
    }
    value.to_string()
}

/// Parse a `SKILL.md` (already LF) into `(name, description)`.
fn describe(name: &str, text: &str) -> Result<String, String> {
    let block = frontmatter(text)
        .ok_or_else(|| format!("{name}/SKILL.md has no frontmatter"))?;
    let lines: Vec<&str> = block.split('\n').collect();
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if line.is_empty() || line.starts_with(' ') || line.starts_with('\t') {
            continue; // stray indented line outside a block scalar
        }
        let Some((key, value)) = split_field(line) else {
            continue;
        };
        let mut value = unquote(&value);
        if matches!(value.as_str(), ">" | "|" | ">-" | "|-") {
            // YAML block scalar: gather the indented continuation
            // lines. `>` folds newlines into spaces, `|` keeps them.
            let mut parts: Vec<String> = Vec::new();
            while i < lines.len()
                && !lines[i].is_empty()
                && (lines[i].starts_with(' ') || lines[i].starts_with('\t'))
            {
                parts.push(lines[i].trim().to_string());
                i += 1;
            }
            value = if value.starts_with('>') {
                parts.join(" ")
            } else {
                parts.join("\n")
            };
        }
        fields.push((key.to_string(), value));
    }
    let description = fields
        .iter()
        .find(|(k, _)| k == "description")
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default();
    if description.is_empty() {
        return Err(format!("{name}/SKILL.md has no frontmatter description"));
    }
    if let Some((_, declared)) = fields.iter().find(|(k, _)| k == "name") {
        if declared != name {
            return Err(format!(
                "{name}/SKILL.md frontmatter name does not match its directory"
            ));
        }
    }
    Ok(description)
}

/// One skill copy attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallResult {
    pub path: PathBuf,
    /// `"installed"`, `"updated"` or `"skipped"`.
    pub status: String,
}

/// `~` → the home directory, the way `Path.expanduser()` did.
fn expanduser(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let Some(rest) = raw.strip_prefix('~') else {
        return path.to_path_buf();
    };
    if !(rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\')) {
        return path.to_path_buf(); // `~user` needs a passwd lookup; left alone
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    match home {
        Some(home) => home.join(rest.trim_start_matches(['/', '\\'])),
        None => path.to_path_buf(),
    }
}

/// Harness skill directories used when the caller names none.
///
/// Personal installs go to Claude Code, OpenCode, pi's user skills
/// directory and the portable Agent Skills location; `project` targets
/// the project-local equivalents. The policy lives here so the native
/// binary and the Python names (`ikat.skills.default_destinations`,
/// which delegates) cannot disagree; anything else — a custom harness —
/// takes an explicit `--dest`.
pub fn default_destinations(project: bool) -> Vec<PathBuf> {
    if project {
        let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        return vec![
            root.join(".claude").join("skills"),
            root.join(".opencode").join("skills"),
            root.join(".agents").join("skills"),
        ];
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("~"));
    vec![
        home.join(".claude").join("skills"),
        home.join(".config").join("opencode").join("skills"),
        home.join(".pi").join("agent").join("skills"),
        home.join(".agents").join("skills"),
    ]
}

/// Validated, deduplicated skill-name selection (all when empty).
fn selected(names: Option<&[String]>) -> Result<Vec<String>, HostError> {
    let Some(names) = names.filter(|names| !names.is_empty()) else {
        return Ok(skill_names());
    };
    let mut chosen: Vec<String> = Vec::new();
    for name in names {
        if !SKILL_NAMES.contains(&name.as_str()) {
            return Err(HostError::Skill(format!(
                "unknown skill '{}'; available: {}",
                name,
                SKILL_NAMES.join(", ")
            )));
        }
        if !chosen.contains(name) {
            chosen.push(name.clone());
        }
    }
    Ok(chosen)
}

/// Copy bundled skills into `destination`.
///
/// Existing skill directories are left alone unless `force` is set, so a
/// re-run never clobbers local edits by accident.
pub fn install(
    destination: &Path,
    names: Option<&[String]>,
    force: bool,
) -> Result<Vec<InstallResult>, HostError> {
    let dest = expanduser(destination);
    let mut results = Vec::new();
    for name in selected(names)? {
        let target = dest.join(&name);
        let marker = target.join("SKILL.md");
        let existed = marker.is_file();
        if existed && !force {
            results.push(InstallResult {
                path: target,
                status: "skipped".to_string(),
            });
            continue;
        }
        std::fs::create_dir_all(&target).map_err(|e| HostError::io(&e, &target))?;
        // Bytes, not text: the published LF endings are the same on every
        // platform, which is what `skill_text` returns.
        std::fs::write(&marker, skill_text(&name).map_err(HostError::Skill)?)
            .map_err(|e| HostError::io(&e, &marker))?;
        results.push(InstallResult {
            path: target,
            status: if existed { "updated" } else { "installed" }.to_string(),
        });
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_bundled_skill_reads_with_lf() {
        assert_eq!(skill_names(), SKILL_NAMES.to_vec());
        for name in SKILL_NAMES {
            let text = skill_text(name).unwrap();
            assert!(text.starts_with("---\n"), "{name}");
            assert!(!text.contains('\r'), "{name} must read with LF endings");
            assert!(text.len() > 500, "{name} looks truncated");
        }
    }

    #[test]
    fn descriptions_are_one_line_and_name_their_directory() {
        for name in SKILL_NAMES {
            let description = skill_description(name).unwrap();
            assert!(!description.is_empty(), "{name}");
            assert!(
                !description.contains('\n'),
                "{name} description is not folded: {description:?}"
            );
            assert_eq!(description, description.trim(), "{name}");
        }
        let cli = skill_description("ikat-cli").unwrap();
        assert!(cli.contains("console script"), "{cli}");
    }

    #[test]
    fn unknown_names_name_the_available_packs() {
        assert_eq!(
            skill_text("nope").unwrap_err(),
            "unknown skill 'nope'; available: ikat, ikat-api, ikat-cli, ikat-mcp"
        );
    }

    #[test]
    fn frontmatter_fences_must_close_a_line() {
        assert_eq!(frontmatter("---\na: 1\n---\nbody"), Some("a: 1"));
        assert_eq!(frontmatter("---\na: 1\n---  \nbody"), Some("a: 1"));
        assert_eq!(frontmatter("---\na: 1\n---"), Some("a: 1"));
        assert_eq!(frontmatter("---\na: ---\n---\n"), Some("a: ---"));
        assert_eq!(frontmatter("no frontmatter"), None);
        assert_eq!(frontmatter("---\nnever closed"), None);
    }

    #[test]
    fn folded_and_literal_block_scalars() {
        let folded = describe("x", "---\nname: x\ndescription: >\n  one\n  two\n---\n").unwrap();
        assert_eq!(folded, "one two");
        let literal =
            describe("x", "---\nname: x\ndescription: |\n  one\n  two\n---\n").unwrap();
        assert_eq!(literal, "one\ntwo");
    }

    #[test]
    fn quoted_values_are_unquoted() {
        assert_eq!(
            describe("x", "---\nname: x\ndescription: \"quoted\"\n---\n").unwrap(),
            "quoted"
        );
        assert_eq!(
            describe("x", "---\nname: x\ndescription: 'single'\n---\n").unwrap(),
            "single"
        );
    }

    #[test]
    fn a_rotten_frontmatter_names_the_fault() {
        assert_eq!(
            describe("x", "no frontmatter here").unwrap_err(),
            "x/SKILL.md has no frontmatter"
        );
        assert_eq!(
            describe("x", "---\nname: x\n---\nbody").unwrap_err(),
            "x/SKILL.md has no frontmatter description"
        );
        assert_eq!(
            describe("x", "---\nname: y\ndescription: d\n---\n").unwrap_err(),
            "x/SKILL.md frontmatter name does not match its directory"
        );
    }

    fn sandbox(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ikat-skills-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn install_reports_installed_then_skipped_then_updated() {
        let dest = sandbox("install");
        let first = install(&dest, None, false).unwrap();
        assert_eq!(
            first.iter().map(|r| r.status.as_str()).collect::<Vec<_>>(),
            vec!["installed"; 4]
        );
        assert!(dest.join("ikat").join("SKILL.md").is_file());
        let again = install(&dest, None, false).unwrap();
        assert_eq!(
            again.iter().map(|r| r.status.as_str()).collect::<Vec<_>>(),
            vec!["skipped"; 4]
        );
        let forced = install(&dest, None, true).unwrap();
        assert_eq!(
            forced.iter().map(|r| r.status.as_str()).collect::<Vec<_>>(),
            vec!["updated"; 4]
        );
        let one = install(&dest, Some(&["ikat-cli".to_string()]), true).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].path.file_name().unwrap().to_string_lossy(), "ikat-cli");
        assert_eq!(
            std::fs::read_to_string(dest.join("ikat-cli").join("SKILL.md")).unwrap(),
            skill_text("ikat-cli").unwrap()
        );
        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn unknown_install_names_are_a_skill_error() {
        let dest = sandbox("unknown");
        let err = install(&dest, Some(&["nope".to_string()]), false).unwrap_err();
        match err {
            HostError::Skill(msg) => assert_eq!(
                msg,
                "unknown skill 'nope'; available: ikat, ikat-api, ikat-cli, ikat-mcp"
            ),
            other => panic!("expected a skill error, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dest);
    }
}
