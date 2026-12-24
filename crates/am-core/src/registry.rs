//! `registry.json`: the agent list, plus creation of agent folders.

use crate::error::{Error, Result};
use crate::fsutil::{atomic_write, atomic_write_json, read_json};
use crate::layout::{FloorLayout, LEAD_ID};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Live state shown in the UI. Only `archived` is persisted (as the `archived` flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentState {
    Active,
    Idle,
    Archived,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    /// The user approves in the terminal pane (default).
    #[default]
    Ask,
    /// Accept file edits without asking.
    AcceptEdits,
    /// Skip prompts (hidden in the UI by design decision).
    Bypass,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRecord {
    pub id: String,
    pub name: String,
    /// Working folder (or the worktree of an isolated temp).
    pub cwd: PathBuf,
    pub provider: String,
    pub model: String,
    pub role: String,
    pub goal: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub is_temp: bool,
    #[serde(default)]
    pub permission_mode: PermissionMode,
    /// Who started this temp (agent id), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Git branch of an isolated temp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Token cap for a temp (from a spawn request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_cap: Option<u64>,
    /// Launch command override for this agent (empty = the provider's setting or default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Opt out of removing API keys from this agent's environment (F15.5). Default: removed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_api_keys: bool,
    /// Per-agent skip-permissions override (F21.3). `None` follows the provider/model setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_permissions: Option<bool>,
    /// A job the app gave this agent, `"assist"` for the meeting assistant (milestone 11). Empty for
    /// every other agent. The rules (budget, breaker, router) test this, never the name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub duty: String,
    /// True when the agent was put to sleep and must not auto-start (M23b/M23c).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sleeping: bool,
    /// ISO timestamp when the agent was put to sleep (M23b/M23c).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_at: Option<String>,
    /// Target agent id if this agent's job was handed off (M23b/M23d).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_off_to: Option<String>,
    /// ISO timestamp when this agent's job was handed off (M23b/M23d).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_off_at: Option<String>,
    /// Source agent id this agent received a handoff from (M23b/M23d).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_off_from: Option<String>,
    pub created_at: String,
}

impl AgentRecord {
    pub fn is_lead(&self) -> bool {
        self.id == LEAD_ID
    }

    /// The meeting assistant of a Realtime recording.
    pub fn is_assist(&self) -> bool {
        self.duty == crate::assist::DUTY_ASSIST
    }

    /// A temp the app started for an AI review or PRD writer (M27).
    pub fn is_ai_job(&self) -> bool {
        self.duty == crate::ai_job::DUTY_AI_JOB
    }

    /// A temp the app owns by duty (`assist` or `ai-job`): a limit refusal drops it quietly.
    pub fn is_app_duty(&self) -> bool {
        self.is_assist() || self.is_ai_job()
    }
}

/// Fields needed to create an agent (Feature 1: name, folder, provider, model, role, goal).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAgent {
    pub name: String,
    pub cwd: PathBuf,
    pub provider: String,
    pub model: String,
    pub role: String,
    pub goal: String,
    #[serde(default)]
    pub permission_mode: PermissionMode,
    #[serde(default)]
    pub is_temp: bool,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub token_cap: Option<u64>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub allow_api_keys: bool,
    /// Per-agent skip-permissions override; `None` follows the provider/model setting (F21.3).
    #[serde(default)]
    pub skip_permissions: Option<bool>,
    /// `"assist"` for the meeting assistant; empty for every other agent (milestone 11).
    #[serde(default)]
    pub duty: String,
    /// Use this exact id instead of deriving one from the name (used for `lead`).
    #[serde(default)]
    pub fixed_id: Option<String>,
}

/// Fields the user can change on an existing agent. `None` leaves the field as is.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPatch {
    pub name: Option<String>,
    pub cwd: Option<PathBuf>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub role: Option<String>,
    pub goal: Option<String>,
    pub permission_mode: Option<PermissionMode>,
    pub command: Option<String>,
    pub allow_api_keys: Option<bool>,
    /// Outer `None` = unchanged; `Some(None)` = back to the provider/model setting (F21.3b).
    /// JSON: field missing = `None`; `null` = `Some(None)`; `true`/`false` = `Some(Some(_))`.
    #[serde(default, deserialize_with = "double_option")]
    pub skip_permissions: Option<Option<bool>>,
}

