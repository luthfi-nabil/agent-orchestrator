//! Meeting assist, the start dialog and the settings group (milestone 11; plan-m11.md 2.10, 2.11,
//! 11; task M11-F03; criteria F19.1a to F19.1d, F19.6b, F19.7c).
//!
//! Pure functions and small types, no widgets: which assistant is proposed, why Realtime cannot be
//! chosen, which provider gets the meeting's text and the note when that provider's usage window is
//! nearly used up. The screens in `screens\meetings.rs` and `screens\media.rs` draw them; the live
//! panel and the overlay (M11-F04, M11-F05) build on the same types.
//!
//! Nothing here shows a token, a cost or a count of turns (F19.6b, decision Q24).

pub use am_core::assist::{AssistPace, AssistSettings, AssistantMode, SuggestionKind};
pub use am_core::meeting::Assist;

use crate::media::{GpuState, MediaData};
use crate::model::{AgentKind, FloorSnapshot, LimitStatus, Provider, ProviderInfo};

/// The duty mark on the agent row of the meeting assistant (plan 2.14).
pub const DUTY_WORDS: &str = "meeting assistant";

/// The note on a provider's usage window appears from this percent used (plan 2.11, F19.1b).
pub const LIMIT_NOTE_PCT: u8 = 80;

/// Label of the "no assistant" entry in the pick lists.
pub const NONE_LABEL: &str = "None: live transcript only";
/// Label of "no backup" in the backup pick list.
pub const NO_BACKUP_LABEL: &str = "None";

/// One entry of the assistant pick list.
#[derive(Debug, Clone, PartialEq)]
pub struct AssistOption {
    pub label: String,
    pub mode: AssistantMode,
    /// Provider id and model, for `AssistantMode::Pick`.
    pub pick: Option<(String, String)>,
}

/// Provider id and model of the front floor's orchestrator.
pub fn orchestrator_of(snap: Option<&FloorSnapshot>) -> Option<(String, String)> {
    snap?
        .agents
        .iter()
        .find(|a| a.kind == AgentKind::Lead)
        .map(|a| (a.provider.id().to_owned(), a.model.clone()))
}

/// `Claude Code · claude-opus-5-5`.
pub fn pair_text(provider: &str, model: &str) -> String {
    let name = Provider::from_id(provider).name();
    if model.trim().is_empty() {
        name.to_owned()
    } else {
        format!("{name} · {model}")
    }
}

/// Label of the "same as the orchestrator" entry.
pub fn floor_label(orch: Option<&(String, String)>) -> String {
    match orch {
        Some((p, m)) => format!("Same as the folder's orchestrator ({})", pair_text(p, m)),
        None => "Same as the folder's orchestrator".to_owned(),
    }
}

/// Every installed provider with each of its models.
fn picks(providers: &[ProviderInfo]) -> Vec<(String, String)> {
    let mut v = vec![];
    for p in providers.iter().filter(|p| p.installed()) {
        let id = p.cfg.provider.id().to_owned();
        let mut models: Vec<String> = if p.models.is_empty() {
            p.cfg.models.clone()
        } else {
            p.models.clone()
        };
        if models.is_empty() && !p.cfg.default_model.trim().is_empty() {
            models.push(p.cfg.default_model.clone());
        }
        if models.is_empty() {
            v.push((id, String::new()));
        } else {
            for m in models {
                v.push((id.clone(), m));
            }
        }
    }
    v
}

/// The assistant pick list: the floor's orchestrator first (the default), then every installed
/// provider and model, then "None: live transcript only". A pick the settings already hold stays in
/// the list even when its provider is not installed any more.
pub fn assistant_options(
    providers: &[ProviderInfo],
    orch: Option<&(String, String)>,
    saved: Option<(&str, &str)>,
) -> Vec<AssistOption> {
    let mut v = vec![AssistOption {
        label: floor_label(orch),
        mode: AssistantMode::Floor,
        pick: None,
    }];
    let mut list = picks(providers);
    if let Some((p, m)) = saved {
        if !p.is_empty() && !list.iter().any(|(lp, lm)| lp == p && lm == m) {
            list.push((p.to_owned(), m.to_owned()));
        }
    }
    for (p, m) in list {
        v.push(AssistOption {
            label: pair_text(&p, &m),
            mode: AssistantMode::Pick,
            pick: Some((p, m)),
        });
    }
    v.push(AssistOption {
        label: NONE_LABEL.to_owned(),
        mode: AssistantMode::None,
        pick: None,
    });
    v
}

