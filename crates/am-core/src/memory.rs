//! Agent memory (Feature 6): `memory.md` with a Rules part that never moves, `handoff.md` with
//! the newest 12 sections, a size cap, and an archive (`memory-archive-raw*.md` holds the moved
//! text word for word, `memory-archive.md` indexes it).
//!
//! Pure file work, no processes. Notes are moved oldest first, where oldest = first in the file.

use crate::error::{Error, Result};
use crate::fsutil::{append_line, atomic_write};
use crate::layout::AgentLayout;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// Handoff sections kept; older ones move to the archive.
pub const HANDOFF_KEEP: usize = 12;
/// A raw archive file is closed and a new one started past this size.
pub const ARCHIVE_ROLL_BYTES: u64 = 256 * 1024;
/// After a trim the file is brought down to this share of the cap, so the next small
/// append does not trim again.
pub const CAP_LOW_WATER_PERCENT: u64 = 75;

/// What one trim did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ArchiveReport {
    /// `memory.md` or `handoff.md`.
    pub source: String,
    /// Notes (memory) or sections (handoff) moved.
    pub moved: usize,
    pub bytes_moved: u64,
    /// File name the text went to (inside the agent folder); `None` when nothing moved.
    pub archive_file: Option<String>,
    /// Size of the source file after the trim.
    pub bytes_after: u64,
}

/// One line of `memory-archive.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveIndexEntry {
    pub time: String,
    pub source: String,
    pub file: String,
    pub title: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffSection {
    /// The heading line without `## `.
    pub title: String,
    /// The `_touched: ..._` value, when present.
    pub touched: Option<String>,
}

/// Everything the Memory tab shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryView {
    pub memory: String,
    pub memory_bytes: u64,
    pub cap_bytes: u64,
    /// The Rules part alone (heading included), empty when the file has none.
    pub rules: String,
    pub handoff: String,
    pub handoff_sections: Vec<HandoffSection>,
    pub archive_index: Vec<ArchiveIndexEntry>,
    /// Raw archive files that exist, in order.
    pub archive_files: Vec<String>,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Error::io(path, e)),
    }
}

/// The Rules heading: `## Rules` or `## Rules (never moved)`, with an optional leading symbol
/// (the hive writes `## 📏 Rules (never moved)`). A heading that only mentions "rules" is a
/// note section (R4.4). The UI uses this function too.
pub fn is_rules_heading(line: &str) -> bool {
    let Some(h) = line.trim_end_matches(['\n', '\r']).strip_prefix("## ") else {
        return false;
    };
    let h = h
        .trim()
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim();
    let h = h.to_ascii_lowercase();
    h == "rules" || h == "rules (never moved)"
}

fn is_bullet(line: &str) -> bool {
    line.starts_with("- ") || line.starts_with("* ")
}

// ---- memory.md parsing -------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SegKind {
    /// Title, headings, the Rules part: never moved.
    Fixed,
    /// A note: one bullet entry, or the prose body of a `## ` section that has no bullets.
    Note,
}

#[derive(Debug, Clone)]
struct Seg {
    kind: SegKind,
    /// The `## ` heading the segment sits under (without `## `), if any.
    section: Option<String>,
    text: String,
}

