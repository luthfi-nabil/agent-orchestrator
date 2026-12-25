//! The second half of the demo floor's behaviour (commands that act on agents, queues, board,
//! memory and automations); split from `fake.rs` to keep each file short.

use super::*;

impl FloorSim {
    pub(super) fn term_input(&mut self, agent: &str, bytes: &[u8]) {
        if let Some(f) = self.floor.as_mut() {
            if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == agent) {
                if !a.info.is_archived() && a.term.feed(bytes) {
                    self.term_dirty = true;
                }
            }
        }
    }

    pub(super) fn term_resize(&mut self, agent: &str, cols: u16, rows: u16) {
        if let Some(f) = self.floor.as_mut() {
            if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == agent) {
                a.term.cols = cols;
                a.term.rows = rows;
                self.term_dirty = true;
            }
        }
    }

    pub(super) fn watch_terminal(&mut self, id: Option<String>) {
        self.watched = id;
        self.term_dirty = true;
    }

    pub(super) fn watch_terminal_extra(&mut self, id: Option<String>) {
        self.watched_extra = id;
        self.term_dirty = true;
    }

    pub(super) fn read_fleet(&mut self) {
        let text = self.fleet_json();
        self.events.push(EngineEvent::Fleet {
            floor: self.fid,
            file: FleetFile {
                text: Some(text),
                age_secs: Some(1),
            },
        });
    }

    pub(super) fn read_log(&mut self, all: bool) {
        let mut rows: Vec<LogRow> = self
            .log
            .iter()
            .filter(|r| all || r.file == 0)
            .cloned()
            .collect();
        rows.sort_by(|a, b| (b.file, &a.time).cmp(&(a.file, &b.time)));
        self.events.push(EngineEvent::LogFile {
            floor: self.fid,
            data: Box::new(LogFileData {
                rows,
                bytes: 2_400_000,
                older: 1,
                all,
            }),
        });
    }

    pub(super) fn send(&mut self, cmd: EngineCommand) {
        // The demo data always loads: a Retry is the plain read of the same screen.
        let cmd = match cmd {
            EngineCommand::Retry(crate::bridge::RetryTarget::Memory(id)) => {
                EngineCommand::ReadMemory(id)
            }
            EngineCommand::Retry(crate::bridge::RetryTarget::Automations) => {
                EngineCommand::ReadAutomations
            }
            EngineCommand::Retry(crate::bridge::RetryTarget::Board) => return,
            c => c,
        };
        if let Some(folder) = self.floor.as_ref().map(|f| f.name.clone()) {
            let fid = self.fid;
            let a = self
                .auto
                .get_or_insert_with(|| crate::fake_auto::DemoAuto::seed(&folder));
            if let Some(evs) = a.handle(fid, &cmd) {
                self.events.extend(evs);
                return;
            }
        }
        if let EngineCommand::PrdDraftAccept {
            draft,
            title,
            owner,
            milestone,
            text,
        } = &cmd
        {
            self.init_prd();
            let fid = self.fid;
            if let Some(p) = self.prd.as_mut() {
                let evs = p.accept_draft(fid, draft, title, owner, milestone, text);
                self.events.extend(evs);
            }
            self.emit_floor();
        }
        if let Some(evs) = self.ai_jobs.handle(self.fid, &cmd) {
            self.events.extend(evs);
            return;
        }
        if matches!(
            cmd,
            EngineCommand::WorkflowStatus
                | EngineCommand::WorkflowDismissFlag { .. }
                | EngineCommand::WorkflowOpen { .. }
                | EngineCommand::WorkflowSave(..)
                | EngineCommand::WorkflowDriftPreview { .. }
                | EngineCommand::WorkflowResolve(..)
                | EngineCommand::WorkflowReviewLast
        ) {
            self.init_workflow();
            let fid = self.fid;
            let res = {
                let Some(f) = self.floor.as_ref() else {
                    return;
                };
                let refs: Vec<&AgentInfo> = f.agents.iter().map(|a| &a.info).collect();
                self.workflow
                    .as_mut()
                    .and_then(|w| w.handle(fid, &cmd, &refs))
            };
            if let Some((evs, should_emit_floor, notified)) = res {
                if notified > 0 {
                    let note_path = match &cmd {
                        EngineCommand::WorkflowSave(req) => self
                            .workflow
                            .as_ref()
                            .map(|w| {
                                w.path_for(crate::workflow::WorkflowTarget::from_core(req.target))
                                    .display()
                                    .to_string()
                            })
                            .unwrap_or_else(|| "AGENTS.md".to_owned()),
                        _ => "AGENTS.md".to_owned(),
                    };
                    if let Some(f) = self.floor.as_mut() {
                        let running_ids: Vec<String> = f
                            .agents
                            .iter()
                            .filter(|a| {
                                !a.info.is_archived()
                                    && !a.info.assist
                                    && a.info.state != AgentState::Paused
                            })
                            .map(|a| a.info.id.clone())
                            .collect();
                        for id in running_ids {
                            f.q_seq += 1;
                            let qid = format!("wf-{}", f.q_seq);
                            let q = f.queues.entry(id).or_default();
                            q.items.push(q_item(
                                &qid,
                                QueueSource::App,
                                "app",
                                QueueKind::Prompt,
                                &[],
                                &format!(
                                    "The workflow file {note_path} changed. Re-read it before your next step."
                                ),
                                0,
                            ));
                        }
                    }
                }
                self.events.extend(evs);
                if should_emit_floor {
                    self.emit_floor();
                }
            }
            return;
        }
        if matches!(
            cmd,
            EngineCommand::PrdList
                | EngineCommand::PrdTemplateList { .. }
                | EngineCommand::PrdTemplateOpen { .. }
                | EngineCommand::PrdTemplatePreview { .. }
                | EngineCommand::PrdTemplateSave { .. }
                | EngineCommand::PrdTemplateRename { .. }
                | EngineCommand::PrdTemplateDelete { .. }
                | EngineCommand::PrdCreateCustom { .. }
                | EngineCommand::PrdAssetList { .. }
                | EngineCommand::PrdAssetImport { .. }
                | EngineCommand::PrdAssetRead { .. }
                | EngineCommand::PrdAssetRenameAlt { .. }
                | EngineCommand::PrdAssetDelete { .. }
                | EngineCommand::PrdDuplicate { .. }
                | EngineCommand::PrdCreate { .. }
                | EngineCommand::PrdOpen { .. }
                | EngineCommand::PrdSave(..)
                | EngineCommand::PrdUpdateMeta { .. }
                | EngineCommand::PrdDelete { .. }
                | EngineCommand::PrdSetComposerPref { .. }
        ) {
            self.init_prd();
            let fid = self.fid;
            let res = {
                let Some(f) = self.floor.as_mut() else {
                    return;
                };
                self.prd
                    .as_mut()
                    .and_then(|p| p.handle(fid, &cmd, &mut f.board))
            };
            if let Some((evs, should_emit_floor)) = res {
                self.events.extend(evs);
                if should_emit_floor {
                    self.emit_floor();
                }
            }
            return;
        }
        if matches!(
            cmd,
            EngineCommand::ChatPost { .. }
                | EngineCommand::ChatClose { .. }
                | EngineCommand::ChatMarkRead { .. }
                | EngineCommand::ChatLoad { .. }
                | EngineCommand::ChatLoadThread { .. }
        ) {
            let (post_text, post_prd_id) = match &cmd {
                EngineCommand::ChatPost { text, prd_id, .. } => {
                    if let Some(raw) = prd_id.as_deref() {
                        self.init_prd();
                        if let Some(Err(reason)) =
                            self.prd.as_ref().map(|p| p.resolve_targetable(raw))
                        {
                            self.chat_notes(vec![crate::chat::ChatNote::Refused(reason)]);
                            return;
                        }
                    }
                    (Some(text.clone()), prd_id.clone())
                }
                _ => (None, None),
            };
            self.init_chat();
            let agents = self.agent_infos();
            let Some(c) = self.chat.as_mut() else { return };
            let out = c.handle(&cmd, &agents);
            let posted_by_user = out
                .notes
                .iter()
                .any(|n| matches!(n, crate::chat::ChatNote::Post(p) if p.from_user()));
            // One message per addressed agent, as the engine writes it (plan-m7 2.5).
            let sent: Vec<(String, String)> = out
                .notes
                .iter()
                .filter_map(|n| match n {
                    crate::chat::ChatNote::Post(p) if p.from_user() => Some(
                        p.deliveries
                            .iter()
                            .map(|d| (d.agent.clone(), p.body.clone()))
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                })
                .flatten()
                .collect();
            if let (Some(f), Some(c)) = (self.floor.as_mut(), self.chat.as_ref()) {
                c.sync_chat_asks(&mut f.board);
            }
            self.chat_notes(out.notes);
            if posted_by_user {
                if let Some(t) = post_text {
                    self.record_prompt_history("chat", &t);
                }
            }
            for (to, body) in sent {
                let delivered_body = match post_prd_id.as_deref() {
                    Some(pid) => self
                        .prd
                        .as_ref()
                        .and_then(|p| p.format_prompt(pid, &body).ok())
                        .unwrap_or(body),
                    None => body,
                };
                let subject: String = delivered_body
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect();
                self.add_message("user", &to, Act::Request, &subject, &delivered_body);
                if let Some(f) = self.floor.as_mut() {
                    if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == to) {
                        a.term.push(line(&[
                            ("› ", Some(6)),
                            (&format!("New message from user: {subject}"), None),
                        ]));
                    }
                }
                self.term_dirty = true;
            }
            if let Some(a) = out.answer {
                self.send(a);
            } else {
                self.emit_floor();
            }
            return;
        }
        match cmd {
            EngineCommand::CreateAgent(n) => {
                if let Some(f) = self.floor.as_mut() {
                    // The engine derives the id from the name; the demo does the same.
                    let base = am_core::registry::slugify(&n.name);
                    let mut id = base.clone();
                    let mut k = 2;
                    while f.agents.iter().any(|a| a.info.id == id) {
                        id = format!("{base}-{k}");
                        k += 1;
                    }
                    let mut info = agent(
                        &id,
                        &n.name,
                        &n.role,
                        AgentKind::Agent,
                        Provider::from_id(&n.provider),
                        &n.model,
                        &n.cwd.display().to_string(),
                    );
                    info.goal = n.goal.clone();
                    info.permission = cmd::perm_from_core(n.permission_mode);
                    info.skip_override = n.skip_permissions;
                    info.state = AgentState::Idle;
                    let mut term = FakeTerm::new();
                    term.banner(&info);
                    f.agents.push(FakeAgent {
                        info,
                        term,
                        busy_until: None,
                    });
                    self.emit_floor();
                }
            }
            EngineCommand::EditAgent { id, patch } => {
                if let Some(f) = self.floor.as_mut() {
                    if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == id) {
                        if let Some(v) = patch.name {
                            a.info.name = v;
                        }
                        if let Some(v) = patch.role {
                            a.info.role = v;
                        }
                        if let Some(v) = patch.goal {
                            a.info.goal = v;
                        }
                        if let Some(v) = patch.cwd {
                            a.info.cwd = v.display().to_string();
                        }
                        if let Some(v) = patch.provider {
                            a.info.provider = Provider::from_id(&v);
                        }
                        if let Some(v) = patch.model {
                            a.info.model = v;
                        }
                        if let Some(v) = patch.permission_mode {
                            a.info.permission = cmd::perm_from_core(v);
                        }
                        if let Some(v) = patch.skip_permissions {
                            a.info.skip_override = v;
                        }
                    }
                    self.emit_floor();
                }
            }
            EngineCommand::ArchiveAgent(id) => {
                self.set_state(&id, AgentState::Archived);
                if let Some(f) = self.floor.as_mut() {
                    if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == id) {
                        a.info.stopping = false;
                        a.info.stop_reason = None;
                    }
                }
                self.emit_floor();
                self.term_dirty = true;
            }
            EngineCommand::RemoveAgent(id) => {
                let ok = self.floor.as_ref().is_some_and(|f| {
                    f.agents.iter().any(|a| {
                        a.info.id == id
                            && a.info.is_archived()
                            && a.info.kind != crate::model::AgentKind::Lead
                    })
                });
                if ok {
                    if let Some(f) = self.floor.as_mut() {
                        f.agents.retain(|a| a.info.id != id);
                    }
                    if let Some(prd) = self.prd.as_mut() {
                        prd.composer_prefs.remove(&id);
                    }
                    self.log_seq += 1;
                    let data = serde_json::json!({ "text": format!("agent {id} removed") });
                    let time =
                        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                    let raw = serde_json::json!({ "time": time, "kind": "remove", "agent": id, "data": data })
                        .to_string();
                    let row = LogRow::new(
                        format!("live:{}", self.log_seq),
                        0,
                        &time,
                        "remove",
                        Some(id.as_str()),
                        &data,
                        raw,
                    );
                    self.log.push(row.clone());
                    self.events.push(EngineEvent::LogLine {
                        floor: self.fid,
                        row: Box::new(row),
                    });
                    self.emit_floor();
                    self.term_dirty = true;
                }
            }
            EngineCommand::RestoreAgent(id) | EngineCommand::RestartAgent(id) => {
                self.set_state(&id, AgentState::Idle);
                if let Some(f) = self.floor.as_mut() {
                    if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == id) {
                        a.info.stopping = false;
                        a.info.stop_reason = None;
                    }
                }
                self.emit_floor();
                self.term_dirty = true;
            }
            EngineCommand::StartFreshAgent(id) => {
                let ok = self.floor.as_mut().is_some_and(|f| {
                    f.agents
                        .iter_mut()
                        .find(|a| a.info.id == id && a.info.state != AgentState::Archived)
                        .map(|a| {
                            a.info.session_missing = false;
                            a.info.stopping = false;
                            a.info.stop_reason = None;
                        })
                        .is_some()
                });
                if ok {
                    self.set_state(&id, AgentState::Idle);
                    self.emit_floor();
                    self.term_dirty = true;
                }
            }
            EngineCommand::ClearAgent(id) => {
                if let Some(f) = self.floor.as_mut() {
                    if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == id) {
                        a.info.stop_reason = None;
                        a.info.sleep_at = None;
                        a.info.wake_failed = None;
                        a.term.push(line(&[(
                            "(demo) summary saved to handoff.md; context cleared",
                            Some(8),
                        )]));
                        a.info.context_pct = a.info.context_pct.map(|_| 0);
                    }
                }
                let name = self
                    .floor
                    .as_ref()
                    .and_then(|f| f.agents.iter().find(|a| a.info.id == id))
                    .map(|a| a.info.name.clone())
                    .unwrap_or_default();
                let evs = self.mem.after_clear(self.fid, &id, &name);
                self.events.extend(evs);
                for stage in [
                    crate::bridge::ClearStep::Summary,
                    crate::bridge::ClearStep::Reset,
                    crate::bridge::ClearStep::Brief,
                    crate::bridge::ClearStep::Done,
                ] {
                    self.events.push(EngineEvent::Clear {
                        floor: self.fid,
                        agent: id.clone(),
                        stage,
                        result: Some("summary saved".to_owned()),
                    });
                }
                self.emit_floor();
                self.term_dirty = true;
            }
            EngineCommand::StopTemp(id) => {
                if let Some(f) = self.floor.as_mut() {
                    if let Some(pos) = f.agents.iter().position(|a| a.info.id == id) {
                        let a = f.agents.remove(pos);
                        f.finished.insert(
                            0,
                            FinishedTemp {
                                id: a.info.id.clone(),
                                objective: a.info.objective.clone().unwrap_or_default(),
                                ok: false,
                                result: "stopped by user".into(),
                                branch: a
                                    .info
                                    .branch
                                    .clone()
                                    .map(|b| format!("{b} · kept"))
                                    .unwrap_or_else(|| "no branch".into()),
                                ended: "now".into(),
                            },
                        );
                    }
                }
                self.emit_floor();
            }
            EngineCommand::SetTemps {
                enabled: allowed,
                max: cap,
            } => {
                let was = self.floor.as_ref().map(|f| f.temps.allowed);
                let mut to_start = Vec::new();
                if let Some(f) = self.floor.as_mut() {
                    f.temps = TempSettings { allowed, cap };
                    if !allowed && was == Some(true) && f.held.is_empty() {
                        // The orchestrator asks for another temp while the switch is off: it is held.
                        f.held.push(HeldTemp {
                            id: "docs-refresh".into(),
                            objective: "Refresh API docs for the totals endpoint".into(),
                            from: "lead".into(),
                            isolate: true,
                            requested: clock(30),
                        });
                    }
                    if allowed {
                        let running = f
                            .agents
                            .iter()
                            .filter(|a| a.info.kind == AgentKind::Temp && !a.info.is_archived())
                            .count() as u32;
                        let free = cap.saturating_sub(running) as usize;
                        to_start = f.held.drain(..free.min(f.held.len())).collect();
                    }
                }
                for h in to_start {
                    self.spawn_temp(&h);
                }
                self.emit_floor();
            }
            EngineCommand::StartHeld(id) => {
                let h = self.floor.as_mut().and_then(|f| {
                    f.held
                        .iter()
                        .position(|h| h.id == id)
                        .map(|i| f.held.remove(i))
                });
                if let Some(h) = h {
                    self.spawn_temp(&h);
                }
                self.emit_floor();
            }
            EngineCommand::DiscardHeld(id) => {
                if let Some(f) = self.floor.as_mut() {
                    f.held.retain(|h| h.id != id);
                }
                self.emit_floor();
            }
            EngineCommand::ChatPost { to, text, .. } => {
                // Demo only: the real chat is in the engine; the demo files a user message per
                // recipient so the Messages screen has something to show.
                let (subject, body) = match text.split_once(
                    "

",
                ) {
                    Some((s, b)) => (s.to_owned(), b.to_owned()),
                    None => (text.lines().next().unwrap_or("").to_owned(), text.clone()),
                };
                let to = if to.is_empty() {
                    vec!["lead".to_owned()]
                } else {
                    to
                };
                for to in to {
                    self.add_message("user", &to, Act::Inform, &subject, &body);
                    if let Some(f) = self.floor.as_mut() {
                        if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == to) {
                            a.term.push(line(&[
                                ("› ", Some(6)),
                                (&format!("New message from user: {subject}"), None),
                            ]));
                        }
                    }
                }
                self.emit_floor();
                self.term_dirty = true;
            }
            EngineCommand::Guard(g) => {
                self.init_guard();
                self.apply_guard(crate::guard_map::unmap_guard_cmd(g));
                self.emit_floor();
            }
            EngineCommand::QueueAdd {
                agent,
                text,
                attachments,
                delivery,
                top,
                prd_id,
            } => {
                let valid_prd = match prd_id {
                    Some(raw) => {
                        self.init_prd();
                        match self.prd.as_ref().map(|p| p.resolve_targetable(&raw)) {
                            Some(Ok((f, _))) => Some(f.meta.id.clone()),
                            Some(Err(reason)) => {
                                self.events.push(EngineEvent::Composer {
                                    floor: self.fid,
                                    agent,
                                    note: ComposerNote::Refused {
                                        reason,
                                        steer: delivery == am_core::queue::Delivery::Now,
                                    },
                                });
                                return;
                            }
                            None => None,
                        }
                    }
                    None => None,
                };
                let drafts = attachments.iter().map(draft_from_ref).collect();
                let mut steer = delivery == am_core::queue::Delivery::Now;
                let mut wake_note: Option<String> = None;
                let is_sleeping = self
                    .floor
                    .as_ref()
                    .and_then(|f| f.agents.iter().find(|a| a.info.id == agent))
                    .is_some_and(|a| a.info.is_sleeping());
                if is_sleeping {
                    let paused_block = self
                        .floor
                        .as_ref()
                        .and_then(|f| f.queues.get(&agent))
                        .is_some_and(|q| {
                            matches!(q.pause, QueuePause::ByUser | QueuePause::AfterFailure)
                        });
                    if steer && paused_block {
                        self.events.push(EngineEvent::Composer {
                            floor: self.fid,
                            agent,
                            note: ComposerNote::Refused {
                                reason: "the queue is paused; resume it first".into(),
                                steer: true,
                            },
                        });
                        return;
                    }
                    if steer {
                        steer = false;
                        wake_note =
                            Some("Waking sleeping agent — Steer queued as normal prompt.".into());
                    }
                    if let Some(f) = self.floor.as_mut() {
                        if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == agent) {
                            if !paused_block {
                                a.info.stop_reason = None;
                                a.info.sleep_at = None;
                                a.info.wake_failed = None;
                                a.info.state = AgentState::Idle;
                                a.info.state_age_min = Some(0);
                            }
                        }
                    }
                }
                self.q_add_with_prd_note(
                    &agent,
                    text,
                    top || steer,
                    steer,
                    drafts,
                    valid_prd,
                    wake_note,
                )
            }
            EngineCommand::QueueEdit {
                agent,
                item,
                text,
                attachments,
            } => {
                if let Some(it) = self
                    .queue(&agent)
                    .and_then(|q| q.items.iter_mut().find(|i| i.id == item))
                {
                    if it.editable() {
                        it.text = text;
                        if let Some(a) = attachments {
                            it.attachments = a.iter().map(draft_from_ref).collect();
                        }
                    }
                }
                self.emit_floor();
            }
            EngineCommand::QueueCancel { agent, item } => {
                if let Some(q) = self.queue(&agent) {
                    if let Some(pos) = q.items.iter().position(|i| i.id == item) {
                        if q.items[pos].cancellable() {
                            let mut it = q.items.remove(pos);
                            it.state = QueueState::Cancelled;
                            it.error = None;
                            q.history.insert(0, it);
                            q.history.truncate(20);
                            // The failed item is gone: nothing blocks the queue any more.
                            if q.pause == QueuePause::AfterFailure && q.failed().is_none() {
                                q.pause = QueuePause::ByUser;
                            }
                        }
                    }
                }
                self.emit_floor();
            }
            EngineCommand::QueueMove { agent, item, to } => {
                if let Some(q) = self.queue(&agent) {
                    if let Some(i) = q.items.iter().position(|x| x.id == item) {
                        if q.items[i].state != QueueState::Delivering {
                            let j = match cmd::move_from_core(to) {
                                MoveTo::Top => 0,
                                MoveTo::Up => i.saturating_sub(1),
                                MoveTo::Down => (i + 1).min(q.items.len() - 1),
                            };
                            let it = q.items.remove(i);
                            q.items.insert(j, it);
                        }
                    }
                }
                self.emit_floor();
            }
            EngineCommand::QueuePause(agent) => {
                if let Some(q) = self.queue(&agent) {
                    if q.pause == QueuePause::Running {
                        q.pause = QueuePause::ByUser;
                    }
                }
                self.emit_floor();
            }
            EngineCommand::QueueResume(agent) => {
                if let Some(q) = self.queue(&agent) {
                    q.pause = QueuePause::Running;
                }
                self.emit_floor();
            }
            EngineCommand::BoardCreate {
                title,
                status,
                assignee,
                priority,
                deps,
                prd,
            } => {
                if let Some(f) = self.floor.as_mut() {
                    let key = format!("{}-{}", f.prefix, f.board.next_ticket);
                    f.board.next_ticket += 1;
                    f.board.cards.push(CardView {
                        id: key,
                        title,
                        status: cmd::status_from_core(status),
                        assignee,
                        priority: priority.map(|p| p as u8),
                        deps,
                        prd: prd.as_deref().and_then(am_core::prd::normalize_prd_id),
                    });
                }
                self.emit_floor();
            }
            EngineCommand::BoardMove { card, to } => {
                if let Some(f) = self.floor.as_mut() {
                    // The assignee stays, also on done.
                    let to = cmd::status_from_core(to);
                    if let Some(c) = f.board.cards.iter_mut().find(|c| c.id == card) {
                        c.status = to;
                    }
                    for a in f.board.asks.iter_mut().filter(|a| a.card == card) {
                        a.card_status = to;
                    }
                }
                self.emit_floor();
            }
            EngineCommand::BoardDrop { card, from, to } => {
                // Like the engine: moves only when the card still has status `from`.
                if let Some(f) = self.floor.as_mut() {
                    let (from, to) = (cmd::status_from_core(from), cmd::status_from_core(to));
                    if let Some(c) = f
                        .board
                        .cards
                        .iter_mut()
                        .find(|c| c.id == card && c.status == from)
                    {
                        c.status = to;
                        for a in f.board.asks.iter_mut().filter(|a| a.card == card) {
                            a.card_status = to;
                        }
                    }
                }
                self.emit_floor();
            }
            EngineCommand::BoardEdit { card, patch } => {
                let (title, assignee, deps, prd) =
                    (patch.title, patch.assignee, patch.deps, patch.prd);
                let priority = patch.priority.map(|p| p.map(|v| v as u8));
                if let Some(c) = self
                    .floor
                    .as_mut()
                    .and_then(|f| f.board.cards.iter_mut().find(|c| c.id == card))
                {
                    if let Some(t) = title {
                        c.title = t;
                    }
                    if let Some(a) = assignee {
                        c.assignee = a;
                    }
                    if let Some(p) = priority {
                        c.priority = p;
                    }
                    if let Some(d) = deps {
                        c.deps = d;
                    }
                    if let Some(pr) = prd {
                        c.prd = pr.as_deref().and_then(am_core::prd::normalize_prd_id);
                    }
                }
                self.emit_floor();
            }
            EngineCommand::SetChatConfirmFloor(on) => {
                self.chat_confirm = on;
                self.emit_floor();
            }
            c @ (EngineCommand::ReadMemory(_)
            | EngineCommand::CompactMemory(_)
            | EngineCommand::ReadArchive { .. }
            | EngineCommand::SetMemoryCap(_)
            | EngineCommand::ListSkills(_)
            | EngineCommand::InstallSkill { .. }
            | EngineCommand::RemoveSkill { .. }) => {
                let evs = self.mem.handle(self.fid, c);
                self.events.extend(evs);
            }
            EngineCommand::SetKeyPrefix(p) => {
                if let Some(f) = self.floor.as_mut() {
                    f.prefix = p;
                }
                self.emit_floor();
            }
            EngineCommand::AnswerAskChecked {
                card,
                index,
                text,
                chosen,
                asked_at,
            } => {
                let same = self.floor.as_ref().is_some_and(|f| {
                    f.board.asks.iter().any(|a| {
                        a.card == card
                            && a.index == index
                            && a.asked_at.as_deref() == Some(&asked_at)
                    })
                });
                if same {
                    self.send(EngineCommand::AnswerAsk {
                        card,
                        index,
                        text,
                        chosen,
                    });
                } else {
                    self.fault(
                        "board.answer_save",
                        None,
                        "The question changed meanwhile; the answer was not sent.",
                    );
                }
            }
            EngineCommand::ResendAnswer { card, index } => {
                if let Some(f) = self.floor.as_mut() {
                    if let Some(a) = f
                        .board
                        .asks
                        .iter_mut()
                        .find(|a| a.card == card && a.index == index)
                    {
                        a.delivery = Some(AskDelivery::Queued);
                    }
                }
                self.emit_floor();
            }
            EngineCommand::AnswerAsk {
                card,
                index,
                text,
                chosen,
            } => {
                if let Some(f) = self.floor.as_mut() {
                    let now = chrono::Local::now().format("%H:%M").to_string();
                    let mut answered = false;
                    let mut answered_text: Option<(usize, String)> = None;
                    if let Some(a) = f
                        .board
                        .asks
                        .iter_mut()
                        .find(|a| a.card == card && a.index == index && a.is_open())
                    {
                        let mut ans = text.trim().to_string();
                        for i in &chosen {
                            if let Some((l, _)) = a.options.get(*i) {
                                ans = if ans.is_empty() {
                                    l.clone()
                                } else {
                                    format!("{l}. {ans}")
                                };
                            }
                        }
                        answered_text = Some((a.index, ans.clone()));
                        a.answer = Some(ans);
                        a.chosen = chosen;
                        a.answered_at = Some(now);
                        a.delivery = Some(AskDelivery::Queued);
                        answered = true;
                    }
                    // The asking agent unblocks its own card; the demo does it at once.
                    if answered && f.board.open_on(&card) == 0 {
                        if let Some(c) = f.board.cards.iter_mut().find(|c| c.id == card) {
                            if c.status == CardStatus::Blocked {
                                c.status = CardStatus::Doing;
                            }
                        }
                        for a in f.board.asks.iter_mut().filter(|a| a.card == card) {
                            a.card_status = CardStatus::Doing;
                        }
                    }
                    if let (Some((i, t)), Some(c)) = (answered_text, self.chat.as_mut()) {
                        let notes = c.card_answered(&card, i, &t);
                        self.chat_notes(notes);
                    }
                }
                self.emit_floor();
            }
            EngineCommand::QueueRetry { agent, item } => {
                let cont = self.queue_continue_on_failure;
                if let Some(q) = self.queue(&agent) {
                    if let Some(it) = q.items.iter_mut().find(|i| i.id == item) {
                        it.state = QueueState::Queued;
                        it.error = None;
                    }
                    if !cont || q.pause == QueuePause::AfterFailure {
                        q.pause = QueuePause::Running;
                    }
                }
                self.emit_floor();
            }
            EngineCommand::QueueSteer { agent, text } => {
                self.q_add(&agent, text, true, true, vec![]);
            }
            EngineCommand::CancelTurn(agent) => {
                let Some(f) = self.floor.as_mut() else {
                    return;
                };
                let Some(a) = f.agents.iter_mut().find(|a| a.info.id == agent) else {
                    self.events.push(EngineEvent::Composer {
                        floor: self.fid,
                        agent,
                        note: ComposerNote::CancelRefused {
                            reason: "unknown agent".into(),
                        },
                    });
                    return;
                };
                if a.info.is_archived() || a.info.assist || a.info.state != AgentState::Active {
                    self.events.push(EngineEvent::Composer {
                        floor: self.fid,
                        agent,
                        note: ComposerNote::CancelRefused {
                            reason: if a.info.assist {
                                "meeting assistant cannot be cancelled".into()
                            } else if a.info.is_sleeping() {
                                "agent is sleeping".into()
                            } else {
                                "agent is idle".into()
                            },
                        },
                    });
                    return;
                }
                a.info.state = AgentState::Idle;
                a.info.cancelling = false;
                a.busy_until = None;
                let (item, can_resend, text, attachments) =
                    if let Some(q) = f.queues.get_mut(&agent) {
                        q.pause = QueuePause::AfterCancel;
                        if let Some(mut cur) = q.now.take() {
                            cur.state = QueueState::Cancelled;
                            let can = matches!(cur.kind, QueueKind::Prompt | QueueKind::Messages);
                            let id = cur.id.clone();
                            let txt = cur.text.clone();
                            let atts = cur.attachments.clone();
                            q.history.insert(0, cur);
                            q.history.truncate(20);
                            (Some(id), can, Some(txt), atts)
                        } else {
                            (None, false, None, Vec::new())
                        }
                    } else {
                        (None, false, None, Vec::new())
                    };
                self.events.push(EngineEvent::Composer {
                    floor: self.fid,
                    agent,
                    note: ComposerNote::TurnCancelled {
                        item,
                        can_resend,
                        text,
                        attachments,
                        input_warning: None,
                    },
                });
                self.emit_floor();
            }
            EngineCommand::ResendCancelled { agent, item } => {
                let found = self
                    .floor
                    .as_mut()
                    .and_then(|f| f.queues.get_mut(&agent))
                    .and_then(|q| {
                        q.history
                            .iter()
                            .find(|i| i.id == item && i.state == QueueState::Cancelled)
                            .cloned()
                    });
                let Some(it) = found else {
                    return;
                };
                if let Some(q) = self.queue(&agent) {
                    if q.pause == QueuePause::AfterCancel {
                        q.pause = QueuePause::Running;
                    }
                    if it.source == QueueSource::User && it.kind == QueueKind::Prompt {
                        self.events.push(EngineEvent::Composer {
                            floor: self.fid,
                            agent,
                            note: ComposerNote::PromptRestored {
                                text: it.text,
                                attachments: it.attachments,
                            },
                        });
                    } else {
                        let mut requeued = it;
                        requeued.state = QueueState::Queued;
                        requeued.confirmed_by = None;
                        requeued.error = None;
                        let n_att = requeued.attachments.len();
                        q.items.insert(0, requeued);
                        self.events.push(EngineEvent::Composer {
                            floor: self.fid,
                            agent,
                            note: ComposerNote::Queued {
                                steer: false,
                                attachments: n_att,
                                wake_note: None,
                            },
                        });
                    }
                }
                self.emit_floor();
            }
            EngineCommand::SleepAgent {
                id,
                force_non_resumable,
            } => {
                self.sleep_agent_demo(&id, force_non_resumable);
            }
            EngineCommand::WakeAgent(id) => {
                self.wake_agent_demo(&id);
            }
            EngineCommand::StartAllAgents => {
                self.start_all_demo();
            }
            EngineCommand::SetAutoSleep(minutes) => {
                self.auto_sleep_minutes = minutes;
                self.emit_floor();
            }
            EngineCommand::HandoffLead {
                provider,
                model,
                note,
                summarize,
            } => {
                self.handoff_lead_demo(&provider, &model, &note, summarize);
            }
            EngineCommand::HandoffWorker {
                source,
                target,
                carry_queue,
                carry_cards,
                summarize,
                note,
            } => {
                self.handoff_worker_demo(
                    &source,
                    target,
                    carry_queue,
                    carry_cards,
                    summarize,
                    &note,
                );
            }
            EngineCommand::HandoffPreview(source) => {
                self.handoff_preview_demo(&source);
            }
            EngineCommand::ClearHandedOffAndStart(id) => {
                self.clear_handed_off_and_start_demo(&id);
            }
            EngineCommand::PromptHistoryLoad(target) => {
                let entries = self
                    .prompt_history
                    .get(&target)
                    .map(|h| h.entries.clone())
                    .unwrap_or_default();
                self.events.push(EngineEvent::PromptHistory {
                    floor: self.fid,
                    target,
                    entries,
                });
            }
            // Missions, secrets, logins and the like have no demo behaviour.
            _ => {}
        }
    }

    fn record_prompt_history(&mut self, target: &str, text: &str) {
        let h = self.prompt_history.entry(target.to_string()).or_default();
        if h.push(text) {
            let entries = h.entries.clone();
            self.events.push(EngineEvent::PromptHistory {
                floor: self.fid,
                target: target.to_string(),
                entries,
            });
        }
    }

    pub(super) fn queue(&mut self, agent: &str) -> Option<&mut QueueView> {
        self.floor
            .as_mut()
            .filter(|f| f.agents.iter().any(|a| a.info.id == agent))
            .map(|f| f.queues.entry(agent.to_string()).or_default())
    }

    pub(super) fn q_add(
        &mut self,
        agent: &str,
        text: String,
        top: bool,
        steer: bool,
        attachments: Vec<AttachDraft>,
    ) {
        self.q_add_with_prd(agent, text, top, steer, attachments, None);
    }

    pub(super) fn q_add_with_prd(
        &mut self,
        agent: &str,
        text: String,
        top: bool,
        steer: bool,
        attachments: Vec<AttachDraft>,
        prd_id: Option<String>,
    ) {
        self.q_add_with_prd_note(agent, text, top, steer, attachments, prd_id, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn q_add_with_prd_note(
        &mut self,
        agent: &str,
        text: String,
        top: bool,
        steer: bool,
        attachments: Vec<AttachDraft>,
        prd_id: Option<String>,
        wake_note: Option<String>,
    ) {
        let Some(f) = self.floor.as_mut() else { return };
        f.q_seq += 1;
        let id = format!("q{}", f.q_seq);
        let Some(q) = self.queue(agent) else { return };
        if q.items.len() as u32 >= QUEUE_CAP {
            self.events.push(EngineEvent::Error(format!(
                "The queue of {agent} is full ({QUEUE_CAP} items). Cancel one first."
            )));
            return;
        }
        let it = QueueItem {
            bot: None,
            id,
            source: QueueSource::User,
            who: "you".into(),
            kind: QueueKind::Prompt,
            acts: vec![],
            text: text.clone(),
            copy_text: None,
            age_secs: 0,
            state: QueueState::Queued,
            confirmed_by: None,
            error: None,
            attachments: attachments.clone(),
            steer,
            prd_id,
        };
        let n_att = it.attachments.len();
        if q.pause == QueuePause::AfterCancel {
            q.pause = QueuePause::Running;
        }
        if top {
            q.items.insert(0, it);
        } else {
            q.items.push(it);
        }
        self.record_prompt_history(agent, &text);
        if let Some(floor) = self.floor.as_ref().map(|_| self.fid) {
            self.events.push(EngineEvent::Composer {
                floor,
                agent: agent.to_string(),
                note: ComposerNote::Queued {
                    steer,
                    attachments: n_att,
                    wake_note,
                },
            });
        }
        self.emit_floor();
    }

    fn sleep_agent_demo(&mut self, id: &str, force_non_resumable: bool) {
        enum Action {
            Refuse(String),
            NeedsConfirm(String),
            Sleep,
        }
        let action = {
            let Some(f) = self.floor.as_ref() else {
                return;
            };
            let Some(a) = f.agents.iter().find(|a| a.info.id == id) else {
                self.events.push(EngineEvent::Sleep {
                    floor: self.fid,
                    note: SleepNote::Refused {
                        agent: id.to_owned(),
                        reason: format!("unknown agent `{id}`"),
                    },
                });
                return;
            };
            if a.info.kind == AgentKind::Temp || a.info.assist {
                Action::Refuse("temps and assistants cannot sleep".into())
            } else if a.info.is_archived() {
                Action::Refuse("agent is archived".into())
            } else if a.info.state == AgentState::Active {
                Action::Refuse("agent is active in a turn".into())
            } else if a.info.is_sleeping() {
                Action::Refuse("agent is already sleeping".into())
            } else if a.info.provider != Provider::ClaudeCode && !force_non_resumable {
                Action::NeedsConfirm(a.info.provider.id().to_owned())
            } else {
                Action::Sleep
            }
        };
        match action {
            Action::Refuse(reason) => {
                self.events.push(EngineEvent::Sleep {
                    floor: self.fid,
                    note: SleepNote::Refused {
                        agent: id.to_owned(),
                        reason: reason.clone(),
                    },
                });
                self.fault(
                    "sleep.blocked",
                    Some(id),
                    &format!("cannot sleep {id}: {reason}"),
                );
            }
            Action::NeedsConfirm(provider) => {
                self.events.push(EngineEvent::Sleep {
                    floor: self.fid,
                    note: SleepNote::NeedsConfirm {
                        agent: id.to_owned(),
                        provider,
                    },
                });
            }
            Action::Sleep => {
                if let Some(f) = self.floor.as_mut() {
                    if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == id) {
                        a.info.stop_reason = Some(StopReason::Sleeping);
                        a.info.sleep_at = Some(chrono::Utc::now().to_rfc3339());
                        a.info.wake_failed = None;
                        a.info.state = AgentState::Idle;
                        a.busy_until = None;
                        a.term.push(line(&[(
                            "Process stopped for sleep. Memory, handoff, queue and inbox kept.",
                            Some(8),
                        )]));
                    }
                }
                self.events.push(EngineEvent::Sleep {
                    floor: self.fid,
                    note: SleepNote::Slept {
                        agent: id.to_owned(),
                        by: "user".into(),
                    },
                });
                self.emit_floor();
                self.term_dirty = true;
            }
        }
    }

    fn wake_agent_demo(&mut self, id: &str) -> bool {
        let outcome = {
            let Some(f) = self.floor.as_mut() else {
                return false;
            };
            let Some(a) = f.agents.iter_mut().find(|a| a.info.id == id) else {
                return false;
            };
            if a.info.is_archived() || a.info.stop_reason == Some(StopReason::HandedOff) {
                Err("agent cannot be woken".to_string())
            } else if a.info.health == Health::NotLoggedIn {
                let reason = "not logged in".to_string();
                a.info.wake_failed = Some(reason.clone());
                Err(reason)
            } else {
                a.info.stop_reason = None;
                a.info.sleep_at = None;
                a.info.wake_failed = None;
                a.info.session_missing = false;
                a.info.state = AgentState::Idle;
                a.info.state_age_min = Some(0);
                a.term.push(line(&[("Woke from sleep.", Some(8))]));
                Ok(())
            }
        };
        match outcome {
            Ok(()) => {
                self.events.push(EngineEvent::Sleep {
                    floor: self.fid,
                    note: SleepNote::Woken {
                        agent: id.to_owned(),
                        by: "user".into(),
                    },
                });
                self.emit_floor();
                self.term_dirty = true;
                true
            }
            Err(reason) => {
                self.events.push(EngineEvent::Sleep {
                    floor: self.fid,
                    note: SleepNote::WakeFailed {
                        agent: id.to_owned(),
                        reason: reason.clone(),
                    },
                });
                self.fault(
                    "sleep.wake_failed",
                    Some(id),
                    &format!("wake failed for {id}: {reason}"),
                );
                self.emit_floor();
                false
            }
        }
    }

    fn start_all_demo(&mut self) {
        let candidates: Vec<String> = self
            .snapshot()
            .map(|snap| {
                snap.agents
                    .iter()
                    .filter(|a| {
                        a.kind != AgentKind::Temp
                            && !a.assist
                            && !a.is_archived()
                            && !a.stopping
                            && !a.is_handed_off()
                            && a.is_sleeping()
                            && !a.queue.pause.is_paused()
                            && !snap.guard.agent(&a.id).is_some_and(|g| {
                                !g.pause.is_empty() || g.level == BreakerLevel::Stop
                            })
                    })
                    .map(|a| a.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut woken = Vec::new();
        for id in candidates {
            if self.wake_agent_demo(&id) {
                woken.push(id);
            }
        }
        self.events.push(EngineEvent::Sleep {
            floor: self.fid,
            note: SleepNote::StartedAll { woken },
        });
    }

    /// Once a second: ages grow; an idle agent with a running queue takes the next item
    /// (one item per turn); a turn ends after about 20 s. A prompt containing "fail" fails
    /// delivery and pauses the queue (demo aid for the failed state).
    pub(super) fn q_step(&mut self) -> bool {
        let tick = self.tick;
        let watched = self.watched.clone();
        let watched_extra = self.watched_extra.clone();
        let Some(f) = self.floor.as_mut() else {
            return false;
        };
        let mut changed = false;
        let mut term_dirty = false;
        for q in f.queues.values_mut() {
            for it in &mut q.items {
                it.age_secs += 1;
            }
        }
        for a in &mut f.agents {
            if let Some(end) = a.busy_until {
                if tick >= end && a.info.state == AgentState::Active {
                    a.info.state = AgentState::Idle;
                    a.info.state_age_min = Some(0);
                    a.busy_until = None;
                    changed = true;
                }
            }
            if a.info.state != AgentState::Idle
                || a.info.health != Health::Ok
                || a.info.is_sleeping()
                || a.info.stop_reason.is_some()
            {
                continue;
            }
            let Some(q) = f.queues.get_mut(&a.info.id) else {
                continue;
            };
            if q.pause.is_paused() || q.items.iter().any(|i| i.state == QueueState::Delivering) {
                continue;
            }
            let next_pos = if self.queue_continue_on_failure {
                q.items.iter().position(|i| i.state == QueueState::Queued)
            } else {
                (q.items.first().map(|i| i.state) == Some(QueueState::Queued)).then_some(0)
            };
            let Some(pos) = next_pos else {
                continue;
            };
            let mut it = q.items.remove(pos);
            let prd_err = it.prd_id.as_deref().and_then(|pid| {
                self.prd
                    .as_ref()
                    .and_then(|p| p.format_prompt(pid, &it.text).err())
            });
            if let Some(reason) = prd_err {
                it.state = QueueState::Failed;
                it.error = Some(reason);
                q.items.insert(pos, it);
                if !self.queue_continue_on_failure {
                    q.pause = QueuePause::AfterFailure;
                }
            } else if it.text.to_lowercase().contains("fail") {
                it.state = QueueState::Failed;
                it.error = Some(
                    "text still in the input box after Enter and one retry (screen check)".into(),
                );
                q.items.insert(pos, it);
                if !self.queue_continue_on_failure {
                    q.pause = QueuePause::AfterFailure;
                }
            } else {
                let delivered_text = match it.prd_id.as_deref() {
                    Some(pid) => self
                        .prd
                        .as_ref()
                        .and_then(|p| p.format_prompt(pid, &it.text).ok())
                        .unwrap_or_else(|| it.text.clone()),
                    None => it.text.clone(),
                };
                it.state = QueueState::Delivered;
                it.confirmed_by = Some(if a.info.provider.is_generic() {
                    ".ack".into()
                } else {
                    "hook".into()
                });
                a.term.push(line(&[
                    ("› ", Some(6)),
                    (
                        &format!("[{}] {}", it.who, ellipsize_plain(&delivered_text, 80)),
                        None,
                    ),
                ]));
                if let Some(prev) = q.now.replace(it) {
                    q.history.insert(0, prev);
                    q.history.truncate(20);
                }
                q.now_turn = "now".into();
                a.info.state = AgentState::Active;
                a.info.state_age_min = Some(0);
                a.busy_until = Some(tick + 300);
            }
            changed = true;
            if watched.as_deref() == Some(a.info.id.as_str())
                || watched_extra.as_deref() == Some(a.info.id.as_str())
            {
                term_dirty = true;
            }
        }
        self.term_dirty |= term_dirty;
        changed
    }

    pub(super) fn poll(&mut self) -> Vec<EngineEvent> {
        self.tick += 1;
        let ai = self.ai_jobs.poll(self.fid);
        self.events.extend(ai);
        let mut queue_changed = false;
        if self.floor.is_some() {
            let notes = self.activity.step();
            self.activity_notes(notes);
        }
        if self.floor.is_some() {
            self.init_chat();
            let agents = self.agent_infos();
            if let Some(c) = self.chat.as_mut() {
                let notes = c.step(&agents);
                if !notes.is_empty() {
                    self.chat_notes(notes);
                    queue_changed = true;
                }
            }
        }
        if self.floor.is_some() && self.tick % 15 == 0 {
            queue_changed |= self.q_step();
        }
        // A new event about every 6 seconds, so the live tail has something to show.
        if self.floor.is_some() && self.tick % 90 == 0 {
            self.log_seq += 1;
            let kinds = [
                (
                    "message",
                    "lead",
                    "lead → ui-dev · inform · INV-15 \"VAT column coming\"",
                ),
                ("wake", "ui-dev", "woken with 1 message"),
                ("breaker", "reviewer", "steer · loop: Grep ×5 in a row"),
                ("budget", "api-dev", "80% of the per-agent budget used"),
            ];
            let (kind, agent, text) = kinds[(self.log_seq % 4) as usize];
            let data = serde_json::json!({ "text": text });
            let time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let raw =
                serde_json::json!({ "time": time, "kind": kind, "agent": agent, "data": data })
                    .to_string();
            let row = LogRow::new(
                format!("live:{}", self.log_seq),
                0,
                &time,
                kind,
                Some(agent),
                &data,
                raw,
            );
            self.log.push(row.clone());
            self.events.push(EngineEvent::LogLine {
                floor: self.fid,
                row: Box::new(row),
            });
        }
        // About once a second: active agents burn tokens and print a line.
        if self.floor.is_some() && self.tick % 15 == 0 {
            let r1 = self.rnd(900);
            let r2 = self.rnd(3);
            let tools = [
                ("Read", "schema.sql"),
                ("Bash", "cargo test"),
                ("Edit", "totals.rs"),
            ];
            let mut changed = false;
            if let Some(f) = self.floor.as_mut() {
                for a in &mut f.agents {
                    match a.info.state {
                        AgentState::Active => {
                            if let Some(t) = a.info.tokens.as_mut() {
                                *t += 200 + r1;
                                if let Some(c) = a.info.cost_usd.as_mut() {
                                    *c += (200 + r1) as f64 / 70_000.0;
                                }
                                if self.tick % 60 == 0 {
                                    a.info.context_pct =
                                        a.info.context_pct.map(|p| (p + 1).min(99));
                                }
                            }
                            if self.tick % 60 == 0 {
                                let (tool, arg) = tools[r2 as usize];
                                if !a.info.provider.is_generic() {
                                    a.info.last_tool = Some((tool.into(), arg.into()));
                                }
                                a.term.push(line(&[
                                    ("⏺ ", Some(5)),
                                    (tool, Some(5)),
                                    (&format!("({arg})"), None),
                                ]));
                                a.term.push(line(&[("  ⎿ ok", Some(8))]));
                                if self.watched.as_deref() == Some(a.info.id.as_str())
                                    || self.watched_extra.as_deref() == Some(a.info.id.as_str())
                                {
                                    self.term_dirty = true;
                                }
                            }
                            changed = true;
                        }
                        AgentState::Idle | AgentState::Archived => {
                            if self.tick % 900 == 0 {
                                a.info.state_age_min = a.info.state_age_min.map(|m| m + 1);
                                changed = true;
                            }
                        }
                        AgentState::Paused => {}
                    }
                }
            }
            if changed || queue_changed {
                self.emit_floor();
            }
        }
        if self.term_dirty {
            self.emit_term();
        }
        std::mem::take(&mut self.events)
    }
}