/// The backup pick list: "None", then every installed provider and model.
pub fn backup_options(
    providers: &[ProviderInfo],
    saved: Option<(&str, &str)>,
) -> Vec<AssistOption> {
    let mut v = vec![AssistOption {
        label: NO_BACKUP_LABEL.to_owned(),
        mode: AssistantMode::None,
        pick: None,
    }];
    let mut list = picks(providers);
    if let Some((p, m)) = saved {
        if !p.is_empty() && !list.iter().any(|(lp, lm)| lp == p && lm == m) {
            list.push((p.to_owned(), m.to_owned()));
        }
    }
    for (p, m) in list {
        v.push(AssistOption {
            label: pair_text(&p, &m),
            mode: AssistantMode::Pick,
            pick: Some((p, m)),
        });
    }
    v
}

/// The label of the entry that `mode` and `pick` stand for.
pub fn current_label(
    opts: &[AssistOption],
    mode: AssistantMode,
    pick: Option<&(String, String)>,
) -> String {
    opts.iter()
        .find(|o| o.mode == mode && (mode != AssistantMode::Pick || o.pick.as_ref() == pick))
        .or_else(|| opts.first())
        .map(|o| o.label.clone())
        .unwrap_or_default()
}

/// What the dialog proposes for the assistant: provider and model of the setting.
pub fn saved_pick(s: &AssistSettings) -> Option<(String, String)> {
    s.provider
        .clone()
        .map(|p| (p, s.model.clone().unwrap_or_default()))
}

/// The provider and model that get the meeting's text, or `None` for "Live transcript only".
pub fn resolve(
    mode: AssistantMode,
    pick: Option<&(String, String)>,
    orch: Option<&(String, String)>,
) -> Option<(String, String)> {
    let floor = || {
        orch.cloned()
            .unwrap_or_else(|| ("claude".to_owned(), String::new()))
    };
    match mode {
        AssistantMode::None => None,
        AssistantMode::Floor => Some(floor()),
        AssistantMode::Pick => Some(pick.cloned().unwrap_or_else(floor)),
    }
}

// ------------------------------------------------------------------------------ Realtime gate

/// Why Realtime cannot be chosen (F19.1d). The dialog shows the sentence beside the disabled card.
#[derive(Debug, Clone, PartialEq)]
pub enum RealtimeRefusal {
    /// The app was built without recording.
    NoMedia,
    /// The speech model is not downloaded.
    NoModel(String),
    /// The model would run on the processor and is not `small`.
    CpuModel(String),
}

impl RealtimeRefusal {
    pub fn text(&self) -> String {
        match self {
            Self::NoMedia => "Realtime is not part of this build: it was built without recording.".to_owned(),
            Self::NoModel(m) => format!(
                "Realtime needs the speech model, and {m} is not downloaded yet. Download it under Recording and speech, or choose After finished."
            ),
            Self::CpuModel(m) => format!(
                "Realtime cannot keep up: {m} would run on the processor. Use the graphics card, or pick the small model under Recording and speech."
            ),
        }
    }
}

/// Whether the model runs on the processor: the switch is off, or no usable graphics card.
fn on_cpu(d: &MediaData) -> bool {
    !d.settings.gpu || matches!(d.gpu, GpuState::NotUsable { .. } | GpuState::None)
}