/// Split `memory.md` into fixed parts and notes. Concatenating every `text` gives the file back.
fn parse_memory(text: &str) -> Vec<Seg> {
    let mut segs: Vec<Seg> = vec![];
    let mut section: Option<String> = None;
    let mut in_rules = false;
    let mut in_fence = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        let new_seg = |kind, section: &Option<String>| Seg {
            kind,
            section: section.clone(),
            text: line.to_owned(),
        };
        // A `## ` line inside a code block is text, not a heading (M4-R15).
        let fence_line = bare.trim_start().starts_with("```");
        if in_fence || fence_line {
            if fence_line {
                in_fence = !in_fence;
            }
            match segs.last_mut() {
                Some(l) => l.text.push_str(line),
                None => segs.push(new_seg(SegKind::Fixed, &section)),
            }
            continue;
        }
        // A `### ` sub-heading is fixed text; the notes under it move on their own (M4-R15).
        if !in_rules && bare.starts_with("### ") {
            segs.push(new_seg(SegKind::Fixed, &section));
            continue;
        }
        if let Some(h) = bare.strip_prefix("## ") {
            section = Some(h.trim().to_owned());
            in_rules = is_rules_heading(bare);
            segs.push(new_seg(SegKind::Fixed, &section));
            continue;
        }
        if in_rules {
            match segs.last_mut() {
                Some(l) if l.kind == SegKind::Fixed => l.text.push_str(line),
                _ => segs.push(new_seg(SegKind::Fixed, &section)),
            }
            continue;
        }
        if is_bullet(bare) {
            segs.push(new_seg(SegKind::Note, &section));
            continue;
        }
        let blank = bare.trim().is_empty();
        match segs.last_mut() {
            // Continuation (or trailing blank line) of the entry above.
            Some(l) if l.kind == SegKind::Note => l.text.push_str(line),
            Some(l) if l.kind == SegKind::Fixed && (blank || section.is_none()) => {
                l.text.push_str(line)
            }
            // Prose under a `## ` heading with no bullets: that body is one note.
            _ if !blank && section.is_some() => segs.push(new_seg(SegKind::Note, &section)),
            Some(l) => l.text.push_str(line),
            None => segs.push(new_seg(SegKind::Fixed, &section)),
        }
    }
    segs
}

fn first_line_title(text: &str) -> String {
    let t = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let t = t.trim_start_matches(['-', '*', '#', ' ']);
    // ` | ` separates index fields, so it cannot appear inside a title.
    t.replace(" | ", " / ").chars().take(80).collect()
}

// ---- archive -----------------------------------------------------------------------------------

/// Highest-numbered raw archive that exists (1 when none do).
fn current_raw_number(a: &AgentLayout) -> u32 {
    let mut n = 1;
    while a.memory_archive_raw(n + 1).exists() {
        n += 1;
    }
    n
}

/// Raw archive files that exist, oldest first, as file names.
pub fn archive_files(a: &AgentLayout) -> Vec<String> {
    let mut v = vec![];
    let mut n = 1;
    while a.memory_archive_raw(n).exists() {
        if let Some(name) = a.memory_archive_raw(n).file_name() {
            v.push(name.to_string_lossy().into_owned());
        }
        n += 1;
    }
    v
}

/// Append `(section, text)` chunks word for word to the raw archive and one index line per chunk.
/// Returns the raw file name. Written before the source is rewritten, so a crash duplicates
/// text rather than losing it.
fn archive_chunks(
    a: &AgentLayout,
    source: &str,
    chunks: &[(Option<String>, String)],
) -> Result<String> {
    let mut n = current_raw_number(a);
    let raw_len = |n| {
        fs::metadata(a.memory_archive_raw(n))
            .map(|m| m.len())
            .unwrap_or(0)
    };
    let add: u64 = chunks.iter().map(|c| c.1.len() as u64).sum();
    if raw_len(n) > 0 && raw_len(n) + add > ARCHIVE_ROLL_BYTES {
        n += 1;
    }
    let raw_path = a.memory_archive_raw(n);
    let raw_name = raw_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let when = now();
    let mut raw = read(&raw_path)?;
    for (section, text) in chunks {
        raw.push_str(&format!(
            "<!-- archived {when} | source: {source} | section: {} -->\n",
            section.as_deref().unwrap_or("-")
        ));
        raw.push_str(text);
        if !text.ends_with('\n') {
            raw.push('\n');
        }
    }
    atomic_write(&raw_path, raw.as_bytes())?;

    let idx = a.memory_archive();
    if !idx.exists() {
        atomic_write(
            &idx,
            b"# Archive index\n\nOne line per moved note: time | source | raw file | first words | size.\n\n",
        )?;
    }
    for (_, text) in chunks {
        append_line(
            &idx,
            &format!(
                "- {when} | {source} | {raw_name} | {} | {} bytes",
                first_line_title(text),
                text.len()
            ),
        )?;
    }
    Ok(raw_name)
}

