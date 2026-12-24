//! Composer state and rules (plan 3.10, M6-F01/F02, criteria F16.1 to F16.3): one draft per
//! agent and tab, attachment chips, the limits that refuse a chip. No Iced widgets and no
//! engine calls here; `screens/composer.rs` draws it and `app/update/composer.rs` acts on it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use iced::widget::text_editor;

use crate::app::TabKey;
use crate::model::{AttKind, AttachDraft, FloorId};

/// Why the box cannot send to this agent (plan 3.10 "Disabled"); `None` when it can.
pub fn off_reason(a: &crate::model::AgentInfo) -> Option<&'static str> {
    use crate::model::Health;
    if a.is_archived() {
        Some("is archived")
    } else if a.is_handed_off() {
        Some("was handed off")
    } else {
        match a.health {
            Health::NotLoggedIn => Some("was not started: the login check failed"),
            Health::BriefUnconfirmed => Some("did not confirm its brief"),
            Health::LimitReached => Some("was not started: the usage limit is reached"),
            _ => None,
        }
    }
}

/// Limits from the settings (plan 3.10 "Limits"): 10 attachments, 25 MB per file, 100 MB per message.
pub const LIM_COUNT: usize = 10;
pub const LIM_FILE: u64 = 25 * 1024 * 1024;
pub const LIM_MSG: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SendMode {
    /// Delivered when the agent is idle.
    #[default]
    Send,
    /// Delivered now.
    Steer,
}

/// One attachment chip. `bad` is the reason it is refused; a refused chip blocks sending until removed.
#[derive(Debug, Clone)]
pub struct Chip {
    pub att: AttachDraft,
    pub bad: Option<String>,
}

/// What the user has typed and attached for one agent.
#[derive(Default)]
pub struct Draft {
    pub text: text_editor::Content,
    pub mode: SendMode,
    pub chips: Vec<Chip>,
    /// One line under the box (after a send, or why nothing was queued).
    pub notice: Option<Notice>,
    /// Chat mode only: the address chips (agent ids; `["all"]` is the whole floor, empty is the
    /// orchestrator). Unused by the composer under a terminal.
    pub to: Vec<String>,
    /// Chat mode: the agent picker under the chips is open.
    pub picker: bool,
    /// Sent to the engine, waiting for its answer (copying runs on a helper thread). The box is
    /// read-only meanwhile and the button says "Attaching…" or "Sending…".
    pub sending: Option<Sending>,
    /// Prompt history index currently recalled (`None` = live draft, M14.2).
    pub history_idx: Option<usize>,
    /// Live draft text stashed while browsing prompt history.
    pub history_stash: Option<String>,
    /// True while the user has not edited or moved cursor inside a recalled multiline entry.
    pub history_pristine: bool,
    /// Compact recent-prompts picker popover is open.
    pub history_open: bool,
    /// Last cancelled turn offered for "Send again" / "Resume queue" (M23.7).
    pub cancelled: Option<CancelledTurn>,
}

/// Summary of the most recent user-cancelled turn for this agent (M23.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelledTurn {
    pub item: Option<String>,
    pub can_resend: bool,
    pub preview: Option<String>,
    pub input_warning: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Sending {
    pub files: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Ok,
    Refused,
    Failed,
    CancelRefused,
    CancelFailed,
}

#[derive(Debug, Clone)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
}

