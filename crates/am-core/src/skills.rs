//! Skills per agent (Feature 7): install from a folder, list, remove.
//!
//! A skill is a folder with a `SKILL.md` whose frontmatter has `name` and `description`.
//! Layout per provider:
//! - Claude Code reads `<agent folder>\.claude\skills\<name>\SKILL.md` (this is the layout of
//!   the hive agents; verified there). Whether Claude Code also loads it through `--add-dir`
//!   is UNVERIFIED on this PC.
//! - Every other provider: the layout its CLI reads is UNVERIFIED (not found in the docs we may
//!   use), so skills are stored in the same `.claude\skills` folder, the app's canonical store,
//!   and [`SkillSupport::Unverified`] tells the UI to say so.

use crate::error::{Error, Result};
use crate::layout::AgentLayout;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Largest skill folder accepted (bytes of all files) and deepest nesting, so a wrong folder
/// (a whole drive) is refused instead of copied.
pub const MAX_SKILL_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_SKILL_FILES: usize = 500;
const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillSupport {
    /// A real agent on this provider repeated the marker of an installed skill (docs/spike-skills-providers.md).
    Verified,
    /// Stored in the canonical folder; the provider may not read it (not run, or not installed).
    Unverified,
    /// The CLI was run and does not load skills from the agent folder: install is off.
    NotLoaded,
}

/// Where and how one provider reads skills (milestone 9, plan-m9.md 2.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillsPlan {
    /// Folder inside the agent folder, with `/` separators. Empty: nothing can be installed.
    pub dir: String,
    pub support: SkillSupport,
    /// What was found, with the CLI version and the date, or why it could not be checked.
    pub note: String,
}

impl SkillsPlan {
    /// Install, list and remove work only when there is a folder and the CLI reads it (or it was
    /// not possible to tell).
    pub fn install_allowed(&self) -> bool {
        !self.dir.is_empty() && self.support != SkillSupport::NotLoaded
    }
}

/// The skills folder of a provider. `override_dir` is the user's value from the Providers screen
/// (`skillsDir`); when it is set the support is `Unverified`, because the user, not a run, chose it.
pub fn plan_for(provider: &str, override_dir: &str) -> SkillsPlan {
    let ov = override_dir.trim().trim_matches(['/', '\\']);
    if !ov.is_empty() {
        return SkillsPlan {
            dir: ov.replace('\\', "/"),
            support: SkillSupport::Unverified,
            note: "Folder set by you; not checked by a run.".into(),
        };
    }
    let p = provider.trim().to_ascii_lowercase();
    let (dir, support, note): (&str, SkillSupport, &str) = match p.as_str() {
        "claude" | "claude-code" | "claude_code" => (
            ".claude/skills",
            SkillSupport::Verified,
            "Claude Code: a marker skill in the agent folder was used through --add-dir (run R4.1, 2026-11-14).",
        ),
        "antigravity" | "agy" => (
            ".agents/skills",
            SkillSupport::Verified,
            "agy 1.5.9, 2026-11-17: a marker skill in an --add-dir folder was repeated by a real agent.",
        ),
        "opencode" | "opencode-go" | "opencode_go" | "opencode go" => (
            "",
            SkillSupport::NotLoaded,
            "OpenCode 2.1.3, 2026-11-17: reads skills from <working folder>/.opencode/skills only; a skill in the agent folder was not loaded.",
        ),
        "gemini" => (
            ".claude/skills",
            SkillSupport::Unverified,
            "Gemini CLI 0.68.0, 2026-11-17: no model run was possible (account refused); `gemini skills list` finds skills only in the working folder (.gemini/skills, .agents/skills) and the user folder.",
        ),
        "codex" | "cursor" => (
            ".claude/skills",
            SkillSupport::Unverified,
            "Not installed on this PC on 2026-11-17: not checked.",
        ),
        "custom" => (
            "",
            SkillSupport::NotLoaded,
            "A custom command has no skills folder until you set one on the Providers screen.",
        ),
        _ => (
            ".claude/skills",
            SkillSupport::Unverified,
            "Not checked: no run has shown that this provider reads skills.",
        ),
    };
    SkillsPlan {
        dir: dir.into(),
        support,
        note: note.into(),
    }
}

