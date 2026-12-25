//! M28 AC-1.4?7. Stage, test, commit, purge. Tests cannot enable a card.
use super::{
    api::*,
    auth,
    commands::field,
    publish,
    service::Service,
    storage::*,
    transport::{self, Installation, Runner},
};
use std::sync::mpsc;

pub(super) struct Probe {
    request: u64,
    p: Platform,
    revision: u64,
    replace: bool,
    rx: mpsc::Receiver<(Credentials, Result<Installation>)>,
}
fn validate_identity(me: Installation, c: &Credentials) -> Result<Installation> {
    let reflected = |secret: &str| {
        me.id.contains(secret)
            || me.name.contains(secret)
            || me.scopes.iter().any(|s| s.contains(secret))
    };
    if me.id.is_empty()
        || me.id.len() > 160
        || reflected(c.token.expose())
        || c.app_token.as_ref().is_some_and(|t| reflected(t.expose()))
    {
        return Err("Invalid identity");
    }
    Ok(me)
}
fn validate(p: Platform, c: &Credentials) -> Result<()> {
    let valid = |s: &BotSecret| {
        !s.expose().is_empty()
            && s.expose().len() <= 2400
            && s.expose().bytes().all(|b| b.is_ascii_graphic())
    };
    if !valid(&c.token)
        || c.app_token.is_some() != (p == Platform::Slack)
        || c.app_token.as_ref().is_some_and(|s| !valid(s))
        || c.application_id.is_some() != (p == Platform::Discord)
        || c.application_id
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 24 || !s.bytes().all(|c| c.is_ascii_digit()))
    {
        return Err("Invalid credentials");
    }
    Ok(())
}
impl Service {
    pub fn reconnect(&mut self) {
        self.links.clear();
        self.locks.clear();
        self.backlog.clear();
        for p in Platform::ALL {
            self.card(p).state = BotState::Off;
            if self.state.card(p).enabled {
                self.card(p).state = match self.launch(p) {
                    Ok(()) => BotState::Connecting,
                    Err(reason) => BotState::Error {
                        reason: reason.into(),
                        retry_at: None,
                    },
                }
            }
        }
    }
    fn launch(&mut self, p: Platform) -> Result<()> {
        let c = self.state.card(p);
        let credentials = self.store.credentials(p, c)?;
        let dir = std::env::temp_dir().join("AgentMonitor-bot-locks");
        std::fs::create_dir_all(&dir).map_err(|_| BAD)?;
        let key = hash(format!("{}:{}", p.label(), c.installation).as_bytes());
        let lock = exclusive(&dir.join(key))?;
        let runner = Runner {
            platform: p,
            credentials,
            installation: c.installation.clone(),
            cursor: c.cursor,
            fence: self.lane.fence.clone(),
            epoch: self.epoch,
        };
        self.locks.insert(p, lock);
        self.links.insert(p, runner.spawn(&self.rt));
        Ok(())
    }
    pub(super) fn cleanup_error(&mut self, reason: &str) {
        for p in Platform::ALL {
            if self
                .state
                .cleanup
                .iter()
                .any(|v| v.starts_with(&format!("bot/{}/", p.label().to_ascii_lowercase())))
            {
                self.card(p).state = BotState::Error {
                    reason: reason.into(),
                    retry_at: None,
                };
            }
        }
    }
    pub fn clean(&mut self) -> Result<()> {
        while let Some(slot) = self.state.cleanup.last() {
            self.store.purge(slot)?;
            self.state.cleanup.pop();
            self.store.save(&self.state)?;
        }
        Ok(())
    }
    pub(super) fn stage(&mut self, p: Platform, c: Credentials, me: Installation) -> Result<()> {
        let slot = format!("bot/{}/{}", p.label().to_ascii_lowercase(), id());
        self.state.cleanup.push(slot.clone());
        self.store.save(&self.state)?;
        if let Err(e) = self.store.stage(&slot, &c) {
            self.clean()?;
            return Err(e);
        }
        let card = self.state.card(p);
        let enabled = card.enabled;
        let old = card.slot.take();
        if card.installation != me.id {
            *card = Card::default()
        }
        card.name = field(&me.name);
        card.scopes = me.scopes.iter().map(|x| field(x)).collect();
        card.installation = me.id;
        card.enabled = enabled;
        card.slot = Some(slot);
        card.application = c.application_id;
        self.state.cleanup.pop();
        self.state.cleanup.extend(old);
        Ok(())
    }
    fn probe(&mut self, p: Platform, request: u64, c: Credentials, replace: bool) -> Result<()> {
        validate(p, &c)?;
        if self.testing.iter().any(|t| t.p == p) {
            return Err("Test in progress");
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.rt.spawn(async move {
            let result = transport::test(p, &c)
                .await
                .map_err(|e| e.reason())
                .and_then(|me| validate_identity(me, &c));
            let _ = tx.try_send((c, result));
        });
        self.testing.push(Probe {
            request,
            p,
            revision: self.state.revision,
            replace,
            rx,
        });
        Ok(())
    }
    pub fn tests_ready(&mut self) -> Result<()> {
        for i in (0..self.testing.len()).rev() {
            let answer = match self.testing[i].rx.try_recv() {
                Ok((c, me)) => me.map(|m| (c, m)),
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(_) => Err("Test failed"),
            };
            let Probe {
                request,
                p,
                revision,
                replace,
                ..
            } = self.testing.swap_remove(i);
            let result = if self.current() && revision == self.state.revision {
                answer
            } else {
                Err("Configuration changed")
            };
            if replace {
                let outcome = result.and_then(|(c, me)| self.stage(p, c, me));
                self.finish(request, outcome)?;
            } else {
                publish(
                    &self.events,
                    BotEvent::TestResult {
                        request_id: request,
                        platform: p,
                        result: result.map(|(_, me)| field(&me.name)).map_err(str::to_owned),
                    },
                )
            }
        }
        Ok(())
    }
    pub fn command(&mut self, n: u64, c: BotCommand) -> Result<()> {
        use BotCommand::*;
        let request = c.request_id();
        if matches!(c, Refresh { .. }) {
            self.snapshot();
            return Ok(());
        }
        let safety = matches!(c, DisableAll { .. } | Enable { enabled: false, .. });
        if n != self.epoch {
            self.epoch = n;
            self.links.clear();
            self.locks.clear();
            self.backlog.clear();
        }
        if !safety && c.expected_revision() != Some(self.state.revision) {
            self.reconnect();
            return self.reject(request, "Configuration changed");
        }
        match c {
            Test {
                platform,
                credentials,
                ..
            } => {
                let result = credentials
                    .map_or_else(
                        || self.store.credentials(platform, self.state.card(platform)),
                        Ok,
                    )
                    .and_then(|c| self.probe(platform, request, c, false));
                if let Err(e) = result {
                    publish(
                        &self.events,
                        BotEvent::TestResult {
                            request_id: request,
                            platform,
                            result: Err(e.into()),
                        },
                    )
                }
                Ok(())
            }
            Replace {
                platform,
                credentials,
                ..
            } => {
                if let Err(e) = self.probe(platform, request, credentials, true) {
                    self.reconnect();
                    return self.reject(request, e);
                }
                self.card(platform).state = BotState::Connecting;
                self.snapshot();
                Ok(())
            }
            _ => {
                let res = self.edit(c);
                self.finish(request, res)
            }
        }
    }
    fn edit(&mut self, cmd: BotCommand) -> Result<()> {
        use BotCommand::*;
        match cmd {
            Enable {
                platform, enabled, ..
            } => {
                let c = self.state.card(platform);
                if enabled {
                    self.store.credentials(platform, c)?;
                }
                c.enabled = enabled;
            }
            DisableAll { .. } => {
                for c in self.state.cards.values_mut() {
                    c.enabled = false
                }
            }
            Remove { platform, .. } => {
                if let Some(c) = self.state.cards.remove(platform.label()) {
                    self.state.cleanup.extend(c.slot)
                }
            }
            SaveGrant {
                grant, risk_ack, ..
            } => auth::save_rule(&mut self.state, &self.store, grant, risk_ack)?,
            RemoveGrant { platform, id, .. } => {
                let c = self.state.card(platform);
                let i = c
                    .grants
                    .iter()
                    .position(|r| r.id == id)
                    .ok_or("Unknown grant")?;
                c.grants.remove(i);
            }
            ConfirmBinding {
                platform,
                id,
                observed_id,
                ..
            } => self
                .pending
                .bind(self.state.card(platform), platform, &id, &observed_id, true)?,
            RejectBinding {
                platform,
                id,
                observed_id,
                ..
            } => self.pending.bind(
                self.state.card(platform),
                platform,
                &id,
                &observed_id,
                false,
            )?,
            _ => return Err("Invalid operation"),
        }
        Ok(())
    }
    fn reject(&mut self, request_id: u64, reason: &str) -> Result<()> {
        publish(
            &self.events,
            BotEvent::Refused {
                request_id,
                reason: reason.into(),
            },
        );
        self.snapshot();
        Ok(())
    }
    fn finish(&mut self, request_id: u64, result: Result<()>) -> Result<()> {
        if let Err(e) = result {
            self.reconnect();
            return self.reject(request_id, e);
        }
        self.pending = Default::default();
        self.answers.clear();
        self.state.revision += 1;
        for c in self.state.cards.values_mut() {
            for (sender, session) in &mut c.users {
                session.listing.clear();
                if !c.grants.iter().any(|g| {
                    g.bound.as_ref() == Some(sender)
                        && session.selected.as_ref().is_some_and(|key| g.allowed(key))
                }) {
                    session.selected = None;
                }
            }
            c.routes.retain(|_, r| {
                c.grants
                    .iter()
                    .any(|g| g.epoch == r.epoch && g.operator && g.allowed(&r.project))
            });
        }
        for p in Platform::ALL {
            self.audit(super::service::row(
                p,
                "desktop",
                BotVerb::Settings,
                BotOutcome::Accepted,
                "configuration saved",
            ))?;
        }
        self.store.save(&self.state)?;
        if let Err(reason) = self.clean() {
            self.reconnect();
            self.cleanup_error(reason);
            return self.reject(request_id, reason);
        }
        self.reconnect();
        self.snapshot();
        publish(&self.events, BotEvent::Applied { request_id });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_identity_rejects_reflected_token_and_app_token() {
        let creds = Credentials {
            token: BotSecret::new("xoxb-bot-secret".into()),
            app_token: Some(BotSecret::new("xapp-app-secret".into())),
            application_id: None,
        };
        let ok = || Installation {
            id: "T123".into(),
            name: "AgentBot".into(),
            scopes: vec!["commands".into()],
        };
        assert!(validate_identity(ok(), &creds).is_ok());

        for bad in [
            Installation {
                id: "xoxb-bot-secret".into(),
                ..ok()
            },
            Installation {
                name: "xapp-app-secret".into(),
                ..ok()
            },
            Installation {
                id: "id-with-xapp-app-secret-inside".into(),
                ..ok()
            },
            Installation {
                scopes: vec!["commands".into(), "leak:xapp-app-secret".into()],
                ..ok()
            },
        ] {
            assert_eq!(
                validate_identity(bad, &creds).err(),
                Some("Invalid identity")
            );
        }
    }
}