/// Read `memory-archive.md` as entries (lines that do not parse are skipped).
pub fn read_archive_index(a: &AgentLayout) -> Vec<ArchiveIndexEntry> {
    let text = read(&a.memory_archive()).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let l = l.strip_prefix("- ")?;
            let parts: Vec<&str> = l.splitn(5, " | ").collect();
            if parts.len() != 5 {
                return None;
            }
            let bytes = parts[4].trim().strip_suffix(" bytes")?.parse().ok()?;
            Some(ArchiveIndexEntry {
                time: parts[0].into(),
                source: parts[1].into(),
                file: parts[2].into(),
                title: parts[3].into(),
                bytes,
            })
        })
        .collect()
}

// ---- memory.md cap -----------------------------------------------------------------------------

/// Keep `memory.md` within `cap_bytes`: when it is over, move the oldest notes (never the Rules
/// part, the title or any heading) to the archive until it is at 75% of the cap or nothing
/// movable is left.
pub fn enforce_memory_cap(a: &AgentLayout, cap_bytes: u64) -> Result<ArchiveReport> {
    let text = read(&a.memory())?;
    let mut report = ArchiveReport {
        source: "memory.md".into(),
        bytes_after: text.len() as u64,
        ..Default::default()
    };
    if text.len() as u64 <= cap_bytes {
        return Ok(report);
    }
    let target = cap_bytes * CAP_LOW_WATER_PERCENT / 100;
    let mut segs = parse_memory(&text);
    let mut size = text.len() as u64;
    let mut moved: Vec<(Option<String>, String)> = vec![];
    let mut keep = vec![true; segs.len()];
    for (i, s) in segs.iter().enumerate() {
        if size <= target {
            break;
        }
        if s.kind == SegKind::Note {
            size -= s.text.len() as u64;
            keep[i] = false;
            moved.push((s.section.clone(), s.text.clone()));
        }
    }
    if moved.is_empty() {
        return Ok(report);
    }
    if read(&a.memory())? != text {
        // The agent wrote meanwhile: leave it, the next timed trim sees the new text (M4-R5).
        return Ok(report);
    }
    let file = archive_chunks(a, "memory.md", &moved)?;
    let mut i = 0;
    segs.retain(|_| {
        i += 1;
        keep[i - 1]
    });
    let out: String = segs.iter().map(|s| s.text.as_str()).collect();
    atomic_write(&a.memory(), out.as_bytes())?;
    report.moved = moved.len();
    report.bytes_moved = moved.iter().map(|m| m.1.len() as u64).sum();
    report.archive_file = Some(file);
    report.bytes_after = out.len() as u64;
    Ok(report)
}

// ---- handoff.md --------------------------------------------------------------------------------

struct HSection {
    title: String,
    touched: Option<String>,
    text: String,
}

/// Split `handoff.md` into the part before the first `## ` heading and its sections.
fn parse_handoff(text: &str) -> (String, Vec<HSection>) {
    let mut head = String::new();
    let mut secs: Vec<HSection> = vec![];
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if let Some(h) = bare.strip_prefix("## ") {
            secs.push(HSection {
                title: h.trim().to_owned(),
                touched: None,
                text: line.to_owned(),
            });
            continue;
        }
        match secs.last_mut() {
            Some(s) => {
                if s.touched.is_none() {
                    if let Some(v) = bare
                        .trim()
                        .strip_prefix("_touched:")
                        .and_then(|v| v.strip_suffix('_'))
                    {
                        s.touched = Some(v.trim().to_owned());
                    }
                }
                s.text.push_str(line)
            }
            None => head.push_str(line),
        }
    }
    (head, secs)
}

/// Sort key for `_touched_`: RFC 3339, or a date and time with a `T` or a space, with or without
/// seconds, zone, `Z` or `UTC`, or a bare date. Anything else is `None` (M4-R6).
fn touched_key(t: &Option<String>) -> Option<i64> {
    let t = t.as_deref()?.trim();
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(t) {
        return Some(d.timestamp_millis());
    }
    let bare = t
        .trim_end_matches("UTC")
        .trim_end_matches("utc")
        .trim_end_matches('Z')
        .trim();
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(bare, fmt) {
            return Some(d.and_utc().timestamp_millis());
        }
    }
    chrono::NaiveDate::parse_from_str(bare, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|d| d.and_utc().timestamp_millis())
}