/// How a provider reads skills (the built-in answer; see [`plan_for`]).
pub fn support_for(provider: &str) -> SkillSupport {
    plan_for(provider, "").support
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    /// Folder name, also the id used to remove it.
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    /// Total size of the skill's files.
    pub bytes: u64,
}

/// `name` and `description` from the `---` frontmatter of a `SKILL.md`.
pub fn parse_frontmatter(text: &str) -> (Option<String>, Option<String>) {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let (mut name, mut desc) = (None, None);
    let rest: Vec<&str> = lines.collect();
    let mut i = 0;
    while i < rest.len() {
        let l = rest[i];
        i += 1;
        if l.trim() == "---" {
            break;
        }
        if l.starts_with(' ') || l.starts_with('\t') {
            continue; // a continuation, read with its key
        }
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let mut v = v.trim().trim_matches(['"', '\'']).trim().to_owned();
        // A block value (`|` or `>`): the indented lines that follow are the text (M4-R9).
        if matches!(v.as_str(), "|" | ">" | "|-" | ">-" | "|+" | ">+") {
            let folded = v.starts_with('>');
            let mut parts: Vec<String> = vec![];
            while i < rest.len()
                && (rest[i].starts_with(' ')
                    || rest[i].starts_with('\t')
                    || rest[i].trim().is_empty())
            {
                if rest[i].trim() == "---" {
                    break;
                }
                parts.push(rest[i].trim().to_owned());
                i += 1;
            }
            v = parts
                .join(if folded { " " } else { "\n" })
                .trim()
                .to_owned();
        }
        match k.trim() {
            "name" if !v.is_empty() => name = Some(v),
            "description" if !v.is_empty() => desc = Some(v),
            _ => {}
        }
    }
    (name, desc)
}

/// A skill name becomes a folder name: letters, digits, `-`, `_`, `.`; no leading dot.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// An `.installing-*` or `.old-*` folder older than this is a leftover.
const STALE_STAGING: std::time::Duration = std::time::Duration::from_secs(600);

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            total += if md.is_dir() {
                dir_size(&e.path())
            } else {
                md.len()
            };
        }
    }
    total
}

/// Skills installed for an agent, sorted by name. A folder without `SKILL.md` is not a skill.
pub fn list(a: &AgentLayout) -> Vec<Skill> {
    list_in(&a.skills())
}

/// [`list`] for a skills folder chosen by the provider (`plan_for`).
pub fn list_in(root: &Path) -> Vec<Skill> {
    let mut v = vec![];
    let Ok(rd) = fs::read_dir(root) else {
        return v;
    };
    for e in rd.flatten() {
        let p = e.path();
        let folder = e.file_name().to_string_lossy().into_owned();
        // Staging and aside folders of an interrupted install are not skills; old ones are
        // swept. A folder whose name cannot be removed by name is not listed (M4-R10).
        if folder.starts_with(".installing-") || folder.starts_with(".old-") {
            let old = fs::metadata(&p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d > STALE_STAGING);
            if old {
                let _ = fs::remove_dir_all(&p); // harmless: leftover of a crash; nothing to report
            }
            continue;
        }
        if !valid_name(&folder) {
            continue;
        }
        let Ok(text) = fs::read_to_string(p.join("SKILL.md")) else {
            continue;
        };
        let (_, desc) = parse_frontmatter(&text);
        v.push(Skill {
            bytes: dir_size(&p),
            name: folder,
            description: desc.unwrap_or_default(),
            path: p,
        });
    }
    v.sort_by(|x, y| x.name.cmp(&y.name));
    v
}

fn copy_tree(
    from: &Path,
    to: &Path,
    depth: usize,
    files: &mut usize,
    bytes: &mut u64,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Error::Invalid("skill folder is nested too deeply".into()));
    }
    fs::create_dir_all(to).map_err(|e| Error::io(to, e))?;
    for e in fs::read_dir(from).map_err(|e| Error::io(from, e))? {
        let e = e.map_err(|e| Error::io(from, e))?;
        let ft = e.file_type().map_err(|x| Error::io(e.path(), x))?;
        if ft.is_symlink() {
            continue; // never follow links out of the folder
        }
        let dest = to.join(e.file_name());
        if ft.is_dir() {
            if e.file_name() == ".git" {
                continue;
            }
            copy_tree(&e.path(), &dest, depth + 1, files, bytes)?;
        } else if ft.is_file() {
            *files += 1;
            *bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            if *files > MAX_SKILL_FILES || *bytes > MAX_SKILL_BYTES {
                return Err(Error::Invalid(
                    "skill folder is too large (500 files or 8 MB)".into(),
                ));
            }
            fs::copy(e.path(), &dest).map_err(|x| Error::io(e.path(), x))?;
        }
    }
    Ok(())
}

