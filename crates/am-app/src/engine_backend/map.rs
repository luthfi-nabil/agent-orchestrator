//! Engine view to UI model mapping (moved out of `engine_backend.rs`, M9-F01).

use super::*;

// ---- mapping ----------------------------------------------------------------------------------

pub(super) fn act_from(a: am_core::Act) -> Act {
    match a {
        am_core::Act::Request => Act::Request,
        am_core::Act::Inform => Act::Inform,
        am_core::Act::Note => Act::Note,
        am_core::Act::Propose => Act::Propose,
        am_core::Act::Query => Act::Query,
        am_core::Act::Agree => Act::Agree,
        am_core::Act::Refuse => Act::Refuse,
        am_core::Act::Done => Act::Done,
    }
}

pub(super) fn minutes_since(iso: &str) -> Option<u32> {
    let t = chrono::DateTime::parse_from_rfc3339(iso).ok()?;
    let d = chrono::Utc::now() - t.with_timezone(&chrono::Utc);
    Some(d.num_minutes().max(0) as u32)
}

pub(super) fn clock(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

pub(super) fn state_from(s: CoreState) -> AgentState {
    match s {
        CoreState::Active => AgentState::Active,
        CoreState::Idle => AgentState::Idle,
        CoreState::Archived => AgentState::Archived,
        CoreState::Paused => AgentState::Paused,
    }
}

pub(super) fn stop_reason_from(r: am_engine::StopReason) -> StopReason {
    match r {
        am_engine::StopReason::Sleeping => StopReason::Sleeping,
        am_engine::StopReason::HandedOff => StopReason::HandedOff,
        am_engine::StopReason::BreakerStop => StopReason::BreakerStop,
        am_engine::StopReason::LimitRefused => StopReason::LimitRefused,
        am_engine::StopReason::NotLoggedIn => StopReason::NotLoggedIn,
        am_engine::StopReason::StartFailed => StopReason::StartFailed,
        am_engine::StopReason::BackgroundDeferred => StopReason::BackgroundDeferred,
        am_engine::StopReason::Exited => StopReason::Exited,
    }
}

fn map_queue_pause(
    paused: bool,
    reasons: &[am_core::queue::PauseReason],
    pause_reason: Option<&str>,
) -> QueuePause {
    use am_core::queue::PauseKind as K;
    if !paused {
        return QueuePause::Running;
    }
    if reasons.iter().any(|r| r.reason == K::DeliveryFailed) || pause_reason.is_some() {
        return QueuePause::AfterFailure;
    }
    if reasons
        .iter()
        .any(|r| matches!(r.reason, K::BreakerStop | K::Limit | K::Budget | K::User))
    {
        return QueuePause::ByUser;
    }
    if reasons.iter().any(|r| r.reason == K::Cancelled) {
        return QueuePause::AfterCancel;
    }
    QueuePause::ByUser
}

pub(super) fn agent_info(v: &AgentView) -> AgentInfo {
    let r: &AgentRecord = &v.record;
    let kind = if r.is_lead() {
        AgentKind::Lead
    } else if r.is_temp {
        AgentKind::Temp
    } else {
        AgentKind::Agent
    };
    AgentInfo {
        id: r.id.clone(),
        name: r.name.clone(),
        role: r.role.clone(),
        goal: r.goal.clone(),
        kind,
        provider: Provider::from_id(&r.provider),
        model: r.model.clone(),
        cwd: r.cwd.display().to_string(),
        permission: perm_from_core(r.permission_mode),
        skip_override: r.skip_permissions,
        skip_effective: v.skip_effective,
        skip_launched: v.skip_launched,
        assist: r.is_assist(),
        state: state_from(v.state),
        state_age_min: v.last_active.as_deref().and_then(minutes_since),
        last_tool: v.last_tool.clone().map(|t| (t, String::new())),
        tokens: v.tokens,
        cost_usd: v.cost_usd,
        context_pct: v.context_pct.map(|p| p.round().clamp(0.0, 100.0) as u8),
        branch: r.branch.clone(),
        objective: r.is_temp.then(|| r.goal.clone()),
        from: r.parent.clone(),
        inbox_waiting: v.inbox_backlog as u32,
        queue: QueueSummary {
            waiting: v.queue_len as u32,
            failed: v.queue_failed as u32,
            pause: map_queue_pause(v.queue_paused, &v.pause_reasons, None),
        },
        health: if v.not_logged_in.is_some() {
            Health::NotLoggedIn
        } else if v
            .start_error
            .as_deref()
            .is_some_and(|e| e.starts_with("limit reached"))
        {
            Health::LimitReached
        } else if v.login_checking {
            Health::LoginChecking
        } else if v.brief_unconfirmed {
            Health::BriefUnconfirmed
        } else {
            Health::Ok
        },
        session_missing: v.session_missing,
        cancelling: v.cancelling,
        stopping: v.stopping,
        stop_reason: v.stop_reason.map(stop_reason_from),
        sleep_at: v.sleep_at.clone(),
        wake_failed: v.wake_failed.clone(),
        handed_off_to: v.handed_off_to.clone(),
        handed_off_at: v.handed_off_at.clone(),
        handed_off_from: v.handed_off_from.clone(),
    }
}

pub(super) fn handoff_note(e: am_engine::HandoffEvent) -> crate::handoff::HandoffNote {
    use crate::handoff::{
        HandoffAutomationRef, HandoffNote, HandoffPreview, HandoffTargetCandidate,
    };
    use am_engine::HandoffEvent as E;
    match e {
        E::Started {
            kind,
            source,
            target,
        } => HandoffNote::Started {
            kind,
            source,
            target,
        },
        E::Done {
            kind,
            source,
            target,
            provider,
            model,
            summary_note,
        } => HandoffNote::Done {
            kind,
            source,
            target,
            provider: provider.as_deref().map(Provider::from_id),
            model,
            summary_note,
        },
        E::Failed {
            kind,
            source,
            reason,
        } => HandoffNote::Failed {
            kind,
            source,
            reason,
        },
        E::OpenLeadModal => HandoffNote::OpenLeadModal,
        E::Preview(p) => HandoffNote::Preview(HandoffPreview {
            source: p.source,
            source_name: p.source_name,
            is_temp: p.is_temp,
            sleeping: p.sleeping,
            paused: p.paused,
            tearing_down: p.tearing_down,
            eligible_queue_count: p.eligible_queue_count,
            eligible_inbox_count: p.eligible_inbox_count,
            open_cards_count: p.open_cards_count,
            open_asks_count: p.open_asks_count,
            automations: p
                .automations
                .into_iter()
                .map(|a| HandoffAutomationRef {
                    id: a.id,
                    kind: a.kind,
                    label: a.label,
                    enabled: a.enabled,
                })
                .collect(),
            candidates: p
                .candidates
                .into_iter()
                .map(|c| HandoffTargetCandidate {
                    id: c.id,
                    name: c.name,
                    provider: Provider::from_id(&c.provider),
                    model: c.model,
                    sleeping: c.sleeping,
                    running: c.running,
                })
                .collect(),
            refusal: p.refusal,
        }),
    }
}

pub(super) fn sleep_note(e: am_engine::SleepEvent) -> SleepNote {
    use am_engine::SleepEvent as E;
    match e {
        E::Slept { agent, by } => SleepNote::Slept { agent, by },
        E::NeedsConfirm { agent, provider } => SleepNote::NeedsConfirm { agent, provider },
        E::Refused { agent, reason } => SleepNote::Refused { agent, reason },
        E::Woken { agent, by } => SleepNote::Woken { agent, by },
        E::WakeFailed { agent, reason } => SleepNote::WakeFailed { agent, reason },
        E::StartedAll { woken } => SleepNote::StartedAll { woken },
        E::BackgroundTabsSetting { enabled } => SleepNote::BackgroundTabsSetting { enabled },
    }
}

pub(super) fn message_view(rec: &MessageRecord, failed_note: Option<&str>) -> MessageView {
    let m = &rec.message;
    let delivery = match (rec.status, failed_note) {
        (_, Some(why)) => Delivery::Failed(why.to_owned()),
        (DeliveryStatus::WakePending, _) => Delivery::WakePending,
        (DeliveryStatus::Batched, _) => Delivery::Batched,
        (DeliveryStatus::Handled, _) => Delivery::Handled,
        (DeliveryStatus::Sent, _) => Delivery::Delivered,
        (DeliveryStatus::Cancelled, _) => Delivery::Cancelled,
    };
    MessageView {
        id: m.id.clone(),
        from: m.from.clone(),
        to: m.to.clone(),
        act: act_from(m.act),
        subject: m.subject.clone(),
        body: m.body.clone(),
        work: m.work.clone(),
        in_reply_to: m.in_reply_to.clone(),
        time: clock(&m.time),
        hops: m.hops.min(255) as u8,
        delivery,
    }
}

pub(super) fn term_color(c: am_term::Color) -> TermColor {
    match c {
        am_term::Color::Default => TermColor::Default,
        am_term::Color::Idx(i) => TermColor::Indexed(i),
        am_term::Color::Rgb(r, g, b) => TermColor::Rgb(r, g, b),
    }
}

pub(super) fn term_cell(c: &am_term::Cell) -> Cell {
    let ch = c.text.chars().next().unwrap_or(' ');
    let (mut fg, mut bg) = (term_color(c.fg), term_color(c.bg));
    if c.inverse {
        // The widget has no inverse flag: swap, with explicit colours for the defaults.
        let new_fg = if bg == TermColor::Default {
            TermColor::Indexed(0)
        } else {
            bg
        };
        let new_bg = if fg == TermColor::Default {
            TermColor::Indexed(7)
        } else {
            fg
        };
        fg = new_fg;
        bg = new_bg;
    }
    Cell {
        ch,
        fg,
        bg,
        bold: c.bold,
    }
}

pub(super) fn recent_entry(path: &Path) -> RecentFolder {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let layout = am_core::FloorLayout::new(path);
    let summary = match am_core::Registry::peek(&layout) {
        Ok(r) if !r.agents.is_empty() => {
            let n = r.agents.iter().filter(|a| !a.archived).count();
            format!("{} agent{}", n, if n == 1 { "" } else { "s" })
        }
        _ => "New floor".into(),
    };
    RecentFolder {
        name,
        path: path.to_path_buf(),
        summary,
        exists: path.is_dir(),
    }
}

// ---- queue mapping ------------------------------------------------------------------------------

pub(super) fn secs_since(iso: &str) -> u64 {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|t| {
            (chrono::Utc::now() - t.with_timezone(&chrono::Utc))
                .num_seconds()
                .max(0) as u64
        })
        .unwrap_or(0)
}