impl Notice {
    pub fn new(kind: NoticeKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
}

/// Everything the composer can do (`app/update/composer.rs` acts on it).
#[derive(Debug, Clone)]
pub enum ComposerMsg {
    Edit(text_editor::Action),
    SetMode(SendMode),
    Send,
    PickFiles,
    Picked(Vec<PathBuf>),
    PickFolder,
    PickedFolder(Option<PathBuf>),
    /// Ctrl+V in the box: an image on the clipboard becomes a chip, otherwise the text is pasted.
    PasteKey,
    PastedImage(Option<PathBuf>),
    PastedText(Option<String>),
    Remove(usize),
    /// Files dropped on the window, or hovering over it.
    Dropped(PathBuf),
    #[cfg(test)]
    DragOver(bool),
    /// Take the waiting Steer back (cancels its queue item).
    CancelSteer,
    /// Chat mode: add or drop an address chip ("all" is the whole floor).
    ToggleTo(String),
    /// Chat mode: open or close the agent picker.
    Picker(bool),
    /// Prompt history recall (M14.2).
    HistoryPrev,
    HistoryNext,
    HistoryToggle,
    HistoryPick(usize),
    /// Cancel the currently running turn by sending the provider's cancel key once (M23.7).
    CancelTurn,
    /// "Send again" on a cancelled prompt or message batch (M23.7).
    ResendCancelled(String),
    /// Resume a queue paused after cancel from the composer notice (M23.7).
    ResumeQueue,
    /// Toggle Normal vs PRD Development Mode in this composer (M25.2).
    SetPrdMode(crate::prd::PromptInjectMode),
    /// Pick target PRD in this composer (M25.2).
    PickPrd(String),
    /// Open PRD Editor (or List) in main window from this composer (M25.2 / M24b).
    OpenPrd(Option<String>),
    /// Open Create PRD modal in main window from this composer (M25.2 / M24b).
    CreatePrd,
}

/// Where a composer sends (plan-m7 M7-F01): an agent's queue, the chat, or one thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Agent(String),
    Chat,
    Thread(String),
}

/// The undo key of the composer box of draft `key` (an agent id, `chat` or `thread:<id>`) in
/// floor `floor`: one history per draft, the same in the main window, a moved window and the pop-out.
pub fn undo_key(floor: FloorId, key: &str) -> crate::undo::UndoKey {
    crate::undo::UndoKey::new("composer", format!("f{floor}/{key}"))
}

/// Draft key of the chat box. Agent names can never be `chat` (reserved) or contain a colon.
pub const CHAT_KEY: &str = "chat";

/// Map a draft key (`agent`, `"chat"`, or `"thread:<id>"`) to its prompt-history target.
pub fn history_target(draft_key: &str) -> &str {
    if draft_key == CHAT_KEY || draft_key.starts_with("thread:") {
        CHAT_KEY
    } else {
        draft_key
    }
}

impl Target {
    #[cfg(test)]
    pub fn key(&self) -> String {
        match self {
            Target::Agent(a) => a.clone(),
            Target::Chat => CHAT_KEY.to_string(),
            Target::Thread(p) => format!("thread:{p}"),
        }
    }

    pub fn from_key(k: &str) -> Target {
        if k == CHAT_KEY {
            Target::Chat
        } else if let Some(p) = k.strip_prefix("thread:") {
            Target::Thread(p.to_string())
        } else {
            Target::Agent(k.to_string())
        }
    }
}

