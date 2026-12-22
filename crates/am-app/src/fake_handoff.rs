//! In-memory demo simulation for M23d Job Handoff (`FakeBackend`, `M23d-F01`).
//! Performs zero real disk I/O.

use crate::bridge::EngineEvent;
use crate::fake::{agent, FakeAgent, FloorSim};
use crate::handoff::{
    candidate_limit_warning, HandoffNote, HandoffPreview, HandoffTargetCandidate,
};
use crate::model::*;

impl FloorSim {
    pub(crate) fn handoff_lead_demo(
        &mut self,
        provider_id: &str,
        model: &str,
        note: &str,
        summarize: bool,
    ) {
        self.init_guard();
        let target_prov = Provider::from_id(provider_id);
        let target_model = model.trim().to_string();
        if target_model.is_empty() {
            let reason = "target model is required".to_string();
            self.events.push(EngineEvent::Handoff {
                floor: self.fid,
                note: HandoffNote::Failed {
                    kind: "lead".into(),
                    source: "lead".into(),
                    reason: reason.clone(),
                },
            });
            self.fault("handoff.invalid_target", Some("lead"), &reason);
            return;
        }
        let g = self.guard_view();
        if let Some(reason) = candidate_limit_warning(&g, &[], target_prov, &target_model) {
            self.events.push(EngineEvent::Handoff {
                floor: self.fid,
                note: HandoffNote::Failed {
                    kind: "lead".into(),
                    source: "lead".into(),
                    reason: reason.clone(),
                },
            });
            self.fault("handoff.target_limited", Some("lead"), &reason);
            return;
        }

        self.events.push(EngineEvent::Handoff {
            floor: self.fid,
            note: HandoffNote::Started {
                kind: "lead".into(),
                source: "lead".into(),
                target: "lead".into(),
            },
        });

        let summary_note = if summarize {
            Some("summary saved before switch".to_string())
        } else {
            None
        };

        if let Some(f) = self.floor.as_mut() {
            if let Some(lead) = f.agents.iter_mut().find(|a| a.info.id == "lead") {
                lead.info.provider = target_prov;
                lead.info.model = target_model.clone();
                lead.info.stop_reason = None;
                lead.info.sleep_at = None;
                lead.info.wake_failed = None;
                lead.info.state = AgentState::Idle;
                lead.info.state_age_min = Some(0);
                if target_prov.is_generic() {
                    lead.info.tokens = None;
                    lead.info.cost_usd = None;
                    lead.info.context_pct = None;
                } else {
                    lead.info.tokens = Some(0);
                    lead.info.cost_usd = Some(0.0);
                    lead.info.context_pct = Some(0);
                }
                lead.busy_until = None;
                lead.term.push(crate::fake::line(&[
                    ("↗ ", Some(6)),
                    (
                        &format!(
                            "Lead switched to {} / {} (id `lead` kept).",
                            target_prov.name(),
                            target_model
                        ),
                        None,
                    ),
                ]));
                if !note.trim().is_empty() {
                    lead.term.push(crate::fake::line(&[
                        ("  note: ", Some(8)),
                        (note.trim(), None),
                    ]));
                }
            }
        }

        // Clear Limit & BreakerStop pauses while keeping User & Budget pauses intact.
        if let Some(ag) = self.guard.agents.get_mut("lead") {
            ag.pause
                .retain(|p| !matches!(p, PauseReason::Limit | PauseReason::BreakerStop));
            if ag.level == BreakerLevel::Stop {
                ag.level = BreakerLevel::None;
                ag.trip_rule = None;
                ag.trip_why = None;
                ag.trip_since = None;
            }
        }
        let still_paused = self
            .guard
            .agents
            .get("lead")
            .is_some_and(|ag| ag.pause.contains(&PauseReason::Budget));
        if !still_paused {
            self.guard.banner = None;
        }
        self.guard.lead_fallback_status = None;

        self.events.push(EngineEvent::Handoff {
            floor: self.fid,
            note: HandoffNote::Done {
                kind: "lead".into(),
                source: "lead".into(),
                target: "lead".into(),
                provider: Some(target_prov),
                model: Some(target_model),
                summary_note,
            },
        });
        self.emit_floor();
        self.term_dirty = true;
    }

