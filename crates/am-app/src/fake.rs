//! In-memory stand-in for `am-engine` (the demo backend, `AM_DEMO=1`; see `bridge.rs`). It seeds a
//! demo floor, answers every `am_engine::EngineCommand` (the one command type, re-exported by
//! `bridge.rs`) and streams scripted terminal output so every screen can be exercised.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::bridge::{Backend, EngineCommand, EngineEvent, Restored};
use crate::cmd;
use crate::model::*;
use crate::term::{Cell, TermColor, TermSnapshot};

mod backend;
mod seed;
mod sim_more;
mod term;
#[cfg(test)]
mod tests;
pub use backend::FakeBackend;
use seed::*;
pub(crate) use term::*;

pub(crate) struct FakeAgent {
    pub(crate) info: AgentInfo,
    pub(crate) term: FakeTerm,
    /// Tick at which a delivered queue item's turn ends.
    pub(crate) busy_until: Option<u64>,
}

pub(crate) struct FakeFloor {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) prefix: String,
    pub(crate) agents: Vec<FakeAgent>,
    pub(crate) messages: Vec<MessageView>,
    pub(crate) temps: TempSettings,
    pub(crate) held: Vec<HeldTemp>,
    pub(crate) finished: Vec<FinishedTemp>,
    pub(crate) msg_seq: u32,
    pub(crate) queues: HashMap<String, QueueView>,
    pub(crate) q_seq: u32,
    pub(crate) board: BoardData,
    pub(crate) plan: PlanData,
}

/// One demo floor. The wrapper `FakeBackend` holds one per tab.
pub(crate) struct FloorSim {
    pub(crate) fid: FloorId,
    pub(crate) floor: Option<FakeFloor>,
    pub(crate) events: Vec<EngineEvent>,
    watched: Option<String>,
    tick: u64,
    seed: u64,
    pub(crate) term_dirty: bool,
    watched_extra: Option<String>,
    mem: crate::fake_mem::DemoMem,
    /// Demo event log, oldest first, and a counter for live rows.
    log: Vec<LogRow>,
    log_seq: u64,
    pub(crate) guard: GuardData,
    chat: Option<crate::fake_chat::DemoChat>,
    chat_confirm: bool,
    /// Demo agent activity logs (milestone 12).
    activity: crate::fake_activity::DemoActivity,
    /// Demo missions, webhooks and secret names (milestone 8).
    pub(crate) auto: Option<crate::fake_auto::DemoAuto>,
    /// Per-target persisted prompt history (M14.2).
    prompt_history: HashMap<String, am_core::prompt_history::PromptHistory>,
    /// M16: non-blocking failed queue toggle mirrored from FakeBackend.
    queue_continue_on_failure: bool,
    /// M24a: in-memory project workflow file simulation.
    pub(crate) workflow: Option<crate::fake_workflow::DemoWorkflow>,
    /// M25: in-memory PRD store & composer preferences simulation.
    pub(crate) prd: Option<crate::fake_prd::DemoPrd>,
    /// M27: demo AI jobs.
    pub(crate) ai_jobs: crate::fake_ai_job::DemoAiJobs,
    /// M23c: auto-sleep idle window for `lead` (default 30 min, 0 = Off).
    pub(crate) auto_sleep_minutes: u32,
    /// M23c: keep background tabs asleep at app start (mirrored from FakeBackend).
    pub(crate) sleep_background_tabs_on_start: bool,
}

fn clock(minutes_from_start: u32) -> String {
    let m = 10 * 60 + 40 + minutes_from_start;
    format!("{:02}:{:02}", (m / 60) % 24, m % 60)
}