/// Install the skill in `source` (a folder with `SKILL.md`) for the agent. The skill's name is
/// the frontmatter `name`, else the folder name. An existing skill of that name is refused
/// unless `replace` is true. The copy is built beside the target and renamed, so a failed copy
/// leaves nothing half-installed.
pub fn install(a: &AgentLayout, source: &Path, replace: bool) -> Result<Skill> {
    install_in(&a.skills(), source, replace)
}

/// [`install`] into a skills folder chosen by the provider (`plan_for`).
pub fn install_in(root: &Path, source: &Path, replace: bool) -> Result<Skill> {
    let md = source.join("SKILL.md");
    let text = fs::read_to_string(&md)
        .map_err(|_| Error::Invalid(format!("no SKILL.md in {}", source.display())))?;
    let (fm_name, desc) = parse_frontmatter(&text);
    let name = fm_name
        .or_else(|| source.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    if !valid_name(&name) {
        return Err(Error::Invalid(format!(
            "skill name `{name}` must be letters, digits, - _ . (max 64)"
        )));
    }
    let target = root.join(&name);
    if target.exists() && !replace {
        return Err(Error::Exists(format!("skill `{name}`")));
    }
    fs::create_dir_all(root).map_err(|e| Error::io(root, e))?;
    let staging = root.join(format!(".installing-{name}"));
    // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
    let _ = fs::remove_dir_all(&staging);
    let (mut files, mut bytes) = (0, 0);
    if let Err(e) = copy_tree(source, &staging, 0, &mut files, &mut bytes) {
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    // Replace by moving the old skill aside first: a failed rename puts it back (M4-R10).
    let aside = root.join(format!(".old-{name}"));
    let had_old = target.exists();
    if had_old {
        let _ = fs::remove_dir_all(&aside); // harmless: a leftover of an earlier crash
        fs::rename(&target, &aside).map_err(|e| Error::io(&target, e))?;
    }
    if let Err(e) = fs::rename(&staging, &target) {
        if had_old {
            let _ = fs::rename(&aside, &target); // harmless: best effort: the old skill comes back
        }
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(&staging);
        return Err(Error::io(&target, e));
    }
    if had_old {
        let _ = fs::remove_dir_all(&aside); // harmless: swept later by `list` if it stays
    }
    Ok(Skill {
        name,
        description: desc.unwrap_or_default(),
        bytes: dir_size(&target),
        path: target,
    })
}

/// Remove an installed skill by name. Only names that [`list`] shows are removable.
pub fn remove(a: &AgentLayout, name: &str) -> Result<()> {
    remove_in(&a.skills(), name)
}

/// [`remove`] from a skills folder chosen by the provider (`plan_for`).
pub fn remove_in(root: &Path, name: &str) -> Result<()> {
    if !valid_name(name) {
        return Err(Error::Invalid(format!("bad skill name `{name}`")));
    }
    let target = root.join(name);
    if !target.join("SKILL.md").is_file() {
        return Err(Error::NotFound(format!("skill `{name}`")));
    }
    fs::remove_dir_all(&target).map_err(|e| Error::io(&target, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::FloorLayout;

    fn agent() -> AgentLayout {
        let d = crate::testutil::tempdir();
        FloorLayout::new(&d).agent("ann")
    }

    fn make_skill(dir: &Path, name_line: &str) {
        fs::create_dir_all(dir.join("refs")).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\n{name_line}description: Does a thing\n---\n# Body\n"),
        )
        .unwrap();
        fs::write(dir.join("refs").join("a.md"), "ref").unwrap();
    }

    #[test]
    fn install_list_remove_round_trip() {
        let a = agent();
        let src = crate::testutil::tempdir().join("my-skill");
        make_skill(&src, "name: pdf-tools\n");
        let s = install(&a, &src, false).unwrap();
        assert_eq!(s.name, "pdf-tools");
        assert!(a.skills().join("pdf-tools/refs/a.md").is_file());
        let l = list(&a);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].description, "Does a thing");
        assert!(l[0].bytes > 0);
        remove(&a, "pdf-tools").unwrap();
        assert!(list(&a).is_empty());
        assert!(remove(&a, "pdf-tools").is_err());
    }

    #[test]
    fn name_falls_back_to_folder_and_duplicates_need_replace() {
        let a = agent();
        let src = crate::testutil::tempdir().join("folder-name");
        make_skill(&src, "");
        assert_eq!(install(&a, &src, false).unwrap().name, "folder-name");
        assert!(matches!(install(&a, &src, false), Err(Error::Exists(_))));
        fs::write(src.join("extra.txt"), "new").unwrap();
        install(&a, &src, true).unwrap();
        assert!(a.skills().join("folder-name/extra.txt").is_file());
    }

    fn skill_with_files(n: usize) -> PathBuf {
        let src = crate::testutil::tempdir().join("big");
        make_skill(&src, "name: big\n"); // SKILL.md + refs/a.md = 2 files
        for i in 0..n.saturating_sub(2) {
            fs::write(src.join(format!("f{i}.txt")), "x").unwrap();
        }
        src
    }

    #[test]
    fn limit_of_500_files_is_exact_and_leaves_nothing_behind() {
        let a = agent();
        // exactly 500 files installs
        install(&a, &skill_with_files(MAX_SKILL_FILES), false).unwrap();
        remove(&a, "big").unwrap();
        // 501 is refused, with no skill and no staging folder left
        let err = install(&a, &skill_with_files(MAX_SKILL_FILES + 1), false).unwrap_err();
        assert!(err.to_string().contains("too large"), "{err}");
        assert!(list(&a).is_empty());
        assert!(!a.skills().join(".installing-big").exists());
        assert!(!a.skills().join("big").exists());
    }

    #[test]
    fn limit_of_8_mb_is_refused_and_leaves_nothing_behind() {
        let a = agent();
        let src = crate::testutil::tempdir().join("heavy");
        make_skill(&src, "name: heavy\n");
        fs::write(src.join("blob.bin"), vec![0u8; MAX_SKILL_BYTES as usize]).unwrap();
        // blob + SKILL.md + refs/a.md is over 8 MB
        let err = install(&a, &src, false).unwrap_err();
        assert!(err.to_string().contains("too large"), "{err}");
        assert!(list(&a).is_empty());
        assert!(!a.skills().join(".installing-heavy").exists());
        // just under the limit installs
        fs::write(
            src.join("blob.bin"),
            vec![0u8; MAX_SKILL_BYTES as usize - 1024],
        )
        .unwrap();
        install(&a, &src, false).unwrap();
    }

    #[test]
    fn nesting_deeper_than_the_limit_is_refused() {
        let a = agent();
        let src = crate::testutil::tempdir().join("deep");
        make_skill(&src, "name: deep\n");
        let mut d = src.clone();
        for i in 0..=MAX_DEPTH + 1 {
            d = d.join(format!("d{i}"));
        }
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("x.txt"), "x").unwrap();
        let err = install(&a, &src, false).unwrap_err();
        assert!(err.to_string().contains("nested"), "{err}");
        assert!(list(&a).is_empty());
    }

    #[test]
    fn git_folders_and_links_are_not_copied() {
        let a = agent();
        let src = crate::testutil::tempdir().join("lean");
        make_skill(&src, "name: lean\n");
        fs::create_dir_all(src.join(".git")).unwrap();
        fs::write(src.join(".git").join("config"), "x").unwrap();
        let outside = crate::testutil::tempdir();
        fs::write(outside.join("secret.txt"), "s").unwrap();
        // a link needs privileges on some systems; the test still checks .git when it fails
        #[cfg(unix)]
        // harmless: test setup; the test checks the result
        let _ = std::os::unix::fs::symlink(&outside, src.join("link"));
        #[cfg(windows)]
        // harmless: test setup; the test checks the result
        let _ = std::os::windows::fs::symlink_dir(&outside, src.join("link"));
        install(&a, &src, false).unwrap();
        let t = a.skills().join("lean");
        assert!(t.join("SKILL.md").is_file());
        assert!(!t.join(".git").exists());
        assert!(!t.join("link").exists());
    }

    #[test]
    fn bad_sources_and_names_are_refused() {
        let a = agent();
        let empty = crate::testutil::tempdir();
        assert!(install(&a, &empty, false).is_err());
        let src = crate::testutil::tempdir().join("x");
        make_skill(&src, "name: ../evil\n");
        assert!(install(&a, &src, false).is_err());
        assert!(remove(&a, "..").is_err());
        assert!(remove(&a, "a/b").is_err());
        assert!(list(&a).is_empty());
    }

    #[test]
    fn support_is_verified_for_claude_only() {
        assert_eq!(support_for("claude"), SkillSupport::Verified);
        assert_eq!(support_for("claude-code"), SkillSupport::Verified);
        assert_eq!(support_for("Claude-Code"), SkillSupport::Verified);
        assert_eq!(support_for("gemini"), SkillSupport::Unverified);
        assert_eq!(support_for(""), SkillSupport::Unverified);
    }
}

