//! M28 section 3. One authenticated transaction includes grants, cursor, replay and routes.
use super::*;
use crate::secrets::SecretStore;
use am_core::fsutil;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    collections::BTreeMap as Map,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) type Result<T> = std::result::Result<T, &'static str>;
pub(super) const BAD: &str = "Invalid bot storage";
const VAULT: &str = "Credential store unavailable";
pub(super) fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
pub(super) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(Default, Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub(super) struct Card {
    pub enabled: bool,
    pub slot: Option<String>,
    pub application: Option<String>,
    pub installation: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub cursor: Option<i64>,
    pub grants: Vec<Rule>,
    pub seen: Map<String, i64>,
    pub users: Map<String, Session>,
    pub routes: Map<String, Route>,
    #[serde(flatten)]
    extra: Map<String, serde_json::Value>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub(super) enum Identity {
    Id(String),
    Handle(String),
    Phone(String),
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub(super) struct Rule {
    pub id: String,
    pub identity: Identity,
    pub bound: Option<String>,
    pub operator: bool,
    pub all: bool,
    pub projects: Vec<String>,
    pub epoch: String,
}
#[derive(Default, Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub(super) struct Session {
    pub listing: Vec<String>,
    pub selected: Option<String>,
    pub closed: bool,
    pub denied: Option<i64>,
    pub times: Vec<i64>,
    pub warned: i64,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub(super) struct Route {
    pub user: String,
    pub dm: String,
    pub epoch: String,
    pub project: String,
    pub agent: String,
    #[serde(default)]
    pub display: String,
    pub instance: String,
    pub reply: String,
    pub digest: String,
    pub expires: i64,
    pub phase: Phase,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub(super) enum Phase {
    Reserved,
    Queued,
    Delivered,
    Closed,
}
#[derive(Default, Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub(super) struct State {
    pub revision: u64,
    pub cards: Map<String, Card>,
    pub projects: Map<String, String>,
    pub cleanup: Vec<String>,
    #[serde(flatten)]
    extra: Map<String, serde_json::Value>,
}
impl State {
    pub fn card(&mut self, p: Platform) -> &mut Card {
        self.cards.entry(p.label().to_owned()).or_default()
    }
}
#[derive(Serialize, Deserialize)]
struct Signed {
    version: u32,
    state: serde_json::Value,
    mac: String,
}

pub(super) struct Store {
    root: PathBuf,
    _lock: fs::File,
    vault: Arc<dyn SecretStore>,
    key: BotSecret,
}
pub(super) fn exclusive(path: &Path) -> Result<fs::File> {
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_| BAD)?;
    fs4::FileExt::try_lock(&f).map_err(|_| "Bot already in use")?;
    Ok(f)
}
impl Store {
    pub fn open(root: PathBuf, vault: Arc<dyn SecretStore>) -> Result<(Self, State)> {
        if !root.is_absolute() {
            return Err(BAD);
        }
        if root.ancestors().any(|a| {
            a.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(".agentmonitor"))
                || a.join(".agentmonitor").is_dir()
        }) {
            return Err(BAD);
        }
        fs::create_dir_all(&root).map_err(|_| BAD)?;
        if root.symlink_metadata().map_err(|_| BAD)?.is_symlink() {
            return Err(BAD);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).map_err(|_| BAD)?;
        }
        if root.canonicalize().map_err(|_| BAD)?.ancestors().any(|a| {
            a.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(".agentmonitor"))
                || a.join(".agentmonitor").is_dir()
        }) {
            return Err(BAD);
        }
        let lock = exclusive(&root.join("owner.lock"))?;
        let path = root.join("connections.json");
        let exists = path.try_exists().map_err(|_| BAD)?;
        let account = format!(
            "bot/local/{}/hmac",
            hash(
                root.canonicalize()
                    .map_err(|_| BAD)?
                    .to_string_lossy()
                    .as_bytes()
            )
        );
        let key = match vault.get(&account).map_err(|_| VAULT)? {
            Some(k) if k.len() == 64 && exists => BotSecret::new(k),
            None if !exists && !root.join("audit.jsonl").exists() => {
                let k = BotSecret::new(format!("{}{}", id(), id()));
                vault.set(&account, k.expose()).map_err(|_| VAULT)?;
                k
            }
            _ => return Err(BAD),
        };
        let store = Self {
            root,
            _lock: lock,
            vault,
            key,
        };
        let state = if exists {
            let signed: Signed = fsutil::read_json(&path).map_err(|_| BAD)?;
            if signed.version != 1
                || !bool::from(subtle::ConstantTimeEq::ct_eq(
                    store.sign(&signed.state)?.as_bytes(),
                    signed.mac.as_bytes(),
                ))
            {
                return Err(BAD);
            }
            serde_json::from_value(signed.state).map_err(|_| BAD)?
        } else {
            let s = State::default();
            store.save(&s)?;
            s
        };
        Ok((store, state))
    }
    pub fn digest(&self, data: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.expose().as_bytes())
            .expect("HMAC accepts any length");
        mac.update(data.as_bytes());
        format!("{:x}", mac.finalize().into_bytes())
    }
    fn sign(&self, state: &serde_json::Value) -> Result<String> {
        Ok(self.digest(&format!(
            "state-v1:{}",
            serde_json::to_string(state).map_err(|_| BAD)?
        )))
    }
    pub fn save(&self, s: &State) -> Result<()> {
        let state = serde_json::to_value(s).map_err(|_| BAD)?;
        let mac = self.sign(&state)?;
        fsutil::atomic_write_json(
            &self.root.join("connections.json"),
            &Signed {
                version: 1,
                state,
                mac,
            },
        )
        .map_err(|_| BAD)
    }
    pub fn audit(&self, row: &BotAudit) -> Result<()> {
        let data = serde_json::json!({"utc":row.time,"platform":row.platform.label(),"senderId":row.sender_id,"verb":format!("{:?}",row.verb),"outcome":format!("{:?}",row.outcome),"reason":row.reason,"project":row.project_id,"agent":row.agent_id,"item":row.item_id});
        fsutil::append_rotating(
            &self.root.join("audit.jsonl"),
            &data.to_string(),
            1024 * 1024,
            3,
        )
        .map_err(|_| "Audit unavailable")
    }
    fn read(&self, slot: &str, kind: &str) -> Result<BotSecret> {
        self.vault
            .get(&format!("{slot}/{kind}"))
            .map_err(|_| VAULT)?
            .map(BotSecret::new)
            .ok_or(VAULT)
    }
    pub fn credentials(&self, p: Platform, c: &Card) -> Result<Credentials> {
        let slot = c.slot.as_deref().ok_or("No credentials")?;
        Ok(Credentials {
            token: self.read(slot, "token")?,
            app_token: if p == Platform::Slack {
                Some(self.read(slot, "app")?)
            } else {
                None
            },
            application_id: c.application.clone(),
        })
    }
    pub fn stage(&self, slot: &str, c: &Credentials) -> Result<()> {
        self.vault
            .set(&format!("{slot}/token"), c.token.expose())
            .map_err(|_| VAULT)?;
        if let Some(t) = &c.app_token {
            self.vault
                .set(&format!("{slot}/app"), t.expose())
                .map_err(|_| VAULT)?
        }
        Ok(())
    }
    pub fn purge(&self, slot: &str) -> Result<()> {
        let a = self.vault.delete(&format!("{slot}/token"));
        let b = self.vault.delete(&format!("{slot}/app"));
        a.and(b).map_err(|_| "Credential cleanup failed")
    }
    pub fn guard(&self, s: &State, text: &str) -> bool {
        s.cards
            .values()
            .filter_map(|c| c.slot.as_ref())
            .chain(s.cleanup.iter())
            .all(|slot| {
                ["token", "app"].iter().all(|kind| {
                    match self.vault.get(&format!("{slot}/{kind}")) {
                        Ok(Some(v)) => !text.contains(BotSecret::new(v).expose()),
                        Ok(None) => true,
                        Err(_) => false,
                    }
                })
            })
    }
}
pub(super) fn hash(data: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", Sha256::digest(data))
}