pub(super) fn map_source(s: CoreSource) -> QueueSource {
    match s {
        CoreSource::User => QueueSource::User,
        CoreSource::Agent => QueueSource::Agent,
        CoreSource::App => QueueSource::App,
        CoreSource::Automation => QueueSource::Automation,
    }
}

pub(super) fn map_kind(k: CoreKind) -> QueueKind {
    match k {
        CoreKind::Prompt => QueueKind::Prompt,
        CoreKind::Messages => QueueKind::Messages,
        CoreKind::Clear => QueueKind::Clear,
        CoreKind::Brief => QueueKind::Brief,
        // the UI has no "meeting update" kind yet (M11-F03/F04); it shows as a prompt
        CoreKind::Meeting => QueueKind::Prompt,
    }
}

pub(super) fn map_state(s: ItemState) -> QueueState {
    match s {
        ItemState::Queued => QueueState::Queued,
        ItemState::Delivering => QueueState::Delivering,
        ItemState::Delivered => QueueState::Delivered,
        ItemState::Failed => QueueState::Failed,
        ItemState::Cancelled => QueueState::Cancelled,
    }
}

/// Engine queue to the UI's view: open items in order, `now` (the item whose turn runs), history.
pub(super) fn map_queue(
    eng: &Engine,
    fid: &str,
    q: &am_engine::QueueView,
    agent_active: bool,
) -> QueueView {
    let index = eng.messages(fid, &q.agent);
    let mut items = Vec::new();
    let mut finished: Vec<QueueItem> = Vec::new();
    for v in &q.items {
        let it = &v.item;
        let mut who = match it.source {
            CoreSource::User => "you".to_string(),
            CoreSource::App => "app".to_string(),
            CoreSource::Automation => it
                .text
                .as_deref()
                .and_then(crate::auto_map::automation_name)
                .unwrap_or_else(|| "automation".to_string()),
            CoreSource::Agent => "agent".to_string(),
        };
        let mut acts = Vec::new();
        let mut msg_parts = Vec::new();
        if it.kind == CoreKind::Messages {
            for id in &it.message_ids {
                if let Some(r) = index.iter().find(|r| &r.message.id == id) {
                    acts.push(act_from(r.message.act));
                    if it.source == CoreSource::Agent {
                        who = r.message.from.clone();
                    }
                    let subj = r.message.subject.trim();
                    let body = r.message.body.trim();
                    let part = match (subj.is_empty(), body.is_empty()) {
                        (false, false) => format!("{subj}\n\n{body}"),
                        (false, true) => subj.to_owned(),
                        (true, false) => body.to_owned(),
                        (true, true) => String::new(),
                    };
                    if !part.is_empty() {
                        msg_parts.push(part);
                    }
                }
            }
        }
        let copy_text = (!msg_parts.is_empty()).then(|| msg_parts.join("\n\n---\n\n"));
        let item = QueueItem {
            bot: it.bot_origin.as_ref().and_then(|o| {
                let platform = match o.platform.as_str() {
                    "telegram" => crate::bridge::Platform::Telegram,
                    "discord" => crate::bridge::Platform::Discord,
                    "slack" => crate::bridge::Platform::Slack,
                    _ => return None,
                };
                Some(crate::bridge::BotQueueLabel {
                    platform,
                    sender_id: o.sender_id.clone(),
                })
            }),
            id: it.id.clone(),
            source: map_source(it.source),
            who,
            kind: map_kind(it.kind),
            acts,
            text: it.text.clone().unwrap_or_else(|| v.preview.clone()),
            copy_text,
            age_secs: secs_since(&it.added_at),
            state: map_state(it.state),
            confirmed_by: None,
            error: it.error.clone(),
            attachments: it
                .attachments
                .iter()
                .map(crate::composer_map::view_att)
                .collect(),
            steer: it.delivery == am_core::queue::Delivery::Now,
            prd_id: it.prd_id.clone(),
        };
        if it.state.is_open() {
            items.push(item);
        } else {
            finished.push(item);
        }
    }
    // Newest delivered item: the turn that runs now, while the agent is busy.
    let now_pos = agent_active
        .then(|| {
            q.items
                .iter()
                .enumerate()
                .filter(|(_, v)| v.item.state == ItemState::Delivered)
                .max_by(|a, b| a.1.item.delivered_at.cmp(&b.1.item.delivered_at))
                .map(|(i, _)| i)
        })
        .flatten();
    let mut now = None;
    let mut now_turn = String::new();
    if let Some(p) = now_pos {
        let id = &q.items[p].item.id;
        if let Some(i) = finished.iter().position(|f| &f.id == id) {
            now_turn = fmt_age(
                q.items[p]
                    .item
                    .delivered_at
                    .as_deref()
                    .map(secs_since)
                    .unwrap_or(0),
            );
            now = Some(finished.remove(i));
        }
    }
    finished.sort_by(|a, b| a.age_secs.cmp(&b.age_secs));
    finished.truncate(20);
    QueueView {
        items,
        now,
        now_turn,
        history: finished,
        pause: map_queue_pause(q.paused, &q.pause_reasons, q.pause_reason.as_deref()),
        steer_hold: q.steer_hold.map(crate::composer_map::hold),
    }
}

