//! The Activity tab (milestone 12, M12-F01 to F03): what the `Message::Activity` arms do and how
//! the engine's pages, new entries and search answers land in `activity_ui`.

use iced::Task;

use crate::activity::*;
use crate::app::*;
use crate::model::*;

fn scroll_end() -> Task<Message> {
    iced::widget::operation::snap_to_end(iced::widget::Id::new(SCROLL_ID))
}

impl App {
    fn activity_key(&self) -> Option<(FloorId, String)> {
        Some((self.active_floor_id()?, self.detail_agent()?))
    }

    /// Keeps the engine's watch in step with what is on screen: the tab opens (the newest page is
    /// asked for and the agent is watched) and closes (unwatched) from any screen change.
    pub(crate) fn activity_sync(&mut self) {
        let want = match (self.detail_tab, self.activity_key()) {
            (DetailTab::Activity, Some(k)) => Some(k),
            _ => None,
        };
        if want == self.activity_watch {
            return;
        }
        if let Some((f, a)) = self.activity_watch.take() {
            self.backend.activity_unwatch(f, &a);
        }
        if let Some((f, a)) = want {
            let st = self.activity_ui.entry((f, a.clone())).or_default();
            st.at_bottom = true;
            st.pill = 0;
            st.loading_older = false;
            self.backend.activity_load(f, &a, None, PAGE);
            self.activity_watch = Some((f, a));
        }
    }

    /// An answer from the engine. Returns the scroll to the bottom when the view should follow.
    pub(crate) fn apply_activity_note(
        &mut self,
        floor: FloorId,
        note: ActivityNote,
    ) -> Task<Message> {
        let watching = |me: &Self, agent: &str| {
            me.activity_watch
                .as_ref()
                .is_some_and(|(f, a)| *f == floor && a == agent)
        };
        match note {
            ActivityNote::Page { agent, page } => {
                let follow = watching(self, &agent);
                let st = self.activity_ui.entry((floor, agent)).or_default();
                let older = st.loading_older;
                st.apply_page(page);
                if follow && !older {
                    return scroll_end();
                }
            }
            ActivityNote::New { agent, entries } => {
                let follow = watching(self, &agent);
                let st = self.activity_ui.entry((floor, agent)).or_default();
                st.apply_new(entries);
                if follow && st.at_bottom {
                    return scroll_end();
                }
            }
            ActivityNote::Found {
                agent,
                query,
                entries,
                more,
            } => {
                let st = self.activity_ui.entry((floor, agent)).or_default();
                st.searching = false;
                st.found = Some(Found {
                    query,
                    entries,
                    more,
                });
            }
        }
        Task::none()
    }

    pub(crate) fn update_activity(&mut self, m: ActivityMsg) -> Task<Message> {
        // Messages that do not need the open agent's state.
        match m {
            ActivityMsg::Copy(text) => return iced::clipboard::write(text),
            ActivityMsg::OpenGuardrails => return self.update(Message::Nav(Screen::Guardrails)),
            ActivityMsg::OpenMessage(id) => {
                self.msg_ui.dir = MsgDir::All;
                self.msg_ui.act = None;
                self.msg_ui.search.clear();
                self.msg_ui.selected = Some(id);
                return self.update(Message::DetailTab(DetailTab::Messages));
            }
            _ => {}
        }
        let Some(key) = self.activity_key() else {
            return Task::none();
        };
        let (floor, agent) = key.clone();
        let st = self.activity_ui.entry(key).or_default();
        match m {
            ActivityMsg::Chip(c) => st.toggle_chip(c),
            ActivityMsg::FailedOnly(b) => st.failed_only = b,
            ActivityMsg::Search(s) => st.search = s,
            ActivityMsg::ToggleTurn(n) => {
                let now = st.blocks().into_iter().find_map(|b| match b {
                    Block::Turn { head, expanded, .. } => match &st.entries[head].detail {
                        Detail::Turn { n: m, .. } if *m == n => Some(expanded),
                        _ => None,
                    },
                    _ => None,
                });
                st.turn_open.insert(n, !now.unwrap_or(false));
            }
            ActivityMsg::ToggleRow(seq) => {
                if !st.row_open.remove(&seq) {
                    st.row_open.insert(seq);
                }
            }
            ActivityMsg::FilesToggle => st.files_open = !st.files_open,
            ActivityMsg::LoadOlder => {
                if let (Some(before), true, false) =
                    (st.oldest_seq(), st.has_older, st.loading_older)
                {
                    st.loading_older = true;
                    self.backend
                        .activity_load(floor, &agent, Some(before), PAGE);
                }
            }
            ActivityMsg::Scrolled(bottom) => {
                st.at_bottom = bottom;
                if bottom {
                    st.pill = 0;
                }
            }
            ActivityMsg::JumpBottom => {
                st.pill = 0;
                st.at_bottom = true;
                return scroll_end();
            }
            ActivityMsg::SearchAll => {
                if !st.search.trim().is_empty() {
                    st.searching = true;
                    let q = st.query();
                    self.backend.activity_search(floor, &agent, q);
                }
            }
            ActivityMsg::BackToTimeline => {
                st.found = None;
                st.searching = false;
            }
            ActivityMsg::SetOn(on) => {
                st.on = on;
                self.backend.activity_set_on(floor, on);
                if on {
                    st.loading_older = false;
                    self.backend.activity_load(floor, &agent, None, PAGE);
                }
            }
            ActivityMsg::Export => {
                let text = st.export_text();
                return Task::perform(
                    async move {
                        let Some(h) = rfd::AsyncFileDialog::new()
                            .set_title("Save the activity entries")
                            .set_file_name("activity.jsonl")
                            .save_file()
                            .await
                        else {
                            return Err(String::new());
                        };
                        let p = h.path().to_path_buf();
                        std::fs::write(&p, text)
                            .map(|_| p.display().to_string())
                            .map_err(|e| e.to_string())
                    },
                    |r| Message::Activity(ActivityMsg::Exported(r)),
                );
            }
            ActivityMsg::Exported(r) => {
                st.note = match r {
                    Ok(p) => Some(format!("Saved {p}")),
                    Err(e) if e.is_empty() => None,
                    Err(e) => Some(format!("Export failed: {e}")),
                };
            }
            ActivityMsg::Copy(_) | ActivityMsg::OpenGuardrails | ActivityMsg::OpenMessage(_) => {}
        }
        Task::none()
    }
}