impl Draft {
    /// Chat mode: add or drop one address chip. "all" excludes the others.
    pub fn toggle_to(&mut self, who: &str) {
        if who == "all" {
            if self.to == ["all"] {
                self.to.clear();
            } else {
                self.to = vec!["all".into()];
            }
        } else {
            self.to.retain(|x| x != "all");
            if let Some(i) = self.to.iter().position(|x| x == who) {
                self.to.remove(i);
            } else {
                self.to.push(who.to_string());
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerOrigin {
    Main {
        tab_key: TabKey,
        floor: FloorId,
    },
    Moved {
        win: iced::window::Id,
        tab_key: TabKey,
        floor: FloorId,
    },
    Popout {
        win: iced::window::Id,
        tab_key: TabKey,
        floor: FloorId,
    },
}

impl ComposerOrigin {
    pub fn tab_key(self) -> TabKey {
        match self {
            Self::Main { tab_key, .. }
            | Self::Moved { tab_key, .. }
            | Self::Popout { tab_key, .. } => tab_key,
        }
    }

    pub fn floor(self) -> FloorId {
        match self {
            Self::Main { floor, .. } | Self::Moved { floor, .. } | Self::Popout { floor, .. } => {
                floor
            }
        }
    }

    pub fn win(self, main_win: Option<iced::window::Id>) -> Option<iced::window::Id> {
        match self {
            Self::Main { .. } => main_win,
            Self::Moved { win, .. } | Self::Popout { win, .. } => Some(win),
        }
    }
}

#[derive(Default)]
pub struct ComposerUi {
    /// Shown for an agent that has no draft yet.
    pub empty: Draft,
    /// Empty PRD summary list used when a floor snapshot is unavailable.
    pub empty_prds: crate::prd::PrdSummaryList,
    /// Kept while the app runs, per tab and agent; not saved across a restart (plan 3.10 "Draft").
    pub drafts: HashMap<(TabKey, String), Draft>,
    /// Window currently hovered by a file/folder drag (`None` = none, M24b).
    pub drag_win: Option<iced::window::Id>,
    /// Fallback drag state when `main_win` is `None` in headless tests.
    pub drag_fallback: bool,
    /// Per-(floor, target) prompt history, oldest first, newest last (M14.2).
    pub history: HashMap<(FloorId, String), Vec<String>>,
    /// Lazy-load tracker so each `(floor, target)` is requested once.
    pub history_requested: HashSet<(FloorId, String)>,
}

impl ComposerUi {
    /// True if a file/folder drag is hovering over `win`.
    pub fn drag_in(&self, win: Option<iced::window::Id>) -> bool {
        match win {
            Some(w) => self.drag_win == Some(w),
            None => self.drag_fallback,
        }
    }

    /// Close any open history popover on `tab`. Returns `true` if one was open.
    pub fn close_history_popovers(&mut self, tab: TabKey) -> bool {
        let mut closed = false;
        for ((tk, _), d) in &mut self.drafts {
            if *tk == tab && d.history_open {
                d.history_open = false;
                closed = true;
            }
        }
        closed
    }
}

impl Draft {
    pub fn text_trimmed(&self) -> String {
        self.text.text().trim().to_string()
    }

    /// Add a file, image or folder by path. A missing path becomes a refused chip.
    pub fn add_path(&mut self, p: &Path) {
        let kind = AttKind::of_path(p);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.display().to_string());
        let size = match std::fs::metadata(p) {
            Ok(m) if m.is_dir() => None,
            Ok(m) => Some(m.len()),
            Err(_) => None,
        };
        self.push(AttachDraft {
            kind,
            name,
            path: p.display().to_string(),
            size,
            pasted: false,
        });
        self.validate();
    }

    /// A pasted image already saved as a draft file.
    pub fn add_pasted(&mut self, p: &Path) {
        let size = std::fs::metadata(p).ok().map(|m| m.len());
        self.push(AttachDraft {
            kind: AttKind::Image,
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "pasted.png".into()),
            path: p.display().to_string(),
            size,
            pasted: true,
        });
        self.validate();
    }

    fn push(&mut self, att: AttachDraft) {
        self.notice = None;
        self.chips.push(Chip { att, bad: None });
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.chips.len() {
            let c = self.chips.remove(i);
            // F16.8f: removing the voice chip before sending deletes the draft file; the text stays.
            if c.att.kind == AttKind::Audio {
                let _ = std::fs::remove_file(&c.att.path);
            }
            self.validate();
        }
    }

    /// Recompute which chips are refused (plan F16.3). Only the file system is read, never written.
    pub fn validate(&mut self) {
        let mut n = 0usize;
        let mut total = 0u64;
        for c in &mut self.chips {
            let size = c.att.size.unwrap_or(0);
            let gone = match c.att.kind {
                AttKind::Folder => !Path::new(&c.att.path).is_dir(),
                _ => c.att.size.is_none(),
            };
            c.bad = if gone && c.att.kind == AttKind::Folder {
                Some("folder not found".into())
            } else if gone {
                Some("file not found".into())
            } else if size > LIM_FILE {
                Some(format!("over {} MB", LIM_FILE / 1024 / 1024))
            } else if n >= LIM_COUNT {
                Some(format!("more than {LIM_COUNT} attachments"))
            } else if total + size > LIM_MSG {
                Some(format!("message over {} MB", LIM_MSG / 1024 / 1024))
            } else {
                n += 1;
                total += size;
                None
            };
        }
    }

    /// Replace the chips with attachments an existing queue item already holds.
    pub fn set_attachments(&mut self, atts: Vec<AttachDraft>) {
        self.chips = atts
            .into_iter()
            .map(|att| Chip { att, bad: None })
            .collect();
        self.validate();
    }

    /// Append attachments not already present (by path) and revalidate.
    pub fn merge_attachments(&mut self, atts: Vec<AttachDraft>) {
        for att in atts {
            let dup = self
                .chips
                .iter()
                .any(|c| Path::new(&c.att.path) == Path::new(&att.path));
            if !dup {
                self.chips.push(Chip { att, bad: None });
            }
        }
        self.validate();
    }

    pub fn has_bad(&self) -> bool {
        self.chips.iter().any(|c| c.bad.is_some())
    }

    /// (accepted chips, bytes of accepted chips).
    pub fn totals(&self) -> (usize, u64) {
        self.chips
            .iter()
            .filter(|c| c.bad.is_none())
            .fold((0, 0), |(n, b), c| (n + 1, b + c.att.size.unwrap_or(0)))
    }

    pub fn attachments(&self) -> Vec<AttachDraft> {
        self.chips.iter().map(|c| c.att.clone()).collect()
    }

    /// Text or an attachment, and no refused chip (orchestrator decision: a refused chip blocks the send).
    pub fn can_send(&self) -> bool {
        (!self.text_trimmed().is_empty() || !self.chips.is_empty()) && !self.has_bad()
    }

    /// Why Send is off, shown as the button's reason.
    pub fn why_not(&self) -> &'static str {
        if self.has_bad() {
            "Remove the refused attachment first"
        } else {
            "Write a message or attach something first"
        }
    }

    pub fn clear_after_send(&mut self) {
        self.text = text_editor::Content::new();
        self.chips.clear();
        self.sending = None;
        self.picker = false;
        // After a Steer the switch goes back to Send.
        self.mode = SendMode::Send;
        self.reset_history_browsing();
        self.history_open = false;
        self.cancelled = None;
    }

    pub fn reset_history_browsing(&mut self) {
        self.history_idx = None;
        self.history_stash = None;
        self.history_pristine = false;
    }

    fn set_text_at_end(&mut self, text: &str) {
        self.text = text_editor::Content::with_text(text);
        self.text
            .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
    }

    pub fn history_prev(&mut self, hist: &[String]) {
        if hist.is_empty() {
            return;
        }
        let idx = match self.history_idx {
            None => {
                self.history_stash = Some(self.text.text());
                hist.len() - 1
            }
            Some(i) => i.saturating_sub(1),
        };
        self.history_idx = Some(idx);
        self.set_text_at_end(&hist[idx]);
        self.history_pristine = true;
        self.notice = None;
    }

    pub fn history_next(&mut self, hist: &[String]) {
        let Some(i) = self.history_idx else {
            return;
        };
        if i + 1 < hist.len() {
            let idx = i + 1;
            self.history_idx = Some(idx);
            self.set_text_at_end(&hist[idx]);
            self.history_pristine = true;
            self.notice = None;
        } else {
            self.history_idx = None;
            let stashed = self.history_stash.take().unwrap_or_default();
            self.set_text_at_end(&stashed);
            self.history_pristine = false;
        }
    }

    pub fn history_pick(&mut self, hist: &[String], idx: usize) {
        let Some(entry) = hist.get(idx) else {
            return;
        };
        if self.history_idx.is_none() {
            self.history_stash = Some(self.text.text());
        }
        self.history_idx = Some(idx);
        self.set_text_at_end(entry);
        self.history_pristine = true;
        self.history_open = false;
        self.notice = None;
    }
}

/// "1.8 MB", "41 KB", "path only" for a folder.
pub fn size_text(size: Option<u64>) -> String {
    let Some(b) = size else {
        return "path only".into();
    };
    if b < 1024 * 1024 {
        format!("{} KB", (b / 1024).max(1))
    } else {
        let mb = b as f64 / 1_048_576.0;
        if mb >= 10.0 {
            format!("{} MB", mb.round() as u64)
        } else {
            format!("{mb:.1} MB")
        }
    }
}

/// Folder where pasted images are saved before sending (plan 3.10 "Draft files"). The engine
/// copies from here and deletes the draft file; the engine removes files older than a day when it starts.
pub fn drafts_dir() -> PathBuf {
    am_engine::composer::drafts_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(name: &str, size: u64) -> Chip {
        Chip {
            att: AttachDraft {
                kind: AttKind::File,
                name: name.into(),
                path: name.into(),
                size: Some(size),
                pasted: false,
            },
            bad: None,
        }
    }

    #[test]
    fn a_file_over_25_mb_is_refused_and_blocks_sending() {
        let mut d = Draft::default();
        d.chips.push(chip("ok.txt", 10));
        d.chips.push(chip("big.sql", 61 * 1024 * 1024));
        d.validate();
        assert_eq!(d.chips[0].bad, None);
        assert_eq!(d.chips[1].bad.as_deref(), Some("over 25 MB"));
        assert!(d.has_bad());
        assert!(!d.can_send());
        d.remove(1);
        assert!(d.can_send());
    }

    #[test]
    fn the_eleventh_attachment_is_refused() {
        let mut d = Draft::default();
        for i in 0..11 {
            d.chips.push(chip(&format!("f{i}"), 1));
        }
        d.validate();
        assert_eq!(d.chips[10].bad.as_deref(), Some("more than 10 attachments"));
        assert_eq!(d.totals().0, 10);
    }

    #[test]
    fn a_message_over_100_mb_refuses_the_chip_that_crosses_it() {
        let mut d = Draft::default();
        for i in 0..5 {
            d.chips.push(chip(&format!("f{i}"), 24 * 1024 * 1024));
        }
        d.validate();
        assert_eq!(d.chips[3].bad, None);
        assert_eq!(d.chips[4].bad.as_deref(), Some("message over 100 MB"));
    }

    #[test]
    fn a_missing_path_is_refused_and_a_real_folder_is_not() {
        let mut d = Draft::default();
        d.add_path(Path::new("Z:\\no\\such\\folder-xyz"));
        assert!(d.chips[0].bad.is_some());
        let mut d = Draft::default();
        d.add_path(&std::env::temp_dir());
        assert_eq!(d.chips[0].att.kind, AttKind::Folder);
        assert_eq!(d.chips[0].bad, None);
    }

    #[test]
    fn empty_text_with_no_attachment_cannot_be_sent() {
        let d = Draft::default();
        assert!(!d.can_send());
    }

    #[test]
    fn sizes_read_like_the_mockup() {
        assert_eq!(size_text(Some(41 * 1024)), "41 KB");
        assert_eq!(size_text(Some(1_887_437)), "1.8 MB");
        assert_eq!(size_text(Some(24 * 1024 * 1024)), "24 MB");
        assert_eq!(size_text(None), "path only");
    }

    #[test]
    fn history_prev_and_next_step_and_restore_stashed_draft() {
        let hist = vec![
            "first".to_string(),
            "second".to_string(),
            "third".to_string(),
        ];
        let mut d = Draft {
            text: text_editor::Content::with_text("live draft"),
            ..Draft::default()
        };

        d.history_prev(&hist);
        assert_eq!(d.history_idx, Some(2));
        assert_eq!(d.text_trimmed(), "third");
        assert!(d.history_pristine);

        d.history_prev(&hist);
        assert_eq!(d.history_idx, Some(1));
        assert_eq!(d.text_trimmed(), "second");

        d.history_prev(&hist);
        assert_eq!(d.history_idx, Some(0));
        assert_eq!(d.text_trimmed(), "first");

        // Clamps at oldest.
        d.history_prev(&hist);
        assert_eq!(d.history_idx, Some(0));
        assert_eq!(d.text_trimmed(), "first");

        d.history_next(&hist);
        assert_eq!(d.history_idx, Some(1));
        assert_eq!(d.text_trimmed(), "second");

        d.history_next(&hist);
        assert_eq!(d.history_idx, Some(2));
        assert_eq!(d.text_trimmed(), "third");

        // Past newest restores live draft.
        d.history_next(&hist);
        assert_eq!(d.history_idx, None);
        assert_eq!(d.text_trimmed(), "live draft");
        assert!(!d.history_pristine);
    }

    #[test]
    fn history_empty_is_noop_and_pick_closes_popover() {
        let mut d = Draft {
            text: text_editor::Content::with_text("keep me"),
            ..Draft::default()
        };
        d.history_prev(&[]);
        assert_eq!(d.history_idx, None);
        assert_eq!(d.text_trimmed(), "keep me");

        let hist = vec!["one".to_string(), "two".to_string()];
        d.history_open = true;
        d.history_pick(&hist, 0);
        assert_eq!(d.history_idx, Some(0));
        assert_eq!(d.text_trimmed(), "one");
        assert!(!d.history_open);
        assert!(d.history_pristine);
    }
}
