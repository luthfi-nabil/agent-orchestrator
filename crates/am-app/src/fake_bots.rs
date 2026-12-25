//! The demo has one desktop on the UI thread, shared by all demo tabs.
use crate::bridge::*;
use crate::fake::FakeBackend;
use std::cell::RefCell;

thread_local! {
    static DESKTOP: RefCell<DemoBots> = RefCell::new(DemoBots::default());
}

pub fn reset() {
    DESKTOP.with_borrow_mut(|demo| *demo = DemoBots::new());
}

impl BotBackend for FakeBackend {
    fn bot_command(&mut self, command: BotCommand) -> Result<(), Busy> {
        DESKTOP.with_borrow_mut(|demo| demo.command(command))
    }

    fn bot_events(&mut self) -> Vec<BotEvent> {
        DESKTOP.with_borrow_mut(|demo| std::mem::take(&mut demo.pending))
    }
}

#[derive(Default)]
struct DemoBots {
    view: ConnectionsView,
    pending: Vec<BotEvent>,
}

impl DemoBots {
    fn new() -> Self {
        let mut view = ConnectionsView {
            projects: vec![ProjectRef {
                opaque_id: "demo".into(),
                label: "Demo project".into(),
            }],
            grants: vec![Grant {
                id: "g1".into(),
                platform: Platform::Telegram,
                identity: Principal::Username("demo_reader".into()),
                access: Access::View,
                projects: vec!["demo".into()],
                all: false,
                bound_id: None,
            }],
            candidates: vec![Candidate {
                platform: Platform::Telegram,
                id: "g1".into(),
                observed_id: "42".into(),
                expires: chrono::Utc::now().timestamp() + 300,
            }],
            attempts: vec![Attempt {
                platform: Platform::Discord,
                id: "123".into(),
                time: chrono::Utc::now().timestamp(),
                reason: "Not authorized".into(),
            }],
            audit: vec![BotAudit {
                platform: Platform::Discord,
                sender_id: "123".into(),
                time: chrono::Utc::now().timestamp(),
                verb: BotVerb::Usage,
                outcome: BotOutcome::Rejected,
                reason: "unauthorized".into(),
                project_id: None,
                agent_id: None,
                item_id: None,
            }],
            ..Default::default()
        };
        view.audit.insert(
            0,
            BotAudit {
                platform: Platform::Telegram,
                sender_id: "72".into(),
                time: chrono::Utc::now().timestamp() - 180,
                verb: BotVerb::Send,
                outcome: BotOutcome::Delivered,
                reason: "hook".into(),
                project_id: Some("demo".into()),
                agent_id: Some("api-dev".into()),
                item_id: Some("h4".into()),
            },
        );
        view.cards[0].configured = true;
        view.cards[0].identity = Some("Demo Telegram".into());
        Self {
            pending: vec![BotEvent::Snapshot(view.clone())],
            view,
        }
    }

    fn command(&mut self, command: BotCommand) -> Result<(), Busy> {
        if self.pending.len() > 126 {
            return Err(Busy);
        }
        let request_id = command.request_id();
        if command
            .expected_revision()
            .is_some_and(|r| r != self.view.revision)
        {
            self.pending.push(BotEvent::Refused {
                request_id,
                reason: "Settings changed. Refresh and try again.".into(),
            });
            return Ok(());
        }
        match command {
            BotCommand::Refresh { .. } => {}
            BotCommand::Test {
                platform,
                credentials,
                ..
            } => {
                let saved = self
                    .view
                    .cards
                    .iter()
                    .any(|c| c.platform == platform && c.configured);
                let result = if platform == Platform::Slack
                    && credentials
                        .as_ref()
                        .is_some_and(|c| c.token.expose() == "demo-scope")
                {
                    Err("Missing scope: im:read. Reinstall the app.".into())
                } else if credentials.is_some() || saved {
                    Ok(format!("Demo {}", platform.label()))
                } else {
                    Err("Missing credentials".into())
                };
                self.pending.push(BotEvent::TestResult {
                    request_id,
                    platform,
                    result,
                });
                return Ok(());
            }
            action => match self.apply(action) {
                Ok(()) => {
                    self.view.revision += 1;
                    self.pending.push(BotEvent::Applied { request_id });
                }
                Err(reason) => {
                    self.pending.push(BotEvent::Refused {
                        request_id,
                        reason: reason.into(),
                    });
                    return Ok(());
                }
            },
        }
        self.pending.push(BotEvent::Snapshot(self.view.clone()));
        Ok(())
    }