/// `None`: Realtime can be chosen.
pub fn realtime_refusal(d: &MediaData) -> Option<RealtimeRefusal> {
    if !d.available {
        return Some(RealtimeRefusal::NoMedia);
    }
    let model = d.settings.model.clone();
    if !d.model_ready() {
        return Some(RealtimeRefusal::NoModel(model));
    }
    if on_cpu(d) && !model.starts_with("small") {
        return Some(RealtimeRefusal::CpuModel(model));
    }
    None
}

// ------------------------------------------------------------------------------ the two lines

/// The most used window of `provider` when it is at 80 % or more: `(window, percent, resets in)`.
fn nearly_full(snap: Option<&FloorSnapshot>, provider: &str) -> Option<(String, u8, String)> {
    let l = snap?
        .guard
        .limits
        .iter()
        .find(|l| l.provider.id() == provider && l.status == LimitStatus::Ok)?;
    l.windows
        .iter()
        .filter(|w| w.used_pct >= LIMIT_NOTE_PCT)
        .max_by_key(|w| w.used_pct)
        .map(|w| (w.short_name().to_owned(), w.used_pct, w.resets_in.clone()))
}

/// Line 1 (F19.1b, F19.7c): which provider gets the meeting's text, and that the sound stays here.
pub fn provider_line(target: Option<&(String, String)>) -> String {
    match target {
        Some((p, m)) => format!(
            "The text of the meeting goes to {}. The sound and the video do not leave this PC.",
            pair_text(p, m)
        ),
        None => "Live transcript only: nothing leaves this PC during the meeting. No agent is started. (The notes tick, when on, still sends the finished transcript to the notes agent.)".to_owned(),
    }
}

/// Line 2: the note when that provider's usage window is at 80 % or more (plan 2.11). A percent of
/// the provider's own window, not a token count or a cost.
pub fn limit_line(
    snap: Option<&FloorSnapshot>,
    target: Option<&(String, String)>,
) -> Option<String> {
    let (p, _) = target?;
    let (window, pct, resets) = nearly_full(snap, p)?;
    let when = if resets.trim().is_empty() {
        String::new()
    } else {
        format!(", resets in {resets}")
    };
    Some(format!(
        "{}: the {window} window is {pct}% used{when}. The assistant may stop before the meeting ends; the live text goes on.",
        Provider::from_id(p).name()
    ))
}

/// What the dialog sends with a Realtime start.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AssistPick {
    pub mode: AssistantMode,
    pub pick: Option<(String, String)>,
}

/// The same check against the engine's own settings type.
pub fn differs_core(s: &AssistSettings, p: &AssistPick) -> bool {
    s.assistant != p.mode || (p.mode == AssistantMode::Pick && saved_pick(s) != p.pick)
}

// ------------------------------------------------------------------------------ the live panel
// (M11-F04; plan-m11.md 2.7, 2.9, 2.11; criteria F19.2a, F19.2b, F19.3e, F19.3i, F19.4a, F19.8a)

pub use am_core::assist::{AssistState, AssistView, MarkState, StallReason, SuggestionView};

use crate::meeting::SegLine;

/// The live pass marks a skipped stretch with a line that starts like this (`live::SKIPPED_TEXT`).
pub const SKIPPED_PREFIX: &str = "[not transcribed live";
/// Live lines kept in the panel; older ones are dropped (the final transcript has them all).
pub const LIVE_ITEMS_MAX: usize = 3000;
/// Distance from the end of the live text (in pixels) under which the view follows new lines.
pub const FOLLOW_PX: f32 = 24.0;
/// Id of the live text's scrollable ("Latest" jumps to its end).
pub const LIVE_SCROLL: &str = "assist-live";

/// Is a scroll position (pixels from the end) at the end of the live text?
pub fn at_end(offset_from_end: f32) -> bool {
    offset_from_end < FOLLOW_PX
}

/// One entry of the live text.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveItem {
    Seg(SegLine),
    /// A stretch the live pass did not transcribe (it is in the final transcript).
    Skipped {
        from: u32,
        to: u32,
    },
    /// A stretch where the microphone was muted.
    Muted {
        from: u32,
        to: u32,
    },
}

