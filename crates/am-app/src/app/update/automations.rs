//! Automations and Connections actions (plan-m8.md M8-F01 to M8-F04; criteria F10.1c, F10.3a,
//! F10.4b, F10.5f, F10.6b to F10.6d). State is `App::auto`; the engine's answers arrive as
//! `EngineEvent::Automations` and `EngineEvent::WebhookSecret`. The UI changes nothing itself: it
//! sends a command and shows the view the engine sends back.
#![allow(unused_imports)]

use std::time::Instant;

use iced::Task;

use crate::app::*;
use crate::auto_map;
use crate::automations::*;
use crate::bridge::EngineCommand;
use crate::model::*;
use am_engine::Redacted;

impl App {
    /// Data of the front floor (empty until the first event).
    pub fn auto_data(&self) -> Option<&AutoData> {
        self.active_floor_id().and_then(|f| self.auto.data.get(&f))
    }

    /// Pending missions and entries waiting for the user: the count on the sidebar row.
    pub fn auto_attention(&self) -> usize {
        self.auto_data()
            .map_or(0, |d| d.pending_count + d.waiting_count)
    }

    /// Who a mission or webhook can send to: the orchestrator, live agents, a new temp.
    pub fn auto_targets(&self) -> Vec<String> {
        let mut v = vec!["lead".to_owned()];
        if let Some(f) = &self.floor {
            for a in &f.agents {
                if a.state != AgentState::Archived && a.id != "lead" && a.kind != AgentKind::Temp {
                    v.push(a.id.clone());
                }
            }
        }
        v.push("temp".to_owned());
        v
    }

    pub(crate) fn apply_automations(
        &mut self,
        floor: FloorId,
        data: AutoData,
        secrets: Vec<SecretRow>,
    ) {
        self.auto.data.insert(floor, data);
        self.auto.conn.secrets = secrets;
    }

    /// The answer to Reveal. Kept only while the dialog is open, for 30 seconds.
    pub(crate) fn apply_webhook_secret(&mut self, floor: FloorId, id: String, value: Secret) {
        if Some(floor) != self.active_floor_id()
            || !matches!(&self.auto.ui.dialog, Some(Dialog::Reveal { id: d }) if *d == id)
        {
            return;
        }
        self.auto.ui.revealed = Some(Revealed {
            id,
            value: value.0,
            until: Instant::now() + REVEAL_FOR,
        });
    }

    /// Each tick: ask a new floor for its first view, follow the listener, expire a revealed secret.
    pub(crate) fn auto_tick(&mut self) {
        if let Some(f) = self.active_floor_id() {
            if self.tabs.get(self.active).is_some_and(|t| t.ready) && self.auto.requested.insert(f)
            {
                self.send(EngineCommand::ReadAutomations);
            }
        }
        self.auto.ui.expire();
        if self.ticks % 15 == 0 {
            let (l, p) = self.backend.listener();
            let first = self.auto.ui.port_text.is_empty();
            if self.auto.conn.listener != l || self.auto.conn.port != p || first {
                let was = self.auto.conn.port.to_string();
                self.auto.conn.listener = l;
                self.auto.conn.port = p;
                if first || self.auto.ui.port_text == was {
                    self.auto.ui.port_text = p.to_string();
                }
            }
        }
    }

    fn auto_close(&mut self) {
        self.auto.ui.dialog = None;
        self.auto.ui.revealed = None;
    }