    pub(crate) fn handoff_preview_demo(&mut self, source: &str) {
        if let Some(folder) = self.floor.as_ref().map(|f| f.name.clone()) {
            self.auto
                .get_or_insert_with(|| crate::fake_auto::DemoAuto::seed(&folder));
        }
        let Some(f) = self.floor.as_ref() else {
            return;
        };
        let Some(src) = f.agents.iter().find(|a| a.info.id == source) else {
            self.events.push(EngineEvent::Handoff {
                floor: self.fid,
                note: HandoffNote::Failed {
                    kind: "worker".into(),
                    source: source.to_owned(),
                    reason: format!("no agent `{source}`"),
                },
            });
            return;
        };

        let refusal = if source == "lead" {
            Some("Use 'Continue on another model' to switch the orchestrator.".to_string())
        } else if src.info.is_archived() {
            Some("Archived agents cannot be handed off.".to_string())
        } else if src.info.assist {
            Some("The meeting assistant cannot be handed off.".to_string())
        } else if src.info.is_handed_off() {
            Some("This agent was already handed off.".to_string())
        } else {
            None
        };

        let eligible_queue_count = f.queues.get(source).map_or(0, |q| {
            q.items
                .iter()
                .filter(|i| i.state == QueueState::Queued)
                .count()
        });
        let eligible_inbox_count = f
            .messages
            .iter()
            .filter(|m| {
                m.to == source && matches!(m.delivery, Delivery::Delivered | Delivery::Batched)
            })
            .count();
        let open_cards_count = f
            .board
            .cards
            .iter()
            .filter(|c| c.status != CardStatus::Done && c.assignee.as_deref() == Some(source))
            .count();
        let open_asks_count = f
            .board
            .asks
            .iter()
            .filter(|a| a.is_open() && a.agent == source)
            .count();
        let automations = self
            .auto
            .as_ref()
            .map(|a| a.automations_targeting(source))
            .unwrap_or_default();
        let candidates = f
            .agents
            .iter()
            .filter(|a| {
                a.info.id != source
                    && !a.info.is_archived()
                    && !a.info.assist
                    && !a.info.is_handed_off()
            })
            .map(|a| HandoffTargetCandidate {
                id: a.info.id.clone(),
                name: a.info.name.clone(),
                provider: a.info.provider,
                model: a.info.model.clone(),
                sleeping: a.info.is_sleeping(),
                running: !a.info.is_sleeping() && a.info.stop_reason.is_none(),
            })
            .collect();

        let paused = src.info.state == AgentState::Paused
            || src.info.queue.pause.is_paused()
            || self
                .guard
                .agents
                .get(source)
                .is_some_and(|g| !g.pause.is_empty());

        self.events.push(EngineEvent::Handoff {
            floor: self.fid,
            note: HandoffNote::Preview(HandoffPreview {
                source: source.to_owned(),
                source_name: src.info.name.clone(),
                is_temp: src.info.kind == AgentKind::Temp,
                sleeping: src.info.is_sleeping(),
                paused,
                tearing_down: false,
                eligible_queue_count,
                eligible_inbox_count,
                open_cards_count,
                open_asks_count,
                automations,
                candidates,
                refusal,
            }),
        });
    }

