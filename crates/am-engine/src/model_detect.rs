//! Which model an agent's CLI really runs (not the one configured at start).
//!
//! Sources, best first: **telemetry** (Claude Code's hook and status line: id and display name;
//! Antigravity's own per-agent CLI log, `--log-file`, whose `Propagating selected model override
//! to backend: label="…"` line names the model), then the **screen** (header and footer of the
//! CLI). Nothing found is `unknown`. See `docs/spike-models.md` for what was seen on this PC.

use crate::floor::Floor;
use crate::runtime::Runtime;
use am_core::eventlog::EventKind;
use am_core::models::same_model;
use am_term::PtySession;
use serde_json::json;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where a detected model name came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelSource {
    /// The CLI's own machine-readable output: hook, status line, CLI log.
    Telemetry,
    /// Read off the terminal screen.
    Screen,
    /// Nothing found: the UI shows the configured model and says so.
    #[default]
    Unknown,
}

impl ModelSource {
    pub fn name(self) -> &'static str {
        match self {
            ModelSource::Telemetry => "telemetry",
            ModelSource::Screen => "screen",
            ModelSource::Unknown => "unknown",
        }
    }
}

const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// `medium` -> `Medium`, `xhigh` -> `XHigh` (the way `agy models` prints them).
fn effort_label(e: &str) -> String {
    match e.to_ascii_lowercase().as_str() {
        "xhigh" => "XHigh".into(),
        o => {
            let mut c = o.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        }
    }
}

/// The text after the last run of two or more spaces (the logo or a hint sits left of it).
fn last_cell(s: &str) -> &str {
    s.trim().rsplit("  ").next().unwrap_or("").trim()
}

fn plausible_name(s: &str) -> bool {
    let n = s.chars().count();
    (3..=60).contains(&n)
        && s.chars().any(|c| c.is_ascii_alphabetic())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || " .-()_/+".contains(c))
}

fn rows(screen: &str) -> Vec<&str> {
    screen
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect()
}

/// `Sonnet 5.5 · Claude Pro` in the banner of Claude Code (seen on 2.1.328): the name left of the
/// plan.
fn claude_banner(screen: &str) -> Option<String> {
    for row in rows(screen).into_iter().take(8) {
        if let Some(i) = row.find(" · Claude ") {
            let name = last_cell(&row[..i]);
            if plausible_name(name) {
                return Some(name.to_owned());
            }
        }
    }
    None
}

/// Antigravity: the footer `Gemini 4 Argon · medium` (the current model), else the header
/// `Gemini 4 Argon (Medium)`. Both seen on agy 1.5.x.
fn agy_screen(screen: &str) -> Option<String> {
    let all = rows(screen);
    for row in all.iter().rev().take(4) {
        if let Some((l, r)) = row.trim_end().rsplit_once(" · ") {
            let r = r.trim();
            if EFFORTS.contains(&r.to_ascii_lowercase().as_str()) {
                // `auto · Gemini 4 Argon · low`: a mode may sit before the model.
                let name = last_cell(l).rsplit(" · ").next().unwrap_or("").trim();
                if plausible_name(name) {
                    return Some(format!("{name} ({})", effort_label(r)));
                }
            }
        }
    }
    for row in all.iter().take(8) {
        let cell = last_cell(row);
        if let Some(open) = cell.rfind(" (") {
            let inner = cell[open + 2..].strip_suffix(')');
            if inner.is_some_and(|e| EFFORTS.contains(&e.to_ascii_lowercase().as_str()))
                && plausible_name(cell)
            {
                return Some(cell.to_owned());
            }
        }
    }
    None
}

/// OpenCode: `Build auto · DeepSeek V4.1 Flash Free OpenCode · high` and
/// `Build · DeepSeek V4.1 Flash Free · 1.1s` (seen on 2.1.3; other layouts unverified).
fn opencode_screen(screen: &str) -> Option<String> {
    for row in rows(screen).into_iter().rev() {
        for mode in ["Build", "Plan"] {
            let Some(i) = row.find(mode) else { continue };
            let rest = row[i + mode.len()..].trim_start();
            let rest = rest.strip_prefix("auto").unwrap_or(rest).trim_start();
            let Some(rest) = rest.strip_prefix("· ") else {
                continue;
            };
            let end = [" OpenCode", " · "]
                .iter()
                .filter_map(|m| rest.find(m))
                .min()
                .unwrap_or(rest.len());
            let name = rest[..end].trim();
            if plausible_name(name) {
                return Some(name.to_owned());
            }
        }
    }
    None
}

/// The model named on the screen of `provider`, if the CLI shows it. Providers whose screens
/// were not seen here (Gemini, Codex, Cursor, custom) give `None`: "unknown".
pub fn from_screen(provider: &str, screen: &str) -> Option<String> {
    match crate::provider_screen::canonical(provider).as_str() {
        "claude" => claude_banner(screen),
        "antigravity" => agy_screen(screen),
        // [U] `opencode mini` is assumed to share OpenCode's screen layout until verified in a live PTY turn.
        "opencode" | "opencode-go" => opencode_screen(screen),
        _ => None,
    }
}