impl LiveItem {
    pub fn at(&self) -> u32 {
        match self {
            Self::Seg(s) => s.t,
            Self::Skipped { from, .. } | Self::Muted { from, .. } => *from,
        }
    }
}

/// What the engine says about the assistant, in the UI's own words.
#[derive(Debug, Clone, PartialEq)]
pub enum AssistEv {
    State(AssistView),
    Suggestion(SuggestionView),
    Topic { text: String, t: f64 },
    Marked { seq: u32, state: MarkState },
    Behind(u32),
    Refused(String),
}

/// Colour class of the state line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Run,
    Ok,
    Pause,
    Off,
    Bad,
}

/// What a state-line button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineBtn {
    Resume,
    /// Opens the provider settings, to pick another AI after a usage limit.
    PickOther,
}

/// The line under the topic (plan 2.9): the word, the sentence and at most one button.
#[derive(Debug, Clone, PartialEq)]
pub struct StateLine {
    pub tone: Tone,
    pub icon: &'static str,
    pub title: String,
    pub detail: String,
    pub button: Option<LineBtn>,
    /// "Start again" is offered next to the button (not for a backup that starts by itself).
    pub restart: bool,
}

/// `14:20` from an ISO time, in local time; the text itself when it does not read.
pub fn local_clock(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_else(|_| iso.to_owned())
}

/// The state line of the assistant, or `None` when nothing is said (After finished, no meeting).
pub fn state_line(v: &AssistView) -> StateLine {
    let line = |tone, icon, title: &str, detail: &str| StateLine {
        tone,
        icon,
        title: title.into(),
        detail: detail.into(),
        button: None,
        restart: false,
    };
    if v.live_only || v.state == AssistState::Off {
        return line(
            Tone::Off,
            "○",
            "Live transcript only",
            "No assistant in this meeting. Nothing leaves this PC during the meeting.",
        );
    }
    match v.state {
        AssistState::Starting => line(
            Tone::Run,
            "◌",
            "Assistant starting",
            "It signs in and reads the board, the chat and the agents of this folder.",
        ),
        AssistState::Listening => line(Tone::Ok, "●", "Listening", "Waiting for new speech."),
        AssistState::Reading => line(
            Tone::Run,
            "◌",
            "Assistant is reading",
            "It has the new lines. Suggestions follow.",
        ),
        AssistState::CatchingUp => line(
            Tone::Run,
            "↻",
            "Assistant is catching up",
            "A long meeting: its memory was cleared and it was briefed again. Nothing is shown twice.",
        ),
        AssistState::Paused => StateLine {
            button: Some(LineBtn::Resume),
            ..line(
                Tone::Pause,
                "Ⅱ",
                "Suggestions paused",
                "Nothing is sent to the assistant. The live text goes on.",
            )
        },
        AssistState::Stalled => stalled_line(v),
        AssistState::Off => line(
            Tone::Off,
            "○",
            "Live transcript only",
            "No assistant in this meeting. Nothing leaves this PC during the meeting.",
        ),
    }
}