    pub(crate) fn handoff_worker_demo(
        &mut self,
        source: &str,
        target: am_engine::HandoffTarget,
        carry_queue: bool,
        carry_cards: bool,
        summarize: bool,
        _note: &str,
    ) {
        let Some(src_info) = self
            .floor
            .as_ref()
            .and_then(|f| f.agents.iter().find(|a| a.info.id == source))
            .map(|a| a.info.clone())
        else {
            let reason = format!("no agent `{source}`");
            self.events.push(EngineEvent::Handoff {
                floor: self.fid,
                note: HandoffNote::Failed {
                    kind: "worker".into(),
                    source: source.to_owned(),
                    reason: reason.clone(),
                },
            });
            self.fault("handoff.invalid_target", Some(source), &reason);
            return;
        };
        if source == "lead" || src_info.is_archived() || src_info.assist || src_info.is_handed_off()
        {
            let reason = "source is not eligible for worker handoff".to_string();
            self.events.push(EngineEvent::Handoff {
                floor: self.fid,
                note: HandoffNote::Failed {
                    kind: "worker".into(),
                    source: source.to_owned(),
                    reason: reason.clone(),
                },
            });
            self.fault("handoff.refused", Some(source), &reason);
            return;
        }

        let target_id = match target {
            am_engine::HandoffTarget::Existing(tid) => {
                let valid = self.floor.as_ref().is_some_and(|f| {
                    f.agents.iter().any(|a| {
                        a.info.id == tid
                            && a.info.id != source
                            && !a.info.is_archived()
                            && !a.info.assist
                            && !a.info.is_handed_off()
                    })
                });
                if !valid {
                    let reason = format!("target agent `{tid}` is not eligible");
                    self.events.push(EngineEvent::Handoff {
                        floor: self.fid,
                        note: HandoffNote::Failed {
                            kind: "worker".into(),
                            source: source.to_owned(),
                            reason: reason.clone(),
                        },
                    });
                    self.fault("handoff.invalid_target", Some(source), &reason);
                    return;
                }
                tid
            }
            am_engine::HandoffTarget::New(new_a) => {
                if new_a.name.trim().is_empty() {
                    let reason = "new agent name is required".to_string();
                    self.events.push(EngineEvent::Handoff {
                        floor: self.fid,
                        note: HandoffNote::Failed {
                            kind: "worker".into(),
                            source: source.to_owned(),
                            reason: reason.clone(),
                        },
                    });
                    self.fault("handoff.invalid_target", Some(source), &reason);
                    return;
                }
                let Some(f) = self.floor.as_mut() else { return };
                let base = am_core::registry::slugify(&new_a.name);
                let mut id = base.clone();
                let mut k = 2;
                while f.agents.iter().any(|a| a.info.id == id) {
                    id = format!("{base}-{k}");
                    k += 1;
                }
                let kind = if src_info.kind == AgentKind::Temp {
                    AgentKind::Temp
                } else {
                    AgentKind::Agent
                };
                let prov = Provider::from_id(&new_a.provider);
                let cwd = if new_a.cwd.as_os_str().is_empty() {
                    src_info.cwd.clone()
                } else {
                    new_a.cwd.display().to_string()
                };
                let mut info = agent(
                    &id,
                    &new_a.name,
                    &new_a.role,
                    kind,
                    prov,
                    &new_a.model,
                    &cwd,
                );
                info.goal = if new_a.goal.is_empty() {
                    src_info.goal.clone()
                } else {
                    new_a.goal
                };
                info.from = src_info.from.clone();
                info.objective = src_info.objective.clone();
                info.branch = src_info.branch.clone();
                info.handed_off_from = Some(source.to_owned());
                info.state = AgentState::Idle;
                let mut term = crate::fake::FakeTerm::new();
                term.banner(&info);
                f.agents.push(FakeAgent {
                    info,
                    term,
                    busy_until: None,
                });
                id
            }
        };

        self.events.push(EngineEvent::Handoff {
            floor: self.fid,
            note: HandoffNote::Started {
                kind: "worker".into(),
                source: source.to_owned(),
                target: target_id.clone(),
            },
        });

        let now = chrono::Utc::now().to_rfc3339();
        if let Some(f) = self.floor.as_mut() {
            if let Some(src) = f.agents.iter_mut().find(|a| a.info.id == source) {
                src.info.handed_off_to = Some(target_id.clone());
                src.info.handed_off_at = Some(now);
                src.info.stop_reason = Some(StopReason::HandedOff);
                src.info.sleep_at = None;
                src.info.state = AgentState::Idle;
                src.busy_until = None;
            }
            if let Some(tgt) = f.agents.iter_mut().find(|a| a.info.id == target_id) {
                tgt.info.handed_off_from = Some(source.to_owned());
                if tgt.info.is_sleeping() {
                    tgt.info.stop_reason = None;
                    tgt.info.sleep_at = None;
                    tgt.info.wake_failed = None;
                    tgt.info.state = AgentState::Idle;
                }
                tgt.term.push(crate::fake::line(&[
                    ("↗ ", Some(6)),
                    (
                        &format!("Received handoff from {source} (handoff-from-{source}.md)."),
                        None,
                    ),
                ]));
            }
            if carry_queue {
                let moved_items: Vec<QueueItem> = if let Some(sq) = f.queues.get_mut(source) {
                    let mut keep = Vec::new();
                    let mut moved = Vec::new();
                    for it in sq.items.drain(..) {
                        if it.state == QueueState::Queued
                            && matches!(it.kind, QueueKind::Prompt | QueueKind::Messages)
                        {
                            moved.push(it);
                        } else {
                            keep.push(it);
                        }
                    }
                    sq.items = keep;
                    moved
                } else {
                    Vec::new()
                };
                if !moved_items.is_empty() {
                    let tq = f.queues.entry(target_id.clone()).or_default();
                    tq.items.extend(moved_items);
                }
                for m in &mut f.messages {
                    if m.to == source
                        && matches!(m.delivery, Delivery::Delivered | Delivery::Batched)
                    {
                        m.to = target_id.clone();
                    }
                }
            }
            if carry_cards {
                for c in &mut f.board.cards {
                    if c.status != CardStatus::Done && c.assignee.as_deref() == Some(source) {
                        c.assignee = Some(target_id.clone());
                    }
                }
                for a in &mut f.board.asks {
                    if a.is_open() && a.agent == source {
                        a.agent = target_id.clone();
                    }
                }
            }
        }

        let summary_note = if summarize && !src_info.is_sleeping() {
            Some("summary saved before handoff".to_string())
        } else {
            None
        };
        self.events.push(EngineEvent::Handoff {
            floor: self.fid,
            note: HandoffNote::Done {
                kind: "worker".into(),
                source: source.to_owned(),
                target: target_id,
                provider: None,
                model: None,
                summary_note,
            },
        });
        self.emit_floor();
        self.term_dirty = true;
    }

    pub(crate) fn clear_handed_off_and_start_demo(&mut self, id: &str) {
        let ok = self.floor.as_mut().is_some_and(|f| {
            f.agents
                .iter_mut()
                .find(|a| a.info.id == id && !a.info.is_archived())
                .map(|a| {
                    a.info.handed_off_to = None;
                    a.info.handed_off_at = None;
                    a.info.stop_reason = None;
                    a.info.wake_failed = None;
                    a.info.state = AgentState::Idle;
                    a.info.state_age_min = Some(0);
                    a.term.push(crate::fake::line(&[(
                        "Handed-off mark cleared; agent started.",
                        Some(8),
                    )]));
                })
                .is_some()
        });
        if ok {
            self.emit_floor();
            self.term_dirty = true;
        }
    }
}
