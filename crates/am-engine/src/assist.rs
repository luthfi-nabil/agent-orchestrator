//! The life of the meeting assistant of a Realtime recording (milestone 11, task M11-B04,
//! plan-m11.md 2.4, 2.5 and 2.9; criteria F19.1c, F19.6a to F19.6d, F19.8a, F19.8b).
//!
//! The assistant is an agent (a temp with `duty: "assist"`) started by the app through the
//! spawner when a Realtime recording begins, outside the temps switch and cap. This module owns
//! its whole life: the start and its checks (login, brief), the state the panel shows, the stall
//! reasons with "Start again", the context refresh, the usage limit and the backup provider, and
//! the teardown at the stop. The exemptions from the budgets and the breaker are in `budget.rs`,
//! `breaker.rs` and `guard.rs`; they test [`AgentRecord::is_assist`], never the name.
//!
//! The updates (B05) and the suggestions (B06) build on the parts marked `pub(crate)` below:
//! [`Assist::run`], [`Floor::assist_agent`], [`Floor::assist_snapshot`],
//! [`Floor::assist_note_update_sent`], [`Floor::assist_note_answer`], [`Floor::assist_publish`].
//! One engine thread: nothing here blocks.

use crate::api::{AssistEvent, EngineEvent, MeetingView};
use crate::floor::{now_iso, Floor};
use crate::meeting::RealtimeInfo;
use crate::provider_screen::ScreenState;
use am_core::assist::{
    self as core, logdata, AssistSettings, AssistState, AssistView, DigestAgent, DigestCard,
    DigestInput, DigestPost, DigestQuestion, StallReason, SuggestionsState, DUTY_ASSIST,
};
use am_core::board::Board;
use am_core::chat::USER;
use am_core::eventlog::EventKind;
use am_core::layout::{MeetingLayout, LEAD_ID};
use am_core::meeting::{parse_segments, Pass};
use am_core::queue::PauseKind;
use am_core::registry::{AgentRecord, AgentState};
use am_core::spawn::SpawnRequest;
use am_core::FloorLayout;
use std::time::{Duration, Instant};

/// The name of the assistant's agent.
pub(crate) const AGENT_NAME: &str = "Meeting assistant";
/// How often the assistant is looked at.
const WATCH_EVERY: Duration = Duration::from_millis(250);
/// The screen is read for a permission prompt this often.
const SCREEN_EVERY: Duration = Duration::from_millis(1000);
/// The last this many seconds of live text go into a new brief after a refresh.
const LIVE_TEXT_SECS: f64 = 180.0;

/// One update (or user question) sent to the meeting assistant, tracked until settled:
/// answered, a turn finished, failed twice, or cancelled/gone (S21).
#[derive(Debug, Clone)]
pub(crate) struct SentUpdate {
    pub item: String,
    pub since: Instant,
    pub failed_at: Option<Instant>,
    pub turns_at: u32,
    pub saw_turn: bool,
    pub tries: u8,
}

/// What a meeting needs of the assistant while it runs. `None` in [`Assist::run`] means no
/// Realtime recording runs (or it is an After finished meeting).
pub(crate) struct Run {
    /// Meeting id (the folder name).
    pub meeting: String,
    pub dir: std::path::PathBuf,
    pub title: String,
    pub started_at: String,
    /// The settings as they were at the start of the recording.
    pub settings: AssistSettings,
    /// Agent id of the assistant; `None` for "Live transcript only", before the start and after a
    /// teardown.
    pub agent: Option<String>,
    pub provider: String,
    pub model: String,
    pub using_backup: bool,
    pub backup_tried: bool,
    /// "Pause suggestions" is on.
    pub paused: bool,
    /// What the panel gets.
    pub view: AssistView,
    /// Updates typed since the last brief (the refresh for providers with no context figure).
    pub updates_since_brief: u32,
    /// The open update (or question) currently awaiting delivery / answer (S21).
    pub sent: Option<SentUpdate>,
    /// The assistant is being cleared and briefed again.
    pub refreshing: bool,
    /// The stall cannot clear by itself ("Start again" is needed).
    sticky: bool,
    /// The state the safety net last saw, and since when it has not moved on (`assist_redeliver.rs`).
    pub watch_state: AssistState,
    pub state_since: Instant,
    /// The safety net stalled the assistant in this state; it stays stalled until the state changes.
    pub net_stalled_in: Option<AssistState>,
    /// The agent had a session at least once.
    session_seen: bool,
    began: Instant,
    last_watch: Instant,
    last_screen: Instant,
    /// The recording ended: waiting for the turn in flight, or 30 seconds.
    pub stopping: Option<Instant>,
    /// The last recording clock seen (seconds), for what arrives after the stop.
    last_clock: f64,
    /// What was published last (so only a change is emitted).
    published: Option<AssistView>,
}

/// The state this module keeps on the floor.
#[derive(Default)]
pub(crate) struct Assist {
    pub(crate) run: Option<Run>,
    /// Set by the spawner when the assistant was dropped because its provider is at its limit.
    pub(crate) last_start_limit: Option<String>,
    /// The updates to the assistant (M11-B05, `assist_updates.rs`).
    pub(crate) upd: crate::assist_updates::Updates,
    /// The assistant chosen for the meeting that starts now (`MeetingStart.assistant`); `None`: the
    /// saved settings.
    pub(crate) start_choice: Option<am_core::assist::AssistSettings>,
    /// Deferred assistant start waiting for a previous assistant's non-blocking teardown to finish.
    pub(crate) pending_start: Option<(String, String, bool)>,
}

impl Assist {
    /// The agent id of the assistant, when one runs.
    pub(crate) fn agent(&self) -> Option<&str> {
        self.run.as_ref()?.agent.as_deref()
    }
}

#[cfg(test)]
impl Run {
    pub(crate) fn new_for_test(
        meeting: &str,
        dir: std::path::PathBuf,
        settings: AssistSettings,
    ) -> Self {
        let now = Instant::now();
        Self {
            meeting: meeting.to_owned(),
            dir,
            title: "T".into(),
            started_at: "2026-12-19T10:00:00Z".into(),
            settings,
            agent: None,
            provider: String::new(),
            model: String::new(),
            using_backup: false,
            backup_tried: false,
            paused: false,
            view: AssistView::default(),
            updates_since_brief: 0,
            sent: None,
            refreshing: false,
            sticky: false,
            watch_state: AssistState::Starting,
            state_since: now,
            net_stalled_in: None,
            session_seen: false,
            began: now,
            last_watch: now,
            last_screen: now,
            stopping: None,
            last_clock: 0.0,
            published: None,
        }
    }
}

// ---- the brief ---------------------------------------------------------------------------------

/// What the brief is made of.
pub(crate) struct BriefInput<'a> {
    pub meeting: &'a str,
    pub title: &'a str,
    pub started_at: &'a str,
    pub digest: &'a str,
    /// A refresh: the last 3 minutes of live text and the suggestions already made.
    pub refresh: Option<RefreshInput>,
}

#[derive(Default, Clone)]
pub(crate) struct RefreshInput {
    pub live_text: String,
    pub suggestions: Vec<String>,
}

