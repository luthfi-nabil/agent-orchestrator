//! Path layout of a floor (plan.md section 2.4). All paths derive from the project folder.

use std::path::{Path, PathBuf};

pub const FLOOR_DIR: &str = ".agentmonitor";

/// Folder of the recordings inside the project folder (milestone 10).
pub const MEETINGS_DIR: &str = "meetings";

/// Lines added to `.git/info/exclude` so recordings are never committed (F18.5c). The `.md` and
/// `.json` files stay visible to git.
pub const MEETING_GIT_EXCLUDES: [&str; 3] = [
    "meetings/**/*.wav",
    "meetings/**/*.mp4",
    "meetings/**/*.part",
];

/// Reserved id of the orchestrator of a floor.
pub const LEAD_ID: &str = "lead";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorLayout {
    project: PathBuf,
}

impl FloorLayout {
    pub fn new(project_folder: impl Into<PathBuf>) -> Self {
        Self {
            project: project_folder.into(),
        }
    }
    pub fn project(&self) -> &Path {
        &self.project
    }
    /// `<project>\.agentmonitor`
    pub fn floor(&self) -> PathBuf {
        self.project.join(FLOOR_DIR)
    }
    /// `chat\` (milestone 7): posts, read markers and attachment copies; written by the app only.
    pub fn chat_dir(&self) -> PathBuf {
        self.floor().join("chat")
    }
    pub fn chat_posts(&self) -> PathBuf {
        self.chat_dir().join("posts.jsonl")
    }
    pub fn chat_state(&self) -> PathBuf {
        self.chat_dir().join("state.json")
    }
    pub fn chat_prompt_history(&self) -> PathBuf {
        self.chat_dir().join("prompt-history.json")
    }
    /// Copies of the files attached to one post.
    pub fn chat_attachments(&self, post: &str) -> PathBuf {
        self.chat_dir().join("attachments").join(post)
    }
    pub fn protocol_md(&self) -> PathBuf {
        self.floor().join("PROTOCOL.md")
    }
    pub fn registry(&self) -> PathBuf {
        self.floor().join("registry.json")
    }
    pub fn fleet(&self) -> PathBuf {
        self.floor().join("fleet.json")
    }
    pub fn usage(&self) -> PathBuf {
        self.floor().join("usage.json")
    }
    pub fn log(&self) -> PathBuf {
        self.floor().join("log.jsonl")
    }
    /// An older, rotated log file: `log.1.jsonl` is the newest of them (plan 3.9).
    pub fn log_old(&self, n: usize) -> PathBuf {
        self.floor().join(format!("log.{n}.jsonl"))
    }
    pub fn board_md(&self) -> PathBuf {
        self.floor().join("board.md")
    }
    pub fn tasks(&self) -> PathBuf {
        self.floor().join("tasks.json")
    }
    /// Lock file serialising the app's writes to `tasks.json`.
    pub fn tasks_lock(&self) -> PathBuf {
        self.floor().join("tasks.json.lock")
    }
    /// Last `board.md` the app accepted (the orchestrator's); restored when anyone else edits it.
    pub fn board_md_approved(&self) -> PathBuf {
        self.floor().join(".board.md.approved")
    }
    /// Folder for edits to `board.md` that were reverted, kept so nothing is lost.
    pub fn board_md_rejected(&self) -> PathBuf {
        self.floor().join("board-rejected")
    }
    /// Read-only copy of the folder's automations for the orchestrator (written by the app only).
    pub fn automations_copy(&self) -> PathBuf {
        self.floor().join("automations.json")
    }
    pub fn settings(&self) -> PathBuf {
        self.floor().join("settings.json")
    }
    /// Crash-safe journal for an in-flight worker/temp handoff (`<project>\.agentmonitor\handoff-journal.json`, M23d).
    pub fn handoff_journal(&self) -> PathBuf {
        self.floor().join("handoff-journal.json")
    }
    /// Master workflow configuration saved by the app (`<project>\.agentmonitor\savedconfig.md`).
    pub fn saved_config_md(&self) -> PathBuf {
        self.floor().join("savedconfig.md")
    }
    pub fn workflow_drift(&self) -> PathBuf {
        self.floor().join("workflow-drift.json")
    }
    pub fn workflow_review(&self) -> PathBuf {
        self.floor().join("workflow-review.json")
    }
    /// Working folder of every AI-job temp (`<project>\.agentmonitor\ai-jobs`, M27).
    pub fn ai_jobs(&self) -> PathBuf {
        self.floor().join("ai-jobs")
    }
    /// One job's folder: `job.json`, `input.md`, `context\`, `out.md` (M27).
    pub fn ai_job(&self, id: &str) -> PathBuf {
        self.ai_jobs().join(id)
    }
    /// Saved PRD review reports (`prds\reviews`, M27).
    pub fn prd_reviews(&self) -> PathBuf {
        self.prds_dir().join("reviews")
    }
    /// Unaccepted AI PRD drafts (`prds\drafts`, M27).
    pub fn prd_drafts(&self) -> PathBuf {
        self.prds_dir().join("drafts")
    }
    /// One AI PRD draft folder (`draft.md`, `review.md`, `meta.json`).
    pub fn prd_draft(&self, id: &str) -> PathBuf {
        self.prd_drafts().join(id)
    }
    /// PRDs directory (`<project>\.agentmonitor\prds`, M25).
    pub fn prds_dir(&self) -> PathBuf {
        self.floor().join("prds")
    }
    /// PRD index & per-target composer preferences (`<project>\.agentmonitor\prds\index.json`, M25).
    pub fn prd_index(&self) -> PathBuf {
        self.prds_dir().join("index.json")
    }
    pub fn prd_asset_cleanup_marker(&self) -> PathBuf {
        self.prds_dir().join("asset-cleanup.json")
    }
    pub fn prd_duplicate_marker(&self) -> PathBuf {
        self.prds_dir().join("duplicate-recovery.json")
    }
    pub fn prd_assets_dir(&self) -> PathBuf {
        self.prds_dir().join("assets")
    }
    pub fn prd_asset_dir(&self, id: &str) -> PathBuf {
        self.prd_assets_dir().join(id)
    }
    pub fn prd_asset_manifest(&self, id: &str) -> PathBuf {
        self.prd_asset_dir(id).join("manifest.json")
    }
    /// PRD Markdown file (`<project>\.agentmonitor\prds\{id}.md`, M25).
    pub fn prd_file(&self, id: &str) -> PathBuf {
        self.prds_dir().join(format!("{id}.md"))
    }
    pub fn spawn_requests(&self) -> PathBuf {
        self.floor().join("spawn-requests")
    }
    pub fn spawn_requests_done(&self) -> PathBuf {
        self.spawn_requests().join(".done")
    }
    pub fn spawn_requests_failed(&self) -> PathBuf {
        self.spawn_requests().join(".failed")
    }
    /// Requests to clear, restart, start or create agents (orchestrator only).
    pub fn agent_requests(&self) -> PathBuf {
        self.floor().join("agent-requests")
    }
    pub fn agent_requests_done(&self) -> PathBuf {
        self.agent_requests().join(".done")
    }
    pub fn agent_requests_failed(&self) -> PathBuf {
        self.agent_requests().join(".failed")
    }
    /// `<project>\.agentmonitor\.lock`: held while a floor is open so it cannot be opened twice.
    pub fn lock(&self) -> PathBuf {
        self.floor().join(".lock")
    }
    pub fn worktrees(&self) -> PathBuf {
        self.floor().join("worktrees")
    }
    pub fn worktree(&self, temp_id: &str) -> PathBuf {
        self.worktrees().join(temp_id)
    }
    /// `<project>\meetings` (milestone 10): visible to the user, not inside `.agentmonitor\`.
    pub fn meetings_dir(&self) -> PathBuf {
        self.project.join(MEETINGS_DIR)
    }
    /// `<project>\meetings\<id>` where `id` is the folder name of the meeting.
    pub fn meeting_dir(&self, id: &str) -> PathBuf {
        self.meetings_dir().join(id)
    }
    /// The files of one meeting.
    pub fn meeting(&self, id: &str) -> MeetingLayout {
        MeetingLayout {
            dir: self.meeting_dir(id),
        }
    }
    pub fn agents(&self) -> PathBuf {
        self.floor().join("agents")
    }
    pub fn agent(&self, id: &str) -> AgentLayout {
        AgentLayout {
            dir: self.agents().join(id),
        }
    }
}

