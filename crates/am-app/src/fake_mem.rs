//! Demo memory and skills (milestone 4) for the demo backend: in-memory `memory.md`, `handoff.md`,
//! an archive and a skill list per agent. The cap and trim rules follow plan 3.8 in a simple way:
//! over the cap, the oldest non-Rules notes move word for word into a raw archive file.

use std::collections::HashMap;
use std::path::Path;

use crate::bridge::{EngineCommand, EngineEvent};
use crate::model::*;

/// After a trim memory sits at this share of the cap.
const CAP_LOW_PERCENT: u64 = 75;

#[derive(Default, Clone)]
struct AgentMem {
    /// (heading, body); the Rules section is first.
    sections: Vec<(String, String)>,
    /// (heading, touched, body), oldest first.
    handoff: Vec<(String, String, String)>,
    index: Vec<ArchiveEntry>,
    /// (file name, text)
    raw: Vec<(String, String)>,
    skills: Vec<SkillInfo>,
}

pub struct DemoMem {
    cap: u64,
    agents: HashMap<String, AgentMem>,
    clock: u32,
}

impl DemoMem {
    pub fn new() -> Self {
        Self {
            cap: MEMORY_CAP_DEFAULT,
            agents: HashMap::new(),
            clock: 0,
        }
    }

    fn stamp(&mut self) -> String {
        self.clock += 1;
        format!(
            "2026-11-14T{:02}:{:02}:00Z",
            10 + self.clock / 60,
            self.clock % 60
        )
    }

    fn agent(&mut self, id: &str) -> &mut AgentMem {
        if !self.agents.contains_key(id) {
            let mut m = AgentMem::default();
            m.sections.push((
                "📏 Rules (never moved)".into(),
                "- Round half-even, never half-up.\n- Write progress before stopping.".into(),
            ));
            for i in 1..=6 {
                m.sections.push((
                    format!("Note {i}: ledger detail"),
                    format!("Durable fact number {i}. ").repeat(40),
                ));
            }
            for i in 1..=4 {
                m.handoff.push((
                    format!("TASK-{i} | piece of work {i}"),
                    format!("2026-11-1{i}T09:00:00Z"),
                    "State: in progress\nNext: finish\nFiles: src/lib.rs\nOpen: none".into(),
                ));
            }
            m.skills.push(SkillInfo {
                name: "capabilities".into(),
                description: "What this agent can do and how to call it.".into(),
                path: format!(".claude\\skills\\capabilities (demo, {id})"),
                bytes: 4300,
            });
            self.agents.insert(id.to_string(), m);
        }
        self.agents.get_mut(id).unwrap()
    }

