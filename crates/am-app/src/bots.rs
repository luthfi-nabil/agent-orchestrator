//! M28 desktop-wide Connections state. Only the draft holds a secret, never a tab or undo record.
use crate::bridge::*;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Id,
    Username,
    Phone,
}

#[derive(Debug, Clone)]
pub enum Action {
    Refresh,
    DisableAll,
    Guide(Platform),
    Edit(Platform),
    Cancel,
    Token(Platform, bool, Arc<BotSecret>),
    Application(Platform, String),
    Store(Platform),
    Test(Platform),
    Enable(Platform, bool),
    Remove(Platform),
    ConfirmRemove(Platform),
    Access(Platform),
    Home,
    New(String),
    EditGrant(Grant),
    Kind(Kind),
    Identity(Arc<BotSecret>),
    Role(Access),
    Risk,
    All,
    Project(String),
    Save,
    Revoke(String),
    ConfirmRevoke(String),
    Bind(Candidate, bool),
    Audit(bool),
}

#[derive(Default)]
pub struct Draft {
    pub token: Option<Arc<BotSecret>>,
    pub app_token: Option<Arc<BotSecret>>,
    pub application_id: String,
}

fn take_secret(value: Option<Arc<BotSecret>>) -> Option<BotSecret> {
    value.map(|s| Arc::try_unwrap(s).unwrap_or_else(|s| BotSecret::new(s.expose().into())))
}

impl Draft {
    pub fn ready(&self, p: Platform) -> bool {
        self.token
            .as_ref()
            .is_some_and(|s| !s.expose().trim().is_empty())
            && (p != Platform::Slack
                || self
                    .app_token
                    .as_ref()
                    .is_some_and(|s| !s.expose().trim().is_empty()))
            && (p != Platform::Discord || !self.application_id.trim().is_empty())
    }

    fn submit(self, p: Platform) -> Option<Credentials> {
        self.ready(p).then(|| Credentials {
            token: take_secret(self.token).unwrap(),
            app_token: take_secret(self.app_token),
            application_id: (p == Platform::Discord).then(|| self.application_id.trim().into()),
        })
    }
}

#[derive(Default)]
pub struct Editor {
    pub original: Option<Grant>,
    pub kind: Kind,
    pub value: String,
    pub access: Access,
    pub all: bool,
    pub projects: Vec<String>,
    pub risk: bool,
    revision: u64,
}

impl Editor {
    fn edit(g: Grant, revision: u64) -> Self {
        let (kind, value) = match &g.identity {
            Principal::UserId(s) => (Kind::Id, s.clone()),
            Principal::Username(s) => (Kind::Username, s.clone()),
            Principal::Phone(_) => (Kind::Phone, String::new()),
        };
        Self {
            kind,
            value,
            access: g.access,
            projects: g.projects.clone(),
            all: g.all,
            original: Some(g),
            revision,
            risk: false,
        }
    }