/// Paths inside one meeting folder `meetings\<id>\` (plan-m10.md 2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetingLayout {
    dir: PathBuf,
}

impl MeetingLayout {
    /// The layout of a meeting folder that is already known by its path.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// State file; written by the app only.
    pub fn meeting_json(&self) -> PathBuf {
        self.dir.join("meeting.json")
    }
    /// Both modes: 16 kHz, 16 bit, 2 channels (left = microphone, right = system audio).
    pub fn audio_wav(&self) -> PathBuf {
        self.dir.join("audio.wav")
    }
    /// Video piece `n` (1 based): `video-001.mp4`.
    pub fn video(&self, n: u32) -> PathBuf {
        self.dir.join(format!("video-{n:03}.mp4"))
    }
    pub fn transcript_jsonl(&self) -> PathBuf {
        self.dir.join("transcript.jsonl")
    }
    pub fn transcript_md(&self) -> PathBuf {
        self.dir.join("transcript.md")
    }
    /// Part `n` (1 based) of a long transcript: `transcript-part-01.md`.
    pub fn transcript_part(&self, n: u32) -> PathBuf {
        self.dir.join(format!("transcript-part-{n:02}.md"))
    }
    pub fn notes_md(&self) -> PathBuf {
        self.dir.join("notes.md")
    }
    /// Reserved for milestone 11 (Realtime); milestone 10 never writes it.
    pub fn suggestions_jsonl(&self) -> PathBuf {
        self.dir.join("suggestions.jsonl")
    }
}