/// Present-`null` becomes `Some(None)`; a missing field stays `None` through `#[serde(default)]`.
fn double_option<'de, D>(d: D) -> std::result::Result<Option<Option<bool>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Option<bool> as serde::Deserialize>::deserialize(d).map(Some)
}

/// Registry schema marker for the skip-permissions migration (milestone 13, plan-m13.md 2.4).
pub const SKIP_SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    /// 0 (missing in the file) = written before milestone 13; see [`Registry::load`].
    #[serde(default)]
    pub skip_schema: u32,
    pub agents: Vec<AgentRecord>,
    /// Agents migrated by the last [`Registry::load`] (0 when none); not saved.
    #[serde(skip)]
    pub migrated_skip: usize,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            skip_schema: SKIP_SCHEMA,
            agents: vec![],
            migrated_skip: 0,
        }
    }
}

/// F21.2d: a registry from before milestone 13. `bypass` agents become override `true` with mode
/// `ask`; the others are pinned to `false` (their saved choice was "run with prompts") with their
/// mode kept. Returns how many agents were changed.
pub fn migrate_skip(agents: &mut [AgentRecord]) -> usize {
    for a in agents.iter_mut() {
        if a.permission_mode == PermissionMode::Bypass {
            a.skip_permissions = Some(true);
            a.permission_mode = PermissionMode::Ask;
        } else if a.skip_permissions.is_none() {
            a.skip_permissions = Some(false);
        }
    }
    agents.len()
}

impl Registry {
    /// Load the registry; a missing file gives an empty one.
    pub fn load(layout: &FloorLayout) -> Result<Self> {
        let p = layout.registry();
        if !p.exists() {
            return Ok(Self::default());
        }
        let mut reg: Self = read_json(&p)?;
        if reg.skip_schema < SKIP_SCHEMA {
            reg.migrated_skip = migrate_skip(&mut reg.agents);
            reg.skip_schema = SKIP_SCHEMA;
            reg.save(layout)?;
        }
        Ok(reg)
    }

    /// Read the registry as it is on disk: no migration, nothing written. For summaries drawn
    /// outside an open floor; the floor's own [`load`](Self::load) does the migration.
    pub fn peek(layout: &FloorLayout) -> Result<Self> {
        let p = layout.registry();
        if !p.exists() {
            return Ok(Self::default());
        }
        read_json(&p)
    }

    pub fn save(&self, layout: &FloorLayout) -> Result<()> {
        atomic_write_json(&layout.registry(), self)
    }