// ---- board, plan, questions --------------------------------------------------------------------

pub(super) fn map_ask(a: &am_engine::AskView) -> AskItem {
    AskItem {
        card: a.card.clone(),
        card_title: a.card_title.clone(),
        card_status: status_from_core(a.card_status),
        index: a.index,
        agent: a.agent.clone(),
        q: a.q.clone(),
        options: a
            .options
            .iter()
            .map(|o| (o.label.clone(), o.detail.clone()))
            .collect(),
        recommended: a.recommended,
        multi: a.multi,
        asked_at: a.asked_at.clone(),
        answer: a.answer.clone(),
        answered_at: a.answered_at.clone(),
        chosen: a.chosen.clone(),
        delivery: a.delivery.as_ref().map(|d| match d {
            am_engine::AnswerDelivery::Queued => AskDelivery::Queued,
            am_engine::AnswerDelivery::Delivered => AskDelivery::Delivered,
            am_engine::AnswerDelivery::Cancelled => AskDelivery::Cancelled,
            am_engine::AnswerDelivery::Failed(w) => AskDelivery::Failed(w.clone()),
        }),
        proof: a.proof.clone(),
        chat: a.source == am_engine::AskSource::Chat,
        post: a.post.clone(),
    }
}

pub(super) fn map_board(b: &am_engine::BoardView) -> BoardData {
    BoardData {
        cards: b
            .cards
            .iter()
            .map(|c| CardView {
                id: c.id.clone(),
                title: c.title.clone(),
                status: status_from_core(c.status),
                assignee: c.assignee.clone(),
                priority: c
                    .priority
                    .as_ref()
                    .and_then(|v| v.as_i64())
                    .map(|n| n.clamp(1, 3) as u8),
                deps: c.deps.clone(),
                prd: c.prd.clone(),
            })
            .collect(),
        asks: b.asks.iter().map(map_ask).collect(),
        next_ticket: b.next_ticket,
        error: b.error.clone(),
    }
}