fn stalled_line(v: &AssistView) -> StateLine {
    use StallReason as R;
    let reason = v.reason.unwrap_or(R::Other);
    let (title, detail): (String, String) = match reason {
        R::NotLoggedIn => (
            "The assistant is not logged in".into(),
            "Log in under Providers, then start the assistant again.".into(),
        ),
        R::BriefUnconfirmed => (
            "The assistant did not confirm its brief".into(),
            "It started, but there is no proof that it read its instructions.".into(),
        ),
        R::Exited => (
            "The assistant stopped".into(),
            "Its terminal closed by itself.".into(),
        ),
        R::PermissionPrompt => (
            "The assistant is waiting at a permission prompt".into(),
            "Answer the prompt in its terminal, or start it again.".into(),
        ),
        R::NoAnswer => (
            "The assistant stopped answering".into(),
            "No answer for 3 minutes.".into(),
        ),
        R::Storm => (
            "The assistant was stopped by the guardrails".into(),
            "Many errors in a row.".into(),
        ),
        R::UsageLimit => {
            let when = v
                .resets_at
                .as_deref()
                .map(local_clock)
                .map(|t| format!(" (resets at {t})"))
                .unwrap_or_default();
            if v.backup_active {
                (
                    format!("The assistant has reached its usage limit{when}"),
                    "The backup assistant is starting by itself. This happens once.".into(),
                )
            } else {
                (
                    format!("The assistant has reached its usage limit{when}"),
                    "No suggestions until then, unless you start the assistant on another AI."
                        .into(),
                )
            }
        }
        R::Other => (
            "The assistant has a problem".into(),
            "It cannot give suggestions now.".into(),
        ),
    };
    // The engine's own sentence says it better (a reset time, a provider name).
    let detail = v
        .reason_text
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(detail);
    let soft = reason == R::UsageLimit && v.backup_active;
    StateLine {
        tone: if soft { Tone::Run } else { Tone::Bad },
        icon: if soft { "◌" } else { "!" },
        title,
        detail: format!("{detail} The recording and the live text go on."),
        button: (reason == R::UsageLimit && !soft).then_some(LineBtn::PickOther),
        restart: !soft,
    }
}

/// Everything the live panel shows and keeps while a Realtime meeting records.
#[derive(Debug, Clone, PartialEq)]
pub struct AssistPanel {
    /// A Realtime meeting runs (or ran in this session): the panel takes the page of the meeting.
    pub realtime: bool,
    pub items: Vec<LiveItem>,
    pub view: AssistView,
    pub topic: Option<String>,
    /// Every suggestion of the meeting in arrival order; dismissed ones stay (a mark can undo it).
    pub suggestions: Vec<SuggestionView>,
    pub behind: u32,
    /// The live text follows new lines (false once the user scrolled up).
    pub follow: bool,
    /// Text of the "Ask the assistant" box.
    pub ask: String,
    /// A question on its way (shown until its answer arrives).
    pub asked: Option<String>,
    /// The engine's last refusal of a command, shown once under the state line.
    pub refusal: Option<String>,
    /// The suggestion whose Copy was clicked last.
    pub copied: Option<u32>,
    /// Highest suggestion number the user has looked at (the chip counts what is above it).
    pub seen: u32,
    /// Seconds into the recording when the microphone was muted; `None` when it is not.
    pub muted_since: Option<u32>,
    /// Open the meeting's page as soon as it is in the list (set at a Realtime start).
    pub open_when_listed: bool,
    /// "Detach" was clicked; the overlay (M11-F05) takes the request.
    pub detach_asked: bool,
}

impl Default for AssistPanel {
    fn default() -> Self {
        Self {
            realtime: false,
            items: Vec::new(),
            view: AssistView::default(),
            topic: None,
            suggestions: Vec::new(),
            behind: 0,
            follow: true,
            ask: String::new(),
            asked: None,
            refusal: None,
            copied: None,
            seen: 0,
            muted_since: None,
            open_when_listed: false,
            detach_asked: false,
        }
    }
}

impl AssistPanel {
    /// Forget the last meeting and begin one (`realtime`: the start asked for Realtime).
    pub fn begin(realtime: bool) -> Self {
        Self {
            realtime,
            open_when_listed: realtime,
            ..Self::default()
        }
    }

    /// A line of live text. Lines come in order; a late one is put at its place by time.
    pub fn push_segment(&mut self, seg: SegLine) {
        self.realtime = true;
        let item = if seg.text.trim_start().starts_with(SKIPPED_PREFIX) {
            LiveItem::Skipped {
                from: seg.t,
                to: seg.t,
            }
        } else {
            LiveItem::Seg(seg)
        };
        self.insert(item);
    }

    /// A skipped stretch with both ends known (the engine's line carries `t0` and `t1`).
    pub fn push_skipped(&mut self, from: u32, to: u32) {
        self.realtime = true;
        self.insert(LiveItem::Skipped { from, to });
    }

