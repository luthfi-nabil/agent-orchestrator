//! The demo backend: one `FloorSim` per tab.

use super::*;

// ---- the backend: one `FloorSim` per tab --------------------------------------------------------

pub struct FakeBackend {
    prd_templates: std::collections::BTreeMap<String, am_engine::PrdTemplateLoaded>,
    sims: Vec<FloorSim>,
    next_id: FloorId,
    recent: Vec<RecentFolder>,
    providers: Vec<ProviderInfo>,
    workflow_review_choice: Option<(Provider, String)>,
    workflow_review_available: bool,
    /// Provider work that finishes at a tick (a check or a test running).
    jobs: Vec<(u64, ProviderCmd)>,
    events: Vec<EngineEvent>,
    closed: Vec<PathBuf>,
    tick: u64,
    checks: Vec<ProviderCheck>,
    trust: bool,
    queue_continue_on_failure: bool,
    sleep_background_tabs_on_start: bool,
    /// Skip-permissions values (milestone 13).
    skip: SkipSettings,
    /// "Ignore limit" values (board L1).
    ignore_limit: IgnoreLimitSettings,
    /// Recording and speech demo data, machine wide (milestone 10).
    media: Option<crate::fake_media::DemoMedia>,
    #[cfg(test)]
    pub(crate) started_floors: Vec<FloorId>,
    #[cfg(test)]
    pub(crate) activated_floors: Vec<FloorId>,
}

