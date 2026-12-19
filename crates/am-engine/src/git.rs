//! Git worktrees for isolated temps. Shells out to `git`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn git_command(repo: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(repo).args(args).stdin(Stdio::null());
    crate::hide_console(&mut cmd);
    cmd
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = git_command(repo, args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// L2: when `project` is a git repository, add `.agentmonitor/` to `.git/info/exclude` so the
/// floor (registry, inboxes, telemetry, worktrees) never lands in the user's `git add -A`.
/// Does nothing for a folder that is not a repository or whose `.git` is a file.
pub fn exclude_floor_dir(project: &Path) -> std::io::Result<bool> {
    let git_dir = project.join(".git");
    if !git_dir.is_dir() {
        return Ok(false);
    }
    let info = git_dir.join("info");
    std::fs::create_dir_all(&info)?;
    let file = info.join("exclude");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let entry = ".agentmonitor/";
    if text.lines().any(|l| {
        matches!(
            l.trim(),
            ".agentmonitor" | ".agentmonitor/" | "/.agentmonitor" | "/.agentmonitor/"
        )
    }) {
        return Ok(false);
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(entry);
    out.push('\n');
    std::fs::write(&file, out)?;
    Ok(true)
}

/// F18.5c: when `project` is a git repository, add the recording patterns of
/// `am_core::layout::MEETING_GIT_EXCLUDES` to `.git/info/exclude` (the `.md` and `.json` files of a
/// meeting stay visible to git). Returns whether the file changed.
pub fn exclude_meetings(project: &Path) -> std::io::Result<bool> {
    let git_dir = project.join(".git");
    if !git_dir.is_dir() {
        return Ok(false);
    }
    let info = git_dir.join("info");
    std::fs::create_dir_all(&info)?;
    let file = info.join("exclude");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut out = text.clone();
    for entry in am_core::layout::MEETING_GIT_EXCLUDES {
        if !text.lines().any(|l| l.trim() == entry) {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(entry);
            out.push('\n');
        }
    }
    if out == text {
        return Ok(false);
    }
    std::fs::write(&file, out)?;
    Ok(true)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
    pub repo: PathBuf,
    pub base_commit: String,
}

/// Create `dest` as a worktree of the repo containing `cwd`, on a new branch.
/// Fails (with the git message) when `cwd` is not in a repo or the repo has no commit yet.
pub fn create_worktree(cwd: &Path, dest: &Path, branch: &str) -> Result<Worktree, String> {
    let top = git(cwd, &["rev-parse", "--show-toplevel"])?;
    let repo = PathBuf::from(top);
    let base = git(&repo, &["rev-parse", "--verify", "HEAD"])?;
    if let Some(p) = dest.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            branch,
            &dest.to_string_lossy(),
            "HEAD",
        ],
    )?;
    Ok(Worktree {
        path: dest.to_path_buf(),
        branch: branch.to_owned(),
        repo,
        base_commit: base,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// Branch kept (it has commits ahead of the base), if any.
    pub kept_branch: Option<String>,
    pub commits: u32,
    pub committed_leftovers: bool,
}

/// Commit leftovers on the temp branch, remove the worktree, keep the branch when it has commits.
pub fn finish_worktree(wt: &Worktree) -> Result<Finished, String> {
    let mut leftovers = false;
    if wt.path.is_dir() {
        let status = git(&wt.path, &["status", "--porcelain"])?;
        if !status.is_empty() {
            git(&wt.path, &["add", "-A"])?;
            git(
                &wt.path,
                &[
                    "-c",
                    "user.name=Agent Monitor",
                    "-c",
                    "user.email=agent-monitor@localhost",
                    "commit",
                    "-q",
                    "-m",
                    "Agent Monitor: uncommitted work of temp on finish",
                ],
            )?;
            leftovers = true;
        }
    }
    let commits: u32 = git(
        &wt.repo,
        &[
            "rev-list",
            "--count",
            &format!("{}..{}", wt.base_commit, wt.branch),
        ],
    )
    .ok()
    .and_then(|s| s.parse().ok())
    .unwrap_or(0);
    git(
        &wt.repo,
        &["worktree", "remove", "--force", &wt.path.to_string_lossy()],
    )?;
    let kept = if commits > 0 {
        Some(wt.branch.clone())
    } else {
        // harmless: the branch may already be gone
        let _ = git(&wt.repo, &["branch", "-D", &wt.branch]);
        None
    };
    Ok(Finished {
        kept_branch: kept,
        commits,
        committed_leftovers: leftovers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_dir_is_excluded_once_and_non_repos_are_left_alone() {
        let d = std::env::temp_dir().join(format!("am-excl-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".git").join("info")).unwrap();
        std::fs::write(d.join(".git").join("info").join("exclude"), "*.log").unwrap();
        assert!(exclude_floor_dir(&d).unwrap());
        assert!(
            !exclude_floor_dir(&d).unwrap(),
            "second call changes nothing"
        );
        let t = std::fs::read_to_string(d.join(".git").join("info").join("exclude")).unwrap();
        assert_eq!(t, "*.log\n.agentmonitor/\n");
        let plain = std::env::temp_dir().join(format!("am-excl-plain-{}", std::process::id()));
        std::fs::create_dir_all(&plain).unwrap();
        assert!(!exclude_floor_dir(&plain).unwrap());
        assert!(!plain.join(".git").exists());
    }

    fn have_git() -> bool {
        let mut cmd = Command::new("git");
        cmd.arg("--version").stdin(Stdio::null());
        crate::hide_console(&mut cmd);
        cmd.output().map(|o| o.status.success()).unwrap_or(false)
    }

    fn repo() -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("am-git-{}-{}", std::process::id(), rand_suffix()));
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q"]).unwrap();
        std::fs::write(d.join("a.txt"), "a").unwrap();
        git(&d, &["add", "-A"]).unwrap();
        git(
            &d,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                "init",
            ],
        )
        .unwrap();
        d
    }

    fn rand_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    #[test]
    fn worktree_with_leftovers_keeps_branch() {
        if !have_git() {
            return;
        }
        let r = repo();
        let dest = r.join("..").join(format!("wt-{}", rand_suffix()));
        let wt = create_worktree(&r, &dest, "temp/t1").unwrap();
        assert!(wt.path.join("a.txt").exists());
        std::fs::write(wt.path.join("new.txt"), "work").unwrap();
        let f = finish_worktree(&wt).unwrap();
        assert_eq!(f.kept_branch.as_deref(), Some("temp/t1"));
        assert_eq!(f.commits, 1);
        assert!(f.committed_leftovers);
        assert!(!wt.path.exists());
        assert!(git(&r, &["branch", "--list", "temp/t1"])
            .unwrap()
            .contains("temp/t1"));
    }

    #[test]
    fn untouched_worktree_drops_branch() {
        if !have_git() {
            return;
        }
        let r = repo();
        let dest = r.join("..").join(format!("wt-{}", rand_suffix()));
        let wt = create_worktree(&r, &dest, "temp/t2").unwrap();
        let f = finish_worktree(&wt).unwrap();
        assert_eq!(f.kept_branch, None);
        assert!(git(&r, &["branch", "--list", "temp/t2"])
            .unwrap()
            .is_empty());
    }

    #[test]
    fn repo_without_commit_fails_cleanly() {
        if !have_git() {
            return;
        }
        let d = std::env::temp_dir().join(format!("am-git-empty-{}", rand_suffix()));
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q"]).unwrap();
        assert!(create_worktree(&d, &d.join("..").join("wtx"), "temp/x").is_err());
    }

    #[test]
    fn not_a_repo_fails() {
        if !have_git() {
            return;
        }
        let d = std::env::temp_dir().join(format!("am-git-none-{}", rand_suffix()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(create_worktree(&d, &d.join("wt"), "temp/y").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn git_command_runs_non_interactively_with_hidden_console() {
        if !have_git() {
            return;
        }
        let r = repo();
        let out = git_command(&r, &["status", "--porcelain"])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
        let _ = std::fs::remove_dir_all(&r);
    }
}