    pub fn get(&self, id: &str) -> Option<&AgentRecord> {
        self.agents.iter().find(|a| a.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut AgentRecord> {
        self.agents.iter_mut().find(|a| a.id == id)
    }

    pub fn active_temps(&self) -> impl Iterator<Item = &AgentRecord> {
        self.agents.iter().filter(|a| a.is_temp && !a.archived)
    }

    /// Create an agent: validate, make the folder with seed files, save the registry.
    pub fn add(&mut self, layout: &FloorLayout, new: NewAgent) -> Result<AgentRecord> {
        validate_new(&new)?;
        // Only the orchestrator (a fixed id) may carry a reserved name (milestone 7).
        if new.fixed_id.is_none() {
            check_not_reserved(&new.name)?;
        }
        let id = match &new.fixed_id {
            Some(id) => {
                if self.get(id).is_some() {
                    return Err(Error::Exists(format!("agent id {id}")));
                }
                id.clone()
            }
            None => self.unique_id(&new.name),
        };
        let rec = AgentRecord {
            id,
            name: new.name.trim().to_owned(),
            cwd: new.cwd,
            provider: new.provider,
            model: new.model,
            role: new.role,
            goal: new.goal,
            archived: false,
            is_temp: new.is_temp,
            permission_mode: new.permission_mode,
            parent: new.parent,
            branch: new.branch,
            token_cap: new.token_cap,
            command: new.command,
            allow_api_keys: new.allow_api_keys,
            skip_permissions: new.skip_permissions,
            duty: new.duty,
            sleeping: false,
            sleep_at: None,
            handed_off_to: None,
            handed_off_at: None,
            handed_off_from: None,
            created_at: now_iso(),
        };
        create_agent_files(layout, &rec)?;
        self.agents.push(rec.clone());
        self.save(layout)?;
        Ok(rec)
    }

    pub fn update(&mut self, layout: &FloorLayout, id: &str, p: AgentPatch) -> Result<AgentRecord> {
        // The change is built on a copy and put in place only when every check and both writes
        // passed, so a late error leaves nothing half changed in memory (L5).
        let mut rec = self
            .get(id)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("agent {id}")))?;
        let before = rec.clone();
        if let Some(v) = p.name {
            if v.trim().is_empty() {
                return Err(Error::Invalid("name is empty".into()));
            }
            // A name that is kept as it is stays allowed (the orchestrator's own name).
            if v.trim() != rec.name {
                check_not_reserved(&v)?;
            }
            rec.name = v.trim().to_owned();
        }
        if let Some(v) = p.cwd {
            check_dir(&v)?;
            rec.cwd = v;
        }
        if let Some(v) = p.provider {
            if v.trim().is_empty() {
                return Err(Error::Invalid("provider is empty".into()));
            }
            rec.provider = v;
        }
        if let Some(v) = p.model {
            rec.model = v;
        }
        if let Some(v) = p.role {
            rec.role = v;
        }
        if let Some(v) = p.goal {
            rec.goal = v;
        }
        if let Some(v) = p.permission_mode {
            rec.permission_mode = v;
        }
        if let Some(v) = p.command {
            rec.command = if v.trim().is_empty() { None } else { Some(v) };
        }
        if let Some(v) = p.allow_api_keys {
            rec.allow_api_keys = v;
        }
        if let Some(v) = p.skip_permissions {
            rec.skip_permissions = v;
        }
        write_identity(layout, &rec)?;
        if let Some(slot) = self.get_mut(id) {
            *slot = rec.clone();
        }
        if let Err(e) = self.save(layout) {
            if let Some(slot) = self.get_mut(id) {
                *slot = before;
            }
            return Err(e);
        }
        Ok(rec)
    }

    pub fn archive(&mut self, layout: &FloorLayout, id: &str) -> Result<()> {
        self.set_archived(layout, id, true)
    }

    pub fn restore(&mut self, layout: &FloorLayout, id: &str) -> Result<()> {
        self.set_archived(layout, id, false)
    }

    fn set_archived(&mut self, layout: &FloorLayout, id: &str, v: bool) -> Result<()> {
        let rec = self
            .get_mut(id)
            .ok_or_else(|| Error::NotFound(format!("agent {id}")))?;
        let before = rec.archived;
        rec.archived = v;
        if let Err(e) = self.save(layout) {
            if let Some(slot) = self.get_mut(id) {
                slot.archived = before;
            }
            return Err(e);
        }
        Ok(())
    }

    /// Persist sleep state atomically (`sleepAt` is cleared when `sleeping` is `false`, M23b-B01).
    pub fn set_sleeping(
        &mut self,
        layout: &FloorLayout,
        id: &str,
        sleeping: bool,
        at: Option<String>,
    ) -> Result<()> {
        let rec = self
            .get_mut(id)
            .ok_or_else(|| Error::NotFound(format!("agent {id}")))?;
        let before = (rec.sleeping, rec.sleep_at.clone());
        rec.sleeping = sleeping;
        rec.sleep_at = if sleeping { at } else { None };
        if let Err(e) = self.save(layout) {
            if let Some(slot) = self.get_mut(id) {
                slot.sleeping = before.0;
                slot.sleep_at = before.1;
            }
            return Err(e);
        }
        Ok(())
    }