impl FakeBackend {
    pub fn new() -> Self {
        Self {
            sims: Vec::new(),
            prd_templates: std::collections::BTreeMap::new(),
            next_id: 1,
            recent: Vec::new(),
            providers: demo_providers(),
            workflow_review_choice: None,
            workflow_review_available: true,
            jobs: Vec::new(),
            events: Vec::new(),
            closed: Vec::new(),
            tick: 0,
            checks: run_provider_checks(),
            trust: true,
            queue_continue_on_failure: false,
            sleep_background_tabs_on_start: true,
            skip: SkipSettings::default(),
            ignore_limit: IgnoreLimitSettings::default(),
            media: None,
            #[cfg(test)]
            started_floors: Vec::new(),
            #[cfg(test)]
            activated_floors: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_workflow_review_available(&mut self, available: bool) {
        self.workflow_review_available = available;
    }
    /// Recompute every agent's effective skip value from the settings and its override. A running
    /// agent keeps the value it started with (`skip_launched`) until it is archived and restored.
    fn refresh_skip(&mut self) {
        let skip = self.skip.clone();
        let defaults: Vec<(Provider, String)> = self
            .providers
            .iter()
            .map(|p| (p.cfg.provider, p.cfg.default_model.clone()))
            .collect();
        for sim in &mut self.sims {
            let Some(f) = sim.floor.as_mut() else {
                continue;
            };
            let mut changed = false;
            for a in &mut f.agents {
                let before = (a.info.skip_effective, a.info.skip_launched);
                let dm = defaults
                    .iter()
                    .find(|(p, _)| *p == a.info.provider)
                    .map(|(_, m)| m.as_str())
                    .unwrap_or("");
                a.info.skip_effective =
                    skip.effective(a.info.provider, &a.info.model, dm, a.info.skip_override);
                if a.info.is_archived() {
                    a.info.skip_launched = None;
                } else if a.info.skip_launched.is_none() {
                    a.info.skip_launched = Some(a.info.skip_effective);
                }
                changed |= before != (a.info.skip_effective, a.info.skip_launched);
            }
            if changed {
                sim.emit_floor();
            }
        }
    }

    pub(super) fn sim(&mut self, id: FloorId) -> Option<&mut FloorSim> {
        self.sims.iter_mut().find(|s| s.fid == id)
    }

    #[cfg(test)]
    pub(crate) fn workflow_mut(
        &mut self,
        id: FloorId,
    ) -> Option<&mut crate::fake_workflow::DemoWorkflow> {
        let sim = self.sim(id)?;
        sim.init_workflow();
        sim.workflow.as_mut()
    }

    #[cfg(test)]
    pub(crate) fn prd_mut(&mut self, id: FloorId) -> Option<&mut crate::fake_prd::DemoPrd> {
        let sim = self.sim(id)?;
        sim.init_prd();
        sim.prd.as_mut()
    }

    #[cfg(test)]
    pub(crate) fn guard_mut(&mut self, id: FloorId) -> Option<&mut GuardData> {
        let sim = self.sim(id)?;
        sim.init_guard();
        Some(&mut sim.guard)
    }

    fn emit_providers(&mut self) {
        for p in &mut self.providers {
            p.agents = self
                .sims
                .iter()
                .filter_map(|s| s.floor.as_ref())
                .flat_map(|f| f.agents.iter())
                .filter(|a| a.info.provider == p.cfg.provider && !a.info.is_archived())
                .count() as u32;
        }
        self.events
            .push(EngineEvent::Providers(self.providers.clone()));
    }

    fn provider(&mut self, p: Provider) -> Option<&mut ProviderInfo> {
        self.providers.iter_mut().find(|x| x.cfg.provider == p)
    }

    /// Demo: the refresh "finds" the same list as Check all and reports it.
    fn finish_refresh(p: &mut ProviderInfo, stamp: &str) {
        let before = p.models.clone();
        Self::refresh_models(p);
        let new_count = am_core::models::count_new_models(&before, &p.models);
        p.models_refresh = if p.cfg.provider == Provider::ClaudeCode {
            ModelsRefresh::claude_done(p.models.len(), new_count)
        } else {
            ModelsRefresh::done(p.models.len(), new_count, stamp)
        };
    }

    fn refresh_models(p: &mut ProviderInfo) {
        let live = if matches!(p.cfg.provider, Provider::OpenCode | Provider::OpenCodeGo)
            && !p.cfg.command.trim().is_empty()
            && p.login != LoginState::NotInstalled
        {
            am_core::models::filter_opencode_models(p.cfg.provider.id(), &demo_opencode_models())
        } else {
            Vec::new()
        };
        p.models =
            am_core::models::effective_models_with_live(p.cfg.provider.id(), &p.cfg.models, &live);
    }

    fn finish_job(&mut self, cmd: ProviderCmd) {
        let stamp = chrono::Local::now().format("%H:%M").to_string();
        match cmd {
            ProviderCmd::CheckAll => {
                for p in &mut self.providers {
                    p.login_running = false;
                    p.checked_at = stamp.clone();
                    Self::refresh_models(p);
                }
            }
            ProviderCmd::TestLogin(prov) => {
                if let Some(p) = self.provider(prov) {
                    p.login_running = false;
                    p.checked_at = stamp;
                    Self::refresh_models(p);
                }
            }
            ProviderCmd::RefreshModels(prov) => {
                if let Some(p) = self.provider(prov) {
                    Self::finish_refresh(p, &stamp);
                }
            }
            ProviderCmd::RefreshAllModels => {
                for p in &mut self.providers {
                    if p.models_refresh.running {
                        Self::finish_refresh(p, &stamp);
                    }
                }
            }
            ProviderCmd::TestBrief(prov) => {
                if let Some(p) = self.provider(prov) {
                    p.brief_running = None;
                    // Demo: OpenCode never proves its brief; the others do.
                    p.brief = if matches!(prov, Provider::OpenCode | Provider::OpenCodeGo) {
                        BriefResult::Unconfirmed(
                            "Brief unconfirmed: no hook, no turn seen on screen, no .ack after 60 s; retried once, same result".into(),
                        )
                    } else {
                        BriefResult::Confirmed("Passed in 6.4 s · proof: .ack held the code".into())
                    };
                }
            }
            _ => {}
        }
        self.emit_providers();
    }
}

impl Backend for FakeBackend {
    fn workflow_review_available(&self) -> bool {
        self.workflow_review_available
    }

    fn workflow_review_choice(&self) -> Option<(Provider, String)> {
        self.workflow_review_choice.clone()
    }

    fn save_workflow_review_choice(&mut self, provider: Provider, model: &str) {
        self.workflow_review_choice = Some((provider, model.to_owned()));
    }
    fn trust_folders(&self) -> bool {
        self.trust
    }

    fn set_trust_folders(&mut self, on: bool) {
        self.trust = on;
    }

    fn queue_continue_on_failure(&self) -> bool {
        self.queue_continue_on_failure
    }

    fn set_queue_continue_on_failure(&mut self, on: bool) {
        self.queue_continue_on_failure = on;
        for sim in &mut self.sims {
            sim.queue_continue_on_failure = on;
            if on {
                let mut unpaused = false;
                if let Some(f) = sim.floor.as_mut() {
                    for q in f.queues.values_mut() {
                        if q.pause == QueuePause::AfterFailure {
                            q.pause = QueuePause::Running;
                            unpaused = true;
                        }
                    }
                }
                if unpaused {
                    sim.emit_floor();
                }
            }
        }
    }

    fn sleep_background_tabs_on_start(&self) -> bool {
        self.sleep_background_tabs_on_start
    }

    fn set_sleep_background_tabs(&mut self, on: bool) {
        self.sleep_background_tabs_on_start = on;
        for sim in &mut self.sims {
            sim.sleep_background_tabs_on_start = on;
            sim.events.push(EngineEvent::Sleep {
                floor: sim.fid,
                note: SleepNote::BackgroundTabsSetting { enabled: on },
            });
            sim.emit_floor();
        }
    }

    fn skip_settings(&self) -> SkipSettings {
        self.skip.clone()
    }

    fn ignore_limit_settings(&self) -> IgnoreLimitSettings {
        self.ignore_limit.clone()
    }

    fn set_ignore_limit(&mut self, provider: Provider, model: &str, ignore: bool) {
        self.ignore_limit.set(provider, model, ignore);
    }

    fn set_skip_permission(&mut self, provider: Provider, model: &str, skip: bool) {
        self.skip.set(provider, model, skip);
        self.refresh_skip();
    }

    fn open_floor(&mut self, path: PathBuf) -> Result<FloorId, String> {
        if !path.is_dir() {
            return Err(format!("Folder not found: {}", path.display()));
        }
        if self
            .sims
            .iter()
            .any(|s| s.floor.as_ref().is_some_and(|f| f.path == path))
        {
            return Err(format!("{} is already open in a tab.", path.display()));
        }
        let id = self.next_id;
        self.next_id += 1;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let mut sim = FloorSim::new(id);
        sim.queue_continue_on_failure = self.queue_continue_on_failure;
        sim.sleep_background_tabs_on_start = self.sleep_background_tabs_on_start;
        sim.open(path.clone());
        self.sims.push(sim);
        self.recent.retain(|r| r.path != path);
        self.recent.insert(
            0,
            RecentFolder {
                name,
                path,
                summary: "9 agents · opened just now".into(),
                exists: true,
            },
        );
        self.emit_providers();
        Ok(id)
    }

    fn close_floor(&mut self, floor: FloorId) {
        if let Some(path) = self
            .sims
            .iter()
            .find(|s| s.fid == floor)
            .and_then(|s| s.floor.as_ref().map(|f| f.path.clone()))
        {
            self.closed.retain(|c| *c != path);
            self.closed.insert(0, path);
            self.closed.truncate(10);
        }
        self.sims.retain(|s| s.fid != floor);
        if let Some(m) = &mut self.media {
            let evs = m.floor_closed(floor);
            self.events.extend(evs.into_iter().map(EngineEvent::Media));
        }
        self.emit_providers();
    }

    fn activate_floor(&mut self, floor: FloorId) {
        let _ = floor;
        #[cfg(test)]
        self.activated_floors.push(floor);
    }

    fn start_floor(&mut self, floor: FloorId) {
        let _ = floor;
        #[cfg(test)]
        self.started_floors.push(floor);
    }

    fn move_floor(&mut self, from: usize, to: usize) {
        if from < self.sims.len() && to < self.sims.len() {
            let s = self.sims.remove(from);
            self.sims.insert(to, s);
        }
    }

    fn restore_tabs(&mut self) -> Restored {
        // The demo keeps no tabs between runs. `AM_DEMO_OPEN=<folder>` opens one at start (screenshots).
        let mut r = Restored::default();
        if let Some(p) = std::env::var_os("AM_DEMO_OPEN").map(PathBuf::from) {
            let res = self.open_floor(p.clone());
            r.active = res.is_ok().then(|| p.clone());
            r.tabs.push((p, res));
        }
        r
    }

    fn recently_closed(&self) -> Vec<PathBuf> {
        self.closed.clone()
    }

    fn send(&mut self, floor: FloorId, cmd: EngineCommand) {
        if let EngineCommand::SetSleepBackgroundTabs(on) = cmd {
            self.set_sleep_background_tabs(on);
            return;
        }
        if let EngineCommand::CancelTurn(ref agent) = cmd {
            let prov_ok = self
                .sim(floor)
                .and_then(|s| s.floor.as_ref())
                .and_then(|f| f.agents.iter().find(|a| a.info.id == *agent))
                .map(|a| a.info.provider)
                .is_none_or(|p| {
                    self.providers
                        .iter()
                        .find(|i| i.cfg.provider == p)
                        .is_some_and(|i| i.cancel_enabled)
                });
            if !prov_ok {
                self.events.push(EngineEvent::Composer {
                    floor,
                    agent: agent.clone(),
                    note: ComposerNote::CancelRefused {
                        reason: "cancel key is not configured for this provider".into(),
                    },
                });
                return;
            }
        }
        let template_command = matches!(
            cmd,
            EngineCommand::PrdTemplateList { .. }
                | EngineCommand::PrdTemplateOpen { .. }
                | EngineCommand::PrdTemplateSave { .. }
                | EngineCommand::PrdTemplateRename { .. }
                | EngineCommand::PrdTemplateDelete { .. }
                | EngineCommand::PrdCreateCustom { .. }
        );
        if template_command {
            if let Some(sim) = self.sims.iter_mut().find(|s| s.fid == floor) {
                sim.init_prd();
                if let Some(prd) = sim.prd.as_mut() {
                    prd.templates = self.prd_templates.clone();
                }
                sim.send(cmd);
                if let Some(prd) = &sim.prd {
                    self.prd_templates = prd.templates.clone();
                }
            }
            let entries: Vec<_> = self
                .prd_templates
                .values()
                .map(|t| t.entry.clone())
                .collect();
            for sim in &self.sims {
                self.events.push(EngineEvent::Prd {
                    floor: sim.fid,
                    note: crate::prd::PrdNote::Extended(am_engine::PrdEvent::Templates {
                        request_id: 0,
                        entries: entries.clone(),
                    }),
                });
            }
        } else if let Some(s) = self.sim(floor) {
            s.send(cmd);
        }
        self.refresh_skip();
    }

    fn term_input(&mut self, floor: FloorId, agent: &str, bytes: Vec<u8>) {
        if let Some(s) = self.sim(floor) {
            s.term_input(agent, &bytes);
        }
    }

    fn term_resize(&mut self, floor: FloorId, agent: &str, cols: u16, rows: u16) {
        if let Some(s) = self.sim(floor) {
            s.term_resize(agent, cols, rows);
        }
    }

    fn watch_terminal(&mut self, floor: FloorId, agent: Option<String>) {
        if let Some(s) = self.sim(floor) {
            s.watch_terminal(agent);
        }
    }

    fn watch_terminal_extra(&mut self, floor: FloorId, agent: Option<String>) {
        if let Some(s) = self.sim(floor) {
            s.watch_terminal_extra(agent);
        }
    }

    fn read_log(&mut self, floor: FloorId, all: bool) {
        if let Some(s) = self.sim(floor) {
            s.read_log(all);
        }
    }

    fn read_fleet(&mut self, floor: FloorId) {
        if let Some(s) = self.sim(floor) {
            s.read_fleet();
        }
    }

    fn activity_load(&mut self, floor: FloorId, agent: &str, before: Option<u64>, limit: usize) {
        if let Some(s) = self.sim(floor) {
            if let Some(r) = s.activity_ref(agent) {
                s.activity.watch(agent);
                let n = s.activity.load(&r, before, limit);
                s.activity_notes(vec![n]);
            }
        }
    }

    fn activity_unwatch(&mut self, floor: FloorId, agent: &str) {
        if let Some(s) = self.sim(floor) {
            s.activity.unwatch(agent);
        }
    }

    fn activity_search(
        &mut self,
        floor: FloorId,
        agent: &str,
        query: crate::activity::ActivityQuery,
    ) {
        if let Some(s) = self.sim(floor) {
            if let Some(r) = s.activity_ref(agent) {
                let n = s.activity.search(&r, &query);
                s.activity_notes(vec![n]);
            }
        }
    }

    fn activity_set_on(&mut self, floor: FloorId, on: bool) {
        if let Some(s) = self.sim(floor) {
            s.activity.set_on(on);
        }
    }

    fn provider_cmd(&mut self, cmd: ProviderCmd) {
        let due = self.tick + 15;
        match cmd {
            ProviderCmd::CheckAll => {
                for p in &mut self.providers {
                    p.login_running = p.installed();
                }
                self.jobs.push((due, ProviderCmd::CheckAll));
            }
            ProviderCmd::TestLogin(prov) => {
                if let Some(p) = self.provider(prov) {
                    p.login_running = true;
                }
                self.jobs.push((due, ProviderCmd::TestLogin(prov)));
            }
            ProviderCmd::RefreshModels(prov) => {
                if let Some(p) = self.provider(prov) {
                    if p.can_refresh_models() {
                        p.models_refresh.running = true;
                        self.jobs.push((due, ProviderCmd::RefreshModels(prov)));
                    }
                }
            }
            ProviderCmd::RefreshAllModels => {
                for p in &mut self.providers {
                    if p.can_refresh_models() {
                        p.models_refresh.running = true;
                    }
                }
                self.jobs.push((due, ProviderCmd::RefreshAllModels));
            }
            ProviderCmd::TestBrief(prov) => {
                if let Some(p) = self.provider(prov) {
                    p.brief_running = Some("9F2C".into());
                }
                self.jobs.push((due + 15, ProviderCmd::TestBrief(prov)));
            }
            ProviderCmd::Save(cfg) => {
                if let Some(p) = self.provider(cfg.provider) {
                    p.cfg = cfg;
                    p.sync_cancel();
                    Self::refresh_models(p);
                }
            }
            ProviderCmd::Reset(prov) => {
                if let Some(p) = self.provider(prov) {
                    p.cfg = ProviderConfig::defaults(prov);
                    p.sync_cancel();
                    Self::refresh_models(p);
                }
            }
            ProviderCmd::LoginInTerminal(prov) => {
                if let Some(p) = self.provider(prov) {
                    p.login_detail = "Login opened in a terminal pane (demo). Finish it there, then press Test login.".into();
                }
            }
        }
        self.emit_providers();
    }

    fn providers(&self) -> Vec<ProviderInfo> {
        self.providers.clone()
    }

    fn poll(&mut self) -> Vec<EngineEvent> {
        self.tick += 1;
        self.refresh_skip();
        let now = self.tick;
        let due: Vec<ProviderCmd> = {
            let mut out = Vec::new();
            self.jobs.retain(|(t, c)| {
                if *t <= now {
                    out.push(c.clone());
                    false
                } else {
                    true
                }
            });
            out
        };
        for c in due {
            self.finish_job(c);
        }
        let mut out = std::mem::take(&mut self.events);
        if let Some(m) = &mut self.media {
            out.extend(m.poll().into_iter().map(EngineEvent::Media));
        }
        for s in &mut self.sims {
            out.extend(s.poll());
        }
        out
    }

    fn recent_folders(&self) -> Vec<RecentFolder> {
        self.recent
            .iter()
            .map(|r| RecentFolder {
                exists: Path::new(&r.path).is_dir(),
                ..r.clone()
            })
            .collect()
    }

    fn forget_folder(&mut self, path: &Path) {
        self.recent.retain(|r| r.path != path);
    }

    fn provider_checks(&self) -> Vec<ProviderCheck> {
        self.checks.clone()
    }

    fn media_cmd(&mut self, floor: FloorId, cmd: crate::media::MediaCmd) {
        let name = self
            .sim(floor)
            .and_then(|s| s.floor.as_ref().map(|f| f.name.clone()))
            .unwrap_or_default();
        let m = self
            .media
            .get_or_insert_with(|| crate::fake_media::DemoMedia::seed(&name));
        let evs = m.handle(floor, &cmd);
        self.events.extend(evs.into_iter().map(EngineEvent::Media));
    }

    fn media_available(&self) -> bool {
        true
    }

    fn mode_label(&self) -> Option<&'static str> {
        Some("demo data")
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}
