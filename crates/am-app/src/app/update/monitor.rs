//! Fleet, guardrails and event log (milestone 5): the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
//! No behaviour change.
#![allow(unused_imports)]

use crate::app::*;
use crate::bridge::{ClearStep, EngineCommand};
use crate::model::*;
use crate::screens;
use crate::term;
use crate::theme::*;
use iced::Task;
use std::path::PathBuf;

impl App {
    pub(crate) fn update_monitor(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::FleetLive(on) => {
                self.fleet_ui.live = on;
                if on {
                    self.read_fleet();
                }
            }
            Message::FleetSort(k) => self.fleet_ui.sort_by(k),
            Message::FleetJson => {
                self.read_fleet();
                self.modal = Some(Modal::FleetJson);
            }
            Message::GuardDraft(f, v) => {
                self.guard_ui.drafts.insert(f, v);
            }
            Message::GuardCommit(f) => {
                use screens::guard_m5::{parse_pct, parse_tokens, GuardField};
                let draft = self.guard_ui.drafts.get(&f).cloned();
                let cmd = match (&f, draft.as_deref()) {
                    (GuardField::LimitWarn(p), Some(d)) => {
                        parse_pct(d).map(|pct| GuardCmd::LimitWarn(*p, pct))
                    }
                    (GuardField::LimitPause(p), Some(d)) => {
                        parse_pct(d).map(|pct| GuardCmd::LimitPause(*p, pct))
                    }
                    (GuardField::FloorLimit, Some(d)) => parse_tokens(d).map(GuardCmd::FloorLimit),
                    (GuardField::AgentDefault, Some(d)) => {
                        parse_tokens(d).map(GuardCmd::AgentDefault)
                    }
                    (GuardField::Spend, Some(d)) => {
                        parse_tokens(d).map(|n| GuardCmd::Rule(RuleKey::Spend, n))
                    }
                    (GuardField::Agent(a), Some(d)) => {
                        parse_tokens(d).map(|n| GuardCmd::AgentLimit {
                            agent: a.clone(),
                            limit: Some(n),
                        })
                    }
                    _ => None,
                };
                if let Some(c) = cmd {
                    self.guard_ui.drafts.remove(&f);
                    self.send(crate::cmd::guard(c));
                }
            }
            Message::GuardStep(key, delta) => {
                let r = self
                    .floor
                    .as_ref()
                    .map(|f| f.guard.rules)
                    .unwrap_or_default();
                let cur = match key {
                    RuleKey::Loop => r.loop_n,
                    RuleKey::Storm => r.storm_n,
                    RuleKey::PingPong => r.pingpong_n,
                    RuleKey::Repeat => r.repeat_n,
                    RuleKey::RepeatTurns => r.repeat_turns_n,
                    RuleKey::Spend => 0,
                };
                let next = (cur as i64 + delta as i64).max(2) as u64;
                self.send(crate::cmd::guard(GuardCmd::Rule(key, next)));
            }
            Message::Guard(cmd) => self.send(crate::cmd::guard(cmd)),
            Message::ResumeAsk(a) => self.modal = Some(Modal::Resume(a)),
            Message::ResumeNow(a) => {
                self.modal = None;
                self.send(crate::cmd::guard(GuardCmd::Resume(a)));
            }
            Message::ResumeRaise(a, n) => {
                self.modal = None;
                self.send(crate::cmd::guard(GuardCmd::AgentLimit {
                    agent: a.clone(),
                    limit: Some(n),
                }));
                self.send(crate::cmd::guard(GuardCmd::Resume(a)));
            }
            Message::LogGuardrails => {
                let rows = self
                    .active_floor_id()
                    .and_then(|f| self.log_ui.floor(f))
                    .map(|f| f.rows.clone())
                    .unwrap_or_default();
                let seen = screens::eventlog::kinds_seen(&rows);
                self.log_ui.only_group(5, &seen);
                self.screen = Screen::EventLog;
                self.read_log();
                self.request_log(true);
            }
            Message::LogQuery(q) => self.log_ui.query = q,
            Message::LogAgent(a) => self.log_ui.agent = a,
            Message::LogRange(r) => {
                self.log_ui.range = r;
                let need_all = r == screens::eventlog::LogRange::All;
                let have_all = self
                    .active_floor_id()
                    .and_then(|f| self.log_ui.floor(f))
                    .is_some_and(|f| f.all_loaded);
                if need_all && !have_all {
                    self.log_ui.selected = None;
                    self.request_log(true);
                }
            }
            Message::LogKind(k) => self.log_ui.toggle_kind(&k),
            Message::LogGroup(g) => {
                let rows = self
                    .active_floor_id()
                    .and_then(|f| self.log_ui.floor(f))
                    .map(|f| f.rows.clone())
                    .unwrap_or_default();
                let seen = screens::eventlog::kinds_seen(&rows);
                self.log_ui.toggle_group(g, &seen);
            }
            Message::LogReset => self.log_ui.reset_filters(),
            Message::LogTail(on) => {
                self.log_ui.tail = on;
                if on {
                    if let Some(f) = self.active_floor_id() {
                        self.log_ui.show_new(f);
                    }
                }
            }
            Message::LogSelect(id) => {
                self.log_ui.selected = if self.log_ui.selected.as_deref() == Some(id.as_str()) {
                    None
                } else {
                    Some(id)
                };
            }
            Message::LogScrolled(away) => {
                self.log_ui.scrolled = away;
                if !away && self.log_ui.tail && self.log_ui.selected.is_none() {
                    if let Some(f) = self.active_floor_id() {
                        self.log_ui.show_new(f);
                    }
                }
            }
            Message::LogShowNew => {
                if let Some(f) = self.active_floor_id() {
                    self.log_ui.show_new(f);
                }
            }
            Message::LogCopy(raw) => return iced::clipboard::write(raw),
            Message::LogExport => {
                let text = self
                    .active_floor_id()
                    .and_then(|f| self.log_ui.floor(f))
                    .map(|fl| {
                        let v = self.log_ui.visible(fl, chrono::Utc::now());
                        screens::eventlog::export_text(&v)
                    })
                    .unwrap_or_default();
                return Task::perform(
                    async move {
                        let Some(h) = rfd::AsyncFileDialog::new()
                            .set_title("Save the filtered events")
                            .set_file_name("events.jsonl")
                            .save_file()
                            .await
                        else {
                            return Err(String::new());
                        };
                        let p = h.path().to_path_buf();
                        std::fs::write(&p, text)
                            .map(|_| p.display().to_string())
                            .map_err(|e| e.to_string())
                    },
                    Message::LogExported,
                );
            }
            Message::LogExported(r) => {
                self.log_ui.note = match r {
                    Ok(p) => Some(format!("Saved {p}")),
                    Err(e) if e.is_empty() => None,
                    Err(e) => Some(format!("Export failed: {e}")),
                };
            }
            Message::DismissError => self.error = None,
            _ => {}
        }
        Task::none()
    }
}

impl App {
    /// Error toast, drawer and recovery notice (milestone 9, M9-F03 and M9-F05).
    pub(crate) fn update_fault(&mut self, m: crate::faults::FaultMsg) -> Task<Message> {
        if self.faults.apply(m) {
            // "Show" on the recovery notice: the event log, app group (kinds `recovery`, `error`).
            let rows = self
                .active_floor_id()
                .and_then(|f| self.log_ui.floor(f))
                .map(|f| f.rows.clone())
                .unwrap_or_default();
            let seen = screens::eventlog::kinds_seen(&rows);
            self.log_ui.only_group(0, &seen);
            self.screen = Screen::EventLog;
            self.read_log();
            self.request_log(true);
        }
        Task::none()
    }
}