    pub fn grant(&self, platform: Platform) -> Result<Grant, &'static str> {
        let value = self.value.trim();
        let identity = match self.kind {
            Kind::Phone if platform != Platform::Telegram => {
                return Err("Phone requires Telegram.")
            }
            Kind::Phone if value.is_empty() && self.original.is_some() => {
                self.original.as_ref().unwrap().identity.clone()
            }
            Kind::Phone
                if !value.starts_with('+')
                    || !(8..=16).contains(&value.len())
                    || !value[1..].bytes().all(|b| b.is_ascii_digit()) =>
            {
                return Err("Enter + and the international number, digits only.")
            }
            Kind::Phone => Principal::Phone(value.into()),
            _ if value.is_empty() || value.contains(char::is_whitespace) => {
                return Err("Enter a single ID or username.")
            }
            Kind::Id => Principal::UserId(value.into()),
            Kind::Username => Principal::Username(value.trim_start_matches('@').into()),
        };
        if self.access == Access::Operator && !self.risk {
            return Err("Acknowledge the operator risk before saving.");
        }
        Ok(Grant {
            id: self
                .original
                .as_ref()
                .map(|g| g.id.clone())
                .unwrap_or_default(),
            platform,
            identity,
            access: self.access,
            all: self.all,
            projects: if self.all {
                vec![]
            } else {
                self.projects.clone()
            },
            bound_id: self.original.as_ref().and_then(|g| g.bound_id.clone()),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Test(Platform),
    Store(Platform),
    Change,
    Access,
}

#[derive(Default)]
pub struct Bots {
    pub view: ConnectionsView,
    pub access: Option<Platform>,
    pub editor: Option<Editor>,
    pub guide: Option<Platform>,
    pub editing: Option<Platform>,
    pub draft: Draft,
    pub remove: Option<Platform>,
    pub revoke: Option<String>,
    pub notice: Option<String>,
    pub tests: std::collections::BTreeMap<Platform, Result<String, String>>,
    pub audit: bool,
    serial: u64,
    pending: Vec<(u64, Request)>,
}

impl Bots {
    pub fn header(&self) -> Option<String> {
        let mut enabled = 0;
        let mut connected = 0;
        let mut errors = 0;
        for card in &self.view.cards {
            if card.enabled {
                enabled += 1;
                match card.state {
                    BotState::Connected => connected += 1,
                    BotState::Error { .. } => errors += 1,
                    _ => {}
                }
            }
        }
        if enabled == 0 {
            return None;
        }
        let mut label = format!("Bots {connected}/{enabled}");
        if errors > 0 {
            label.push_str(&format!(
                " · {errors} error{}",
                if errors == 1 { "" } else { "s" }
            ));
        }
        Some(label)
    }

    pub fn testing(&self, p: Platform) -> bool {
        self.pending.iter().any(|(_, r)| *r == Request::Test(p))
    }

    pub fn escape(&mut self) {
        if self.editing.is_some()
            || self.editor.is_some()
            || self.remove.is_some()
            || self.revoke.is_some()
        {
            self.cancel();
        } else {
            self.access = None;
            self.guide = None;
        }
    }

    pub fn cancel(&mut self) {
        self.editing = None;
        self.draft = Draft::default();
        self.editor = None;
        self.remove = None;
        self.revoke = None;
    }

    pub fn poll(&mut self, backend: &mut dyn Backend) {
        for event in backend.bot_events() {
            if let BotEvent::Snapshot(view) = event {
                if view.revision >= self.view.revision {
                    self.view = view;
                }
                continue;
            }
            let id = match &event {
                BotEvent::TestResult { request_id, .. }
                | BotEvent::Applied { request_id }
                | BotEvent::Refused { request_id, .. } => *request_id,
                BotEvent::Snapshot(_) => unreachable!(),
            };
            let Some(index) = self.pending.iter().position(|(r, _)| *r == id) else {
                continue;
            };
            let (_, kind) = self.pending.remove(index);
            match event {
                BotEvent::TestResult {
                    platform, result, ..
                } if kind == Request::Test(platform) => {
                    self.notice = None;
                    self.tests.insert(platform, result);
                }
                BotEvent::Applied { .. } => {
                    if kind == Request::Access {
                        self.editor = None;
                        self.revoke = None;
                    }
                    self.remove = None;
                    self.notice = Some("Changes applied.".into());
                }
                BotEvent::Refused { reason, .. } => {
                    if let Request::Test(p) = kind {
                        self.tests.insert(p, Err(reason.clone()));
                    }
                    self.notice = Some(reason);
                }
                _ => {}
            }
        }
    }

    pub fn update(&mut self, a: Action, backend: &mut dyn Backend) {
        self.serial += 1;
        let request_id = self.serial;
        let revision = self.view.revision;
        self.notice = None;
        let mut kind = Request::Change;

        let cmd = match a {
            Action::Refresh => BotCommand::Refresh { request_id },
            Action::DisableAll => BotCommand::DisableAll {
                request_id,
                revision,
            },
            Action::Enable(platform, enabled) => BotCommand::Enable {
                platform,
                enabled,
                request_id,
                revision,
            },
            Action::Remove(p) => {
                self.cancel();
                self.remove = Some(p);
                return;
            }
            Action::ConfirmRemove(platform) if self.remove == Some(platform) => {
                self.tests.remove(&platform);
                BotCommand::Remove {
                    request_id,
                    revision,
                    platform,
                }
            }
            Action::Store(platform) | Action::Test(platform) => {
                let testing = matches!(a, Action::Test(_));
                let credentials = if self.editing == Some(platform) {
                    if !self.draft.ready(platform) {
                        self.notice = Some("Fill in all credential fields.".into());
                        return;
                    }
                    self.editing = None;
                    std::mem::take(&mut self.draft).submit(platform)
                } else {
                    None
                };
                self.tests.remove(&platform);
                if testing {
                    kind = Request::Test(platform);
                    BotCommand::Test {
                        request_id,
                        revision,
                        platform,
                        credentials,
                    }
                } else if let Some(credentials) = credentials {
                    kind = Request::Store(platform);
                    BotCommand::Replace {
                        request_id,
                        revision,
                        platform,
                        credentials,
                    }
                } else {
                    return;
                }
            }
            Action::Save => {
                let (Some(platform), Some(e)) = (self.access, &self.editor) else {
                    return;
                };
                let grant = match e.grant(platform) {
                    Ok(g) => g,
                    Err(reason) => {
                        self.notice = Some(reason.into());
                        return;
                    }
                };
                kind = Request::Access;
                BotCommand::SaveGrant {
                    request_id,
                    revision: e.revision,
                    grant,
                    risk_ack: e.risk,
                }
            }
            Action::ConfirmRevoke(id) if self.revoke.as_ref() == Some(&id) => {
                let Some(platform) = self.access else { return };
                kind = Request::Access;
                BotCommand::RemoveGrant {
                    request_id,
                    revision,
                    id,
                    platform,
                }
            }
            Action::Bind(candidate, accept) => {
                if !self.view.candidates.contains(&candidate)
                    || candidate.expires <= chrono::Utc::now().timestamp()
                {
                    self.notice = Some("Identity check expired. Send a fresh command.".into());
                    return;
                }
                let Candidate {
                    platform,
                    id,
                    observed_id,
                    ..
                } = candidate;
                if accept {
                    if !self
                        .view
                        .grants
                        .iter()
                        .any(|g| g.platform == platform && g.id == id && g.bound_id.is_none())
                    {
                        return;
                    }
                    BotCommand::ConfirmBinding {
                        request_id,
                        revision,
                        id,
                        observed_id,
                        platform,
                    }
                } else {
                    BotCommand::RejectBinding {
                        request_id,
                        revision,
                        id,
                        observed_id,
                        platform,
                    }
                }
            }
            other => {
                self.local(other);
                return;
            }
        };
        let refresh = matches!(cmd, BotCommand::Refresh { .. });
        if backend.bot_command(cmd).is_err() {
            self.notice = Some("Bot service busy. Retry the action.".into());
        } else if !refresh {
            self.pending.push((request_id, kind));
            self.notice = Some("Waiting for the bot service…".into());
        }
    }

    fn local(&mut self, a: Action) {
        match a {
            Action::Guide(p) => self.guide = (self.guide != Some(p)).then_some(p),
            Action::Edit(p) => {
                self.cancel();
                self.editing = Some(p);
                self.tests.remove(&p);
            }
            Action::Cancel => self.cancel(),
            Action::Token(p, app, value) => {
                if self.editing != Some(p) {
                    self.local(Action::Edit(p));
                }
                if app {
                    self.draft.app_token = Some(value)
                } else {
                    self.draft.token = Some(value)
                }
            }
            Action::Application(p, v) => {
                if self.editing != Some(p) {
                    self.local(Action::Edit(p));
                }
                self.draft.application_id = v;
            }
            Action::Home => {
                self.cancel();
                self.access = None;
                self.audit = false;
            }
            Action::Access(p) => {
                self.cancel();
                self.access = Some(p);
            }
            Action::Audit(on) => self.audit = on,
            Action::New(value) => {
                self.cancel();
                self.editor = Some(Editor {
                    value,
                    revision: self.view.revision,
                    ..Default::default()
                });
            }
            Action::EditGrant(g) => {
                self.cancel();
                self.editor = Some(Editor::edit(g, self.view.revision));
            }
            Action::Revoke(id) => {
                self.cancel();
                self.revoke = Some(id);
            }
            _ => {
                if let Some(e) = &mut self.editor {
                    match a {
                        Action::Kind(k)
                            if e.original.is_none()
                                && (k != Kind::Phone
                                    || self.access == Some(Platform::Telegram)) =>
                        {
                            e.kind = k;
                            e.value.clear();
                        }
                        Action::Identity(v) if e.original.is_none() => e.value = v.expose().into(),
                        Action::Role(role) => {
                            e.access = role;
                            e.risk = false;
                        }
                        Action::Risk => e.risk = !e.risk,
                        Action::All => e.all = !e.all,
                        Action::Project(id) => {
                            if e.projects.contains(&id) {
                                e.projects.retain(|p| p != &id)
                            } else {
                                e.projects.push(id)
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