#[cfg(test)]
mod m9_tests {
    use super::*;
    use crate::layout::FloorLayout;

    #[test]
    fn a_block_description_is_read_and_staging_folders_are_not_skills() {
        let (n, d) = parse_frontmatter(
            "---\nname: x\ndescription: |\n  first line\n  second line\n---\nbody",
        );
        assert_eq!(n.as_deref(), Some("x"));
        assert_eq!(d.as_deref(), Some("first line\nsecond line"));
        let (_, d) = parse_frontmatter("---\ndescription: >\n  one\n  two\nname: y\n---\n");
        assert_eq!(d.as_deref(), Some("one two"));

        let dir = crate::testutil::tempdir();
        let a = FloorLayout::new(&dir).agent("ann");
        for name in [".installing-z", "bad name", "good"] {
            let p = a.skills().join(name);
            fs::create_dir_all(&p).unwrap();
            fs::write(p.join("SKILL.md"), "---\ndescription: d\n---\n").unwrap();
        }
        let names: Vec<_> = list(&a).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["good"]);
    }

    #[test]
    fn replace_keeps_the_old_skill_when_nothing_fails_and_leaves_no_aside_folder() {
        let dir = crate::testutil::tempdir();
        let a = FloorLayout::new(&dir).agent("ann");
        let src = dir.join("src-skill");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("SKILL.md"), "---\nname: k\ndescription: v1\n---\n").unwrap();
        install(&a, &src, false).unwrap();
        fs::write(src.join("SKILL.md"), "---\nname: k\ndescription: v2\n---\n").unwrap();
        install(&a, &src, true).unwrap();
        assert_eq!(list(&a)[0].description, "v2");
        assert!(!a.skills().join(".old-k").exists());
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    #[test]
    fn each_provider_has_a_plan_and_only_a_run_makes_it_verified() {
        assert_eq!(plan_for("claude", "").support, SkillSupport::Verified);
        let agy = plan_for("antigravity", "");
        assert_eq!(
            (agy.dir.as_str(), agy.support),
            (".agents/skills", SkillSupport::Verified)
        );
        let oc = plan_for("opencode", "");
        assert!(!oc.install_allowed() && oc.support == SkillSupport::NotLoaded);
        let oc_go = plan_for("opencode-go", "");
        assert!(!oc_go.install_allowed() && oc_go.support == SkillSupport::NotLoaded);
        let oc_go_ov = plan_for("opencode-go", ".opencode/skills");
        assert!(oc_go_ov.install_allowed() && oc_go_ov.support == SkillSupport::Unverified);
        assert_eq!(plan_for("gemini", "").support, SkillSupport::Unverified);
        assert_eq!(plan_for("codex", "").support, SkillSupport::Unverified);
        let c = plan_for("custom", "");
        assert!(c.dir.is_empty() && !c.install_allowed());
        // the user's own folder turns install on, unverified
        let own = plan_for("custom", r"my\skills/");
        assert_eq!(own.dir, "my/skills");
        assert!(own.install_allowed() && own.support == SkillSupport::Unverified);
    }
}
