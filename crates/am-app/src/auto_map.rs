//! The engine's automation views to the UI's (plan-m8.md M8-F01), and the UI's forms to the
//! engine's commands. The one place that knows the shape of `am_engine::AutomationsEvent`;
//! called from `engine_backend.rs` and, for the commands, from the update code and the demo.

use am_core::appstate::ApprovalSetting;
use am_core::automation::{Mission, Webhook};
use am_engine::approval::{ApprovalEntry, EntryKind};
use am_engine::automations::{AutomationsEvent, MissionSave};
use am_engine::webhook_server::ListenerState;
use am_engine::webhooks::WebhookSave;
use am_engine::EngineCommand;

use crate::automations::*;

fn wait_kind(k: EntryKind) -> WaitKind {
    match k {
        EntryKind::MissionAdd => WaitKind::MissionAdd,
        EntryKind::MissionEdit => WaitKind::MissionEdit,
        EntryKind::WebhookAdd => WaitKind::WebhookAdd,
        EntryKind::WebhookEdit => WaitKind::WebhookEdit,
        EntryKind::Hold => WaitKind::Hold,
    }
}

fn wait_row(e: &ApprovalEntry) -> WaitRow {
    WaitRow {
        card: e.card.clone(),
        kind: wait_kind(e.kind),
        target: e.target.clone(),
    }
}

/// The name inside the leading `[mission NAME]` or `[webhook NAME]` of an automation's queue
/// text, so a queue row can say which automation it came from (F10.1a, F10.6a).
pub fn automation_name(text: &str) -> Option<String> {
    let rest = text.strip_prefix('[')?;
    let (head, _) = rest.split_once(']')?;
    let name = head
        .strip_prefix("mission ")
        .or_else(|| head.strip_prefix("webhook "))?;
    Some(name.trim().to_owned()).filter(|n| !n.is_empty())
}

pub fn data(ev: &AutomationsEvent) -> AutoData {
    AutoData {
        loaded: true,
        missions: ev.view.missions.clone(),
        webhooks: ev.view.webhooks.clone(),
        waiting: ev.waiting.iter().map(wait_row).collect(),
        ask_first: ev.view.approval == ApprovalSetting::Ask,
        pending_count: ev.view.pending_count,
        waiting_count: ev.view.waiting_count,
    }
}

pub fn secrets(ev: &AutomationsEvent) -> Vec<SecretRow> {
    ev.secrets
        .secrets
        .iter()
        .map(|s| SecretRow {
            name: s.name.clone(),
            warning: s.warning.clone(),
        })
        .collect()
}

pub fn listener(l: &ListenerState) -> Listener {
    match l {
        ListenerState::Off => Listener::Off,
        ListenerState::Listening { port } => Listener::Listening(*port),
        ListenerState::Failed { port, reason } => Listener::Failed {
            port: *port,
            reason: reason.clone(),
        },
    }
}

// ---- commands ----------------------------------------------------------------------------

pub fn mission_save(f: &MissionForm) -> Result<EngineCommand, String> {
    Ok(EngineCommand::MissionSave(MissionSave {
        id: f.id.clone(),
        label: f.label.trim().to_owned(),
        to: f.to.clone(),
        body: f.body.text().trim().to_owned(),
        schedule: f.schedule()?,
        enabled: f.enabled,
    }))
}

/// A switch press: the same mission with `enabled` flipped.
pub fn mission_toggle(m: &Mission) -> EngineCommand {
    EngineCommand::MissionSave(MissionSave {
        id: Some(m.id.clone()),
        label: m.label.clone(),
        to: m.to.clone(),
        body: m.body.clone(),
        schedule: m.schedule.clone(),
        enabled: !m.enabled,
    })
}

pub fn webhook_save(f: &WebhookForm) -> EngineCommand {
    EngineCommand::WebhookSave(WebhookSave {
        id: f.id.clone(),
        name: f.name.trim().to_owned(),
        description: f.description.trim().to_owned(),
        to: f.to.clone(),
        prompt: f.prompt.text().trim().to_owned(),
        auth: f.auth,
        hold: f.hold,
        enabled: f.enabled,
    })
}

pub fn webhook_toggle(w: &Webhook) -> EngineCommand {
    EngineCommand::WebhookSave(WebhookSave {
        id: Some(w.id.clone()),
        name: w.name.clone(),
        description: w.description.clone(),
        to: w.to.clone(),
        prompt: w.prompt.clone(),
        auth: w.auth,
        hold: w.hold,
        enabled: !w.enabled,
    })
}

pub fn approval(ask_first: bool) -> EngineCommand {
    EngineCommand::SetAutomationApproval(if ask_first {
        ApprovalSetting::Ask
    } else {
        ApprovalSetting::None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mission_form_becomes_a_save_command() {
        let mut f = MissionForm::new("lead");
        f.label = " Standup ".into();
        f.body = iced::widget::text_editor::Content::with_text("Ask everyone");
        match mission_save(&f).unwrap() {
            EngineCommand::MissionSave(s) => {
                assert_eq!(s.label, "Standup");
                assert_eq!(s.body, "Ask everyone");
                assert!(s.id.is_none());
            }
            _ => panic!("wrong command"),
        }
    }

    #[test]
    fn a_queue_row_names_its_automation() {
        assert_eq!(
            automation_name("[mission Board update] Run it").as_deref(),
            Some("Board update")
        );
        assert_eq!(
            automation_name(
                "[webhook Support desk] card INV-4
x"
            )
            .as_deref(),
            Some("Support desk")
        );
        assert_eq!(automation_name("hello [mission x]"), None);
        assert_eq!(automation_name("[note] hi"), None);
    }

    #[test]
    fn a_bad_schedule_makes_no_command() {
        let mut f = MissionForm::new("lead");
        f.every = "5".into();
        f.unit = "minutes".into();
        assert!(mission_save(&f).is_err());
    }

    #[test]
    fn the_listener_state_maps_one_to_one() {
        assert_eq!(
            listener(&ListenerState::Listening { port: 4319 }),
            Listener::Listening(4319)
        );
        assert!(matches!(
            listener(&ListenerState::Failed {
                port: 80,
                reason: "in use".into()
            }),
            Listener::Failed { port: 80, .. }
        ));
    }
}