/// The first prompt of the assistant (plan 2.4 "Brief"): the job, the floor digest, the paths it
/// may read, the answer format and the rules.
pub(crate) fn brief_text(layout: &FloorLayout, agent: &AgentRecord, i: &BriefInput) -> String {
    let a = layout.agent(&agent.id);
    let mut s = format!(
        "[MEETING ASSISTANT] You are the meeting assistant of the meeting \"{title}\" (meeting id `{id}`, started {started}). \
Floor protocol: {protocol}. Your folder: {folder}.\n\n\
Your job: read along while the meeting runs. The app sends you short updates with what was just said \
(`You:` is the user, `Others:` is everybody else) and what changed on the floor. After each update, tell the \
user what is useful for the conversation: a fact from the floor that answers what was said (\"already done\", \
\"Tester is on it\"), something to say or ask, a warning when what was said does not match the floor, or a \
follow-up to keep for the notes.\n\n",
        title = i.title,
        id = i.meeting,
        started = i.started_at,
        protocol = layout.protocol_md().display(),
        folder = a.dir().display(),
    );
    s.push_str("## The floor now\n\n");
    s.push_str(i.digest.trim());
    s.push_str("\n\n");
    if let Some(r) = &i.refresh {
        s.push_str(
            "## You were briefed again\n\nYour memory was cleared to keep you fast. Do not repeat what you already said.\n\n",
        );
        if !r.suggestions.is_empty() {
            s.push_str("Suggestions already made:\n");
            for t in &r.suggestions {
                s.push_str(&format!("- {t}\n"));
            }
            s.push('\n');
        }
        if !r.live_text.trim().is_empty() {
            s.push_str("The last minutes of the meeting:\n");
            s.push_str(r.live_text.trim());
            s.push_str("\n\n");
        }
    }
    s.push_str(&format!(
        "## Files you may read (read-only, only when you need detail)\n\n- `{tasks}` the cards\n- `{board}` the plan\n- `{fleet}` the agents\n- `{posts}` the chat\n- the agents' `handoff.md` under `{agents}`\n\n",
        tasks = layout.tasks().display(),
        board = layout.board_md().display(),
        fleet = layout.fleet().display(),
        posts = layout.chat_posts().display(),
        agents = layout.agents().display(),
    ));
    s.push_str(&format!(
        "## How to answer\n\nAnswer every update with at most one JSON file in `{outbox}`:\n\n```json\n\
{{ \"to\": \"meeting\", \"act\": \"inform\", \"work\": \"{id}\",\n  \"topic\": \"One line: what the meeting is about now.\",\n  \"suggestions\": [\n    {{ \"kind\": \"info\", \"text\": \"AMN-12 (login page) is already done: Backend finished it. No need to check it.\",\n      \"cards\": [\"AMN-12\"], \"agents\": [\"backend\"], \"quote\": \"we still have to check the login page\" }}\n  ] }}\n```\n\n\
`kind` is one of `info`, `suggest`, `warn`, `action`, `answer` (`answer` only for a question the user asked you).\n\n",
        outbox = a.outbox().display(),
        id = i.meeting,
    ));
    s.push_str(
        "## Talking to the meeting\n\n\
`meeting` is the only address you may write to. Every other message, spawn request or agent request of yours is refused and reaches nobody. \
The app checks each answer: at most 5 suggestions are taken, text over 240 characters is cut, an unknown kind becomes `info`, \
a card key or agent id that is not in the floor is removed, and a suggestion equal to one of the last 5 minutes is not shown again. \
The user can pin or dismiss each suggestion; pinned ones are kept for the notes.\n\n",
    );
    s.push_str(
        "## Rules\n\n\
- Suggest only. Never edit a file of the project or of the floor, never message an agent, never start a temp. \
Your only message goes to `meeting`.\n\
- Answer every update with at most one outbox file. Write nothing when there is nothing useful to say.\n\
- Keep each line under 240 characters and give at most 5 suggestions.\n\
- Name card keys and agent ids only when they exist in the floor above.\n\
- Write in the language the meeting is speaking.\n\
- Do not repeat a suggestion you made in the last 5 minutes.\n",
    );
    s
}

// ---- the floor snapshot (digest input) -------------------------------------------------------