    pub(crate) fn update_auto(&mut self, m: AutoMsg) -> Task<Message> {
        self.auto.ui.notice = None;
        match m {
            AutoMsg::Tab(t) => {
                self.auto.ui.tab = t;
                self.auto.ui.selected = None;
            }
            AutoMsg::Select(s) => self.auto.ui.selected = s,
            AutoMsg::SetApproval(ask) => self.send(auto_map::approval(ask)),
            AutoMsg::NewMission => {
                self.auto.ui.dialog = Some(Dialog::Mission(Box::new(MissionForm::new("lead"))));
            }
            AutoMsg::EditMission(id) => {
                if let Some(m) = self
                    .auto_data()
                    .and_then(|d| d.missions.iter().find(|m| m.id == id))
                {
                    let f = MissionForm::from(m);
                    self.auto.ui.dialog = Some(Dialog::Mission(Box::new(f)));
                }
            }
            AutoMsg::RunNow(id) => self.send(EngineCommand::MissionRunNow(id)),
            AutoMsg::Skip(id) => self.send(EngineCommand::MissionSkip(id)),
            AutoMsg::RunAllPending => {
                for id in self.pending_ids() {
                    self.send(EngineCommand::MissionRunNow(id));
                }
            }
            AutoMsg::SkipAllPending => {
                for id in self.pending_ids() {
                    self.send(EngineCommand::MissionSkip(id));
                }
            }
            AutoMsg::Toggle(id) => {
                let cmd = self
                    .auto_data()
                    .and_then(|d| d.missions.iter().find(|m| m.id == id))
                    .map(auto_map::mission_toggle);
                if let Some(c) = cmd {
                    self.send(c);
                }
            }
            AutoMsg::ToggleWebhook(id) => {
                let cmd = self
                    .auto_data()
                    .and_then(|d| d.webhooks.iter().find(|w| w.id == id))
                    .map(auto_map::webhook_toggle);
                if let Some(c) = cmd {
                    self.send(c);
                }
            }
            AutoMsg::NewWebhook => {
                self.auto.ui.dialog = Some(Dialog::Webhook(Box::new(WebhookForm::new("lead"))));
            }
            AutoMsg::EditWebhook(id) => {
                if let Some(w) = self
                    .auto_data()
                    .and_then(|d| d.webhooks.iter().find(|w| w.id == id))
                {
                    let f = WebhookForm::from(w);
                    self.auto.ui.dialog = Some(Dialog::Webhook(Box::new(f)));
                }
            }
            AutoMsg::CopyUrl(id) => {
                let url = webhook_url(self.auto.conn.port, &id);
                self.auto.ui.notice = Some("Address copied.".into());
                return iced::clipboard::write(url);
            }
            AutoMsg::Reveal(id) => {
                self.auto.ui.revealed = None;
                self.auto.ui.dialog = Some(Dialog::Reveal { id: id.clone() });
                self.send(EngineCommand::WebhookReveal(id));
            }
            AutoMsg::CopySecret => {
                if let Some(r) = &self.auto.ui.revealed {
                    return iced::clipboard::write(r.value.clone());
                }
            }
            AutoMsg::RemoveAsk(id) => {
                let is_mission = self
                    .auto_data()
                    .is_some_and(|d| d.missions.iter().any(|m| m.id == id));
                self.auto.ui.dialog = Some(if is_mission {
                    Dialog::RemoveMission(id)
                } else {
                    Dialog::RemoveWebhook(id)
                });
            }
            AutoMsg::RotateAsk(id) => self.auto.ui.dialog = Some(Dialog::RotateWebhook(id)),
            AutoMsg::Confirm => self.auto_confirm(),
            AutoMsg::Close => self.auto_close(),
            AutoMsg::FSave => self.auto_save(),
            AutoMsg::SecretAdd => self.auto.ui.dialog = Some(Dialog::Secret(SecretForm::default())),
            AutoMsg::SecretReplace(name) => {
                self.auto.ui.dialog = Some(Dialog::Secret(SecretForm {
                    replace: true,
                    name,
                    ..Default::default()
                }));
            }
            AutoMsg::SecretDeleteAsk(n) => self.auto.ui.dialog = Some(Dialog::DeleteSecret(n)),
            AutoMsg::PortText(s) => {
                self.auto.ui.port_text = s;
                self.auto.ui.port_error = None;
            }
            AutoMsg::PortApply => match check_port(&self.auto.ui.port_text) {
                Ok(p) => {
                    self.auto.ui.port_error = None;
                    self.backend.set_webhook_port(p);
                    self.auto.conn.port = p;
                    self.auto.ui.notice =
                        Some(format!("Port {p} saved. The listener restarts on it."));
                }
                Err(e) => self.auto.ui.port_error = Some(e),
            },
            other => self.auto_form_field(other),
        }
        Task::none()
    }