/// One sort key per section: its own time, or when it has none the time of the nearest section
/// above it (so a section the agent wrote with an odd time is ranked by file position, not
/// always oldest). Sections before any parsable time are oldest.
fn ranked_times(secs: &[HSection]) -> Vec<Option<i64>> {
    let mut last = None;
    secs.iter()
        .map(|s| {
            if let Some(k) = touched_key(&s.touched) {
                last = Some(k);
            }
            // No `_touched_` line at all stays oldest; an odd value ranks by position.
            touched_key(&s.touched).or(if s.touched.is_some() { last } else { None })
        })
        .collect()
}

/// The sections of `handoff.md` in file order.
pub fn handoff_sections(a: &AgentLayout) -> Vec<HandoffSection> {
    let (_, secs) = parse_handoff(&read(&a.handoff()).unwrap_or_default());
    secs.into_iter()
        .map(|s| HandoffSection {
            title: s.title,
            touched: s.touched,
        })
        .collect()
}

/// Keep the newest `keep` sections of `handoff.md` (by `_touched_`, ties go to the later one in
/// the file); the rest move to the archive word for word. Kept sections keep their file order.
pub fn trim_handoff(a: &AgentLayout, keep: usize) -> Result<ArchiveReport> {
    let text = read(&a.handoff())?;
    let mut report = ArchiveReport {
        source: "handoff.md".into(),
        bytes_after: text.len() as u64,
        ..Default::default()
    };
    let (head, secs) = parse_handoff(&text);
    if secs.len() <= keep {
        return Ok(report);
    }
    let times = ranked_times(&secs);
    let key = |i: usize| (times[i], i);
    let mut order: Vec<usize> = (0..secs.len()).collect();
    order.sort_by(|&x, &y| key(y).cmp(&key(x))); // newest first
    let mut gone: Vec<usize> = order[keep..].to_vec();
    gone.sort_by_key(|&i| key(i)); // oldest first into the archive
    let mut drop = vec![false; secs.len()];
    for &i in &gone {
        drop[i] = true;
    }
    let moved: Vec<(Option<String>, String)> = gone
        .iter()
        .map(|&i| (Some(secs[i].title.clone()), secs[i].text.clone()))
        .collect();
    if read(&a.handoff())? != text {
        // The agent wrote meanwhile: leave it, the next timed trim sees the new text (M4-R5).
        return Ok(report);
    }
    let file = archive_chunks(a, "handoff.md", &moved)?;
    let mut out = head;
    for (i, s) in secs.iter().enumerate() {
        if !drop[i] {
            out.push_str(&s.text);
        }
    }
    atomic_write(&a.handoff(), out.as_bytes())?;
    report.moved = moved.len();
    report.bytes_moved = moved.iter().map(|m| m.1.len() as u64).sum();
    report.archive_file = Some(file);
    report.bytes_after = out.len() as u64;
    Ok(report)
}

/// Both trims in one call (what the engine runs on a timer and after a clear). Only trims that
/// moved something are returned.
pub fn compact(a: &AgentLayout, cap_bytes: u64) -> Result<Vec<ArchiveReport>> {
    let mut v = vec![];
    let r = trim_handoff(a, HANDOFF_KEEP)?;
    if r.moved > 0 {
        v.push(r);
    }
    let r = enforce_memory_cap(a, cap_bytes)?;
    if r.moved > 0 {
        v.push(r);
    }
    Ok(v)
}

// ---- clear summary -----------------------------------------------------------------------------

/// Safety net for a clear: when the agent did not touch `handoff.md` since `since`, the app adds
/// a section so the reset never loses the fact that work was in flight. Returns whether it wrote.
pub fn stamp_clear_summary(
    a: &AgentLayout,
    agent_name: &str,
    since: std::time::SystemTime,
) -> Result<bool> {
    stamp_clear(a, agent_name, since, "context cleared")
}

/// Like [`stamp_clear_summary`] for a clear that is only queued (queue paused): the section says
/// "clear requested", because the reset has not been typed yet.
pub fn stamp_clear_requested(
    a: &AgentLayout,
    agent_name: &str,
    since: std::time::SystemTime,
) -> Result<bool> {
    stamp_clear(a, agent_name, since, "context clear requested")
}