const AGY_LOG_MARK: &str = "Propagating selected model override to backend: label=\"";

/// The last model label in the text of an Antigravity CLI log (`--log-file`).
pub fn from_agy_log(text: &str) -> Option<String> {
    let i = text.rfind(AGY_LOG_MARK)?;
    let rest = &text[i + AGY_LOG_MARK.len()..];
    let end = rest.find('"')?;
    let label = rest[..end].trim();
    (!label.is_empty()).then(|| label.to_owned())
}

/// The last `max` bytes of a file as text (lossy); `None` when it cannot be read.
pub fn tail_text(path: &Path, max: u64) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(max))).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Per-agent CLI log of Antigravity (`--log-file`): its model line is the "telemetry".
pub fn agy_log_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("agy-cli.log")
}

/// Read at most the last `max` bytes of the file, but nothing before byte `from`.
fn read_since(path: &Path, from: u64, max: u64) -> Option<String> {
    let len = std::fs::metadata(path).ok()?.len();
    if len <= from {
        return None;
    }
    let want = (len - from).min(max);
    tail_text(path, want)
}

/// How often the screen and the CLI log are read for the model.
const CHECK_EVERY: Duration = Duration::from_secs(2);

impl Runtime {
    /// Forget the model of the process that ended; the log of Antigravity is read from its
    /// current end on (older lines belong to an earlier process).
    pub(crate) fn reset_model(&mut self, log: &Path) {
        self.model_detected = None;
        self.model_source = ModelSource::Unknown;
        self.model_checked = None;
        self.model_mismatch_logged = None;
        self.model_log_from = std::fs::metadata(log).map(|m| m.len()).unwrap_or(0);
    }

    /// Record a model the CLI reported. Telemetry beats the screen; the same source updates.
    pub(crate) fn note_model(&mut self, name: String, source: ModelSource) {
        let name = name.trim().to_owned();
        if name.is_empty()
            || (self.model_source == ModelSource::Telemetry && source == ModelSource::Screen)
        {
            return;
        }
        self.model_detected = Some(name);
        self.model_source = source;
    }

    /// Read the CLI log (Antigravity) and the screen for the model, at most every two seconds.
    pub(crate) fn detect_model(&mut self, session: &PtySession, provider: &str, log: &Path) {
        if self
            .model_checked
            .is_some_and(|t| t.elapsed() < CHECK_EVERY)
        {
            return;
        }
        self.model_checked = Some(Instant::now());
        if crate::provider_screen::canonical(provider) == "antigravity" {
            if let Some(m) = read_since(log, self.model_log_from, 64 * 1024)
                .as_deref()
                .and_then(from_agy_log)
            {
                self.note_model(m, ModelSource::Telemetry);
                return;
            }
        }
        if self.model_source != ModelSource::Telemetry {
            if let Some(m) = from_screen(provider, &session.text()) {
                self.note_model(m, ModelSource::Screen);
            }
        }
    }
}