pub(super) fn map_memory(v: &am_core::memory::MemoryView) -> MemoryData {
    MemoryData {
        memory: v.memory.clone(),
        memory_bytes: v.memory_bytes,
        cap_bytes: v.cap_bytes,
        rules: v.rules.clone(),
        handoff: v.handoff.clone(),
        handoff_sections: v
            .handoff_sections
            .iter()
            .map(|h| HandoffSec {
                title: h.title.clone(),
                touched: h.touched.clone(),
            })
            .collect(),
        archive_index: v
            .archive_index
            .iter()
            .map(|e| ArchiveEntry {
                time: e.time.clone(),
                source: e.source.clone(),
                file: e.file.clone(),
                title: e.title.clone(),
                bytes: e.bytes,
            })
            .collect(),
        archive_files: v.archive_files.clone(),
    }
}

pub(super) fn map_skills(v: &am_engine::SkillsView) -> SkillsData {
    SkillsData {
        verified: v.support == am_core::skills::SkillSupport::Verified,
        dir: v.dir.clone(),
        install_allowed: v.install_allowed,
        note: v.note.clone(),
        not_loaded: v.support == am_core::skills::SkillSupport::NotLoaded,
        skills: v
            .skills
            .iter()
            .map(|k| SkillInfo {
                name: k.name.clone(),
                description: k.description.clone(),
                path: k.path.display().to_string(),
                bytes: k.bytes,
            })
            .collect(),
    }
}