    fn insert(&mut self, item: LiveItem) {
        let at = item.at();
        let i = self.items.partition_point(|x| x.at() <= at);
        self.items.insert(i, item);
        if self.items.len() > LIVE_ITEMS_MAX {
            let cut = self.items.len() - LIVE_ITEMS_MAX;
            self.items.drain(..cut);
        }
    }

    /// The microphone was muted or unmuted at this second of the recording.
    pub fn mute_changed(&mut self, muted: bool, at: u32) {
        match (muted, self.muted_since) {
            (true, None) => self.muted_since = Some(at),
            (false, Some(from)) => {
                self.muted_since = None;
                self.insert(LiveItem::Muted { from, to: at });
            }
            _ => {}
        }
    }

    pub fn apply(&mut self, e: AssistEv) {
        self.realtime = true;
        match e {
            AssistEv::State(v) => {
                self.behind = v.behind_seconds;
                self.view = v;
                self.refusal = None;
            }
            AssistEv::Suggestion(s) => {
                if s.kind == SuggestionKind::Answer {
                    self.asked = None;
                }
                if !self.suggestions.iter().any(|x| x.seq == s.seq) {
                    self.suggestions.push(s);
                }
            }
            AssistEv::Topic { text, .. } => {
                self.topic = Some(text).filter(|t| !t.trim().is_empty());
            }
            AssistEv::Marked { seq, state } => {
                if let Some(s) = self.suggestions.iter_mut().find(|s| s.seq == seq) {
                    s.state = state;
                }
            }
            AssistEv::Behind(n) => self.behind = n,
            AssistEv::Refused(why) => {
                self.refusal = Some(why);
                self.asked = None;
            }
        }
    }

    /// The suggestions to draw, newest first: not dismissed, of a kind the user chose (an
    /// answer is always shown).
    pub fn shown<'a>(
        &'a self,
        kinds: &'a [SuggestionKind],
    ) -> impl Iterator<Item = &'a SuggestionView> {
        self.suggestions.iter().rev().filter(move |s| {
            s.state != MarkState::Dismissed
                && (s.kind == SuggestionKind::Answer || kinds.contains(&s.kind))
        })
    }

    /// How many suggestions came since the user last looked (the recording bar's chip).
    pub fn unseen(&self, kinds: &[SuggestionKind]) -> usize {
        self.suggestions
            .iter()
            .filter(|s| {
                s.seq > self.seen
                    && s.state == MarkState::New
                    && (s.kind == SuggestionKind::Answer || kinds.contains(&s.kind))
            })
            .count()
    }

    /// The user looked at the panel: everything so far is seen.
    pub fn mark_seen(&mut self) {
        self.seen = self.suggestions.iter().map(|s| s.seq).max().unwrap_or(0);
    }

    /// Pin, or unpin when it is pinned already. Returns the state to send.
    pub fn toggle_pin(&mut self, seq: u32) -> Option<MarkState> {
        let s = self.suggestions.iter_mut().find(|s| s.seq == seq)?;
        s.state = if s.state == MarkState::Pinned {
            MarkState::New
        } else {
            MarkState::Pinned
        };
        Some(s.state)
    }

    pub fn dismiss(&mut self, seq: u32) -> bool {
        match self.suggestions.iter_mut().find(|s| s.seq == seq) {
            Some(s) => {
                s.state = MarkState::Dismissed;
                true
            }
            None => false,
        }
    }

    /// "Clear all": what is shown goes; pinned ones stay.
    pub fn clear_all(&mut self) {
        for s in &mut self.suggestions {
            if s.state == MarkState::New {
                s.state = MarkState::Dismissed;
            }
        }
    }

    pub fn pinned(&self) -> usize {
        self.suggestions
            .iter()
            .filter(|s| s.state == MarkState::Pinned)
            .count()
    }

    /// The assistant takes questions and pauses (it runs, or at least is expected to).
    pub fn assistant_on(&self) -> bool {
        !(self.view.live_only || self.view.state == AssistState::Off)
    }
}

