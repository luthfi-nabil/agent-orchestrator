//! `model` part: memory (moved out of `model.rs`, M9-F01).

// ---- memory and skills (milestone 4, plan 3.5 and 3.8) ---------------------------------------------

/// Default memory cap (plan 3.8): 32 KB.
pub const MEMORY_CAP_DEFAULT: u64 = 32 * 1024;
/// Smallest cap the engine accepts.
pub const MEMORY_CAP_MIN: u64 = 2048;
/// `handoff.md` keeps this many sections; the 13th moves out.
pub const HANDOFF_KEEP: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffSec {
    pub title: String,
    pub touched: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub time: String,
    /// `memory.md` or `handoff.md`.
    pub source: String,
    pub file: String,
    pub title: String,
    pub bytes: u64,
}

/// One agent's memory files as the Memory tab shows them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MemoryData {
    pub memory: String,
    pub memory_bytes: u64,
    pub cap_bytes: u64,
    /// Rules part alone (never moved).
    pub rules: String,
    pub handoff: String,
    pub handoff_sections: Vec<HandoffSec>,
    pub archive_index: Vec<ArchiveEntry>,
    pub archive_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub path: String,
    pub bytes: u64,
}

/// One agent's installed skills.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillsData {
    /// The provider is known to read skills from this folder (Claude Code).
    pub verified: bool,
    pub skills: Vec<SkillInfo>,
    /// Skills folder inside the agent folder (empty: this provider has none).
    pub dir: String,
    /// Install is on. Off when the CLI does not load skills from the agent folder.
    pub install_allowed: bool,
    /// What was found, with the CLI version and the date, or why it could not be checked.
    pub note: String,
    /// `NotLoaded` lists the copied skills as "not loaded by this CLI".
    pub not_loaded: bool,
}

/// Split `memory.md` into its `## ` sections: (heading, body). Text before the first heading is
/// kept as a section with an empty heading.
pub fn split_sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            out.push((h.trim().to_string(), String::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        } else if !line.trim().is_empty() && !line.starts_with("# ") {
            out.push((String::new(), format!("{line}\n")));
        }
    }
    for s in &mut out {
        s.1 = s.1.trim().to_string();
    }
    out
}

/// A Rules heading: the one rule of `am_core::memory` (exact word, optional leading symbol), so
/// the screen pins what the trim keeps (R4.4).
pub fn is_rules_heading(h: &str) -> bool {
    am_core::memory::is_rules_heading(&format!("## {}", h.trim_start_matches('#').trim()))
}

pub fn fmt_bytes(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}