pub(super) fn map_plan(p: &am_engine::PlanView) -> PlanData {
    PlanData {
        text: p.text.clone(),
        reverts: p
            .reverts
            .iter()
            .map(|r| PlanRevert {
                time: clock(&r.time),
                agent: r.agent.clone(),
                kept_at: r.kept_at.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_agent_view() -> AgentView {
        AgentView {
            record: AgentRecord {
                id: "dev".into(),
                name: "Dev".into(),
                cwd: std::path::PathBuf::from("."),
                provider: "claude".into(),
                model: "sonnet-5.5".into(),
                role: "dev".into(),
                goal: "work".into(),
                created_at: "2026-12-20T00:00:00Z".into(),
                ..Default::default()
            },
            state: CoreState::Idle,
            session_missing: false,
            running: false,
            last_tool: None,
            tokens: None,
            cost_usd: None,
            context_pct: None,
            model_seen: None,
            model_detected: None,
            model_source: Default::default(),
            model_differs: false,
            last_active: None,
            inbox_backlog: 0,
            start_error: None,
            queue_len: 0,
            queue_failed: 0,
            queue_paused: false,
            pause_reasons: vec![],
            brief_unconfirmed: false,
            not_logged_in: None,
            login_checking: false,
            skip_effective: true,
            skip_from_agent: false,
            skip_launched: None,
            cancelling: false,
            stopping: false,
            stop_reason: None,
            sleep_at: None,
            wake_failed: None,
            handed_off_to: None,
            handed_off_at: None,
            handed_off_from: None,
        }
    }

    #[test]
    fn maps_all_stop_reasons_and_stopping_flag() {
        let cases = [
            (
                am_engine::StopReason::Sleeping,
                StopReason::Sleeping,
                true,
                false,
            ),
            (
                am_engine::StopReason::HandedOff,
                StopReason::HandedOff,
                true,
                false,
            ),
            (
                am_engine::StopReason::BreakerStop,
                StopReason::BreakerStop,
                true,
                false,
            ),
            (
                am_engine::StopReason::LimitRefused,
                StopReason::LimitRefused,
                true,
                false,
            ),
            (
                am_engine::StopReason::NotLoggedIn,
                StopReason::NotLoggedIn,
                false,
                true,
            ),
            (
                am_engine::StopReason::StartFailed,
                StopReason::StartFailed,
                false,
                true,
            ),
            (
                am_engine::StopReason::BackgroundDeferred,
                StopReason::BackgroundDeferred,
                true,
                false,
            ),
            (
                am_engine::StopReason::Exited,
                StopReason::Exited,
                false,
                false,
            ),
        ];

        for (eng_reason, ui_reason, intentional, failure) in cases {
            let mut v = sample_agent_view();
            v.stopping = true;
            v.stop_reason = Some(eng_reason);
            let mapped = agent_info(&v);
            assert!(mapped.stopping);
            assert_eq!(mapped.stop_reason, Some(ui_reason));
            assert_eq!(ui_reason.is_intentional(), intentional);
            assert_eq!(ui_reason.is_failure(), failure);
            assert_eq!(ui_reason.is_intentional(), eng_reason.is_intentional());
            assert_eq!(ui_reason.is_failure(), eng_reason.is_failure());
        }

        let running = sample_agent_view();
        let mapped = agent_info(&running);
        assert!(!mapped.stopping);
        assert_eq!(mapped.stop_reason, None);
        assert_eq!(mapped.sleep_at, None);
        assert_eq!(mapped.wake_failed, None);

        let mut sleeping = sample_agent_view();
        sleeping.stop_reason = Some(am_engine::StopReason::Sleeping);
        sleeping.sleep_at = Some("2026-12-20T00:00:00Z".into());
        sleeping.wake_failed = Some("not logged in".into());
        let mapped_sleep = agent_info(&sleeping);
        assert!(mapped_sleep.is_sleeping());
        assert_eq!(
            mapped_sleep.sleep_at.as_deref(),
            Some("2026-12-20T00:00:00Z")
        );
        assert_eq!(mapped_sleep.wake_failed.as_deref(), Some("not logged in"));
    }

    #[test]
    fn maps_all_sleep_events() {
        use am_engine::SleepEvent as E;
        assert_eq!(
            sleep_note(E::Slept {
                agent: "lead".into(),
                by: "auto".into()
            }),
            SleepNote::Slept {
                agent: "lead".into(),
                by: "auto".into()
            }
        );
        assert_eq!(
            sleep_note(E::NeedsConfirm {
                agent: "ui".into(),
                provider: "antigravity".into()
            }),
            SleepNote::NeedsConfirm {
                agent: "ui".into(),
                provider: "antigravity".into()
            }
        );
        assert_eq!(
            sleep_note(E::Refused {
                agent: "temp-1".into(),
                reason: "temps never sleep".into()
            }),
            SleepNote::Refused {
                agent: "temp-1".into(),
                reason: "temps never sleep".into()
            }
        );
        assert_eq!(
            sleep_note(E::Woken {
                agent: "lead".into(),
                by: "user".into()
            }),
            SleepNote::Woken {
                agent: "lead".into(),
                by: "user".into()
            }
        );
        assert_eq!(
            sleep_note(E::WakeFailed {
                agent: "ui".into(),
                reason: "login failed".into()
            }),
            SleepNote::WakeFailed {
                agent: "ui".into(),
                reason: "login failed".into()
            }
        );
        assert_eq!(
            sleep_note(E::StartedAll {
                woken: vec!["lead".into(), "ui".into()]
            }),
            SleepNote::StartedAll {
                woken: vec!["lead".into(), "ui".into()]
            }
        );
        assert_eq!(
            sleep_note(E::BackgroundTabsSetting { enabled: false }),
            SleepNote::BackgroundTabsSetting { enabled: false }
        );
    }
}
