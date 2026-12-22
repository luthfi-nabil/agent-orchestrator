//! Floor methods for editing an agent and for its memory and skills (split from `floor.rs`).

use super::*;

impl Floor {
    pub(crate) fn edit_agent(&mut self, id: &str, patch: AgentPatch) {
        let restart = patch.provider.is_some()
            || patch.model.is_some()
            || patch.cwd.is_some()
            || patch.command.is_some()
            || patch.permission_mode.is_some();
        let before = self.registry.get(id).cloned();
        match self.registry.update(&self.layout, id, patch) {
            Ok(rec) => {
                // A session belongs to one CLI and one working folder (M22).
                let moved = before.is_some_and(|b| {
                    let name = crate::provider_screen::canonical;
                    b.cwd != rec.cwd || name(&b.provider) != name(&rec.provider)
                });
                if moved {
                    self.forget_session(id);
                }
                // Settings that shape the launch line only apply to the next start; restart now
                // if the agent is running so the change is not silently ignored.
                if restart
                    && !rec.archived
                    && (self.rts.get(id).is_some_and(|r| r.alive())
                        || self.stops.has_start_session(id))
                {
                    self.stop_session_async(
                        id,
                        crate::stop::AfterStop::StartSession {
                            boot: None,
                            forget_session: moved,
                            apply_lead_defaults: false,
                            clear_breaker_and_budget: false,
                            clear_session_missing: false,
                            mark_clear_brief_wait: false,
                            spawn_log_event: None,
                        },
                    );
                }
            }
            Err(e) => self.fault(
                "floor.agent_edit",
                Some(id),
                format!("cannot edit {id}: {e}"),
            ),
        }
    }

    /// Trim `memory.md` to the cap and `handoff.md` to 12 sections; tell the UI what moved.
    pub(crate) fn compact_memory(&mut self, id: &str) -> Vec<am_core::memory::ArchiveReport> {
        let a = self.layout.agent(id);
        match am_core::memory::compact(&a, self.settings.memory_cap_bytes) {
            Ok(reports) => {
                for r in &reports {
                    self.log(
                        EventKind::MemoryArchive,
                        Some(id),
                        json!({ "source": r.source, "moved": r.moved, "bytes": r.bytes_moved,
                                "file": r.archive_file }),
                    );
                }
                if !reports.is_empty() {
                    self.emit_memory(id);
                }
                reports
            }
            Err(e) => {
                self.fault(
                    "memory.trim",
                    Some(id),
                    format!("cannot trim memory of {id}: {e}"),
                );
                vec![]
            }
        }
    }

    pub(crate) fn emit_memory(&self, id: &str) {
        let view = am_core::memory::view(&self.layout.agent(id), self.settings.memory_cap_bytes);
        self.emit(EngineEvent::Memory(Box::new(MemoryEvent {
            agent: id.to_owned(),
            view,
        })));
    }

    /// The skills plan and folder of an agent's provider; moves skills an earlier build stored in
    /// `.claude/skills` once, when this provider reads another folder (M9-B08).
    pub(crate) fn skills_root(
        &self,
        id: &str,
    ) -> (am_core::skills::SkillsPlan, std::path::PathBuf) {
        let provider = self
            .registry
            .get(id)
            .map(|r| r.provider.clone())
            .unwrap_or_default();
        let plan = self.providers.skills_plan(&provider);
        let a = self.layout.agent(id);
        let root = if plan.dir.is_empty() {
            a.skills() // listed and removable even when install is off
        } else {
            plan.dir
                .split('/')
                .fold(a.dir().to_path_buf(), |p, part| p.join(part))
        };
        if !plan.dir.is_empty() && root != a.skills() {
            self.move_old_skills(id, &a.skills(), &root);
        }
        (plan, root)
    }

    /// One-time move of skills from the old canonical folder to the provider's own folder.
    fn move_old_skills(&self, id: &str, from: &std::path::Path, to: &std::path::Path) {
        let old = am_core::skills::list_in(from);
        if old.is_empty() {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(to) {
            self.fault(
                "skills.migrate",
                Some(id),
                format!("cannot make {}: {e}", to.display()),
            );
            return;
        }
        for sk in old {
            let dest = to.join(&sk.name);
            if dest.exists() {
                continue;
            }
            match std::fs::rename(&sk.path, &dest) {
                Ok(()) => self.log(
                    EventKind::Skill,
                    Some(id),
                    json!({ "action": "move", "skill": sk.name, "to": dest.display().to_string() }),
                ),
                Err(e) => self.fault(
                    "skills.migrate",
                    Some(id),
                    format!("cannot move skill {}: {e}", sk.name),
                ),
            }
        }
    }

    pub(crate) fn emit_skills(&self, id: &str) {
        let (plan, root) = self.skills_root(id);
        self.emit(EngineEvent::Skills(SkillsView {
            agent: id.to_owned(),
            support: plan.support,
            skills: am_core::skills::list_in(&root),
            dir: plan.dir.clone(),
            install_allowed: plan.install_allowed(),
            note: plan.note,
        }));
    }
}