fn stamp_clear(
    a: &AgentLayout,
    agent_name: &str,
    since: std::time::SystemTime,
    what: &str,
) -> Result<bool> {
    let p = a.handoff();
    let modified = fs::metadata(&p).and_then(|m| m.modified()).ok();
    if modified.is_some_and(|m| m >= since) {
        return Ok(false);
    }
    let when = now();
    let mut text = read(&p)?;
    // One `context-clear` section at a time: a later clear replaces it, so repeated clears do
    // not push real work out of the 12 sections (M4-R16).
    let (head, secs) = parse_handoff(&text);
    if secs.iter().any(|x| x.title.starts_with("context-clear |")) {
        let mut out = head;
        for sec in secs
            .iter()
            .filter(|x| !x.title.starts_with("context-clear |"))
        {
            out.push_str(&sec.text);
        }
        text = out;
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!(
        "\n## context-clear | {agent_name} was cleared by the app\n_touched: {when}_\n\
         State: {what} at {when}; the agent did not update this file first, so what it was doing is unknown.\n\
         Next: read memory.md Rules and the sections above; ask whoever dispatched you if work was in flight.\n\
         Files: -\nOpen: -\n"
    ));
    atomic_write(&p, text.as_bytes())?;
    Ok(true)
}

// ---- view --------------------------------------------------------------------------------------

/// The Rules part of `memory.md` (heading and body), empty when the file has none.
pub fn rules_part(memory: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in memory.split_inclusive('\n') {
        if line.starts_with("## ") {
            inside = is_rules_heading(line);
        }
        if inside {
            out.push_str(line);
        }
    }
    out
}

pub fn view(a: &AgentLayout, cap_bytes: u64) -> MemoryView {
    let memory = read(&a.memory()).unwrap_or_default();
    let handoff = read(&a.handoff()).unwrap_or_default();
    MemoryView {
        memory_bytes: memory.len() as u64,
        cap_bytes,
        rules: rules_part(&memory),
        handoff_sections: handoff_sections(a),
        archive_index: read_archive_index(a),
        archive_files: archive_files(a),
        memory,
        handoff,
    }
}