/// Words for a suggestion kind: the mark and its name (plan 2.7; mockup `KINDS`).
pub fn kind_words(k: SuggestionKind) -> (&'static str, &'static str) {
    match k {
        SuggestionKind::Info => ("i", "From the floor"),
        SuggestionKind::Suggest => ("→", "Say or ask"),
        SuggestionKind::Warn => ("▲", "Does not match"),
        SuggestionKind::Action => ("✓", "Follow-up"),
        SuggestionKind::Answer => ("?", "Answer"),
    }
}

/// The words of the chip on the recording bar.
pub fn chip_text(n: usize) -> String {
    match n {
        0 => "no new suggestions".into(),
        1 => "1 new suggestion".into(),
        n => format!("{n} new suggestions"),
    }
}

/// The text of a suggestion cut into pieces: plain text and card keys (a key is a link only
/// when it is in `cards`).
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Card(String),
}

pub fn pieces(text: &str, cards: &[String]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut rest = text;
    'outer: while !rest.is_empty() {
        // The earliest card key in what is left.
        let mut best: Option<(usize, &String)> = None;
        for k in cards.iter().filter(|k| !k.is_empty()) {
            if let Some(i) = rest.find(k.as_str()) {
                if best.is_none_or(|(b, bk)| i < b || (i == b && k.len() > bk.len())) {
                    best = Some((i, k));
                }
            }
        }
        match best {
            Some((i, k)) => {
                if i > 0 {
                    out.push(Piece::Text(rest[..i].to_owned()));
                }
                out.push(Piece::Card(k.clone()));
                rest = &rest[i + k.len()..];
            }
            None => {
                out.push(Piece::Text(rest.to_owned()));
                break 'outer;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{ModelRow, ModelState};
    use crate::model::{LimitWindow, ProviderLimit};

    fn data() -> MediaData {
        MediaData {
            loaded: true,
            available: true,
            models: vec![ModelRow {
                name: "large-v3-turbo".into(),
                mb: 1549,
                note: String::new(),
                state: ModelState::Have,
            }],
            gpu: GpuState::InUse {
                name: "RTX".into(),
                memory_gb: 8,
            },
            ..Default::default()
        }
    }

    #[test]
    fn realtime_is_open_with_the_model_on_the_graphics_card() {
        assert_eq!(realtime_refusal(&data()), None);
    }

    #[test]
    fn realtime_is_refused_without_recording() {
        let mut d = data();
        d.available = false;
        assert_eq!(realtime_refusal(&d), Some(RealtimeRefusal::NoMedia));
        assert!(RealtimeRefusal::NoMedia
            .text()
            .contains("without recording"));
    }

    #[test]
    fn realtime_is_refused_without_the_model() {
        let mut d = data();
        d.models[0].state = ModelState::None;
        let r = realtime_refusal(&d).unwrap();
        assert!(matches!(r, RealtimeRefusal::NoModel(_)));
        assert!(r.text().contains("not downloaded"));
    }

    #[test]
    fn realtime_on_the_processor_needs_the_small_model() {
        let mut d = data();
        d.settings.gpu = false;
        assert!(matches!(
            realtime_refusal(&d),
            Some(RealtimeRefusal::CpuModel(_))
        ));
        d.settings.model = "small".into();
        d.models[0].name = "small".into();
        assert_eq!(realtime_refusal(&d), None);
        let mut d = data();
        d.gpu = GpuState::NotUsable {
            name: "x".into(),
            reason: "old".into(),
        };
        assert!(matches!(
            realtime_refusal(&d),
            Some(RealtimeRefusal::CpuModel(_))
        ));
    }

    fn snap() -> FloorSnapshot {
        use crate::model::{BoardData, GuardData, PlanData, TempSettings};
        FloorSnapshot {
            folder_name: "x".into(),
            folder_path: std::path::PathBuf::from("x"),
            ticket_prefix: "X".into(),
            agents: vec![],
            messages: vec![],
            temps: TempSettings {
                allowed: true,
                cap: 3,
            },
            held: vec![],
            finished: vec![],
            tokens_today: 0,
            queues: Default::default(),
            board: BoardData::default(),
            plan: PlanData::default(),
            guard: GuardData::default(),
            chat_unread: (0, 0),
            chat_confirm: false,
            workflow: Default::default(),
            prds: Default::default(),
            auto_sleep_minutes: 30,
            sleep_background_tabs_on_start: true,
        }
    }

    fn limit(provider: Provider, pct: u8) -> ProviderLimit {
        ProviderLimit {
            provider,
            status: LimitStatus::Ok,
            plan: None,
            read_ago: Some(10),
            source: None,
            warn_pct: 80,
            pause_pct: 95,
            windows: vec![LimitWindow {
                group: None,
                window: "5h".into(),
                used_pct: pct,
                resets_in: "2 h 10 min".into(),
                resets_at: None,
            }],
        }
    }

    #[test]
    fn the_limit_note_appears_from_80_percent_and_names_no_tokens_or_cost() {
        let mut snap = snap();
        let target = Some(("claude".to_owned(), "claude-opus-5-5".to_owned()));
        snap.guard.limits = vec![limit(Provider::ClaudeCode, 79)];
        assert_eq!(limit_line(Some(&snap), target.as_ref()), None);
        snap.guard.limits = vec![limit(Provider::ClaudeCode, 83)];
        let n = limit_line(Some(&snap), target.as_ref()).unwrap();
        assert!(
            n.contains("83%") && n.contains("2 h 10 min") && n.contains("Claude Code"),
            "{n}"
        );
        for bad in ["token", "cost", "turn", "$"] {
            assert!(!n.to_lowercase().contains(bad), "{bad} in {n}");
        }
        // another provider's window does not count
        snap.guard.limits = vec![limit(Provider::Antigravity, 99)];
        assert_eq!(limit_line(Some(&snap), target.as_ref()), None);
        // live transcript only: no provider, no note
        snap.guard.limits = vec![limit(Provider::ClaudeCode, 99)];
        assert_eq!(limit_line(Some(&snap), None), None);
    }

    #[test]
    fn the_provider_line_says_text_goes_and_sound_does_not() {
        let t = Some(("claude".to_owned(), "claude-opus-5-5".to_owned()));
        let l = provider_line(t.as_ref());
        assert!(l.contains("Claude Code · claude-opus-5-5"), "{l}");
        assert!(l.contains("text of the meeting goes to"), "{l}");
        assert!(
            l.contains("sound and the video do not leave this PC"),
            "{l}"
        );
        let none = provider_line(None);
        assert!(none.contains("nothing leaves this PC"), "{none}");
    }

    #[test]
    fn the_default_assistant_is_the_orchestrators() {
        let orch = Some(("claude".to_owned(), "claude-opus-5-5".to_owned()));
        let opts = assistant_options(&[], orch.as_ref(), None);
        assert_eq!(opts.first().unwrap().mode, AssistantMode::Floor);
        assert!(opts[0].label.contains("claude-opus-5-5"));
        assert_eq!(opts.last().unwrap().label, NONE_LABEL);
        assert_eq!(
            resolve(AssistantMode::Floor, None, orch.as_ref()),
            orch.clone()
        );
        assert_eq!(resolve(AssistantMode::None, None, orch.as_ref()), None);
        let pick = (
            "antigravity".to_owned(),
            "claude-sonnet-5-5-medium".to_owned(),
        );
        assert_eq!(
            resolve(AssistantMode::Pick, Some(&pick), orch.as_ref()),
            Some(pick)
        );
    }

    #[test]
    fn a_saved_pick_stays_in_the_list_and_is_found_again() {
        let saved = ("gemini", "gemini-4-hydrogen");
        let opts = assistant_options(&[], None, Some(saved));
        let pick = Some((saved.0.to_owned(), saved.1.to_owned()));
        let l = current_label(&opts, AssistantMode::Pick, pick.as_ref());
        assert!(l.contains("gemini-4-hydrogen"), "{l}");
        assert_eq!(current_label(&opts, AssistantMode::None, None), NONE_LABEL);
    }
}
