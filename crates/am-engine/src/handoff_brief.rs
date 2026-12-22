//! App-built continuation brief assembler (`M23d-B02`, `docs/plan-m23b-d.md` §4.1.3 & §4.2,
//! criteria `M23d.1c`, `M23d.3a`).
//!
//! Reads floor and agent files directly (`handoff.md`, `memory.md`, `activity.jsonl`,
//! `board.md`, `tasks.json`, `queue.json`, `inbox/`, running temps) so continuation briefs work
//! even when the previous agent was limited, stopped, or sleeping.

use crate::floor::Floor;
use am_core::activity::{self, Detail, EntryKind};
use am_core::board::{Board, Status};
use am_core::handoff::{
    build_continuation_brief, extract_memory_rules_and_tail, truncate_head_bytes,
    truncate_tail_bytes, HandoffBriefInput,
};
use am_core::layout::LEAD_ID;
use am_core::queue::{ItemState, Queue};
use am_core::registry::AgentRecord;
use std::fmt::Write as _;

const MAX_HANDOFF_MD_BYTES: usize = 6 * 1024;
const MAX_MEMORY_MD_BYTES: usize = 4 * 1024;
const MAX_ACTIVITY_BYTES: usize = 2 * 1024;
const MAX_BOARD_MD_BYTES: usize = 3 * 1024;
const MAX_ACTIVITY_ENTRIES: usize = 15;

fn read_text(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn summarize_activity(layout: &am_core::layout::AgentLayout) -> String {
    let mut recs = activity::read_tail_records(&layout.activity(), 64 * 1024);
    if recs.is_empty() {
        recs = activity::read_records(&layout.activity());
    }
    if recs.is_empty() {
        return String::new();
    }
    let entries = activity::fold(&recs);
    let recent: Vec<_> = entries
        .into_iter()
        .filter(|e| matches!(e.kind, EntryKind::Turn | EntryKind::Tool))
        .collect();
    let skip = recent.len().saturating_sub(MAX_ACTIVITY_ENTRIES);
    let mut out = String::new();
    for e in recent.into_iter().skip(skip) {
        match &e.detail {
            Detail::Turn {
                source,
                prompt,
                end,
                tools,
                failed,
                ..
            } => {
                let p = prompt.as_deref().unwrap_or("").replace('\n', " ");
                let p_short: String = p.chars().take(80).collect();
                let _ = writeln!(
                    out,
                    "- [{}] turn ({}, end={}, tools={}, failed={}) {}",
                    e.time,
                    source.as_deref().unwrap_or("?"),
                    end.as_deref().unwrap_or("running"),
                    tools,
                    failed,
                    p_short
                );
            }
            Detail::Tool {
                tool, input, error, ..
            } => {
                let inp: String = input.replace('\n', " ").chars().take(80).collect();
                let status = if let Some(err) = error {
                    format!("err: {}", err.chars().take(60).collect::<String>())
                } else if e.ok == Some(false) {
                    "failed".into()
                } else {
                    "ok".into()
                };
                let _ = writeln!(out, "- [{}] tool `{tool}` ({status}): {inp}", e.time);
            }
            _ => {}
        }
    }
    truncate_tail_bytes(&out, MAX_ACTIVITY_BYTES)
}

fn summarize_board_cards_and_asks(floor: &Floor, scope_agent: Option<&str>) -> (String, String) {
    let cards = if let Ok(b) = Board::load(&floor.layout) {
        b.cards
    } else if let Some(v) = &floor.board.last_view {
        v.cards.clone()
    } else {
        vec![]
    };
    let mut cards_out = String::new();
    let mut asks_out = String::new();
    for c in &cards {
        if c.status == Status::Done {
            continue;
        }
        let matches_card = match scope_agent {
            None => true,
            Some(a) => c.assignee.as_deref() == Some(a),
        };
        if matches_card {
            let assignee = c.assignee.as_deref().unwrap_or("unassigned");
            let _ = writeln!(
                cards_out,
                "- `{}` [{}] ({assignee}): {}",
                c.id,
                c.status.as_str(),
                c.title
            );
        }
        for (idx, q) in c.human_qa.iter().enumerate() {
            if !q.is_open() {
                continue;
            }
            let matches_ask = match scope_agent {
                None => true,
                Some(a) => q.from.as_deref() == Some(a),
            };
            if matches_ask {
                let from = q.from.as_deref().unwrap_or("floor");
                let _ = writeln!(
                    asks_out,
                    "- `{}` ask #{idx} (from `{from}`): {}",
                    c.id,
                    q.headline()
                );
            }
        }
    }
    (
        truncate_head_bytes(&cards_out, 2048),
        truncate_head_bytes(&asks_out, 2048),
    )
}

fn summarize_pending_work(floor: &Floor, agent_id: &str) -> String {
    let queue = floor
        .rts
        .get(agent_id)
        .map(|rt| rt.queue.clone())
        .or_else(|| Queue::load(&floor.layout, agent_id).ok())
        .unwrap_or_default();
    let open_items: Vec<_> = queue
        .items
        .iter()
        .filter(|i| matches!(i.state, ItemState::Queued | ItemState::Delivering))
        .collect();
    let inbox = floor.inbox_records(agent_id);
    if open_items.is_empty() && inbox.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "Queue items pending: {}; inbox messages waiting: {}.\n",
        open_items.len(),
        inbox.len()
    );
    for it in open_items.iter().take(10) {
        let _ = writeln!(out, "- queue `{}`: {}", it.id, it.preview(80));
    }
    for r in inbox.iter().take(10) {
        let _ = writeln!(
            out,
            "- inbox `{}` from `{}` ({}): {}",
            r.message.id,
            r.message.from,
            r.message.act.as_str(),
            r.message.subject
        );
    }
    truncate_head_bytes(&out, 2048)
}