    fn memory_text(m: &AgentMem) -> String {
        m.sections
            .iter()
            .map(|(h, b)| format!("## {h}\n\n{b}\n"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn handoff_text(m: &AgentMem) -> String {
        let mut s = String::from("# Handoff\n\n");
        for (h, t, b) in &m.handoff {
            s.push_str(&format!("## {h}\n_touched: {t}_\n\n{b}\n\n"));
        }
        s
    }

    fn view(&self, id: &str) -> MemoryData {
        let empty = AgentMem::default();
        let m = self.agents.get(id).unwrap_or(&empty);
        let memory = Self::memory_text(m);
        MemoryData {
            memory_bytes: memory.len() as u64,
            cap_bytes: self.cap,
            rules: m
                .sections
                .iter()
                .find(|(h, _)| is_rules_heading(h))
                .map(|(h, b)| format!("## {h}\n\n{b}\n"))
                .unwrap_or_default(),
            handoff: Self::handoff_text(m),
            handoff_sections: m
                .handoff
                .iter()
                .map(|(h, t, _)| HandoffSec {
                    title: h.clone(),
                    touched: Some(t.clone()),
                })
                .collect(),
            archive_index: m.index.clone(),
            archive_files: m.raw.iter().map(|(f, _)| f.clone()).collect(),
            memory,
        }
    }

    /// Trim: memory to 75 % of the cap (oldest non-Rules notes first), handoff to 12 sections.
    fn compact(&mut self, id: &str) -> bool {
        self.agent(id);
        let cap = self.cap;
        let now = self.stamp();
        let m = self.agents.get_mut(id).unwrap();
        let mut moved = false;
        if Self::memory_text(m).len() as u64 > cap {
            let low = cap * CAP_LOW_PERCENT / 100;
            let file = format!("memory-archive-raw-{}.md", m.raw.len() + 1);
            let mut text = String::new();
            let mut any = false;
            while Self::memory_text(m).len() as u64 > low {
                let Some(pos) = m.sections.iter().position(|(h, _)| !is_rules_heading(h)) else {
                    break;
                };
                let (h, b) = m.sections.remove(pos);
                let block = format!("## {h}\n\n{b}\n\n");
                m.index.push(ArchiveEntry {
                    time: now.clone(),
                    source: "memory.md".into(),
                    file: file.clone(),
                    title: h,
                    bytes: block.len() as u64,
                });
                text.push_str(&block);
                any = true;
            }
            if any {
                m.raw.push((file, text));
                moved = true;
            }
        }
        if m.handoff.len() > HANDOFF_KEEP {
            let file = format!("memory-archive-raw-{}.md", m.raw.len() + 1);
            let mut text = String::new();
            while m.handoff.len() > HANDOFF_KEEP {
                let (h, t, b) = m.handoff.remove(0);
                let block = format!("## {h}\n_touched: {t}_\n\n{b}\n\n");
                m.index.push(ArchiveEntry {
                    time: now.clone(),
                    source: "handoff.md".into(),
                    file: file.clone(),
                    title: h,
                    bytes: block.len() as u64,
                });
                text.push_str(&block);
            }
            m.raw.push((file, text));
            moved = true;
        }
        moved
    }

    /// The agent's summary step of a clear: a stamped handoff section, then the trim.
    pub fn after_clear(&mut self, fid: FloorId, id: &str, name: &str) -> Vec<EngineEvent> {
        self.agent(id);
        let now = self.stamp();
        let m = self.agents.get_mut(id).unwrap();
        m.handoff.push((
            format!("clear | summary before clear ({name})"),
            now,
            "State: context cleared (demo)\nNext: continue from the brief\nFiles: n/a\nOpen: none"
                .into(),
        ));
        self.compact(id);
        vec![EngineEvent::Memory {
            floor: fid,
            agent: id.to_string(),
            data: Box::new(self.view(id)),
        }]
    }

    pub fn handle(&mut self, fid: FloorId, cmd: EngineCommand) -> Vec<EngineEvent> {
        let mem = |s: &Self, id: &str| EngineEvent::Memory {
            floor: fid,
            agent: id.to_string(),
            data: Box::new(s.view(id)),
        };
        let skills = |s: &mut Self, id: &str| EngineEvent::Skills {
            floor: fid,
            agent: id.to_string(),
            data: SkillsData {
                verified: true,
                skills: s.agent(id).skills.clone(),
                dir: ".claude/skills".into(),
                install_allowed: true,
                note: "Claude Code: a marker skill was used through --add-dir (demo).".into(),
                not_loaded: false,
            },
        };
        match cmd {
            EngineCommand::ReadMemory(id) => {
                self.agent(&id);
                vec![mem(self, &id)]
            }
            EngineCommand::CompactMemory(id) => {
                self.compact(&id);
                vec![mem(self, &id)]
            }
            EngineCommand::ReadArchive { agent, file } => {
                let text = self
                    .agent(&agent)
                    .raw
                    .iter()
                    .find(|(f, _)| *f == file)
                    .map(|(_, t)| t.clone())
                    .unwrap_or_default();
                vec![EngineEvent::ArchiveText {
                    floor: fid,
                    agent,
                    file,
                    text,
                }]
            }
            EngineCommand::SetMemoryCap(b) => {
                self.cap = b.max(MEMORY_CAP_MIN);
                let ids: Vec<String> = self.agents.keys().cloned().collect();
                for id in &ids {
                    self.compact(id);
                }
                ids.iter().map(|id| mem(self, id)).collect()
            }
            EngineCommand::ListSkills(id) => vec![skills(self, &id)],
            EngineCommand::InstallSkill {
                agent,
                source,
                replace,
            } => {
                let Ok(text) = std::fs::read_to_string(source.join("SKILL.md")) else {
                    return vec![EngineEvent::Error(format!(
                        "{} has no SKILL.md; nothing installed",
                        source.display()
                    ))];
                };
                let name = source
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let desc = text
                    .lines()
                    .find_map(|l| l.strip_prefix("description:"))
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let a = self.agent(&agent);
                if a.skills.iter().any(|s| s.name == name) && !replace {
                    return vec![EngineEvent::Error(format!(
                        "a skill named {name} is already installed"
                    ))];
                }
                a.skills.retain(|s| s.name != name);
                a.skills.push(SkillInfo {
                    path: Path::new(".claude")
                        .join("skills")
                        .join(&name)
                        .display()
                        .to_string(),
                    name,
                    description: desc,
                    bytes: text.len() as u64,
                });
                vec![skills(self, &agent)]
            }
            EngineCommand::RemoveSkill { agent, name } => {
                self.agent(&agent).skills.retain(|s| s.name != name);
                vec![skills(self, &agent)]
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(ev: &[EngineEvent]) -> MemoryData {
        ev.iter()
            .rev()
            .find_map(|e| match e {
                EngineEvent::Memory { data, .. } => Some((**data).clone()),
                _ => None,
            })
            .expect("a memory event")
    }

    #[test]
    fn over_cap_moves_oldest_notes_word_for_word_and_keeps_rules() {
        let mut m = DemoMem::new();
        let before = memory(&m.handle(1, EngineCommand::ReadMemory("a".into())));
        assert!(before.rules.contains("half-even"));
        let first_note = split_sections(&before.memory)[1].clone();
        let ev = m.handle(1, EngineCommand::SetMemoryCap(MEMORY_CAP_MIN));
        let after = memory(&ev);
        assert!(after.memory_bytes <= MEMORY_CAP_MIN);
        assert!(after.rules.contains("half-even"), "Rules never move");
        assert!(!after.archive_files.is_empty());
        let raw = match &m.handle(
            1,
            EngineCommand::ReadArchive {
                agent: "a".into(),
                file: after.archive_files[0].clone(),
            },
        )[0]
        {
            EngineEvent::ArchiveText { text, .. } => text.clone(),
            _ => panic!("archive text"),
        };
        assert!(raw.contains(&first_note.1), "moved text is word for word");
        assert!(after
            .archive_index
            .iter()
            .any(|e| e.title == first_note.0 && e.source == "memory.md"));
    }

    #[test]
    fn handoff_keeps_twelve_sections() {
        let mut m = DemoMem::new();
        m.handle(1, EngineCommand::ReadMemory("a".into()));
        let mut last = MemoryData::default();
        for _ in 0..10 {
            last = memory(&m.after_clear(1, "a", "Alpha"));
        }
        assert_eq!(last.handoff_sections.len(), HANDOFF_KEEP);
        assert!(last.archive_index.iter().any(|e| e.source == "handoff.md"));
    }

    #[test]
    fn skills_install_replace_and_remove() {
        let dir = std::env::temp_dir().join(format!("am-fake-skill-{}", std::process::id()));
        let skill = dir.join("my-skill");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(
            skill.join("SKILL.md"),
            "---
description: hi
---
",
        )
        .unwrap();
        let mut m = DemoMem::new();
        let install = |m: &mut DemoMem, replace| {
            m.handle(
                1,
                EngineCommand::InstallSkill {
                    agent: "a".into(),
                    source: skill.clone(),
                    replace,
                },
            )
        };
        assert!(
            matches!(&install(&mut m, false)[0], EngineEvent::Skills { data, .. } if data.skills.iter().any(|s| s.name == "my-skill"))
        );
        assert!(matches!(&install(&mut m, false)[0], EngineEvent::Error(_)));
        assert!(matches!(
            &install(&mut m, true)[0],
            EngineEvent::Skills { .. }
        ));
        let ev = m.handle(
            1,
            EngineCommand::RemoveSkill {
                agent: "a".into(),
                name: "my-skill".into(),
            },
        );
        assert!(
            matches!(&ev[0], EngineEvent::Skills { data, .. } if !data.skills.iter().any(|s| s.name == "my-skill"))
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