    fn card(&mut self, platform: Platform) -> &mut CardView {
        self.view
            .cards
            .iter_mut()
            .find(|c| c.platform == platform)
            .unwrap()
    }

    fn apply(&mut self, action: BotCommand) -> Result<(), &'static str> {
        match action {
            BotCommand::Replace { platform, .. } => {
                let card = self.card(platform);
                card.configured = true;
                card.identity = Some(format!("Demo {}", platform.label()));
            }
            BotCommand::Enable {
                platform, enabled, ..
            } => {
                let card = self.card(platform);
                if enabled && !card.configured {
                    return Err("Missing credentials");
                }
                card.enabled = enabled;
                card.state = if enabled {
                    BotState::Connected
                } else {
                    BotState::Off
                };
            }
            BotCommand::DisableAll { .. } => {
                for card in &mut self.view.cards {
                    card.enabled = false;
                    card.state = BotState::Off;
                }
            }
            BotCommand::Remove { platform, .. } => {
                let card = self.card(platform);
                card.enabled = false;
                card.configured = false;
                card.identity = None;
                card.state = BotState::Off;
                self.view.grants.retain(|g| g.platform != platform);
                self.view.candidates.retain(|c| c.platform != platform);
            }
            BotCommand::SaveGrant {
                mut grant,
                risk_ack,
                ..
            } => {
                if grant.access == Access::Operator
                    && !risk_ack
                    && !self
                        .view
                        .grants
                        .iter()
                        .any(|g| g.access == Access::Operator)
                {
                    return Err("Acknowledge operator access");
                }
                if matches!(grant.identity, Principal::Phone(_)) {
                    if grant.platform != Platform::Telegram {
                        return Err("Telegram only");
                    }
                    grant.identity = Principal::Phone("••••".into());
                }
                if grant.id.is_empty() {
                    grant.id = format!("demo-{}", self.view.revision);
                }
                self.view.grants.retain(|g| g.id != grant.id);
                self.view.grants.push(grant);
            }
            BotCommand::RemoveGrant { id, .. } => {
                self.view.grants.retain(|g| g.id != id);
                self.view.candidates.retain(|c| c.id != id);
            }
            BotCommand::ConfirmBinding {
                id,
                observed_id,
                platform,
                ..
            } => {
                if !self.view.candidates.iter().any(|c| {
                    c.platform == platform
                        && c.id == id
                        && c.observed_id == observed_id
                        && c.expires > chrono::Utc::now().timestamp()
                }) {
                    return Err("Binding unavailable");
                }
                let grant = self
                    .view
                    .grants
                    .iter_mut()
                    .find(|g| g.id == id && g.platform == platform)
                    .ok_or("Grant unavailable")?;
                if grant.bound_id.is_some() {
                    return Err("ID mismatch");
                }
                grant.bound_id = Some(observed_id);
                self.view.candidates.retain(|c| c.id != id);
            }
            BotCommand::RejectBinding { id, .. } => self.view.candidates.retain(|c| c.id != id),
            BotCommand::Test { .. } | BotCommand::Refresh { .. } => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_without_tabs_can_test_and_toggle() {
        reset();
        let mut demo: Box<dyn Backend> = Box::new(FakeBackend::new());
        let platform = Platform::Telegram;
        assert!(
            matches!(demo.bot_events().as_slice(), [BotEvent::Snapshot(v)] if v.cards.len()==3 && v.cards.iter().all(|c| !c.enabled) && !v.audit.is_empty())
        );
        demo.bot_command(BotCommand::Test {
            request_id: 1,
            revision: 0,
            platform,
            credentials: None,
        })
        .unwrap();
        assert!(matches!(
            demo.bot_events().as_slice(),
            [BotEvent::TestResult { result: Ok(_), .. }]
        ));
        demo.bot_command(BotCommand::Enable {
            request_id: 2,
            revision: 0,
            platform,
            enabled: true,
        })
        .unwrap();
        assert!(
            matches!(demo.bot_events().as_slice(), [BotEvent::Applied { request_id:2 }, BotEvent::Snapshot(v)] if v.cards[0].state==BotState::Connected)
        );
        demo.bot_command(BotCommand::DisableAll {
            request_id: 3,
            revision: 1,
        })
        .unwrap();
        assert!(
            matches!(demo.bot_events().as_slice(), [_, BotEvent::Snapshot(v)] if v.cards.iter().all(|c| !c.enabled))
        );
        assert!(demo.bot_events().is_empty());
    }
}