fn summarize_running_temps(floor: &Floor) -> String {
    let temps: Vec<_> = floor
        .registry
        .agents
        .iter()
        .filter(|a| {
            a.is_temp && !a.archived && !a.is_assist() && !floor.teardowns.is_tearing_down(&a.id)
        })
        .collect();
    if temps.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for t in temps {
        let parent = t.parent.as_deref().unwrap_or(LEAD_ID);
        let branch = t.branch.as_deref().unwrap_or("none");
        let _ = writeln!(
            out,
            "- `{}` ({}) parent=`{parent}` branch=`{branch}`: {}",
            t.id,
            t.name,
            t.goal.chars().take(100).collect::<String>()
        );
    }
    truncate_head_bytes(&out, 1536)
}

impl Floor {
    /// Build the continuation brief for an orchestrator (`lead`) model switch (`M23d.1c`).
    pub(crate) fn build_lead_handoff_brief(
        &mut self,
        note: &str,
        auto_reason: Option<&str>,
    ) -> String {
        self.scan_workflow(false);
        let rec = self.registry.get(LEAD_ID).cloned();
        let wf = rec
            .as_ref()
            .and_then(|r| self.workflow_path_for_agent(r))
            .map(|p| p.display().to_string());
        let al = self.layout.agent(LEAD_ID);
        let handoff_md = truncate_tail_bytes(read_text(&al.handoff()).trim(), MAX_HANDOFF_MD_BYTES);
        let memory_md =
            extract_memory_rules_and_tail(&read_text(&al.memory()), MAX_MEMORY_MD_BYTES);
        let activity_summary = summarize_activity(&al);
        let board_summary = truncate_head_bytes(
            read_text(&self.layout.board_md()).trim(),
            MAX_BOARD_MD_BYTES,
        );
        let (open_cards_summary, open_asks_summary) = summarize_board_cards_and_asks(self, None);
        let pending_work_summary = summarize_pending_work(self, LEAD_ID);
        let running_temps_summary = summarize_running_temps(self);

        build_continuation_brief(&HandoffBriefInput {
            title: "Orchestrator Continuation Brief".into(),
            subtitle: "You are continuing as the floor orchestrator (`lead`) on a new model/session. All floor files, queues, inbox messages, board cards, and running temps remain yours.".into(),
            protocol_path: self.layout.protocol_md().display().to_string(),
            workflow_path: wf,
            user_note: note.to_owned(),
            auto_reason: auto_reason.map(str::to_owned),
            temp_report_to: None,
            handoff_md,
            memory_md,
            activity_summary,
            board_md_path: self.layout.board_md().display().to_string(),
            board_summary,
            open_cards_summary,
            open_asks_summary,
            pending_work_summary,
            running_temps_summary,
        })
    }

    /// Build the continuation brief for a worker or temp job handoff (`M23d.3a`, `M23d.3d`).
    pub(crate) fn build_worker_handoff_brief(
        &mut self,
        target: &AgentRecord,
        journal: &am_core::handoff::HandoffJournal,
        temp_report_to: Option<&str>,
    ) -> String {
        let source = &journal.source;
        self.scan_workflow(false);
        let wf = self
            .workflow_path_for_agent(target)
            .map(|p| p.display().to_string());
        let src_al = self.layout.agent(source);
        let handoff_md =
            truncate_tail_bytes(read_text(&src_al.handoff()).trim(), MAX_HANDOFF_MD_BYTES);
        let memory_md =
            extract_memory_rules_and_tail(&read_text(&src_al.memory()), MAX_MEMORY_MD_BYTES);
        let activity_summary = summarize_activity(&src_al);
        let board_summary = truncate_head_bytes(
            read_text(&self.layout.board_md()).trim(),
            MAX_BOARD_MD_BYTES,
        );

        // Summarize reassigned cards/asks (or target's current cards from source).
        let mut cards_summary = String::new();
        let mut asks_summary = String::new();
        if let Ok(b) = Board::load(&self.layout) {
            for cid in &journal.reassign_cards {
                if let Some(c) = b.card(cid) {
                    let _ = writeln!(
                        cards_summary,
                        "- `{}` [{}]: {}",
                        c.id,
                        c.status.as_str(),
                        c.title
                    );
                }
            }
            for (cid, idx) in &journal.reassign_asks {
                if let Some(q) = b.card(cid).and_then(|c| c.human_qa.get(*idx)) {
                    let _ = writeln!(asks_summary, "- `{cid}` ask #{idx}: {}", q.headline());
                }
            }
        }
        let pending_work_summary = format!(
            "Carried over {} queue item(s) and {} inbox message(s) from `{source}`.",
            journal.move_queue_items.len(),
            journal.move_message_ids.len()
        );

        build_continuation_brief(&HandoffBriefInput {
            title: format!("Job Handoff Brief from `{source}`"),
            subtitle: format!(
                "You (`{}`) are taking over work handed off from `{source}`.",
                target.id
            ),
            protocol_path: self.layout.protocol_md().display().to_string(),
            workflow_path: wf,
            user_note: journal.note.clone(),
            auto_reason: None,
            temp_report_to: temp_report_to.map(str::to_owned),
            handoff_md,
            memory_md,
            activity_summary,
            board_md_path: self.layout.board_md().display().to_string(),
            board_summary,
            open_cards_summary: truncate_head_bytes(&cards_summary, 2048),
            open_asks_summary: truncate_head_bytes(&asks_summary, 2048),
            pending_work_summary,
            running_temps_summary: String::new(),
        })
    }
}