impl Floor {
    /// The floor as the digest and "what changed" see it (plan 2.5): cards, `board.md`, agents (not
    /// the assistant itself), the newest posts of both chat boxes and the open questions.
    pub(crate) fn assist_snapshot(&self, title: &str, started_at: &str) -> DigestInput {
        let board = Board::load(&self.layout).unwrap_or_default();
        let cards: Vec<DigestCard> = board
            .cards
            .iter()
            .map(|c| {
                let done_at = ["doneAt", "completedAt", "finishedAt", "updatedAt"]
                    .iter()
                    .find_map(|k| c.extra.get(*k).and_then(|v| v.as_str()));
                DigestCard::from_card(c, done_at)
            })
            .collect();
        let questions: Vec<DigestQuestion> = board
            .cards
            .iter()
            .flat_map(|c| {
                c.human_qa
                    .iter()
                    .enumerate()
                    .filter(|(_, q)| q.is_open())
                    .map(|(n, q)| DigestQuestion {
                        id: format!("{}-{}", c.id, n + 1),
                        card: Some(c.id.clone()),
                        from: q.from.clone().unwrap_or_else(|| LEAD_ID.to_owned()),
                        text: q.q.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let plan = std::fs::read_to_string(self.layout.board_md()).unwrap_or_default();
        let fleet = self.build_fleet_snapshot();
        let agents: Vec<DigestAgent> = fleet
            .agents
            .iter()
            .filter(|a| self.registry.get(&a.id).is_some_and(|r| !r.is_assist()))
            .map(|a| {
                let card = board
                    .cards
                    .iter()
                    .find(|c| {
                        c.status != am_core::board::Status::Done
                            && c.assignee.as_deref() == Some(a.id.as_str())
                    })
                    .map(|c| c.id.clone());
                DigestAgent::from_fleet(a, card)
            })
            .collect();
        let posts = self.chat.store.posts();
        let newest = |done: bool| -> Vec<DigestPost> {
            let mut v: Vec<&am_core::chat::Post> = posts
                .iter()
                .filter(|p| if done { p.in_reports() } else { p.in_you() })
                .collect();
            let n = v.len().saturating_sub(core::DIGEST_POSTS);
            v.drain(..n);
            v.into_iter().map(DigestPost::from_post).collect()
        };
        let mut all = newest(false);
        let mut done = newest(true);
        for p in &mut done {
            p.done = true;
        }
        all.retain(|p| !done.iter().any(|d| d.id == p.id));
        all.extend(done);
        DigestInput {
            title: title.to_owned(),
            started_at: started_at.to_owned(),
            now: now_iso(),
            cards,
            plan,
            agents,
            posts: all,
            questions,
        }
    }

    /// The last 3 minutes of live text of the running meeting, as `[MM:SS] You: ...` lines.
    fn assist_recent_live_text(&self, dir: &std::path::Path) -> String {
        let l = MeetingLayout::at(dir);
        let text = std::fs::read_to_string(l.transcript_jsonl()).unwrap_or_default();
        let segs: Vec<_> = parse_segments(&text)
            .into_iter()
            .filter(|s| s.pass == Pass::Live && !s.text.trim().is_empty())
            .collect();
        let end = segs.iter().map(|s| s.t1).fold(0.0, f64::max);
        segs.iter()
            .filter(|s| s.t1 >= end - LIVE_TEXT_SECS)
            .map(|s| {
                format!(
                    "[{}] {}: {}",
                    core::clock(s.t0),
                    s.speaker.label(),
                    s.text.trim()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

// ---- the meeting's side: start, stop, the view ---------------------------------------------------

impl Floor {
    /// The agent id of the assistant that runs, if any (for the updates, B05).
    #[allow(dead_code)] // used by M11-B05 and M11-B06
    pub(crate) fn assist_agent(&self) -> Option<String> {
        self.assist.agent().map(str::to_owned)
    }

    /// True when `id` is the active meeting assistant of a running Realtime meeting (S19),
    /// including while its old instance is tearing down for a restart.
    pub(crate) fn assist_owns_agent(&self, id: &str) -> bool {
        self.registry
            .get(id)
            .is_some_and(|r| !r.archived && r.is_assist())
            && (self.assist.agent() == Some(id) || self.teardowns.is_tearing_down(id))
    }

    /// `MeetingView` with the assistant's state of this meeting.
    pub(crate) fn assist_meeting_view(&self) -> Option<MeetingView> {
        let mut v = self.meetings.view()?;
        if let Some(run) = &self.assist.run {
            if run.meeting == v.id {
                v.assist = Some(run.view.clone());
            }
        }
        Some(v)
    }

    /// Floor open: an assistant a crash left behind is removed (it belongs to a meeting that is
    /// over).
    pub(crate) fn assist_sweep(&mut self) {
        let left: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|a| a.is_assist())
            .map(|a| a.id.clone())
            .collect();
        for id in left {
            self.teardown_start(&id, "left behind", crate::teardown::TeardownOnDone::None);
        }
    }

    /// One engine turn: start the assistant with a Realtime recording, watch it, end it with the
    /// recording.
    pub(crate) fn assist_tick(&mut self) {
        if let Some(t) = self.meetings.live_clock() {
            if let Some(r) = self.assist.run.as_mut() {
                r.last_clock = t;
            }
        }
        let rec = self.meetings.realtime_recording();
        let have = self.assist.run.as_ref().map(|r| r.meeting.clone());
        match (rec, have) {
            (Some(info), None) => self.assist_begin(info),
            (Some(info), Some(m)) if info.id != m => {
                self.assist_end("another meeting");
                self.assist_begin(info);
            }
            (None, Some(_)) => self.assist_stop_step(),
            _ => {}
        }
        if !self.teardowns.has_assist() {
            if let Some((provider, model, again)) = self.assist.pending_start.take() {
                self.assist_start_agent(provider, model, again);
            }
        }
        if self.assist.run.is_some() {
            self.assist_watch();
        }
        self.assist_updates_tick();
    }

    fn assist_begin(&mut self, info: RealtimeInfo) {
        let mut settings = self.assist.start_choice.take().unwrap_or_else(|| {
            self.cfg
                .media
                .as_ref()
                .map(|m| m.lock().settings().assist.clone())
                .unwrap_or_default()
        });
        settings.sanitize();
        let lead = self.registry.get(LEAD_ID);
        let orch = lead
            .map(|l| (l.provider.clone(), l.model.clone()))
            .unwrap_or_default();
        let resolved = settings.resolve((&orch.0, &orch.1));
        let now = Instant::now();
        let mut run = Run {
            meeting: info.id,
            dir: info.dir,
            title: info.title,
            started_at: info.started_at,
            settings: settings.clone(),
            agent: None,
            provider: String::new(),
            model: String::new(),
            using_backup: false,
            backup_tried: false,
            paused: false,
            view: AssistView {
                hidden_from_capture: settings.hide_overlay_from_capture,
                ..Default::default()
            },
            updates_since_brief: 0,
            sent: None,
            refreshing: false,
            sticky: false,
            watch_state: AssistState::Starting,
            state_since: now,
            net_stalled_in: None,
            session_seen: false,
            began: now,
            last_watch: now,
            last_screen: now,
            stopping: None,
            last_clock: 0.0,
            published: None,
        };
        let Some((provider, model)) = resolved else {
            // F19.1c: "Live transcript only": the live text goes on, no agent starts.
            run.view.state = AssistState::Off;
            run.view.live_only = true;
            self.assist.run = Some(run);
            self.assist_publish();
            return;
        };
        run.view.state = AssistState::Starting;
        self.assist.run = Some(run);
        self.assist_publish();
        self.assist_request_start(provider, model, false);
    }

    /// Start the assistant immediately, or defer until any in-flight assistant teardown finishes so
    /// the new `meeting-assistant` never collides with the old folder or registry entry.
    fn assist_request_start(&mut self, provider: String, model: String, again: bool) {
        if self.teardowns.has_assist() {
            self.assist.pending_start = Some((provider, model, again));
        } else {
            self.assist.pending_start = None;
            self.assist_start_agent(provider, model, again);
        }
    }

    /// Start the agent on this provider and model; a failure is a stall with its reason.
    /// `again`: a new brief of a running meeting ("Start again"): the last minutes and the
    /// suggestions made go into it.
    pub(crate) fn assist_start_agent(&mut self, provider: String, model: String, again: bool) {
        let model = if model.trim().is_empty() {
            self.default_model_for(&provider)
        } else {
            model
        };
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        run.provider = provider.clone();
        run.model = model.clone();
        let (meeting, title, started_at, dir) = (
            run.meeting.clone(),
            run.title.clone(),
            run.started_at.clone(),
            run.dir.clone(),
        );
        let digest = core::build_digest(&self.assist_snapshot(&title, &started_at));
        let refresh = self.assist_refresh_input(&dir, again);
        let layout = self.layout.clone();
        let digest_text = digest.text.clone();
        let prompt = {
            let (m, t, s, d) = (
                meeting.clone(),
                title.clone(),
                started_at.clone(),
                digest_text.clone(),
            );
            move |rec: &AgentRecord| {
                brief_text(
                    &layout,
                    rec,
                    &BriefInput {
                        meeting: &m,
                        title: &t,
                        started_at: &s,
                        digest: &d,
                        refresh: refresh.clone(),
                    },
                )
            }
        };
        let req = SpawnRequest {
            objective: format!("Meeting assistant of \"{title}\""),
            cwd: self.layout.project().to_path_buf(),
            name: Some(AGENT_NAME.into()),
            provider: Some(provider.clone()),
            command: None,
            model: Some(model.clone()),
            isolate: Some(false),
            token_cap: None,
            skip_permissions: None,
        };
        self.assist.last_start_limit = None;
        match self.start_temp_with(&req, USER, DUTY_ASSIST, Some(&prompt)) {
            Ok(info) => {
                let id = info
                    .get("tempId")
                    .and_then(|t| t.as_str())
                    .unwrap_or_default()
                    .to_owned();
                // The digest is kept where a tester can read what the assistant was told.
                self.assist_write_digest(&id, &dir, &digest_text);
                if let Some(run) = self.assist.run.as_mut() {
                    run.agent = Some(id.clone());
                    run.view.agent = Some(id.clone());
                    run.updates_since_brief = 0;
                    run.sent = None;
                    run.session_seen = false;
                    run.began = Instant::now();
                    run.view.state = AssistState::Starting;
                    run.view.reason = None;
                    run.view.reason_text = None;
                    run.view.resets_at = None;
                    run.sticky = false;
                    run.net_stalled_in = None;
                    run.watch_state = AssistState::Starting;
                    run.state_since = Instant::now();
                }
                // S6: every new assistant is logged, also after "Start again".
                self.log(
                    EventKind::AssistStart,
                    Some(&id),
                    logdata::start(&meeting, &id, &provider, &model),
                );
                self.assist_publish();
            }
            Err(why) => {
                let limit = self.assist.last_start_limit.take();
                match limit {
                    Some(l) => {
                        let resets = self.assist_limit_reset(&provider);
                        self.assist_stall(StallReason::UsageLimit, Some(l), resets, false);
                    }
                    None => self.assist_stall(StallReason::Other, Some(why), None, true),
                }
            }
        }
    }

    /// The digest the assistant was told: in its folder (`digest.md`) and, S5, in the meeting folder
    /// (`assistant-digest.md`, the newest wins) because its folder is deleted at the teardown.
    fn assist_write_digest(&self, id: &str, meeting_dir: &std::path::Path, text: &str) {
        let res = am_core::fsutil::atomic_write(
            &self.layout.agent(id).dir().join("digest.md"),
            text.as_bytes(),
        );
        self.note_err("floor.file_write", Some(id), "write digest.md", res);
        let res = am_core::fsutil::atomic_write(
            &meeting_dir.join("assistant-digest.md"),
            text.as_bytes(),
        );
        self.note_err(
            "floor.file_write",
            Some(id),
            "write assistant-digest.md",
            res,
        );
    }

    fn assist_refreshing(&self) -> bool {
        self.assist.run.as_ref().is_some_and(|r| r.refreshing)
    }

    /// Seconds into the recording: the clock while it runs, else the last one seen (S3: an answer
    /// that comes in during the teardown belongs at the end of the meeting, not at 00:00).
    pub(crate) fn assist_clock(&self) -> f64 {
        self.meetings
            .live_clock()
            .or_else(|| self.assist.run.as_ref().map(|r| r.last_clock))
            .unwrap_or(0.0)
    }

    /// What a new brief of a running meeting adds: the last minutes of live text and the
    /// suggestions already made. Empty for the first brief.
    fn assist_refresh_input(&self, dir: &std::path::Path, force: bool) -> Option<RefreshInput> {
        let run = self.assist.run.as_ref()?;
        if !force && !run.refreshing && !run.using_backup && run.view.state != AssistState::Stalled
        {
            let made = SuggestionsState::load(&MeetingLayout::at(dir).suggestions_jsonl());
            if made.views().is_empty() && self.assist_recent_live_text(dir).is_empty() {
                return None;
            }
        }
        let made = SuggestionsState::load(&MeetingLayout::at(dir).suggestions_jsonl());
        Some(RefreshInput {
            live_text: self.assist_recent_live_text(dir),
            suggestions: made
                .views()
                .iter()
                .map(|v| format!("[{}] {}", core::clock(v.t), v.text))
                .collect(),
        })
    }

    /// When the provider's window resets (ISO), from the limits meter.
    fn assist_limit_reset(&self, provider: &str) -> Option<String> {
        let key = Self::limit_provider_key(provider);
        self.limits
            .file
            .providers
            .get(&key)?
            .windows
            .iter()
            .filter_map(|w| w.resets_at.clone())
            .min()
    }

    // ---- watching ------------------------------------------------------------------------------

    fn assist_watch(&mut self) {
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        if run.last_watch.elapsed() < WATCH_EVERY {
            return;
        }
        run.last_watch = Instant::now();
        if run.stopping.is_some() {
            return self.assist_stop_step();
        }
        let Some(agent) = run.agent.clone() else {
            return;
        };
        if run.view.state == AssistState::Stalled && run.sticky {
            return;
        }
        let Some(rt) = self.rts.get(&agent) else {
            return;
        };
        let alive = rt.alive();
        let login_checking = rt.login_checking;
        let (
            not_logged_in,
            brief_unconfirmed,
            start_error,
            idle,
            paused_limit,
            limit_until,
            delivered,
        ) = (
            rt.not_logged_in.clone(),
            rt.brief_unconfirmed,
            rt.start_error.clone(),
            rt.state == AgentState::Idle && rt.in_flight.is_none(),
            rt.queue.has_pause(PauseKind::Limit),
            rt.queue
                .pause_entry(PauseKind::Limit)
                .and_then(|p| p.until.clone()),
            rt.brief_confirmed
                || (rt.brief_plan.is_some()
                    && rt.brief.is_none()
                    && !rt.login_checking
                    && rt.session.is_some()
                    && rt.queue.open_count() == 0
                    && rt.started_at.elapsed() > Duration::from_secs(1)),
        );
        if rt.session.is_some() {
            if let Some(r) = self.assist.run.as_mut() {
                r.session_seen = true;
            }
        }
        // 1. the start checks (sticky: "Start again" is the way out)
        if let Some(why) = not_logged_in {
            return self.assist_stall(StallReason::NotLoggedIn, Some(why), None, true);
        }
        if brief_unconfirmed {
            return self.assist_stall(StallReason::BriefUnconfirmed, None, None, true);
        }
        let provider = self
            .assist
            .run
            .as_ref()
            .map(|r| r.provider.clone())
            .unwrap_or_default();
        // 2. the provider's usage limit: the panel says so; a backup provider takes over once
        if paused_limit || start_error.as_deref().is_some_and(|e| e.contains("limit")) {
            let resets = limit_until.or_else(|| self.assist_limit_reset(&provider));
            return self.assist_stall(StallReason::UsageLimit, start_error, resets, false);
        }
        if let Some(e) = start_error {
            return self.assist_stall(StallReason::Other, Some(e), None, true);
        }
        // 3. the process ended
        let seen = self
            .assist
            .run
            .as_ref()
            .is_some_and(|r| r.session_seen || r.began.elapsed() > Duration::from_secs(5));
        // M11R-1: a refresh restarts the process; while its login check runs there is no session
        // yet, and that is not "the process ended".
        let restarting = login_checking && self.assist_refreshing();
        if self.cfg.start_sessions && !alive && seen && !restarting {
            return self.assist_stall(StallReason::Exited, None, None, true);
        }
        // 4. a permission prompt is waiting (clears when it is answered)
        if alive && self.assist_permission_waiting(&agent, &provider) {
            return self.assist_stall(StallReason::PermissionPrompt, None, None, false);
        }
        // 5. delivery & no-answer tracking on `run.sent` (`assist_redeliver.rs`, S17-S21).
        if self.assist_check_delivery(&agent) {
            return;
        }
        // Nothing is wrong: the state follows the agent.
        let (paused, refreshing) = self
            .assist
            .run
            .as_ref()
            .map(|r| (r.paused, r.refreshing))
            .unwrap_or((false, false));
        if !delivered {
            let st = if refreshing {
                AssistState::CatchingUp
            } else {
                AssistState::Starting
            };
            return self.assist_follow(st);
        }
        if refreshing {
            if let Some(r) = self.assist.run.as_mut() {
                r.refreshing = false;
            }
        }
        let state = if paused {
            AssistState::Paused
        } else if idle {
            AssistState::Listening
        } else {
            AssistState::Reading
        };
        self.assist_follow(state);
        // 6. the context fills up: clear and brief again
        let (pct, updates) = (
            self.rts.get(&agent).and_then(|r| r.context_pct),
            self.assist
                .run
                .as_ref()
                .map_or(0, |r| r.updates_since_brief),
        );
        if idle && !paused && core::needs_refresh(pct, updates) {
            self.assist_refresh();
        }
    }

    fn assist_permission_waiting(&mut self, agent: &str, provider: &str) -> bool {
        let Some(run) = self.assist.run.as_mut() else {
            return false;
        };
        if run.last_screen.elapsed() < SCREEN_EVERY {
            return run.view.reason == Some(StallReason::PermissionPrompt)
                && run.view.state == AssistState::Stalled;
        }
        run.last_screen = Instant::now();
        let Some(screen) = self
            .rts
            .get(agent)
            .and_then(|r| r.session.as_ref())
            .map(|s| s.text())
        else {
            return false;
        };
        self.provider_for(provider).screen_state(&screen) == ScreenState::PermissionPrompt
    }

    /// Move to a state that is not a stall; clears an earlier stall that goes away by itself.
    pub(crate) fn assist_set_state(&mut self, st: AssistState) {
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        if run.view.state == st && run.view.reason.is_none() {
            return;
        }
        run.view.state = st;
        run.view.reason = None;
        run.view.reason_text = None;
        run.view.resets_at = None;
        self.assist_publish();
    }

    /// The assistant is stalled for `reason`; the recording and the live text go on. `sticky`:
    /// it stays stalled until "Start again". A usage limit with a backup provider set starts a new
    /// assistant on it, once, by itself (F19.6d).
    pub(crate) fn assist_stall(
        &mut self,
        reason: StallReason,
        text: Option<String>,
        resets_at: Option<String>,
        sticky: bool,
    ) {
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        let new = run.view.state != AssistState::Stalled || run.view.reason != Some(reason);
        run.view.state = AssistState::Stalled;
        run.view.reason = Some(reason);
        run.view.reason_text = Some(text.clone().unwrap_or_else(|| reason_sentence(reason)));
        run.view.resets_at = resets_at;
        run.sticky = sticky;
        run.watch_state = AssistState::Stalled;
        run.state_since = Instant::now();
        let meeting = run.meeting.clone();
        let backup = (reason == StallReason::UsageLimit && !run.backup_tried)
            .then(|| run.settings.backup())
            .flatten();
        if new {
            self.log(
                EventKind::AssistStalled,
                self.assist.agent().map(str::to_owned).as_deref(),
                logdata::stalled(&meeting, reason),
            );
        }
        self.assist_publish();
        if let Some((p, m)) = backup {
            self.assist_switch_to_backup(p, m);
        }
    }

    fn assist_switch_to_backup(&mut self, provider: String, model: String) {
        if let Some(r) = self.assist.run.as_mut() {
            r.backup_tried = true;
            r.using_backup = true;
            r.view.backup_active = true;
            r.refreshing = false;
            r.sticky = false;
            r.view.state = AssistState::Starting;
            r.view.reason = None;
            r.view.reason_text = None;
            r.view.resets_at = None;
        }
        self.assist_remove_agent("backup provider");
        self.assist_publish();
        self.assist_request_start(provider, model, true);
    }

    /// Stop and drop the assistant's process and agent (the run stays).
    fn assist_remove_agent(&mut self, why: &str) {
        let Some(id) = self.assist.run.as_mut().and_then(|r| {
            r.sent = None;
            r.view.agent = None;
            r.agent.take()
        }) else {
            return;
        };
        self.breaker.reset_agent(&id);
        self.teardown_start(&id, why, crate::teardown::TeardownOnDone::None);
    }

    // ---- the context refresh ---------------------------------------------------------------------

    /// F19.8b: the context passed 70 % (or 60 updates): clear it and brief again with a new digest,
    /// the last minutes of live text and the suggestions already made.
    fn assist_refresh(&mut self) {
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        let Some(id) = run.agent.clone() else { return };
        run.refreshing = true;
        run.view.state = AssistState::CatchingUp;
        run.updates_since_brief = 0;
        run.sent = None;
        run.net_stalled_in = None;
        run.state_since = Instant::now();
        // M11R-1: the new process has not been seen yet (as at the first start).
        run.session_seen = false;
        run.began = Instant::now();
        let (meeting, title, started_at, dir) = (
            run.meeting.clone(),
            run.title.clone(),
            run.started_at.clone(),
            run.dir.clone(),
        );
        self.log(
            EventKind::AssistRefresh,
            Some(&id),
            logdata::refresh(&meeting, &id),
        );
        let Some(rec) = self.registry.get(&id).cloned() else {
            return;
        };
        let digest = core::build_digest(&self.assist_snapshot(&title, &started_at));
        let text = brief_text(
            &self.layout,
            &rec,
            &BriefInput {
                meeting: &meeting,
                title: &title,
                started_at: &started_at,
                digest: &digest.text,
                refresh: self.assist_refresh_input(&dir, true),
            },
        );
        self.assist_write_digest(&id, &dir, &digest.text);
        // Fresh process and fresh conversation: the same effect as the clear flow, with no summary
        // to write (the assistant keeps no memory), and the brief of the assistant, not the generic
        // one.
        self.stop_session(&id);
        self.forget_session(&id);
        // M11R-2: the old context figure belongs to the old conversation. If it stayed, the next
        // idle tick (before any new status line) would refresh again, and again.
        if let Some(rt) = self.rts.get_mut(&id) {
            rt.context_pct = None;
            rt.tokens = None;
            rt.cost_usd = None;
            // M11R-7: the refresh brief carries the last 3 minutes of live text, so any open
            // update or failed-delivery pause from the old conversation must not carry over.
            rt.queue
                .items
                .retain(|i| !(i.state.is_open() && i.kind == am_core::queue::QueueKind::Meeting));
            rt.queue.remove_pause(PauseKind::DeliveryFailed);
            // M11R-4: nor is the old brief proof the new process's. A launch-line brief set it; if it
            // stayed, the watch would read "delivered" during the new login check.
            rt.brief_confirmed = false;
        }
        self.start_session(&id, Some(text));
        self.assist_publish();
    }

    // ---- commands --------------------------------------------------------------------------------

    /// `AssistRestart` ("Start again"): a new assistant with a fresh brief.
    pub(crate) fn assist_restart(&mut self) {
        let Some(run) = self.assist.run.as_ref() else {
            return self.assist_refuse("no meeting is recording in Realtime");
        };
        if run.stopping.is_some() {
            return self.assist_refuse("the meeting has ended");
        }
        if run.view.live_only {
            return self.assist_refuse("this meeting has no assistant (live transcript only)");
        }
        let (provider, model) = {
            let orch = self
                .registry
                .get(LEAD_ID)
                .map(|l| (l.provider.clone(), l.model.clone()))
                .unwrap_or_default();
            match run.settings.resolve((&orch.0, &orch.1)) {
                Some(pm) => pm,
                None => return self.assist_refuse("this meeting has no assistant"),
            }
        };
        // The user fixed something (the login, most often): the answer of the last login check is
        // not trusted.
        self.login.invalidate(&provider);
        self.assist_remove_agent("start again");
        if let Some(r) = self.assist.run.as_mut() {
            r.backup_tried = false;
            r.using_backup = false;
            r.view.backup_active = false;
            r.refreshing = false;
            r.sticky = false;
            r.view.state = AssistState::Starting;
            r.view.reason = None;
            r.view.reason_text = None;
            r.view.resets_at = None;
        }
        self.assist_publish();
        self.assist_request_start(provider, model, true);
    }

    /// `AssistPause`: the updates stop or go on (B05 reads [`Run::paused`]); the live text goes on.
    pub(crate) fn assist_pause(&mut self, on: bool) {
        let Some(run) = self.assist.run.as_mut() else {
            return self.assist_refuse("no meeting is recording in Realtime");
        };
        if run.view.live_only {
            return self.assist_refuse("this meeting has no assistant (live transcript only)");
        }
        run.paused = on;
        if run.view.state != AssistState::Stalled && run.view.state != AssistState::Starting {
            run.view.state = if on {
                AssistState::Paused
            } else {
                AssistState::Listening
            };
        }
        self.assist_publish();
    }

    fn assist_refuse(&self, reason: &str) {
        self.emit(EngineEvent::Assist(AssistEvent::Refused {
            reason: reason.to_owned(),
        }));
    }

    // ---- for the updates and the suggestions (B05, B06) -----------------------------------------

    /// An update was typed into the assistant's terminal (B05): an answer is now awaited.
    #[allow(dead_code)] // used by M11-B05
    pub(crate) fn assist_note_update_sent(&mut self, item: String) {
        let turns = self
            .assist
            .agent()
            .and_then(|id| self.rts.get(id))
            .map_or(0, |rt| rt.turn_starts);
        let now = Instant::now();
        if let Some(r) = self.assist.run.as_mut() {
            r.updates_since_brief += 1;
            r.sent = Some(SentUpdate {
                item,
                since: now,
                failed_at: None,
                turns_at: turns,
                saw_turn: false,
                tries: 1,
            });
            // an update going out is progress for the safety net
            r.state_since = now;
        }
    }

    /// The assistant answered (an outbox file to `meeting` was taken in, B06): prove any
    /// unproven `Meeting` update in flight (S17) or failed (`assist_late_proof`), and settle
    /// `run.sent` so no timeout or retype follows.
    #[allow(dead_code)] // used by M11-B06
    pub(crate) fn assist_note_answer(&mut self) {
        let Some(agent) = self.assist.agent().map(str::to_owned) else {
            return;
        };
        let mut settled = false;
        let mut submit_log = None;
        let mut provider_name = None;
        let mut was_in_flight = false;
        if let Some(rt) = self.rts.get_mut(&agent) {
            if rt
                .in_flight
                .as_ref()
                .is_some_and(|f| !f.proven && f.kind == am_core::queue::QueueKind::Meeting)
            {
                was_in_flight = true;
                submit_log = rt.prove("answer");
                rt.queue.remove_pause(PauseKind::DeliveryFailed);
                if rt.state == AgentState::Idle {
                    let _ = rt.finish_turn();
                }
                provider_name = self.registry.get(&agent).map(|r| r.provider.clone());
                settled = true;
            }
        }
        if let Some(mut data) = submit_log {
            if let (Some(o), Some(p)) = (data.as_object_mut(), provider_name) {
                o.insert("provider".into(), serde_json::json!(p));
            }
            self.qdirty.insert(agent.clone());
            self.log(EventKind::Submit, Some(&agent), data);
        }
        if !was_in_flight {
            // D1: an answer is proof that an update whose delivery failed was taken after all.
            self.assist_late_proof(&agent, "answer");
        }
        if let Some(r) = self.assist.run.as_mut() {
            // Keep `sent` only if it points to an item still `Queued` (not yet typed).
            let still_queued = !settled
                && r.sent.as_ref().is_some_and(|s| {
                    self.rts.get(&agent).is_some_and(|rt| {
                        rt.queue
                            .get(&s.item)
                            .is_some_and(|i| i.state == am_core::queue::ItemState::Queued)
                    })
                });
            if !still_queued {
                r.sent = None;
            }
            r.net_stalled_in = None;
            r.state_since = Instant::now();
        }
        if self
            .assist
            .run
            .as_ref()
            .is_some_and(|r| r.view.reason == Some(StallReason::NoAnswer))
        {
            self.assist_set_state(AssistState::Listening);
        }
    }

    /// Send the state when it changed.
    pub(crate) fn assist_publish(&mut self) {
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        if run.published.as_ref() == Some(&run.view) {
            return;
        }
        run.published = Some(run.view.clone());
        let v = run.view.clone();
        self.emit(EngineEvent::Assist(AssistEvent::State(v)));
        self.assist_sync_live_block(None);
    }

    // ---- hooks of the spawner, the guard and the router ------------------------------------------

    /// A temp was torn down (`remove_temp`): when it was the assistant and nobody here asked for it,
    /// the process ended.
    pub(crate) fn assist_temp_ended(&mut self, temp: &str, _why: &str) {
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        if run.agent.as_deref() != Some(temp) {
            return;
        }
        run.agent = None;
        run.view.agent = None;
        if run.stopping.is_some() {
            return;
        }
        self.assist_stall(StallReason::Exited, None, None, true);
    }

    /// The breaker's `storm` rule tripped for this agent: when it is the assistant, it is stalled.
    pub(crate) fn assist_storm(&mut self, agent: &str) {
        if self.assist.agent() == Some(agent) {
            self.assist_stall(StallReason::Storm, None, None, true);
        }
    }

    // ---- the end -----------------------------------------------------------------------------------

    /// The recording ended: no further update; the assistant is torn down when its turn in flight
    /// ends, or after 30 seconds.
    fn assist_stop_step(&mut self) {
        let Some(run) = self.assist.run.as_mut() else {
            return;
        };
        if run.stopping.is_none() {
            run.stopping = Some(Instant::now());
        }
        let since = run.stopping.unwrap_or_else(Instant::now);
        let busy = run
            .agent
            .as_ref()
            .and_then(|a| self.rts.get(a))
            .is_some_and(|r| r.alive() && (r.state == AgentState::Active || r.in_flight.is_some()));
        if busy && since.elapsed() < self.cfg.assist_stop_wait {
            return;
        }
        self.assist_end("recording ended");
    }

    /// Tear the assistant down and forget the run.
    fn assist_end(&mut self, reason: &str) {
        self.assist.pending_start = None;
        let agent = self.assist.agent().map(str::to_owned);
        let meeting = self
            .assist
            .run
            .as_ref()
            .map(|r| r.meeting.clone())
            .unwrap_or_default();
        self.assist_remove_agent("meeting ended");
        if let Some(id) = agent {
            self.log(
                EventKind::AssistStop,
                Some(&id),
                logdata::stop(&meeting, &id, reason),
            );
        }
        if let Some(mut run) = self.assist.run.take() {
            run.view = AssistView {
                state: AssistState::Off,
                hidden_from_capture: run.view.hidden_from_capture,
                ..Default::default()
            };
            self.emit(EngineEvent::Assist(AssistEvent::State(run.view)));
        }
    }
}

/// The one sentence for a stall reason when nothing more specific is known (plan 2.9).
pub(crate) fn reason_sentence(r: StallReason) -> String {
    match r {
        StallReason::NotLoggedIn => "the assistant's provider is not logged in",
        StallReason::BriefUnconfirmed => "the assistant did not confirm its brief",
        StallReason::Exited => "the assistant's process ended",
        StallReason::PermissionPrompt => "the assistant is waiting for a permission",
        StallReason::NoAnswer => "the assistant has not answered for 3 minutes",
        StallReason::Storm => "the assistant had many errors in a row",
        StallReason::UsageLimit => "the assistant's provider has reached its usage limit",
        StallReason::Other => "the assistant could not start",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_core::registry::NewAgent;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// A floor with no sessions, and an assistant agent that has its brief proven and sits idle.
    fn floor_with_assistant() -> (Floor, Arc<Mutex<Vec<EngineEvent>>>) {
        let p = std::env::temp_dir().join(format!(
            "am-assist-unit-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join(".agentmonitor")).unwrap();
        std::fs::write(
            p.join(".agentmonitor").join("settings.json"),
            r#"{"leadProvider":"claude","leadModel":"m","defaultProvider":"claude","defaultTempModel":"m","providerCommands":{"claude":"cmd.exe"}}"#,
        )
        .unwrap();
        let seen: Arc<Mutex<Vec<EngineEvent>>> = Arc::default();
        let sink = seen.clone();
        let cfg = crate::EngineConfig {
            start_sessions: false,
            poll_limits: false,
            trust_folders: false,
            ..crate::EngineConfig::default()
        };
        let mut f = Floor::open(
            "f1".into(),
            p.clone(),
            cfg,
            Arc::new(move |e| sink.lock().unwrap().push(e.event)),
            Arc::new(Mutex::new(HashMap::new())),
            Arc::default(),
            true,
        )
        .unwrap();
        let rec = f
            .registry
            .add(
                &f.layout.clone(),
                NewAgent {
                    name: AGENT_NAME.into(),
                    cwd: p.clone(),
                    provider: "claude".into(),
                    model: "m".into(),
                    role: "Temp".into(),
                    duty: DUTY_ASSIST.into(),
                    goal: "g".into(),
                    is_temp: true,
                    fixed_id: Some("meeting-assistant".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        f.ensure_runtime(&rec.id);
        f.rts.get_mut(&rec.id).unwrap().brief_confirmed = true;
        let ago = |s: u64| Instant::now().checked_sub(Duration::from_secs(s));
        let now = Instant::now();
        f.assist.run = Some(Run {
            meeting: "m1".into(),
            dir: p.join("meetings").join("m1"),
            title: "T".into(),
            started_at: "2026-12-16T10:00:00Z".into(),
            settings: AssistSettings::default(),
            agent: Some(rec.id),
            provider: "claude".into(),
            model: "m".into(),
            using_backup: false,
            backup_tried: false,
            paused: false,
            view: AssistView {
                state: AssistState::Listening,
                ..Default::default()
            },
            updates_since_brief: 0,
            sent: None,
            refreshing: false,
            sticky: false,
            watch_state: AssistState::Listening,
            state_since: now,
            net_stalled_in: None,
            session_seen: true,
            began: ago(60).unwrap_or(now),
            last_watch: ago(5).unwrap_or(now),
            last_screen: now,
            stopping: None,
            last_clock: 0.0,
            published: None,
        });
        (f, seen)
    }

    fn watch(f: &mut Floor) {
        if let Some(r) = f.assist.run.as_mut() {
            r.last_watch = Instant::now()
                .checked_sub(Duration::from_secs(5))
                .unwrap_or_else(Instant::now);
        }
        f.assist_watch();
    }

    fn view(f: &Floor) -> AssistView {
        f.assist.run.as_ref().unwrap().view.clone()
    }

    /// F19.8a: an update was typed and no answer came for 3 minutes: stalled, "Start again".
    #[test]
    fn no_answer_for_three_minutes_stalls_and_an_answer_clears_it() {
        let (mut f, _) = floor_with_assistant();
        watch(&mut f);
        assert_eq!(view(&f).state, AssistState::Listening);
        let item = am_core::queue::QueueItem::meeting("u1");
        let id = item.id.clone();
        {
            let rt = f.rts.get_mut("meeting-assistant").unwrap();
            rt.queue.add(item).unwrap();
            let _ = rt.queue.mark_delivering(&id);
            let _ = rt.queue.mark_delivered(&id);
        }
        f.assist_note_update_sent(id);
        assert_eq!(f.assist.run.as_ref().unwrap().updates_since_brief, 1);
        watch(&mut f);
        assert_eq!(view(&f).state, AssistState::Listening, "not yet");
        f.assist.run.as_mut().unwrap().sent.as_mut().unwrap().since = Instant::now()
            .checked_sub(Duration::from_secs(181))
            .unwrap();
        watch(&mut f);
        let v = view(&f);
        assert_eq!(v.state, AssistState::Stalled);
        assert_eq!(v.reason, Some(StallReason::NoAnswer));
        assert!(v.reason_text.unwrap().contains("3 minutes"));
        // the answer comes late: the stall goes
        f.assist_note_answer();
        assert_eq!(view(&f).state, AssistState::Listening);
        assert!(f.assist.run.as_ref().unwrap().sent.is_none());
    }

    /// S7: a turn that took longer than the limit and has just come back is not a "no answer".
    #[test]
    fn a_late_turn_that_came_back_is_not_a_no_answer_stall() {
        let (mut f, _) = floor_with_assistant();
        let item = am_core::queue::QueueItem::meeting("u1");
        let id = item.id.clone();
        {
            let rt = f.rts.get_mut("meeting-assistant").unwrap();
            rt.queue.add(item).unwrap();
            let _ = rt.queue.mark_delivering(&id);
            let _ = rt.queue.mark_delivered(&id);
        }
        f.assist_note_update_sent(id);
        {
            let s = f.assist.run.as_mut().unwrap().sent.as_mut().unwrap();
            s.since = Instant::now()
                .checked_sub(Duration::from_secs(181))
                .unwrap();
            s.saw_turn = true; // the turn was seen to run; the agent is idle again
        }
        watch(&mut f);
        let v = view(&f);
        assert_ne!(v.reason, Some(StallReason::NoAnswer), "{v:?}");
        assert_eq!(v.state, AssistState::Listening);
        assert!(f.assist.run.as_ref().unwrap().sent.is_none());
    }

    /// F19.8b: a provider that reports no context use is cleared and briefed again every 60 updates.
    #[test]
    fn sixty_updates_without_a_context_figure_refresh_the_assistant() {
        let (mut f, seen) = floor_with_assistant();
        for i in 0..59 {
            f.assist_note_update_sent(format!("u-{i}"));
        }
        f.assist.run.as_mut().unwrap().sent = None;
        watch(&mut f);
        assert_eq!(
            view(&f).state,
            AssistState::Listening,
            "59 updates: no refresh"
        );
        f.assist_note_update_sent("u-59".into());
        f.assist.run.as_mut().unwrap().sent = None;
        watch(&mut f);
        let v = view(&f);
        assert_eq!(v.state, AssistState::CatchingUp);
        assert_eq!(f.assist.run.as_ref().unwrap().updates_since_brief, 0);
        let log = am_core::eventlog::read_all(&f.layout).unwrap();
        assert!(log.iter().any(|e| e.kind == EventKind::AssistRefresh));
        assert!(
            log.iter().all(|e| !serde_json::to_string(&e.data)
                .unwrap()
                .contains("briefed again")),
            "the log holds no brief text"
        );
        assert!(seen
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, EngineEvent::Assist(AssistEvent::State(v)) if v.state == AssistState::CatchingUp)));
        let digest =
            std::fs::read_to_string(f.layout.agent("meeting-assistant").dir().join("digest.md"))
                .unwrap();
        assert!(!digest.is_empty());
    }

    /// A stall that needs "Start again" does not clear by itself; one that does not, clears.
    #[test]
    fn a_sticky_stall_stays_until_start_again() {
        let (mut f, _) = floor_with_assistant();
        f.assist_stall(StallReason::Exited, None, None, true);
        watch(&mut f);
        assert_eq!(view(&f).state, AssistState::Stalled);
        f.assist_stall(StallReason::NoAnswer, None, None, false);
        f.assist.run.as_mut().unwrap().sticky = false;
        watch(&mut f);
        assert_ne!(
            view(&f).state,
            AssistState::Stalled,
            "a stall that is not sticky clears"
        );
    }

    #[test]
    fn every_reason_has_a_sentence() {
        for r in [
            StallReason::NotLoggedIn,
            StallReason::BriefUnconfirmed,
            StallReason::Exited,
            StallReason::PermissionPrompt,
            StallReason::NoAnswer,
            StallReason::Storm,
            StallReason::UsageLimit,
            StallReason::Other,
        ] {
            assert!(!reason_sentence(r).is_empty());
        }
    }

    #[test]
    fn the_brief_names_the_outbox_the_format_and_the_rules() {
        let layout = FloorLayout::new(std::env::temp_dir().join("am-assist-brief"));
        let rec: AgentRecord = serde_json::from_value(serde_json::json!({
            "id": "meeting-assistant", "name": "Meeting assistant", "cwd": ".", "provider": "p",
            "model": "m", "role": "Temp", "goal": "g", "createdAt": "2026-12-16T10:00:00Z",
            "duty": "assist"
        }))
        .unwrap();
        assert!(rec.is_assist());
        let t = brief_text(
            &layout,
            &rec,
            &BriefInput {
                meeting: "2026-12-16_1000_weekly",
                title: "Weekly",
                started_at: "2026-12-16T10:00:00Z",
                digest: "DIGEST BODY",
                refresh: None,
            },
        );
        assert!(t.contains("DIGEST BODY"));
        assert!(t.contains("\"to\": \"meeting\""));
        assert!(t.contains("Suggest only"));
        assert!(t.contains("2026-12-16_1000_weekly"));
        assert!(!t.contains("You were briefed again"));
        let r = brief_text(
            &layout,
            &rec,
            &BriefInput {
                meeting: "m",
                title: "T",
                started_at: "s",
                digest: "D",
                refresh: Some(RefreshInput {
                    live_text: "[00:10] You: hello".into(),
                    suggestions: vec!["[00:20] AMN-1 is done".into()],
                }),
            },
        );
        assert!(r.contains("You were briefed again"));
        assert!(r.contains("AMN-1 is done"));
        assert!(r.contains("You: hello"));
    }

    /// M11R-6: a healthy turn with no outbox answer that starts and ends between two `assist_watch`
    /// ticks must still settle `run.sent`, whereas a failed delivery must NOT.
    #[test]
    fn m11r6_fast_healthy_no_answer_turn_clears_awaiting_since_but_failed_delivery_does_not() {
        let (mut f, _) = floor_with_assistant();
        let item = am_core::queue::QueueItem::meeting("hello");
        let item_id = item.id.clone();
        f.rts
            .get_mut("meeting-assistant")
            .unwrap()
            .queue
            .add(item)
            .unwrap();
        f.assist_note_update_sent(item_id.clone());
        // Simulate a delivery failure: `in_flight` becomes None and `state` stays Idle with no turn.
        {
            let rt = f.rts.get_mut("meeting-assistant").unwrap();
            let _ = rt.queue.mark_delivering(&item_id);
            rt.in_flight = Some(crate::floor::InFlight {
                item_id: item_id.clone(),
                source: am_core::queue::QueueSource::App,
                kind: am_core::queue::QueueKind::Meeting,
                message_ids: vec![],
                snippet: String::new(),
                snippet_seen: false,
                snippet_before: 0,
                paste_baseline_bytes: 0,
                was_busy_before: false,
                history_before: 0,
                screen_before: String::new(),
                had_steer_hold_before: false,
                code: None,
                at: Instant::now(),
                started: Instant::now(),
                submitted: true,
                baseline_bytes: 0,
                proven: false,
                retried: false,
                steer_method: None,
                send_key: vec![],
                key_due: None,
            });
            let _ = rt.fail("no proof", true);
        }
        watch(&mut f);
        assert!(
            f.assist.run.as_ref().unwrap().sent.is_some(),
            "a failed delivery must not count as a turn that came back"
        );

        // Now simulate a healthy turn that starts and finishes before the next `assist_watch` tick.
        {
            let rt = f.rts.get_mut("meeting-assistant").unwrap();
            let _ = rt.queue.retry(&item_id);
            let _ = rt.queue.mark_delivering(&item_id);
            rt.queue.remove_pause(PauseKind::DeliveryFailed);
            rt.turn_starts += 1;
            let _ = rt.queue.mark_delivered(&item_id);
            rt.state = AgentState::Idle;
        }
        watch(&mut f);
        assert!(
            f.assist.run.as_ref().unwrap().sent.is_none(),
            "a completed healthy turn between watch ticks must settle run.sent"
        );
    }

    /// M11R-7 / S18 / S21: `assist_refresh`, `queue_retry`, `queue_resume`, and `queue_cancel` must
    /// clear `sent.failed_at` (or settle `run.sent`), and `assist_refresh` must drop open
    /// `Meeting` items and `DeliveryFailed`.
    #[test]
    fn m11r7_refresh_retry_resume_and_cancel_clear_failed_at() {
        let (mut f, _) = floor_with_assistant();
        let make_failed = |f: &mut Floor| -> String {
            let item = am_core::queue::QueueItem::meeting("speech");
            let id = item.id.clone();
            {
                let rt = f.rts.get_mut("meeting-assistant").unwrap();
                rt.queue.add(item).unwrap();
            }
            f.assist_note_update_sent(id.clone());
            {
                let rt = f.rts.get_mut("meeting-assistant").unwrap();
                let _ = rt.queue.mark_delivering(&id);
                rt.in_flight = Some(crate::floor::InFlight {
                    item_id: id.clone(),
                    source: am_core::queue::QueueSource::App,
                    kind: am_core::queue::QueueKind::Meeting,
                    message_ids: vec![],
                    snippet: String::new(),
                    snippet_seen: false,
                    snippet_before: 0,
                    paste_baseline_bytes: 0,
                    was_busy_before: false,
                    history_before: 0,
                    screen_before: String::new(),
                    had_steer_hold_before: false,
                    code: None,
                    at: Instant::now(),
                    started: Instant::now(),
                    submitted: true,
                    baseline_bytes: 0,
                    proven: false,
                    retried: false,
                    steer_method: None,
                    send_key: vec![],
                    key_due: None,
                });
                let _ = rt.fail("no proof", true);
            }
            watch(f);
            assert!(
                f.assist
                    .run
                    .as_ref()
                    .unwrap()
                    .sent
                    .as_ref()
                    .and_then(|s| s.failed_at)
                    .is_some(),
                "watch must stamp sent.failed_at on Failed item"
            );
            id
        };

        let id1 = make_failed(&mut f);
        f.queue_retry("meeting-assistant", &id1);
        watch(&mut f);
        assert!(
            f.assist
                .run
                .as_ref()
                .unwrap()
                .sent
                .as_ref()
                .is_some_and(|s| s.failed_at.is_none()),
            "queue_retry must clear sent.failed_at"
        );
        let _ = f
            .rts
            .get_mut("meeting-assistant")
            .unwrap()
            .queue
            .cancel(&id1);
        watch(&mut f);
        assert!(f.assist.run.as_ref().unwrap().sent.is_none());

        let _id2 = make_failed(&mut f);
        f.queue_resume("meeting-assistant");
        watch(&mut f);
        assert!(
            f.assist
                .run
                .as_ref()
                .unwrap()
                .sent
                .as_ref()
                .is_some_and(|s| s.failed_at.is_none()),
            "queue_resume must clear sent.failed_at"
        );
        f.assist.run.as_mut().unwrap().sent = None;
        let _ = f
            .rts
            .get_mut("meeting-assistant")
            .unwrap()
            .queue
            .cancel(&_id2);

        let id3 = make_failed(&mut f);
        f.queue_cancel("meeting-assistant", &id3);
        let rt = f.rts.get("meeting-assistant").unwrap();
        assert!(
            !rt.queue.has_pause(PauseKind::DeliveryFailed),
            "cancelling the failed meeting item removes DeliveryFailed pause"
        );
        watch(&mut f);
        assert!(
            f.assist.run.as_ref().unwrap().sent.is_none(),
            "cancelling the failed item settles run.sent"
        );

        let _id4 = make_failed(&mut f);
        f.assist_refresh();
        let rt = f.rts.get("meeting-assistant").unwrap();
        assert!(
            f.assist.run.as_ref().unwrap().sent.is_none(),
            "assist_refresh must settle run.sent"
        );
        assert!(
            !rt.queue
                .items
                .iter()
                .any(|i| i.state.is_open() && i.kind == am_core::queue::QueueKind::Meeting),
            "assist_refresh must drop open Meeting items"
        );
        assert!(
            !rt.queue.has_pause(PauseKind::DeliveryFailed),
            "assist_refresh must remove DeliveryFailed pause"
        );
    }

    /// S20 unit check: on a provider with screen busy markers (`agy`), `AgentState::Active` with
    /// `in_flight.is_none()` and unchanged `turn_starts` does NOT prove a failed update; on a
    /// `custom` provider without busy markers it DOES prove it.
    #[test]
    fn s20_active_without_turn_starts_only_proves_custom_providers_without_busy_markers() {
        let (mut f, _) = floor_with_assistant();
        let setup_failed = |f: &mut Floor, provider: &str| -> String {
            f.registry.get_mut("meeting-assistant").unwrap().provider = provider.into();
            f.assist.run.as_mut().unwrap().provider = provider.into();
            let item = am_core::queue::QueueItem::meeting("speech");
            let id = item.id.clone();
            {
                let rt = f.rts.get_mut("meeting-assistant").unwrap();
                rt.queue.add(item).unwrap();
                let _ = rt.queue.mark_delivering(&id);
                let _ = rt.queue.mark_failed(&id, "no proof");
                rt.queue.pause(Some("no proof".into()));
                rt.state = AgentState::Active;
                rt.in_flight = None;
            }
            f.assist_note_update_sent(id.clone());
            id
        };

        // 1. Provider with busy markers (`agy`): Active without turn_starts must NOT prove.
        let id_agy = setup_failed(&mut f, "agy");
        watch(&mut f);
        let rt = f.rts.get("meeting-assistant").unwrap();
        assert_eq!(
            rt.queue.get(&id_agy).unwrap().state,
            am_core::queue::ItemState::Failed
        );
        assert!(rt.queue.has_pause(PauseKind::DeliveryFailed));

        // Once a real busy turn increments turn_starts, `agy` proves it.
        f.rts.get_mut("meeting-assistant").unwrap().turn_starts += 1;
        watch(&mut f);
        let rt = f.rts.get("meeting-assistant").unwrap();
        assert_eq!(
            rt.queue.get(&id_agy).unwrap().state,
            am_core::queue::ItemState::Delivered
        );
        assert!(!rt.queue.has_pause(PauseKind::DeliveryFailed));

        // 2. Custom provider without busy markers: Active && in_flight.is_none() proves it.
        let id_custom = setup_failed(&mut f, "custom");
        watch(&mut f);
        let rt = f.rts.get("meeting-assistant").unwrap();
        assert_eq!(
            rt.queue.get(&id_custom).unwrap().state,
            am_core::queue::ItemState::Delivered
        );
        assert!(!rt.queue.has_pause(PauseKind::DeliveryFailed));
    }
}