    /// Persist handoff target and timestamp atomically (`handedOffAt` cleared when `to` is `None`, M23b-B01).
    pub fn set_handed_off(
        &mut self,
        layout: &FloorLayout,
        id: &str,
        to: Option<String>,
        at: Option<String>,
    ) -> Result<()> {
        let rec = self
            .get_mut(id)
            .ok_or_else(|| Error::NotFound(format!("agent {id}")))?;
        let before = (rec.handed_off_to.clone(), rec.handed_off_at.clone());
        rec.handed_off_to = to.clone();
        rec.handed_off_at = if to.is_some() { at } else { None };
        if let Err(e) = self.save(layout) {
            if let Some(slot) = self.get_mut(id) {
                slot.handed_off_to = before.0;
                slot.handed_off_at = before.1;
            }
            return Err(e);
        }
        Ok(())
    }

    /// Persist `handedOffFrom` atomically on a newly created handoff target (`M23d-B03`).
    pub fn set_handed_off_from(
        &mut self,
        layout: &FloorLayout,
        id: &str,
        from: Option<String>,
    ) -> Result<()> {
        let rec = self
            .get_mut(id)
            .ok_or_else(|| Error::NotFound(format!("agent {id}")))?;
        let before = rec.handed_off_from.clone();
        rec.handed_off_from = from;
        if let Err(e) = self.save(layout) {
            if let Some(slot) = self.get_mut(id) {
                slot.handed_off_from = before;
            }
            return Err(e);
        }
        Ok(())
    }

    /// Drop a record (used when a temp is torn down). The caller removes the folder.
    pub fn remove(&mut self, layout: &FloorLayout, id: &str) -> Result<AgentRecord> {
        let i = self
            .agents
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| Error::NotFound(format!("agent {id}")))?;
        let rec = self.agents.remove(i);
        self.save(layout)?;
        Ok(rec)
    }

    fn unique_id(&self, name: &str) -> String {
        let mut base = slugify(name);
        // `agents/<id>/` cannot be made for a Windows device name (L6).
        if is_device_name(&base) {
            base.push_str("-agent");
        }
        if self.get(&base).is_none() && base != LEAD_ID {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|c| self.get(c).is_none())
            .unwrap()
    }
}

/// A name Windows reserves for a device (`con`, `nul`, `com1`, ...), with or without an extension.
pub fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
    ) || ["com", "lpt"].iter().any(|p| {
        stem.strip_prefix(p)
            .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
    })
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() {
        "agent".into()
    } else {
        out
    }
}

fn check_dir(p: &Path) -> Result<()> {
    if p.as_os_str().is_empty() {
        return Err(Error::Invalid("working folder is empty".into()));
    }
    if !p.is_dir() {
        return Err(Error::Invalid(format!(
            "working folder does not exist: {}",
            p.display()
        )));
    }
    Ok(())
}

fn check_not_reserved(name: &str) -> Result<()> {
    if crate::chat::is_reserved_name(name) {
        return Err(Error::Invalid(format!(
            "`{}` is a reserved name; choose another",
            name.trim()
        )));
    }
    Ok(())
}

fn validate_new(n: &NewAgent) -> Result<()> {
    if n.name.trim().is_empty() {
        return Err(Error::Invalid("name is empty".into()));
    }
    if n.provider.trim().is_empty() {
        return Err(Error::Invalid("provider is empty".into()));
    }
    check_dir(&n.cwd)
}

use crate::fsutil::now_iso;

pub const RULES_HEADING: &str = "## Rules (never moved)";

fn write_identity(layout: &FloorLayout, rec: &AgentRecord) -> Result<()> {
    let text = format!(
        "# {name}\n\n- id: {id}\n- role: {role}\n- provider: {prov} ({model})\n\n## Goal\n\n{goal}\n",
        name = rec.name,
        id = rec.id,
        role = rec.role,
        prov = rec.provider,
        model = rec.model,
        goal = rec.goal
    );
    atomic_write(&layout.agent(&rec.id).identity(), text.as_bytes())
}