impl Floor {
    /// Write one `model-mismatch` event when the model the CLI runs is not the configured one;
    /// again only when the detected model changes.
    pub(crate) fn check_model_mismatch(&mut self, id: &str, rec: &am_core::AgentRecord) {
        let Some(rt) = self.rts.get_mut(id) else {
            return;
        };
        let Some(detected) = rt.model_detected.clone() else {
            return;
        };
        if rt.model_mismatch_logged.as_deref() == Some(detected.as_str())
            || same_model(&rec.model, &detected)
        {
            return;
        }
        rt.model_mismatch_logged = Some(detected.clone());
        let source = rt.model_source.name();
        self.log(
            EventKind::ModelMismatch,
            Some(id),
            json!({ "provider": rec.provider, "configured": rec.model, "detected": detected, "source": source }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured on this PC (spike M2-B08 and 2026-11-19), shortened.
    const AGY_IDLE: &str = "      ▄▀▀▄        Antigravity CLI 1.5.6\n     ▀▀▀▀▀▀       Gemini 4 Argon (Medium)\n   ▄▀▀    ▀▀▄     ~/spk1\n────────────\n>\n────────────\n? for shortcuts                                  Gemini 4 Argon · medium";
    const AGY_AFTER_SWITCH: &str = "      ▄▀▀▄        Antigravity CLI 1.5.6\n     ▀▀▀▀▀▀       Gemini 4 Argon (Medium)\n────────────\n> /model\n  switched\n────────────\n>\n────────────\n? for shortcuts                              Claude Sonnet 5.5 · high";
    const AGY_TRUST: &str = "Accessing workspace:\n\nC:\\Users\\x\\spk1\n\nDo you trust the contents of this project?\n\n> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm\n                                  Gemini 4 Argon · medium";
    const OPENCODE_IDLE: &str = " • OC-7733 code                    Code OC-0002                  +\n  ┃\n  ┃  Reply with only the code OC-0002.\n  ┃\n     OC-0002\n     Build · DeepSeek V4.1 Flash Free · 1.1s · 4.8 tok/s\n  ┃\n  ┃  Build auto · DeepSeek V4.1 Flash Free OpenCode · high\n  ╹▀▀▀▀▀\n  ~/spk3                              8.1K (4%)  ctrl+p commands";
    const CLAUDE_START: &str = " ▐▛███▛█   Claude Code v2.1.328\n▝▜██████▀  Sonnet 5.5 · Claude Pro\n ▝▝   ▝▝   D:\\Koding\\AgentMonitor\\app\n────\n❯ Try \"fix lint errors\"\n────\n  ⏵⏵ bypass permissions on";

    #[test]
    fn agy_footer_is_the_current_model_and_the_header_the_fallback() {
        assert_eq!(
            from_screen("agy", AGY_IDLE).as_deref(),
            Some("Gemini 4 Argon (Medium)")
        );
        // After a switch the footer says the new model; the old header must not win.
        assert_eq!(
            from_screen("antigravity", AGY_AFTER_SWITCH).as_deref(),
            Some("Claude Sonnet 5.5 (High)")
        );
        // No footer yet: the header.
        let header_only = "      ▄▀▀▄        Antigravity CLI 1.5.6\n     ▀▀▀▀▀▀       Gemini 4 Argon (Low)\n   ▄▀▀    ▀▀▄     ~/spk1";
        assert_eq!(
            from_screen("agy", header_only).as_deref(),
            Some("Gemini 4 Argon (Low)")
        );
        // The trust dialog has a footer too.
        assert_eq!(
            from_screen("agy", AGY_TRUST).as_deref(),
            Some("Gemini 4 Argon (Medium)")
        );
        // Footer with the permission mode in front (agy 1.5.11, seen 2026-11-19).
        let with_mode = "Accessing workspace:
Do you trust the contents of this project?
  ↑/↓ Navigate · enter Confirm
                                      auto · Gemini 4 Argon · low";
        assert_eq!(
            from_screen("agy", with_mode).as_deref(),
            Some("Gemini 4 Argon (Low)")
        );
        // Not the footer hint `↑/↓ Navigate · enter Confirm`.
        assert_eq!(
            from_screen("agy", "x\n  ↑/↓ Navigate · enter Confirm"),
            None
        );
    }

    #[test]
    fn claude_banner_and_opencode_footer() {
        assert_eq!(
            from_screen("claude", CLAUDE_START).as_deref(),
            Some("Sonnet 5.5")
        );
        assert_eq!(
            from_screen("opencode", OPENCODE_IDLE).as_deref(),
            Some("DeepSeek V4.1 Flash Free")
        );
        assert_eq!(
            from_screen("opencode-go", OPENCODE_IDLE).as_deref(),
            Some("DeepSeek V4.1 Flash Free")
        );
    }

    #[test]
    fn unseen_providers_and_plain_screens_are_unknown() {
        for p in ["gemini", "codex", "cursor", "custom", "nonsense"] {
            assert_eq!(from_screen(p, AGY_IDLE), None, "{p}");
        }
        assert_eq!(from_screen("claude", "just text\nmore text"), None);
        assert_eq!(from_screen("agy", ""), None);
        assert_eq!(from_screen("opencode", "Build is done today"), None);
    }

    #[test]
    fn the_agy_log_names_the_last_selected_model() {
        let log = "I1119 09:45:19.085380       1 model_config_manager.go:375] Propagating selected model override to backend: label=\"Gemini 4 Neon (High)\"\nI1119 09:45:20.1 x.go:1] other line\nI1119 09:45:21.2 model_config_manager.go:375] Propagating selected model override to backend: label=\"Gemini 4 Argon (Medium)\"\nI1119 09:45:22 y.go:2] tail";
        assert_eq!(
            from_agy_log(log).as_deref(),
            Some("Gemini 4 Argon (Medium)")
        );
        assert_eq!(from_agy_log("nothing here"), None);
        assert_eq!(
            from_agy_log("Propagating selected model override to backend: label=\"\""),
            None
        );
    }

    #[test]
    fn tail_text_reads_only_the_end() {
        let d = std::env::temp_dir().join(format!("am-md-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.log");
        std::fs::write(&p, format!("{}END", "x".repeat(1000))).unwrap();
        let t = tail_text(&p, 10).unwrap();
        assert_eq!(t.len(), 10);
        assert!(t.ends_with("END"));
        assert_eq!(tail_text(&d.join("none.log"), 10), None);
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn source_names() {
        assert_eq!(ModelSource::Telemetry.name(), "telemetry");
        assert_eq!(ModelSource::default().name(), "unknown");
    }
}