    fn pending_ids(&self) -> Vec<String> {
        self.auto_data()
            .map(|d| {
                d.missions
                    .iter()
                    .filter(|m| m.pending.is_some())
                    .map(|m| m.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Field edits of the open form.
    fn auto_form_field(&mut self, m: AutoMsg) {
        match (&mut self.auto.ui.dialog, m) {
            (Some(Dialog::Mission(f)), AutoMsg::FLabel(s)) => f.label = s,
            (Some(Dialog::Mission(f)), AutoMsg::FTo(s)) => f.to = s,
            (Some(Dialog::Mission(f)), AutoMsg::FBody(a)) => f.body.perform(a),
            (Some(Dialog::Mission(f)), AutoMsg::FKind(k)) => f.kind = k,
            (Some(Dialog::Mission(f)), AutoMsg::FEvery(s)) => f.every = s,
            (Some(Dialog::Mission(f)), AutoMsg::FUnit(s)) => f.unit = s,
            (Some(Dialog::Mission(f)), AutoMsg::FDay(i)) => {
                if let Some(d) = f.days.get_mut(i) {
                    *d = !*d;
                }
            }
            (Some(Dialog::Mission(f)), AutoMsg::FTime(s)) => f.time = s,
            (Some(Dialog::Mission(f)), AutoMsg::FEnabled(b)) => f.enabled = b,
            (Some(Dialog::Webhook(f)), AutoMsg::FLabel(s)) => f.name = s,
            (Some(Dialog::Webhook(f)), AutoMsg::FDescription(s)) => f.description = s,
            (Some(Dialog::Webhook(f)), AutoMsg::FTo(s)) => f.to = s,
            (Some(Dialog::Webhook(f)), AutoMsg::FBody(a)) => f.prompt.perform(a),
            (Some(Dialog::Webhook(f)), AutoMsg::FAuth(a)) => f.auth = a,
            (Some(Dialog::Webhook(f)), AutoMsg::FHold(b)) => f.hold = b,
            (Some(Dialog::Webhook(f)), AutoMsg::FEnabled(b)) => f.enabled = b,
            (Some(Dialog::Secret(f)), AutoMsg::SecretName(s)) if !f.replace => f.name = s,
            (Some(Dialog::Secret(f)), AutoMsg::SecretValue(s)) => f.value = s,
            _ => {}
        }
    }

    /// Save of the open form: shows its errors first, sends the command when it is valid.
    fn auto_save(&mut self) {
        let cmd = match &mut self.auto.ui.dialog {
            Some(Dialog::Mission(f)) => {
                f.tried = true;
                if !f.valid() {
                    return;
                }
                match auto_map::mission_save(f) {
                    Ok(c) => c,
                    Err(_) => return,
                }
            }
            Some(Dialog::Webhook(f)) => {
                f.tried = true;
                if !f.valid() {
                    return;
                }
                auto_map::webhook_save(f)
            }
            Some(Dialog::Secret(f)) => {
                f.tried = true;
                if !f.valid() {
                    return;
                }
                EngineCommand::SecretSave {
                    name: f.name.clone(),
                    value: Redacted(std::mem::take(&mut f.value)),
                }
            }
            _ => return,
        };
        self.auto.ui.dialog = None;
        self.send(cmd);
    }

    fn auto_confirm(&mut self) {
        match self.auto.ui.dialog.take() {
            Some(Dialog::RemoveMission(id)) => {
                if self.auto.ui.selected.as_ref() == Some(&id) {
                    self.auto.ui.selected = None;
                }
                self.send(EngineCommand::MissionRemove(id));
            }
            Some(Dialog::RemoveWebhook(id)) => {
                if self.auto.ui.selected.as_ref() == Some(&id) {
                    self.auto.ui.selected = None;
                }
                self.send(EngineCommand::WebhookRemove(id));
            }
            Some(Dialog::RotateWebhook(id)) => {
                // The new secret is shown at once: the old one has stopped working.
                self.send(EngineCommand::WebhookRotate(id.clone()));
                self.auto.ui.revealed = None;
                self.auto.ui.dialog = Some(Dialog::Reveal { id: id.clone() });
                self.send(EngineCommand::WebhookReveal(id));
            }
            Some(Dialog::DeleteSecret(n)) => self.send(EngineCommand::SecretDelete(n)),
            other => self.auto.ui.dialog = other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let (app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
        app
    }

    fn open_floor(app: &mut App) {
        let _ = app.update(Message::OpenFolderGo(std::env::temp_dir()));
    }

    #[test]
    fn closing_the_reveal_dialog_forgets_the_secret() {
        let mut a = app();
        a.auto.ui.dialog = Some(Dialog::Reveal { id: "wh_1".into() });
        a.auto.ui.revealed = Some(Revealed {
            id: "wh_1".into(),
            value: "s3cret".into(),
            until: Instant::now() + REVEAL_FOR,
        });
        let _ = a.update_auto(AutoMsg::Close);
        assert!(a.auto.ui.revealed.is_none() && a.auto.ui.dialog.is_none());
    }

    #[test]
    fn a_secret_that_arrives_for_another_dialog_is_dropped() {
        let mut a = app();
        a.apply_webhook_secret(1, "wh_1".into(), Secret("x".into()));
        assert!(a.auto.ui.revealed.is_none());
    }

    #[test]
    fn the_port_box_refuses_80_and_keeps_the_error_until_edited() {
        let mut a = app();
        let _ = a.update_auto(AutoMsg::PortText("80".into()));
        let _ = a.update_auto(AutoMsg::PortApply);
        assert!(a.auto.ui.port_error.is_some());
        let _ = a.update_auto(AutoMsg::PortText("4400".into()));
        assert!(a.auto.ui.port_error.is_none());
        let _ = a.update_auto(AutoMsg::PortApply);
        assert!(a.auto.ui.port_error.is_none());
        assert_eq!(a.auto.conn.port, 4400);
    }

    #[test]
    fn saving_an_invalid_mission_form_keeps_the_dialog_and_shows_errors() {
        let mut a = app();
        let _ = a.update_auto(AutoMsg::NewMission);
        let _ = a.update_auto(AutoMsg::FSave);
        match &a.auto.ui.dialog {
            Some(Dialog::Mission(f)) => assert!(f.tried && f.label_error().is_some()),
            _ => panic!("the form closed"),
        }
    }

    #[test]
    fn a_saved_secret_closes_the_form_and_no_value_stays_behind() {
        let mut a = app();
        let _ = a.update_auto(AutoMsg::SecretAdd);
        let _ = a.update_auto(AutoMsg::SecretName("MY_TOKEN".into()));
        let _ = a.update_auto(AutoMsg::SecretValue("a-long-enough-secret".into()));
        let _ = a.update_auto(AutoMsg::FSave);
        assert!(a.auto.ui.dialog.is_none());
    }

    #[test]
    fn the_demo_floor_answers_with_missions_and_the_form_adds_one() {
        let mut a = app();
        open_floor(&mut a);
        for _ in 0..40 {
            let _ = a.update(Message::Tick);
        }
        let n = a.auto_data().map(|d| d.missions.len());
        assert!(n.is_some_and(|n| n >= 4), "demo missions arrived: {n:?}");
        let _ = a.update_auto(AutoMsg::NewMission);
        let _ = a.update_auto(AutoMsg::FLabel("Nightly".into()));
        let _ = a.update_auto(AutoMsg::FBody(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Paste(std::sync::Arc::new("Do the thing".into())),
        )));
        let _ = a.update_auto(AutoMsg::FSave);
        for _ in 0..5 {
            let _ = a.update(Message::Tick);
        }
        let d = a.auto_data().unwrap();
        assert!(d.missions.iter().any(|m| m.label == "Nightly"));
    }
}