/// Make `agents\<id>\` with identity, memory, handoff and the message folders.
/// Existing memory.md and handoff.md are never overwritten.
pub fn create_agent_files(layout: &FloorLayout, rec: &AgentRecord) -> Result<()> {
    let a = layout.agent(&rec.id);
    for d in [
        a.inbox(),
        a.inbox_done(),
        a.outbox(),
        a.outbox_sent(),
        a.outbox_failed(),
        a.spawn_requests(),
        a.agent_requests(),
        a.connections_requests(),
        a.connections_results(),
        a.skills(),
        a.telemetry(),
    ] {
        fs::create_dir_all(&d).map_err(|e| Error::io(&d, e))?;
    }
    write_identity(layout, rec)?;
    if !a.memory().exists() {
        let seed = format!(
            "# Memory: {}\n\n{}\n\n- (no rules yet)\n\n## Notes\n",
            rec.name, RULES_HEADING
        );
        atomic_write(&a.memory(), seed.as_bytes())?;
    }
    if !a.handoff().exists() {
        let seed = format!(
            "# Handoff: {}\n\n_One section per piece of work. The app keeps the newest 12._\n",
            rec.name
        );
        atomic_write(&a.handoff(), seed.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    fn new_agent(cwd: &Path, name: &str) -> NewAgent {
        NewAgent {
            name: name.into(),
            cwd: cwd.to_path_buf(),
            provider: "claude".into(),
            model: "sonnet".into(),
            role: "Backend".into(),
            goal: "Build the core".into(),
            ..Default::default()
        }
    }

    #[test]
    fn create_writes_folder_and_survives_reload() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut r = Registry::load(&l).unwrap();
        let a = r.add(&l, new_agent(&proj, "Back End")).unwrap();
        assert_eq!(a.id, "back-end");
        let dir = l.agent("back-end");
        assert!(dir.identity().exists());
        assert!(dir.inbox_done().is_dir());
        assert!(dir.outbox_failed().is_dir());
        assert!(fs::read_to_string(dir.memory())
            .unwrap()
            .contains(RULES_HEADING));
        assert!(dir.handoff().exists());

        let r2 = Registry::load(&l).unwrap();
        assert_eq!(r2, r);
        assert_eq!(r2.get("back-end").unwrap().role, "Backend");
    }

    #[test]
    fn duplicate_names_get_suffix_and_lead_is_reserved() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut r = Registry::default();
        assert_eq!(r.add(&l, new_agent(&proj, "Bob")).unwrap().id, "bob");
        assert_eq!(r.add(&l, new_agent(&proj, "Bob")).unwrap().id, "bob-2");
        // Reserved names are refused (milestone 7, F17.4f); `lead` is the orchestrator's alone.
        for name in [
            "Lead",
            "user",
            "Inbox",
            "ALL",
            "broadcast",
            "orchestrator",
            "app",
            "chat",
        ] {
            assert!(
                matches!(r.add(&l, new_agent(&proj, name)), Err(Error::Invalid(_))),
                "{name}"
            );
        }
        assert!(r.get("lead-2").is_none());
        let mut n = new_agent(&proj, "Orchestrator");
        n.fixed_id = Some("lead".into());
        assert_eq!(r.add(&l, n.clone()).unwrap().id, "lead");
        assert!(matches!(r.add(&l, n), Err(Error::Exists(_))));
    }

    #[test]
    fn validation() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut r = Registry::default();
        assert!(r.add(&l, new_agent(&proj, "  ")).is_err());
        assert!(r.add(&l, new_agent(&proj.join("nope"), "x")).is_err());
        let mut n = new_agent(&proj, "x");
        n.provider = String::new();
        assert!(r.add(&l, n).is_err());
        assert!(r.agents.is_empty());
    }

    #[test]
    fn archive_restore_and_edit_persist() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut r = Registry::default();
        r.add(&l, new_agent(&proj, "Ann")).unwrap();
        r.archive(&l, "ann").unwrap();
        assert!(Registry::load(&l).unwrap().get("ann").unwrap().archived);
        r.restore(&l, "ann").unwrap();
        assert!(!Registry::load(&l).unwrap().get("ann").unwrap().archived);
        r.update(
            &l,
            "ann",
            AgentPatch {
                goal: Some("New goal".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let again = Registry::load(&l).unwrap();
        assert_eq!(again.get("ann").unwrap().goal, "New goal");
        assert!(fs::read_to_string(l.agent("ann").identity())
            .unwrap()
            .contains("New goal"));
        assert!(r.archive(&l, "ghost").is_err());
    }

    #[test]
    fn existing_memory_is_not_overwritten() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut r = Registry::default();
        let a = r.add(&l, new_agent(&proj, "Ann")).unwrap();
        fs::write(l.agent("ann").memory(), "custom").unwrap();
        create_agent_files(&l, &a).unwrap();
        assert_eq!(
            fs::read_to_string(l.agent("ann").memory()).unwrap(),
            "custom"
        );
    }

    #[test]
    fn device_names_get_a_safe_folder_id() {
        assert!(is_device_name("con") && is_device_name("NUL.txt") && is_device_name("com3"));
        assert!(!is_device_name("com10") && !is_device_name("console") && !is_device_name("ann"));
        let dir = crate::testutil::tempdir();
        let l = FloorLayout::new(&dir);
        let reg = Registry::default();
        assert_eq!(reg.unique_id("Con"), "con-agent");
        assert_eq!(reg.unique_id("nul"), "nul-agent");
        let _ = l;
    }

    #[test]
    fn old_registry_is_migrated_once() {
        // F21.2d: a file from before milestone 13 has no `skipSchema`.
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        std::fs::create_dir_all(l.floor()).unwrap();
        let mk = |id: &str, mode: &str| {
            serde_json::json!({"id": id, "name": id, "cwd": proj, "provider": "claude",
                "model": "m", "role": "", "goal": "", "permissionMode": mode,
                "createdAt": "2026-01-01T00:00:00Z"})
        };
        let old = serde_json::json!({"agents": [mk("a", "bypass"), mk("b", "ask"), mk("c", "acceptEdits")]});
        std::fs::write(l.registry(), old.to_string()).unwrap();
        let r = Registry::load(&l).unwrap();
        assert_eq!(r.migrated_skip, 3);
        assert_eq!(r.skip_schema, SKIP_SCHEMA);
        let a = r.get("a").unwrap();
        assert_eq!(
            (a.skip_permissions, a.permission_mode),
            (Some(true), PermissionMode::Ask)
        );
        let b = r.get("b").unwrap();
        assert_eq!(
            (b.skip_permissions, b.permission_mode),
            (Some(false), PermissionMode::Ask)
        );
        let c = r.get("c").unwrap();
        assert_eq!(
            (c.skip_permissions, c.permission_mode),
            (Some(false), PermissionMode::AcceptEdits)
        );
        // saved: the second load changes nothing
        let again = Registry::load(&l).unwrap();
        assert_eq!(again.migrated_skip, 0);
        assert_eq!(again.get("a").unwrap().skip_permissions, Some(true));
        let on_disk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(l.registry()).unwrap()).unwrap();
        assert_eq!(on_disk["skipSchema"], 1);
    }

    #[test]
    fn new_registry_is_not_migrated_and_override_roundtrips() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut r = Registry::default();
        assert_eq!(r.skip_schema, SKIP_SCHEMA);
        r.add(&l, new_agent(&proj, "Ann")).unwrap();
        let mut r = Registry::load(&l).unwrap();
        assert_eq!(r.migrated_skip, 0);
        assert_eq!(r.get("ann").unwrap().skip_permissions, None);
        // pin, then back to the provider setting: the field leaves the file (F21.3b)
        let pin = |v| AgentPatch {
            skip_permissions: v,
            ..Default::default()
        };
        r.update(&l, "ann", pin(Some(Some(false)))).unwrap();
        let t = std::fs::read_to_string(l.registry()).unwrap();
        assert!(t.contains("\"skipPermissions\": false"), "{t}");
        r.update(&l, "ann", AgentPatch::default()).unwrap();
        assert_eq!(r.get("ann").unwrap().skip_permissions, Some(false));
        r.update(&l, "ann", pin(Some(None))).unwrap();
        let t = std::fs::read_to_string(l.registry()).unwrap();
        assert!(!t.contains("skipPermissions"), "{t}");
    }

    #[test]
    fn patch_skip_permissions_null_means_follow_setting() {
        let p: AgentPatch = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(p.skip_permissions, None, "omitted = unchanged");
        let p: AgentPatch = serde_json::from_str(r#"{"skipPermissions":null}"#).unwrap();
        assert_eq!(p.skip_permissions, Some(None), "null = follow the setting");
        let p: AgentPatch = serde_json::from_str(r#"{"skipPermissions":true}"#).unwrap();
        assert_eq!(p.skip_permissions, Some(Some(true)));
        let p: AgentPatch = serde_json::from_str(r#"{"skipPermissions":false}"#).unwrap();
        assert_eq!(p.skip_permissions, Some(Some(false)));
    }

    #[test]
    fn slug() {
        assert_eq!(slugify("  Hello, World! "), "hello-world");
        assert_eq!(slugify("!!!"), "agent");
    }

    #[test]
    fn legacy_v020_registry_loads_and_sleep_and_handoff_helpers_persist_atomically() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        std::fs::create_dir_all(l.floor()).unwrap();
        let legacy = serde_json::json!({
            "skipSchema": 1,
            "agents": [{
                "id": "ann",
                "name": "Ann",
                "cwd": proj,
                "provider": "claude",
                "model": "sonnet",
                "role": "Backend",
                "goal": "Build",
                "archived": false,
                "isTemp": false,
                "permissionMode": "ask",
                "createdAt": "2026-12-01T00:00:00Z"
            }]
        });
        std::fs::write(l.registry(), legacy.to_string()).unwrap();
        let mut r = Registry::load(&l).unwrap();
        let ann = r.get("ann").unwrap();
        assert!(!ann.sleeping);
        assert_eq!(ann.sleep_at, None);
        assert_eq!(ann.handed_off_to, None);
        assert_eq!(ann.handed_off_at, None);
        assert_eq!(ann.handed_off_from, None);

        r.set_sleeping(&l, "ann", true, Some("2026-12-20T10:00:00Z".into()))
            .unwrap();
        let raw = std::fs::read_to_string(l.registry()).unwrap();
        assert!(raw.contains("\"sleeping\": true"), "{raw}");
        assert!(
            raw.contains("\"sleepAt\": \"2026-12-20T10:00:00Z\""),
            "{raw}"
        );

        r.set_sleeping(&l, "ann", false, None).unwrap();
        r.set_handed_off(
            &l,
            "ann",
            Some("ann-2".into()),
            Some("2026-12-20T11:00:00Z".into()),
        )
        .unwrap();
        let reloaded = Registry::load(&l).unwrap();
        let ann2 = reloaded.get("ann").unwrap();
        assert!(!ann2.sleeping);
        assert_eq!(ann2.sleep_at, None);
        assert_eq!(ann2.handed_off_to.as_deref(), Some("ann-2"));
        assert_eq!(ann2.handed_off_at.as_deref(), Some("2026-12-20T11:00:00Z"));
        let raw2 = std::fs::read_to_string(l.registry()).unwrap();
        assert!(!raw2.contains("\"sleeping\""), "{raw2}");
        assert!(raw2.contains("\"handedOffTo\": \"ann-2\""), "{raw2}");
        assert!(
            raw2.contains("\"handedOffAt\": \"2026-12-20T11:00:00Z\""),
            "{raw2}"
        );

        assert!(r.set_sleeping(&l, "missing", true, None).is_err());
        assert!(r
            .set_handed_off(&l, "missing", Some("x".into()), None)
            .is_err());
    }
}