/// Text of one raw archive file (for the "open archive" view). Only names from
/// [`archive_files`] are accepted.
pub fn read_archive_file(a: &AgentLayout, file: &str) -> Result<String> {
    if !archive_files(a).iter().any(|f| f == file) {
        return Err(Error::NotFound(format!("archive file `{file}`")));
    }
    read(&a.dir().join(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::FloorLayout;

    fn agent() -> AgentLayout {
        let d = crate::testutil::tempdir();
        let a = FloorLayout::new(&d).agent("ann");
        fs::create_dir_all(a.dir()).unwrap();
        a
    }

    fn memory_with(n: usize) -> String {
        let mut s = String::from(
            "# Memory: Ann\n\n## \u{1F4CF} Rules (never moved)\n- always read handoff first\n- never push\n\n## Notes\n",
        );
        for i in 0..n {
            s.push_str(&format!(
                "- note {i:03} {}\n  continued line {i}\n",
                "x".repeat(60)
            ));
        }
        s
    }

    #[test]
    fn rules_and_headings_never_move_and_archive_is_word_for_word() {
        let a = agent();
        fs::write(a.memory(), memory_with(40)).unwrap();
        let r = enforce_memory_cap(&a, 1500).unwrap();
        assert!(r.moved > 0);
        let after = fs::read_to_string(a.memory()).unwrap();
        assert!(after.len() as u64 <= 1500 * 75 / 100);
        assert!(after.contains("- always read handoff first\n- never push\n"));
        assert!(after.starts_with("# Memory: Ann\n"));
        assert!(after.contains("## Notes\n"));
        assert!(!after.contains("note 000"));
        assert!(after.contains("note 039"));
        let raw = fs::read_to_string(a.memory_archive_raw(1)).unwrap();
        for i in 0..r.moved {
            let note = format!("- note {i:03} {}\n  continued line {i}\n", "x".repeat(60));
            assert!(raw.contains(&note), "note {i} not verbatim in archive");
        }
        for i in 0..40 {
            let key = format!("note {i:03}");
            assert!(after.contains(&key) || raw.contains(&key));
        }
        let idx = read_archive_index(&a);
        assert_eq!(idx.len(), r.moved);
        assert_eq!(idx[0].file, "memory-archive-raw.md");
        assert!(idx[0].title.starts_with("note 000"));
    }

    #[test]
    fn under_cap_changes_nothing_and_a_rules_only_file_cannot_shrink() {
        let a = agent();
        fs::write(a.memory(), memory_with(2)).unwrap();
        let r = enforce_memory_cap(&a, 32 * 1024).unwrap();
        assert_eq!(r.moved, 0);
        assert!(!a.memory_archive_raw(1).exists());
        let rules_only = format!("# M\n\n## Rules\n{}\n", "- r\n".repeat(500));
        fs::write(a.memory(), &rules_only).unwrap();
        let r = enforce_memory_cap(&a, 100).unwrap();
        assert_eq!(r.moved, 0);
        assert_eq!(fs::read_to_string(a.memory()).unwrap(), rules_only);
    }

    #[test]
    fn preamble_bullets_like_the_hive_memory_are_notes() {
        let a = agent();
        let mut s = String::from("# Memory X\n\n_Append notes below._\n");
        for i in 0..30 {
            s.push_str(&format!("- fact {i} {}\n", "y".repeat(50)));
        }
        s.push_str("\n## \u{1F4CF} Rules (never moved)\n- keep me\n");
        fs::write(a.memory(), &s).unwrap();
        let r = enforce_memory_cap(&a, 1000).unwrap();
        assert!(r.moved > 0);
        let after = fs::read_to_string(a.memory()).unwrap();
        assert!(after.contains("_Append notes below._"));
        assert!(after.contains("- keep me"));
        assert!(!after.contains("fact 0 "));
    }

    #[test]
    fn archive_rolls_to_a_new_file() {
        let a = agent();
        fs::write(
            a.memory_archive_raw(1),
            "z".repeat(ARCHIVE_ROLL_BYTES as usize),
        )
        .unwrap();
        fs::write(a.memory(), memory_with(40)).unwrap();
        let r = enforce_memory_cap(&a, 1500).unwrap();
        assert_eq!(r.archive_file.as_deref(), Some("memory-archive-raw-2.md"));
        assert_eq!(archive_files(&a).len(), 2);
    }

    fn handoff_with(n: usize) -> String {
        let mut s = String::from("# Handoff: Ann\n\n_One section per piece of work._\n");
        for i in 0..n {
            s.push_str(&format!(
                "\n## W-{i} | work {i}\n_touched: 2026-11-{:02}T10:00:00Z_\nState: s{i}\n",
                i + 1
            ));
        }
        s
    }

    #[test]
    fn thirteenth_handoff_section_moves_out_oldest_by_touched() {
        let a = agent();
        // The first section is the newest: it stays, W-1 goes.
        let h = handoff_with(13).replacen(
            "_touched: 2026-11-01T10:00:00Z_",
            "_touched: 2026-12-01T10:00:00Z_",
            1,
        );
        fs::write(a.handoff(), &h).unwrap();
        let r = trim_handoff(&a, HANDOFF_KEEP).unwrap();
        assert_eq!(r.moved, 1);
        let after = fs::read_to_string(a.handoff()).unwrap();
        assert!(after.contains("## W-0 |"));
        assert!(!after.contains("## W-1 |"));
        assert_eq!(handoff_sections(&a).len(), 12);
        assert!(after.starts_with("# Handoff: Ann\n"));
        let raw = fs::read_to_string(a.memory_archive_raw(1)).unwrap();
        assert!(raw.contains("## W-1 | work 1\n_touched: 2026-11-02T10:00:00Z_\nState: s1\n"));
        assert_eq!(read_archive_index(&a)[0].source, "handoff.md");
    }

    #[test]
    fn twelve_sections_stay_and_untimed_sections_are_oldest() {
        let a = agent();
        fs::write(a.handoff(), handoff_with(12)).unwrap();
        assert_eq!(trim_handoff(&a, 12).unwrap().moved, 0);
        let mut h = handoff_with(12);
        h.push_str("\n## no-time | old\nState: ?\n");
        fs::write(a.handoff(), &h).unwrap();
        let r = trim_handoff(&a, 12).unwrap();
        assert_eq!(r.moved, 1);
        assert!(!fs::read_to_string(a.handoff()).unwrap().contains("no-time"));
    }

    #[test]
    fn clear_stamp_only_when_handoff_untouched() {
        let a = agent();
        fs::write(a.handoff(), handoff_with(1)).unwrap();
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        assert!(stamp_clear_summary(&a, "Ann", future).unwrap());
        assert!(fs::read_to_string(a.handoff())
            .unwrap()
            .contains("## context-clear |"));
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        assert!(!stamp_clear_summary(&a, "Ann", past).unwrap());
    }

    #[test]
    fn view_reports_rules_sections_and_index() {
        let a = agent();
        fs::write(a.memory(), memory_with(3)).unwrap();
        fs::write(a.handoff(), handoff_with(2)).unwrap();
        let v = view(&a, 1000);
        assert!(v.rules.starts_with("## \u{1F4CF} Rules"));
        assert!(v.rules.contains("never push"));
        assert!(!v.rules.contains("note 000"));
        assert_eq!(v.handoff_sections.len(), 2);
        assert_eq!(
            v.handoff_sections[0].touched.as_deref(),
            Some("2026-11-01T10:00:00Z")
        );
        assert!(read_archive_file(&a, "../x").is_err());
    }
}

#[cfg(test)]
mod m9_tests {
    use super::*;

    #[test]
    fn only_the_rules_heading_is_pinned() {
        assert!(is_rules_heading("## Rules"));
        assert!(is_rules_heading("## 📏 Rules (never moved)"));
        assert!(is_rules_heading("## Rules (never moved)\n"));
        assert!(!is_rules_heading("## Rules of thumb I learned"));
        assert!(!is_rules_heading("## Build rules"));
        assert!(!is_rules_heading("### Rules"));
    }

    #[test]
    fn a_heading_inside_a_code_fence_and_a_sub_heading_are_not_note_headings() {
        let text = "# T\n\n## Notes\n- a\n```\n## not a heading\n```\n### Sub\n- b\n";
        let segs = parse_memory(text);
        let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, text);
        // the fenced block stays with note `a`; `### Sub` is fixed text
        assert!(segs
            .iter()
            .any(|s| s.kind == SegKind::Note && s.text.contains("## not a heading")));
        assert!(segs
            .iter()
            .any(|s| s.kind == SegKind::Fixed && s.text == "### Sub\n"));
        assert_eq!(
            segs.iter()
                .filter(|s| s.section.as_deref() == Some("not a heading"))
                .count(),
            0
        );
    }

    #[test]
    fn touched_formats_are_read_and_odd_ones_rank_by_position() {
        for t in [
            "2026-11-14T10:00",
            "2026-11-14 10:00",
            "2026-11-14 10:00:05 UTC",
            "2026-11-14T10:00:00Z",
        ] {
            assert!(touched_key(&Some(t.into())).is_some(), "{t}");
        }
        assert!(touched_key(&Some("yesterday".into())).is_none());
        let sec = |t: &str| HSection {
            title: "x".into(),
            touched: Some(t.into()),
            text: String::new(),
        };
        let ranked = ranked_times(&[
            sec("2026-11-14 10:00"),
            sec("sometime"),
            sec("2026-11-14 11:00"),
        ]);
        assert_eq!(ranked[1], ranked[0]);
        assert!(ranked[2] > ranked[1]);
    }

    #[test]
    fn a_second_clear_replaces_the_context_clear_section() {
        let dir = crate::testutil::tempdir();
        let a = crate::layout::FloorLayout::new(&dir).agent("ann");
        fs::create_dir_all(a.handoff().parent().unwrap()).unwrap();
        fs::write(
            a.handoff(),
            "# H

## w-1 | real
_touched: 2026-11-14T10:00:00Z_
State: x
",
        )
        .unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        assert!(stamp_clear_summary(&a, "Ann", later).unwrap());
        assert!(stamp_clear_summary(&a, "Ann", later).unwrap());
        let t = fs::read_to_string(a.handoff()).unwrap();
        assert_eq!(t.matches("## context-clear |").count(), 1);
        assert!(t.contains("## w-1 | real"));
    }
}