/// Paths inside one agent folder `agents\<id>\`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLayout {
    dir: PathBuf,
}

impl AgentLayout {
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn identity(&self) -> PathBuf {
        self.dir.join("identity.md")
    }
    pub fn memory(&self) -> PathBuf {
        self.dir.join("memory.md")
    }
    pub fn memory_archive(&self) -> PathBuf {
        self.dir.join("memory-archive.md")
    }
    /// Raw archive of moved notes: n = 1 is `memory-archive-raw.md`, then `memory-archive-raw-2.md`.
    pub fn memory_archive_raw(&self, n: u32) -> PathBuf {
        if n <= 1 {
            self.dir.join("memory-archive-raw.md")
        } else {
            self.dir.join(format!("memory-archive-raw-{n}.md"))
        }
    }
    pub fn handoff(&self) -> PathBuf {
        self.dir.join("handoff.md")
    }
    pub fn inbox(&self) -> PathBuf {
        self.dir.join("inbox")
    }
    pub fn inbox_done(&self) -> PathBuf {
        self.inbox().join(".done")
    }
    /// Messages the user cancelled in the queue.
    pub fn inbox_cancelled(&self) -> PathBuf {
        self.inbox().join(".cancelled")
    }
    /// The agent's prompt queue (written by the app only).
    pub fn queue(&self) -> PathBuf {
        self.dir.join("queue.json")
    }
    /// The agent's composer prompt history (M14.2, written by the app only).
    pub fn prompt_history(&self) -> PathBuf {
        self.dir.join("prompt-history.json")
    }
    /// One-time code the agent writes to prove it received its brief.
    pub fn ack(&self) -> PathBuf {
        self.dir.join(".ack")
    }
    /// Long start brief, read by the agent when the launch line cannot carry it.
    pub fn brief(&self) -> PathBuf {
        self.dir.join("brief.md")
    }
    /// Continuation brief written during orchestrator handoff (`agents/<id>/handoff-brief.md`, M23d).
    pub fn handoff_brief(&self) -> PathBuf {
        self.dir.join("handoff-brief.md")
    }
    /// Continuation brief written during worker/temp handoff (`agents/<target>/handoff-from-<source>.md`, M23d).
    pub fn handoff_from_brief(&self, source: &str) -> PathBuf {
        self.dir.join(format!("handoff-from-{source}.md"))
    }
    /// Temp worktree metadata file (`agents/<id>/worktree.json`).
    pub fn worktree_json(&self) -> PathBuf {
        self.dir.join("worktree.json")
    }
    /// Copies of attachments sent to this agent (milestone 6): `attachments\<owner id>\<name>`.
    pub fn attachments(&self) -> PathBuf {
        self.dir.join("attachments")
    }
    /// Folder of one queue item or message.
    pub fn attachments_of(&self, owner: &str) -> PathBuf {
        self.attachments().join(owner)
    }
    pub fn outbox(&self) -> PathBuf {
        self.dir.join("outbox")
    }
    pub fn outbox_sent(&self) -> PathBuf {
        self.outbox().join(".sent")
    }
    pub fn outbox_failed(&self) -> PathBuf {
        self.outbox().join(".failed")
    }
    pub fn spawn_requests(&self) -> PathBuf {
        self.dir.join("spawn-requests")
    }
    pub fn spawn_requests_done(&self) -> PathBuf {
        self.spawn_requests().join(".done")
    }
    pub fn spawn_requests_failed(&self) -> PathBuf {
        self.spawn_requests().join(".failed")
    }
    pub fn agent_requests(&self) -> PathBuf {
        self.dir.join("agent-requests")
    }
    pub fn agent_requests_done(&self) -> PathBuf {
        self.agent_requests().join(".done")
    }
    pub fn agent_requests_failed(&self) -> PathBuf {
        self.agent_requests().join(".failed")
    }
    pub fn connections_requests(&self) -> PathBuf {
        self.dir.join("connections").join("requests")
    }
    pub fn connections_results(&self) -> PathBuf {
        self.dir.join("connections").join("results")
    }
    pub fn skills(&self) -> PathBuf {
        self.dir.join(".claude").join("skills")
    }
    pub fn telemetry(&self) -> PathBuf {
        self.dir.join(".telemetry")
    }
    pub fn telemetry_events(&self) -> PathBuf {
        self.telemetry().join("events.jsonl")
    }
    pub fn provider_settings(&self) -> PathBuf {
        self.dir.join("provider-settings.json")
    }
    /// The agent's activity log (milestone 12). Written by the app only.
    pub fn activity(&self) -> PathBuf {
        self.dir.join("activity.jsonl")
    }
    /// A rotated activity file: `activity.1.jsonl` is the newest older one.
    pub fn activity_old(&self, n: usize) -> PathBuf {
        self.dir.join(format!("activity.{n}.jsonl"))
    }
    /// A rotated raw telemetry file (`events.1.jsonl`).
    pub fn telemetry_events_old(&self) -> PathBuf {
        self.telemetry().join("events.1.jsonl")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_follow_plan() {
        let l = FloorLayout::new("D:/proj");
        assert!(l.floor().ends_with(".agentmonitor"));
        let a = l.agent("lead");
        assert!(a.outbox_failed().ends_with("agents/lead/outbox/.failed"));
        assert!(a.telemetry_events().ends_with(".telemetry/events.jsonl"));
        assert!(a.activity().ends_with("agents/lead/activity.jsonl"));
        assert!(a.activity_old(2).ends_with("agents/lead/activity.2.jsonl"));
        assert!(l.spawn_requests_done().ends_with("spawn-requests/.done"));
        assert!(l.chat_posts().ends_with(".agentmonitor/chat/posts.jsonl"));
        assert!(l.chat_state().ends_with("chat/state.json"));
        assert!(l
            .chat_prompt_history()
            .ends_with("chat/prompt-history.json"));
        assert!(a
            .prompt_history()
            .ends_with("agents/lead/prompt-history.json"));
        assert!(l.chat_attachments("p1").ends_with("chat/attachments/p1"));
        assert!(l
            .automations_copy()
            .ends_with(".agentmonitor/automations.json"));
    }
}