pub(crate) fn agent(
    id: &str,
    name: &str,
    role: &str,
    kind: AgentKind,
    provider: Provider,
    model: &str,
    cwd: &str,
) -> AgentInfo {
    AgentInfo {
        id: id.into(),
        name: name.into(),
        role: role.into(),
        goal: String::new(),
        kind,
        provider,
        model: model.into(),
        cwd: cwd.into(),
        permission: PermissionMode::Ask,
        skip_override: None,
        skip_effective: true,
        skip_launched: None,
        assist: false,
        state: AgentState::Idle,
        state_age_min: Some(0),
        last_tool: None,
        tokens: if provider.is_generic() { None } else { Some(0) },
        cost_usd: if provider.is_generic() {
            None
        } else {
            Some(0.0)
        },
        context_pct: if provider.is_generic() { None } else { Some(0) },
        branch: None,
        objective: None,
        from: None,
        inbox_waiting: 0,
        queue: QueueSummary::default(),
        health: Health::Ok,
        session_missing: false,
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

impl FloorSim {
    fn new(fid: FloorId) -> Self {
        Self {
            fid,
            floor: None,
            events: Vec::new(),
            watched: None,
            tick: 0,
            seed: 0x2545_F491_4F6C_DD1D ^ u64::from(fid),
            term_dirty: false,
            watched_extra: None,
            mem: crate::fake_mem::DemoMem::new(),
            log: demo_log(),
            log_seq: 0,
            guard: GuardData::default(),
            chat: None,
            auto: None,
            chat_confirm: true,
            activity: crate::fake_activity::DemoActivity::new(),
            prompt_history: seed_prompt_history(),
            queue_continue_on_failure: false,
            workflow: None,
            prd: None,
            ai_jobs: crate::fake_ai_job::DemoAiJobs::seeded(),
            auto_sleep_minutes: am_core::sleep::DEFAULT_AUTO_SLEEP_MINUTES,
            sleep_background_tabs_on_start: true,
        }
    }

    fn rnd(&mut self, n: u64) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed % n.max(1)
    }

    fn snapshot(&self) -> Option<FloorSnapshot> {
        let f = self.floor.as_ref()?;
        Some(FloorSnapshot {
            folder_name: f.name.clone(),
            folder_path: f.path.clone(),
            ticket_prefix: f.prefix.clone(),
            agents: f
                .agents
                .iter()
                .map(|a| {
                    let mut i = a.info.clone();
                    i.queue = f
                        .queues
                        .get(&i.id)
                        .map(QueueView::summary)
                        .unwrap_or_default();
                    i
                })
                .collect(),
            messages: f.messages.clone(),
            temps: f.temps,
            held: f.held.clone(),
            finished: f.finished.clone(),
            tokens_today: f.agents.iter().filter_map(|a| a.info.tokens).sum(),
            queues: f.queues.clone(),
            board: f.board.clone(),
            plan: f.plan.clone(),
            guard: self.guard_view(),
            chat_unread: self.chat.as_ref().map_or((0, 0), |c| c.unread()),
            chat_confirm: self.chat_confirm,
            workflow: self
                .workflow
                .as_ref()
                .map(|w| {
                    let refs: Vec<&AgentInfo> = f.agents.iter().map(|a| &a.info).collect();
                    w.summary(&refs)
                })
                .unwrap_or_default(),
            prds: self
                .prd
                .as_ref()
                .map(crate::fake_prd::DemoPrd::summary_list)
                .unwrap_or_default(),
            auto_sleep_minutes: self.auto_sleep_minutes,
            sleep_background_tabs_on_start: self.sleep_background_tabs_on_start,
        })
    }

    pub(crate) fn init_workflow(&mut self) {
        if self.workflow.is_some() {
            return;
        }
        if let Some(f) = self.floor.as_ref() {
            self.workflow = Some(crate::fake_workflow::DemoWorkflow::seed(&f.path));
        }
    }

    pub(crate) fn init_prd(&mut self) {
        if self.prd.is_some() {
            return;
        }
        if let Some(f) = self.floor.as_ref() {
            self.prd = Some(crate::fake_prd::DemoPrd::seed(&f.path));
        }
    }

    /// Seed the demo chat from the board (once the floor exists).
    fn init_chat(&mut self) {
        if self.chat.is_some() {
            return;
        }
        if let Some(f) = self.floor.as_mut() {
            let c = crate::fake_chat::DemoChat::seed(&f.board);
            c.link_asks(&mut f.board);
            f.board.asks.extend(c.no_card_asks());
            self.chat = Some(c);
        }
    }

    fn agent_infos(&self) -> Vec<AgentInfo> {
        self.floor
            .as_ref()
            .map(|f| f.agents.iter().map(|a| a.info.clone()).collect())
            .unwrap_or_default()
    }

    fn activity_ref(&self, agent: &str) -> Option<crate::fake_activity::AgentRef> {
        let a = &self
            .floor
            .as_ref()?
            .agents
            .iter()
            .find(|a| a.info.id == agent)?
            .info;
        Some(crate::fake_activity::AgentRef {
            id: a.id.clone(),
            kind: a.kind,
            provider: a.provider,
            archived: a.is_archived(),
        })
    }

    fn activity_notes(&mut self, notes: Vec<crate::activity::ActivityNote>) {
        for note in notes {
            self.events.push(EngineEvent::Activity {
                floor: self.fid,
                note,
            });
        }
    }

    fn chat_notes(&mut self, notes: Vec<crate::chat::ChatNote>) {
        for note in notes {
            self.events.push(EngineEvent::Chat {
                floor: self.fid,
                note,
            });
        }
    }

    /// Fill the demo guardrail state from the agents (once).
    pub(crate) fn init_guard(&mut self) {
        if self.guard.live {
            return;
        }
        let Some(f) = self.floor.as_ref() else { return };
        let mut g = GuardData {
            live: true,
            ..GuardData::default()
        };
        for a in &f.agents {
            let i = &a.info;
            let has_tok = i.tokens.is_some() || i.kind == AgentKind::Temp;
            let mut ag = AgentGuard {
                inbox: i.inbox_waiting as usize,
                last_active: Some(if i.state == AgentState::Active {
                    "now".into()
                } else {
                    "8 min ago".into()
                }),
                budget_limit: if !has_tok {
                    None
                } else if i.id == "lead" {
                    Some(600_000)
                } else if i.kind == AgentKind::Temp {
                    Some(20_000)
                } else {
                    Some(400_000)
                },
                limit_own: i.id == "lead" || i.kind == AgentKind::Temp,
                limit_pct: (i.provider == Provider::ClaudeCode).then_some(52),
                ..Default::default()
            };
            match i.id.as_str() {
                "api-dev" => {
                    ag.level = BreakerLevel::Steer;
                    ag.trip_rule = Some("storm".into());
                    ag.trip_why = Some(
                        "8 tool errors in 10 min (cargo test exit 101 ×6, Edit no match ×2)".into(),
                    );
                    ag.trip_since = Some("11:04".into());
                }
                "ui-dev" => {
                    ag.pause = vec![PauseReason::DeliveryFailed, PauseReason::User];
                }
                "qa" => {
                    ag.limit_group = Some("Claude and GPT models".into());
                    ag.limit_pct = Some(53);
                }
                "reviewer" => {
                    ag.level = BreakerLevel::Constrain;
                    ag.pause = vec![PauseReason::Constrain];
                    ag.trip_rule = Some("loop".into());
                    ag.trip_why = Some("Grep \"unwrap\\(\" ×6 after steer · trip 2".into());
                    ag.trip_since = Some("11:07".into());
                }
                _ => {}
            }
            if i.kind == AgentKind::Temp {
                ag.pause = vec![PauseReason::Budget];
            }
            g.agents.insert(i.id.clone(), ag);
        }
        let w = |group: Option<&str>, window: &str, pct: u8, resets: &str, at: &str| LimitWindow {
            group: group.map(str::to_owned),
            window: window.into(),
            used_pct: pct,
            resets_in: resets.into(),
            resets_at: Some(at.into()),
        };
        let np = |provider: Provider, status: LimitStatus| ProviderLimit {
            provider,
            status,
            plan: None,
            source: None,
            read_ago: None,
            warn_pct: 80,
            pause_pct: 90,
            windows: vec![],
        };
        g.limits = vec![
            ProviderLimit {
                provider: Provider::ClaudeCode,
                status: LimitStatus::Ok,
                plan: Some("Pro plan".into()),
                source: Some("status line".into()),
                read_ago: Some(40),
                warn_pct: 80,
                pause_pct: 90,
                windows: vec![
                    w(None, "5 hour", 52, "1 h 38 min", "12:50"),
                    w(None, "Weekly · all models", 47, "3 d 21 h", "Fri 09:00"),
                    w(None, "Weekly · Opus", 26, "3 d 21 h", "Fri 09:00"),
                ],
            },
            ProviderLimit {
                provider: Provider::Antigravity,
                status: LimitStatus::Ok,
                plan: None,
                source: Some("agy /usage".into()),
                read_ago: Some(190),
                warn_pct: 80,
                pause_pct: 90,
                windows: vec![
                    w(Some("Gemini Models"), "5 hour", 25, "3 h 10 min", "14:22"),
                    w(Some("Gemini Models"), "Weekly", 40, "4 d 18 h", "Sat 06:00"),
                    w(
                        Some("Claude and GPT models"),
                        "5 hour",
                        53,
                        "2 h 05 min",
                        "13:17",
                    ),
                    w(
                        Some("Claude and GPT models"),
                        "Weekly",
                        45,
                        "4 d 18 h",
                        "Sat 06:00",
                    ),
                    w(Some("Gemini 4 Argon"), "5 hour", 0, "4 h 59 min", "16:11"),
                    w(Some("Gemini 4 Argon"), "Weekly", 0, "6 d 23 h", "Mon 11:00"),
                ],
            },
            np(Provider::OpenCode, LimitStatus::NotApplicable),
            ProviderLimit {
                provider: Provider::OpenCodeGo,
                status: LimitStatus::Ok,
                plan: Some("OpenCode Go (Personal)".into()),
                source: Some("opencode api".into()),
                read_ago: Some(120),
                warn_pct: 80,
                pause_pct: 90,
                windows: vec![
                    w(None, "5h", 13, "3 h 40 min", "14:52"),
                    w(None, "weekly", 6, "2 d 14 h", "Sun 01:00"),
                    w(None, "monthly", 3, "28 d 19 h", "Thu 06:00"),
                ],
            },
            np(Provider::Gemini, LimitStatus::NotLoggedIn),
            np(Provider::Codex, LimitStatus::NotInstalled),
            np(Provider::Cursor, LimitStatus::NotInstalled),
        ];
        g.trips = vec![
            Trip { time: "11:07".into(), agent: "reviewer".into(), level: BreakerLevel::Constrain, rule: "loop".into(), detail: "Grep \"unwrap\\(\" ×6 in a row after steer · queue held for non-user/lead items".into() },
            Trip { time: "11:04".into(), agent: "api-dev".into(), level: BreakerLevel::Steer, rule: "storm".into(), detail: "8 tool errors in 10 min · Circuit breaker: steer delivered".into() },
            Trip { time: "10:49".into(), agent: "reviewer".into(), level: BreakerLevel::Steer, rule: "loop".into(), detail: "Grep \"unwrap\\(\" ×5 in a row · Circuit breaker: steer delivered".into() },
        ];
        self.guard = g;
    }

    fn apply_guard(&mut self, cmd: GuardCmd) {
        let g = &mut self.guard;
        match cmd {
            GuardCmd::Period(p) => g.period = p,
            GuardCmd::FloorLimit(n) => g.floor_limit = Some(n),
            GuardCmd::AgentDefault(n) => g.agent_default = Some(n),
            GuardCmd::AgentLimit { agent, limit } => {
                if let Some(a) = g.agents.get_mut(&agent) {
                    a.limit_own = limit.is_some();
                    a.budget_limit = limit.or(g.agent_default);
                }
            }
            GuardCmd::Rule(k, n) => match k {
                RuleKey::Loop => g.rules.loop_n = n as u32,
                RuleKey::Storm => g.rules.storm_n = n as u32,
                RuleKey::PingPong => g.rules.pingpong_n = n as u32,
                RuleKey::Repeat => g.rules.repeat_n = n as u32,
                RuleKey::RepeatTurns => g.rules.repeat_turns_n = n as u32,
                RuleKey::Spend => g.rules.spend_tokens = n,
            },
            GuardCmd::ResetBreaker(id) => {
                if let Some(a) = g.agents.get_mut(&id) {
                    a.level = BreakerLevel::None;
                    a.pause.retain(|r| *r != PauseReason::Constrain);
                    a.trip_rule = None;
                    a.trip_why = None;
                    a.trip_since = None;
                }
            }
            GuardCmd::Resume(id) => {
                if let Some(a) = g.agents.get_mut(&id) {
                    a.pause
                        .retain(|r| !matches!(r, PauseReason::Budget | PauseReason::Limit));
                }
            }
            GuardCmd::RaiseFloorAndResume(n) => {
                g.floor_limit = Some(n);
                for a in g.agents.values_mut() {
                    a.pause.retain(|r| *r != PauseReason::Budget);
                }
            }
            GuardCmd::ResumeFloor => {
                for a in g.agents.values_mut() {
                    a.pause.retain(|r| *r != PauseReason::Budget);
                }
            }
            GuardCmd::LimitWarn(p, pct) => {
                g.limit_warn = pct;
                if let Some(l) = g.limits.iter_mut().find(|l| l.provider == p) {
                    l.warn_pct = pct;
                }
            }
            GuardCmd::LimitPause(p, pct) => {
                g.limit_pause = pct;
                if let Some(l) = g.limits.iter_mut().find(|l| l.provider == p) {
                    l.pause_pct = pct;
                }
            }
            GuardCmd::RefreshLimits(p) => {
                if let Some(l) = g.limits.iter_mut().find(|l| l.provider == p) {
                    l.read_ago = Some(0);
                    if l.status == LimitStatus::NoReading {
                        l.status = LimitStatus::Ok;
                    }
                }
            }
            GuardCmd::BannerAnswer(idx) => {
                let is_handoff = g.banner.as_ref().is_some_and(|b| {
                    idx + 1 == b.options.len()
                        && b.options
                            .get(idx)
                            .is_some_and(|o| o.contains("another model"))
                });
                if is_handoff {
                    self.events.push(EngineEvent::Handoff {
                        floor: self.fid,
                        note: crate::handoff::HandoffNote::OpenLeadModal,
                    });
                } else {
                    g.banner = None;
                }
            }
            GuardCmd::LeadLimitFallback(mode) => {
                g.lead_limit_fallback = mode;
                g.lead_fallback_status = None;
            }
        }
    }

    /// The guardrail state with the figures that follow the agents refreshed.
    pub(crate) fn guard_view(&self) -> GuardData {
        let mut g = self.guard.clone();
        if let Some(wf) = self.workflow.as_ref() {
            for target in [
                crate::workflow::WorkflowTarget::SavedConfigMd,
                crate::workflow::WorkflowTarget::AgentsMd,
                crate::workflow::WorkflowTarget::ClaudeMd,
                crate::workflow::WorkflowTarget::DotClaudeMd,
            ] {
                if let Some(f) = wf.files.get(&target) {
                    g.lead_backup_models = am_core::handoff::parse_lead_backup_models(&f.text)
                        .into_iter()
                        .map(|b| BackupModelSpec {
                            provider: Provider::from_id(&b.provider),
                            model: b.model,
                        })
                        .collect();
                    break;
                }
            }
        }
        if let Some(f) = self.floor.as_ref() {
            let mut total = 0;
            for a in &f.agents {
                if let Some(ag) = g.agents.get_mut(&a.info.id) {
                    ag.counted = a.info.tokens.map(|t| t * 6 / 10);
                    ag.inbox = a.info.inbox_waiting as usize;
                    total += ag.counted.unwrap_or(0);
                }
            }
            g.floor_used = g.live.then_some(total);
        }
        g
    }

    /// `fleet.json` in the shape of plan section 3.9 (the demo's version).
    fn fleet_json(&self) -> String {
        let snap = self.snapshot();
        let g = self.guard_view();
        let agents: Vec<serde_json::Value> = snap
            .iter()
            .flat_map(|s| s.agents.iter())
            .map(|a| {
                let ag = g.agents.get(&a.id).cloned().unwrap_or_default();
                serde_json::json!({
                    "id": a.id, "name": a.name, "role": a.role, "provider": a.provider.id(),
                    "model": a.model, "isTemp": a.kind == AgentKind::Temp,
                    "state": if ag.pause.is_empty() { a.state.label().to_lowercase() } else { "paused".into() },
                    "pauseReasons": ag.pause.iter().map(|r| r.label()).collect::<Vec<_>>(),
                    "breakerLevel": ag.level.label(),
                    "lastTool": a.last_tool.as_ref().map(|t| t.0.clone()),
                    "tokens": a.tokens, "countedTokens": ag.counted,
                    "budgetLimit": ag.budget_limit, "budgetPct": ag.budget_pct(),
                    "limitGroup": ag.limit_group, "limitPct": ag.limit_pct,
                    "costUsd": a.cost_usd, "contextPct": a.context_pct,
                    "queueLen": a.queue.waiting, "inboxBacklog": a.inbox_waiting,
                    "lastActive": ag.last_active,
                })
            })
            .collect();
        let limits: Vec<serde_json::Value> = g.limits.iter().map(|l| {
            let wins: Vec<serde_json::Value> = l.windows.iter().map(|w| serde_json::json!({
                "group": w.group, "window": w.window, "usedPct": w.used_pct, "resetsAt": w.resets_at,
            })).collect();
            serde_json::json!({
                "provider": l.provider.id(), "status": l.status.chip_text(), "plan": l.plan,
                "warnPct": l.warn_pct, "pausePct": l.pause_pct, "windows": wins,
            })
        }).collect();
        let floor_pct = g
            .floor_used
            .zip(g.floor_limit)
            .and_then(|(u, l)| (l > 0).then(|| ((u * 100) / l) as u32));
        let v = serde_json::json!({
            "schema": 1,
            "writtenAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "floor": self.floor.as_ref().map(|f| f.path.display().to_string()),
            "budgetPeriod": if g.period == BudgetPeriod::Daily { "daily" } else { "rolling5h" },
            "floorBudget": { "limit": g.floor_limit, "used": g.floor_used, "pct": floor_pct },
            "limits": limits,
            "agents": agents,
        });
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }

    /// A typed error as the engine would report it (milestone 9).
    pub(crate) fn fault(&mut self, code: &str, agent: Option<&str>, text: &str) {
        self.events.push(EngineEvent::Fault {
            floor: self.fid,
            fault: crate::bridge::FaultView {
                code: code.into(),
                is_error: true,
                agent: agent.map(str::to_owned),
                text: text.into(),
                time: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            },
        });
    }

    pub(crate) fn emit_floor(&mut self) {
        self.init_guard();
        self.init_chat();
        self.init_workflow();
        if let Some(s) = self.snapshot() {
            self.events.push(EngineEvent::Floor(self.fid, Box::new(s)));
        }
    }

    fn emit_term(&mut self) {
        for w in [self.watched.clone(), self.watched_extra.clone()]
            .into_iter()
            .flatten()
        {
            if let Some(a) = self
                .floor
                .as_ref()
                .and_then(|f| f.agents.iter().find(|a| a.info.id == w))
            {
                self.events.push(EngineEvent::Terminal {
                    floor: self.fid,
                    agent: w.clone(),
                    snapshot: Box::new(a.term.snapshot()),
                });
            }
        }
        self.term_dirty = false;
    }

    fn open(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let prefix: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(3)
            .collect::<String>()
            .to_uppercase();
        let cwd = path.display().to_string();
        let mk = |id: &str, nm: &str, role: &str, kind, prov, model: &str| {
            agent(id, nm, role, kind, prov, model, &cwd)
        };

        let mut lead = mk(
            "lead",
            "lead",
            "Plans work, starts temps",
            AgentKind::Lead,
            Provider::ClaudeCode,
            "opus-5.5",
        );
        lead.state = AgentState::Active;
        lead.last_tool = Some(("Write".into(), "tasks.json".into()));
        lead.tokens = Some(182_400);
        lead.cost_usd = Some(4.12);
        lead.context_pct = Some(46);

        let mut api = mk(
            "api-dev",
            "api-dev",
            "Backend developer",
            AgentKind::Agent,
            Provider::ClaudeCode,
            "sonnet-5.5",
        );
        api.state = AgentState::Active;
        api.last_tool = Some(("Bash".into(), "cargo test".into()));
        api.tokens = Some(96_100);
        api.cost_usd = Some(1.38);
        api.context_pct = Some(71);

        let mut ui = mk(
            "ui-dev",
            "ui-dev",
            "Frontend developer",
            AgentKind::Agent,
            Provider::ClaudeCode,
            "sonnet-5.5",
        );
        ui.state_age_min = Some(4);
        ui.last_tool = Some(("Edit".into(), "invoice_list.rs".into()));
        ui.tokens = Some(54_000);
        ui.cost_usd = Some(0.77);
        ui.context_pct = Some(32);
        // Pinned "Never skip": asks even though its model is on.
        ui.skip_override = Some(false);

        let mut qa = mk(
            "qa",
            "qa",
            "Tester",
            AgentKind::Agent,
            Provider::Antigravity,
            "sonnet-5.5",
        );
        qa.state_age_min = Some(12);
        qa.health = Health::BriefUnconfirmed;
        qa.skip_override = Some(true);

        let mut rev = mk(
            "reviewer",
            "reviewer",
            "Code reviewer",
            AgentKind::Agent,
            Provider::ClaudeCode,
            "opus-5.5",
        );
        rev.state = AgentState::Active;
        rev.last_tool = Some(("Grep".into(), "unwrap\\(".into()));
        rev.tokens = Some(41_700);
        rev.cost_usd = Some(0.94);
        rev.context_pct = Some(88);

        let mut temp = mk(
            "temp-7f3a",
            "temp-7f3a",
            "Temp",
            AgentKind::Temp,
            Provider::ClaudeCode,
            "sonnet-5.5",
        );
        temp.state = AgentState::Active;
        temp.branch = Some("temp/7f3a".into());
        temp.objective = Some("Add VAT column migration".into());
        temp.from = Some("lead".into());
        temp.last_tool = Some(("Read".into(), "schema.sql".into()));
        temp.tokens = Some(21_300);
        temp.cost_usd = Some(0.29);
        temp.context_pct = Some(18);

        let mut planner = mk(
            "planner",
            "planner",
            "Planner",
            AgentKind::Agent,
            Provider::ClaudeCode,
            "fable-5.2",
        );
        planner.state = AgentState::Archived;
        planner.state_age_min = Some(2 * 24 * 60);
        planner.tokens = Some(310_200);
        planner.cost_usd = Some(9.80);
        let mut docs = mk(
            "docs-writer",
            "docs-writer",
            "Documentation",
            AgentKind::Agent,
            Provider::ClaudeCode,
            "sonnet-5.5",
        );
        docs.state = AgentState::Archived;
        docs.state_age_min = Some(5 * 24 * 60);
        docs.tokens = Some(72_500);
        docs.cost_usd = Some(1.05);

        let mut research = mk(
            "researcher",
            "researcher",
            "Market research",
            AgentKind::Agent,
            Provider::Gemini,
            "gemini-3-pro",
        );
        research.state = AgentState::Paused;
        research.health = Health::NotLoggedIn;
        research.stop_reason = Some(StopReason::NotLoggedIn);

        let mut agents: Vec<FakeAgent> = [lead, api, ui, qa, rev, temp, research, planner, docs]
            .into_iter()
            .map(|info| {
                let mut term = FakeTerm::new();
                if info.state == AgentState::Archived {
                    term.push(line(&[(
                        "Process ended. Agent archived; folder and memory kept.",
                        Some(8),
                    )]));
                } else {
                    term.banner(&info);
                }
                let busy_until = (info.id == "api-dev").then_some(450);
                FakeAgent {
                    info,
                    term,
                    busy_until,
                }
            })
            .collect();
        for a in &mut agents {
            if a.info.id == "lead" {
                a.term.push(line(&[
                    ("› ", Some(6)),
                    ("New messages (1): from api-dev · done · ", None),
                    (&format!("{prefix}-14", prefix = prefix), None),
                ]));
                a.term.push(line(&[
                    ("⏺ Write", Some(5)),
                    ("(.agentmonitor\\spawn-requests\\vat-migration.json)", None),
                ]));
                a.term.push(line(&[("  ⎿ Wrote 9 lines", Some(8))]));
            }
        }

        let p = prefix.clone();
        let m = |n: u32,
                 from: &str,
                 to: &str,
                 act: Act,
                 subject: &str,
                 body: &str,
                 work: Option<&str>,
                 t: u32,
                 d: Delivery| MessageView {
            id: format!(
                "2026-11-12T{:02}-{:02}-00-000Z-{:06x}",
                (10 * 60 + 40 + t) / 60,
                (10 * 60 + 40 + t) % 60,
                n * 7919
            ),
            from: from.into(),
            to: to.into(),
            act,
            subject: subject.into(),
            body: body.into(),
            work: work.map(String::from),
            in_reply_to: None,
            time: clock(t),
            hops: 1,
            delivery: d,
        };
        let messages = vec![
            m(1, "lead", "api-dev", Act::Request, "Invoice totals endpoint", "Add GET /invoices/{id}/totals returning net, vat, gross. Round half-even. Reply with done when tests pass.", Some(&format!("{p}-14")), 0, Delivery::Handled),
            m(2, "lead", "ui-dev", Act::Request, "Invoice list screen", "Build the list screen from design\\invoice-list.html.", Some(&format!("{p}-16")), 1, Delivery::Handled),
            m(3, "api-dev", "lead", Act::Done, "Totals endpoint done", "All 42 tests pass. Branch merged locally.", Some(&format!("{p}-14")), 9, Delivery::Delivered),
            m(4, "lead", "ui-dev", Act::Note, "Heads-up: new VAT column", "A vat_rate column is coming; no action needed yet.", Some(&format!("{p}-15")), 11, Delivery::Batched),
            m(5, "qa", "lead", Act::Query, "Which build do I test?", "Two branches contain the totals work. Which one is current?", Some(&format!("{p}-14")), 14, Delivery::WakePending),
            m(6, "lead", "broadcast", Act::Inform, "Standup at 11:30", "Short status from everyone, please.", None, 16, Delivery::Delivered),
            m(7, "reviewer", "ghost-agent", Act::Request, "Review request", "Please look at the unwrap calls.", None, 18, Delivery::Failed("unknown recipient \"ghost-agent\"".into())),
            m(8, "user", "lead", Act::Inform, "Priorities changed", "VAT migration comes before the PDF export.", Some(&format!("{p}-15")), 20, Delivery::Handled),
        ];

        self.floor = Some(FakeFloor {
            name: name.clone(),
            path: path.clone(),
            prefix: prefix.clone(),
            agents,
            messages,
            temps: TempSettings {
                allowed: true,
                cap: 3,
            },
            held: Vec::new(),
            finished: vec![
                FinishedTemp {
                    id: "temp-41bc".into(),
                    objective: "Seed fixtures for invoice tests".into(),
                    ok: true,
                    result: "report delivered to lead".into(),
                    branch: "temp/41bc · 3 commits kept".into(),
                    ended: "09:40".into(),
                },
                FinishedTemp {
                    id: "—".into(),
                    objective: "Profile slow PDF export".into(),
                    ok: false,
                    result: "cwd not found: D:\\Projects\\pdf-render".into(),
                    branch: "moved to spawn-requests\\.failed".into(),
                    ended: "07:58".into(),
                },
            ],
            msg_seq: 100,
            queues: seed_queues(),
            q_seq: 100,
            board: seed_board(&prefix),
            plan: seed_plan(),
        });
        self.init_prd();
        self.emit_floor();
    }

    fn add_message(&mut self, from: &str, to: &str, act: Act, subject: &str, body: &str) {
        let Some(f) = self.floor.as_mut() else { return };
        f.msg_seq += 1;
        let t = (self.tick / 900) as u32 + 25;
        f.messages.push(MessageView {
            id: format!(
                "2026-11-12T{:02}-{:02}-00-000Z-{:06x}",
                (10 * 60 + 40 + t) / 60,
                (10 * 60 + 40 + t) % 60,
                f.msg_seq * 7919
            ),
            from: from.into(),
            to: to.into(),
            act,
            subject: subject.into(),
            body: body.into(),
            work: None,
            in_reply_to: None,
            time: clock(t),
            hops: 1,
            delivery: if act == Act::Note {
                Delivery::Batched
            } else {
                Delivery::Delivered
            },
        });
    }

    fn spawn_temp(&mut self, held: &HeldTemp) {
        let Some(f) = self.floor.as_mut() else { return };
        let short: String = held
            .id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(4)
            .collect();
        let id = format!("temp-{short}");
        let cwd = f.path.display().to_string();
        let mut info = agent(
            &id,
            &id,
            "Temp",
            AgentKind::Temp,
            Provider::ClaudeCode,
            "sonnet-5.5",
            &cwd,
        );
        info.state = AgentState::Active;
        info.objective = Some(held.objective.clone());
        info.from = Some(held.from.clone());
        info.branch = held.isolate.then(|| format!("temp/{short}"));
        let mut term = FakeTerm::new();
        term.banner(&info);
        term.push(line(&[(
            &format!("[temp brief] Objective: {}", held.objective),
            Some(8),
        )]));
        f.agents.push(FakeAgent {
            info,
            term,
            busy_until: None,
        });
    }

    fn set_state(&mut self, id: &str, state: AgentState) {
        if let Some(f) = self.floor.as_mut() {
            if let Some(a) = f.agents.iter_mut().find(|a| a.info.id == id) {
                a.info.state = state;
                a.info.state_age_min = Some(0);
                let msg = match state {
                    AgentState::Archived => {
                        "Process ended. Agent archived; folder and memory kept."
                    }
                    AgentState::Active | AgentState::Idle => "Process started.",
                    AgentState::Paused => "Paused.",
                };
                a.term.push(line(&[(msg, Some(8))]));
            }
        }
    }
}

fn provider_version_command(prog: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut c = Command::new("cmd");
        c.args(["/C", prog, "--version"])
            .stdin(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new(prog);
        c.arg("--version").stdin(std::process::Stdio::null());
        c
    }
}

pub(crate) fn run_provider_checks() -> Vec<ProviderCheck> {
    let version = |prog: &str| -> Option<String> {
        let out = provider_version_command(prog).output().ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .map(|s| s.trim().to_string())
    };
    let claude = version("claude");
    let git = version("git");
    vec![
        ProviderCheck {
            name: "Claude Code".into(),
            ok: claude.is_some(),
            detail: match claude {
                Some(v) => format!("{v} · uses your signed-in subscription"),
                None => "`claude` not found on PATH. Set the full path in settings.".into(),
            },
        },
        ProviderCheck {
            name: "Antigravity".into(),
            ok: false,
            detail: "Launch command not set. Agents use the generic adapter: no tokens, cost or context %.".into(),
        },
        ProviderCheck {
            name: "git".into(),
            ok: git.is_some(),
            detail: match git {
                Some(v) => format!("{v} · worktrees available for temps"),
                None => "git not found: temps cannot be isolated in a worktree.".into(),
            },
        },
    ]
}

/// An attachment as the engine takes it, back to the chip the Queue tab shows (demo only: the
/// real engine copies the file and reports its own record).
fn draft_from_ref(r: &am_core::attachment::AttachmentRef) -> AttachDraft {
    let path = std::path::Path::new(&r.path);
    let meta = std::fs::metadata(path).ok();
    let name = r.name.clone().unwrap_or_else(|| {
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| r.path.clone())
    });
    let is_image = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp"
        )
    });
    let kind = if meta.as_ref().is_some_and(|m| m.is_dir()) {
        AttKind::Folder
    } else if is_image {
        AttKind::Image
    } else {
        AttKind::File
    };
    AttachDraft {
        kind,
        name,
        path: r.path.clone(),
        size: meta.filter(|m| m.is_file()).map(|m| m.len()),
        pasted: false,
    }
}
