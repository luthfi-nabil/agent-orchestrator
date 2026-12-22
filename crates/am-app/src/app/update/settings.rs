//! Providers and guardrail switches: the `Message` arms moved out of `App::update` (architecture review item 3, M6-F00).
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
    pub(crate) fn sync_prov_editors(&mut self) {
        let cfg = self
            .prov_ui
            .draft
            .as_ref()
            .or_else(|| self.provider(self.prov_ui.selected).map(|p| &p.cfg))
            .cloned();
        let (cli_text, skip_text) = match cfg {
            Some(c) => (format_env_lines(&c.cli_env), format_env_lines(&c.skip_env)),
            None => (String::new(), String::new()),
        };
        self.prov_ui.cli_env_editor = iced::widget::text_editor::Content::with_text(&cli_text);
        self.prov_ui.skip_env_editor = iced::widget::text_editor::Content::with_text(&skip_text);
        self.prov_ui.cli_env_err = None;
        self.prov_ui.skip_env_err = None;
    }

    pub(crate) fn update_settings(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ProvSelect(p) => {
                self.prov_ui.selected = p;
                self.prov_ui.draft = None;
                self.sync_prov_editors();
            }
            Message::ProvEdit(f, s) => {
                let sel = self.prov_ui.selected;
                if let Some(cur) = self.provider(sel).map(|p| p.cfg.clone()) {
                    let d = self.prov_ui.draft.get_or_insert(cur);
                    match f {
                        ProvField::Command => d.command = s,
                        ProvField::Flag => d.skip_flag = s,
                        ProvField::Model => {
                            d.default_model = s;
                            d.default_model_explicit = true;
                        }
                        ProvField::ModelArgs => d.model_args = s,
                        ProvField::ExtraArgs => d.extra_args = s,
                        ProvField::LoginCommand => d.login_command = s,
                        ProvField::MidTurn => {
                            d.mid_turn = if s == "join" {
                                MidTurn::Join
                            } else {
                                MidTurn::Interrupt
                            }
                        }
                        ProvField::SendKey => d.send_key = s,
                        ProvField::CancelKey => d.cancel_key = s,
                        ProvField::SkillsDir => d.skills_dir = s,
                    }
                }
            }
            Message::ProvEnvEdit(kind, action) => {
                let is_edit = matches!(action, iced::widget::text_editor::Action::Edit(_));
                let text = match kind {
                    ProvEnvKind::Cli => {
                        self.prov_ui.cli_env_editor.perform(action);
                        self.prov_ui.cli_env_editor.text()
                    }
                    ProvEnvKind::Skip => {
                        self.prov_ui.skip_env_editor.perform(action);
                        self.prov_ui.skip_env_editor.text()
                    }
                };
                if is_edit {
                    let sel = self.prov_ui.selected;
                    match parse_env_lines(&text) {
                        Ok(map) => {
                            match kind {
                                ProvEnvKind::Cli => self.prov_ui.cli_env_err = None,
                                ProvEnvKind::Skip => self.prov_ui.skip_env_err = None,
                            }
                            if let Some(cur) = self.provider(sel).map(|p| p.cfg.clone()) {
                                let unchanged = match kind {
                                    ProvEnvKind::Cli => cur.cli_env == map,
                                    ProvEnvKind::Skip => cur.skip_env == map,
                                };
                                if self.prov_ui.draft.is_some() || !unchanged {
                                    let d = self.prov_ui.draft.get_or_insert(cur);
                                    match kind {
                                        ProvEnvKind::Cli => d.cli_env = map,
                                        ProvEnvKind::Skip => d.skip_env = map,
                                    }
                                }
                            }
                        }
                        Err(err) => match kind {
                            ProvEnvKind::Cli => self.prov_ui.cli_env_err = Some(err),
                            ProvEnvKind::Skip => self.prov_ui.skip_env_err = Some(err),
                        },
                    }
                }
            }
            Message::ProvSave => {
                if self.prov_ui.cli_env_err.is_none() && self.prov_ui.skip_env_err.is_none() {
                    if let Some(d) = self.prov_ui.draft.take() {
                        self.backend.provider_cmd(ProviderCmd::Save(d));
                    }
                    self.sync_prov_editors();
                }
            }
            Message::ProvDiscard => {
                self.prov_ui.draft = None;
                self.sync_prov_editors();
            }
            Message::ProvReset => {
                self.prov_ui.draft = None;
                self.backend
                    .provider_cmd(ProviderCmd::Reset(self.prov_ui.selected));
                self.sync_prov_editors();
            }
            Message::TrustFolders(on) => {
                self.trust_folders = on;
                self.backend.set_trust_folders(on);
            }
            Message::QueueContinueOnFailure(on) => {
                self.queue_continue_on_failure = on;
                self.backend.set_queue_continue_on_failure(on);
            }
            Message::SetAutoSleep(minutes) => {
                self.guard_ui.sleep_custom = false;
                self.guard_ui.sleep_custom_draft.clear();
                self.send(EngineCommand::SetAutoSleep(minutes));
            }
            Message::AutoSleepDraft(s) => {
                self.guard_ui.sleep_custom = true;
                self.guard_ui.sleep_custom_draft = s;
            }
            Message::AutoSleepCommit => {
                if let Ok(m) = self.guard_ui.sleep_custom_draft.trim().parse::<u32>() {
                    let clamped = m.clamp(1, 480);
                    self.guard_ui.sleep_custom = true;
                    self.guard_ui.sleep_custom_draft = clamped.to_string();
                    self.send(EngineCommand::SetAutoSleep(clamped));
                }
            }
            Message::SetSleepBackgroundTabs(on) => {
                self.sleep_background_tabs_on_start = on;
                self.backend.set_sleep_background_tabs(on);
            }
            Message::Prov(c) => self.backend.provider_cmd(c),
            Message::SkipToggle(p, model, on) => {
                self.backend.set_skip_permission(p, &model, on);
                self.skip = self.backend.skip_settings();
                self.prov_ui.skip_note = true;
            }
            Message::SkipAll(p, on) => {
                let rows = self
                    .provider(p)
                    .map(|i| screens::skip::rows_for(self, i))
                    .unwrap_or_default();
                for m in rows {
                    self.backend.set_skip_permission(p, &m, on);
                }
                self.skip = self.backend.skip_settings();
                self.prov_ui.skip_note = true;
            }
            Message::IgnoreLimitToggle(p, model, on) => {
                self.backend.set_ignore_limit(p, &model, on);
                self.ignore_limit = self.backend.ignore_limit_settings();
            }
            Message::SetTempsAllowed(on) => {
                if let Some(f) = &self.floor {
                    let cap = f.temps.cap;
                    self.send(EngineCommand::SetTemps {
                        enabled: on,
                        max: cap,
                    });
                }
            }
            Message::CapStep(d) => {
                if let Some(f) = &self.floor {
                    let cap = (f.temps.cap as i32 + d).clamp(1, MAX_TEMPS_CAP as i32) as u32;
                    let allowed = f.temps.allowed;
                    self.send(EngineCommand::SetTemps {
                        enabled: allowed,
                        max: cap,
                    });
                }
            }
            Message::StartHeld(id) => self.send(EngineCommand::StartHeld(id)),
            Message::DiscardHeld(id) => self.send(EngineCommand::DiscardHeld(id)),
            _ => {}
        }
        Task::none()
    }
}
