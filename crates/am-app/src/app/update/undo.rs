//! `Message::Undo` (M27 F7, owned by m27-fe2): records text edits and replays undo/redo.
use crate::app::*;
use crate::undo::{page_of, DocSnap, DocStore, DocTarget, Replay, UndoKey, UndoMsg};
use iced::advanced::widget::operation::{Focusable, Operation, Outcome};
use iced::widget::text_editor::Action;
use iced::widget::Id;
use iced::{Rectangle, Task};
use std::time::Instant;

/// Finds the focused widget that has an id. It always answers (unlike `find_focused`, which stays
/// silent when nothing is focused): `(focused something, its history key if it has one)`.
struct FindFocusedKey {
    keys: Vec<(Id, String)>,
    any: bool,
    key: Option<String>,
}

impl Operation<(bool, Option<String>)> for FindFocusedKey {
    fn focusable(&mut self, id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused() {
            if let Some(id) = id {
                self.any = true;
                self.key = self
                    .keys
                    .iter()
                    .find(|(k, _)| k == id)
                    .map(|(_, name)| name.clone());
            }
        }
    }

    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<(bool, Option<String>)>)) {
        operate(self);
    }

    fn finish(&self) -> Outcome<(bool, Option<String>)> {
        Outcome::Some((self.any, self.key.clone()))
    }
}

impl App {
    pub(crate) fn update_undo(&mut self, msg: UndoMsg) -> Task<Message> {
        let now = Instant::now();
        match msg {
            UndoMsg::Request {
                win,
                redo,
                fallback,
            } => {
                self.undo.key_win = Some(win);
                // Which text box has the focus? The answer comes back as `Focused`.
                let keys = self.undo.ids().map(|k| (Id::from(k.clone()), k)).collect();
                iced::advanced::widget::operate(FindFocusedKey {
                    keys,
                    any: false,
                    key: None,
                })
                .map(move |(any, key)| {
                    Message::Undo(UndoMsg::Focused {
                        any,
                        id: key,
                        redo,
                        fallback: fallback.clone(),
                    })
                })
            }
            UndoMsg::Focused {
                any,
                id,
                redo,
                fallback,
            } => self.undo_key(any, id, redo, fallback, None),
            UndoMsg::Input {
                id,
                before,
                after,
                f,
            } => {
                self.undo.record_input(&id, &before, &after, &f, now);
                self.update((f.0)(after))
            }
            UndoMsg::Edited {
                id,
                before,
                action,
                f,
            } => {
                if let Action::Edit(edit) = &action {
                    self.undo.record_edit(&id, &before, edit, &f, now);
                }
                self.update((f.0)(action))
            }
            UndoMsg::Moved { id, action, f } => {
                self.undo.cursor_moved(&id);
                self.update((f.0)(action))
            }
            UndoMsg::Step { id, redo, current } => {
                self.undo.key_win = None;
                self.undo_key(true, Some(id), redo, None, Some(current))
            }
            UndoMsg::Doc {
                target,
                store,
                after,
            } => {
                self.restore_doc(target, &store, after);
                Task::none()
            }
            UndoMsg::DocUndo(target) => self.undo_doc(target),
            UndoMsg::DropScope(prefix) => {
                self.undo.drop_scope(&prefix);
                // Search boxes keyed by a bare widget id have no floor in their key.
                self.undo.drop_raw();
                Task::none()
            }
        }
    }

    /// Turns a rewrite that was just loaded into an editor (PRD or workflow) into one undo step,
    /// and a regenerated template into one.
    pub(crate) fn undo_doc_sync(&mut self) {
        let mut loaded: Vec<(DocTarget, DocSnap)> = self
            .prd_ui
            .iter_mut()
            .filter_map(|(f, ui)| ui.pending_doc_step.take().map(|s| (DocTarget::Prd(*f), s)))
            .collect();
        loaded.extend(self.workflow_ui.iter_mut().filter_map(|(f, ui)| {
            ui.pending_rewrite
                .take()
                .map(|s| (DocTarget::Workflow(*f), s))
        }));
        for (target, before) in loaded {
            self.doc_external(target, before);
        }
        let regens: Vec<(FloorId, (String, String))> = self
            .prd_ui
            .iter_mut()
            .filter_map(|(f, ui)| ui.extended.pending_template_regen.take().map(|s| (*f, s)))
            .collect();
        for (fid, (before, after)) in regens {
            let Some(ui) = self.prd_ui.get(&fid) else {
                continue;
            };
            let scope = crate::screens::prd_templates::template_scope(&ui.extended);
            let key = UndoKey::new("prd.template.markdown", Self::undo_scope_in(fid, &scope));
            if self.undo.replaying {
                self.undo.follow_regen(&key.id(), &after);
                continue;
            }
            let f = crate::undo::ActionFn(std::sync::Arc::new(|a| {
                Message::Prd(crate::prd::PrdMsg::TemplateEdit(a))
            }));
            self.undo
                .record_editor_regen(&key.id(), &before, &after, &f, Instant::now());
        }
        self.undo.end_message();
    }

    /// The editor page that Ctrl+Z in `win` (`None`: the main window) is about.
    fn undo_page(&self, win: Option<iced::window::Id>) -> Option<String> {
        if self.modal.is_some() || win.is_some_and(|w| Some(w) != self.main_win) {
            return None;
        }
        let fid = self.active_floor_id()?;
        match self.screen {
            Screen::Prds => {
                let ai = self.prd_ai.get(&fid);
                if ai.is_some_and(|a| a.preview.is_some() || a.gen.is_some()) {
                    return None;
                }
                let ui = self.prd_ui.get(&fid)?;
                let editing = matches!(ui.stage, crate::prd::PrdStage::Editing);
                if editing && ai.is_some_and(|a| a.review.is_some()) {
                    None
                } else if ui.extended.manage_templates {
                    let scope = crate::screens::prd_templates::template_scope(&ui.extended);
                    Some(format!("f{fid}/{}", scope.trim_end_matches('/')))
                } else if editing {
                    ui.open_id.as_ref().map(|p| format!("f{fid}/prd:{p}"))
                } else {
                    None
                }
            }
            Screen::Workflow => {
                let ui = self.workflow_ui.get(&fid)?;
                let other = ui.review_open
                    || ui.drift_preview.is_some()
                    || ui.drift_pending.is_some()
                    || ui.drift_resolving;
                (!other && ui.doc.is_some()).then(|| format!("f{fid}/workflow"))
            }
            _ => None,
        }
    }

    /// Ctrl+Z / Ctrl+Y: `id` is the history of the focused box, `any` says that a box has the
    /// focus, `current` is its text when it is an editor.
    fn undo_key(
        &mut self,
        any: bool,
        id: Option<String>,
        redo: bool,
        fallback: Option<Box<Message>>,
        current: Option<String>,
    ) -> Task<Message> {
        let win = self.undo.key_win.take();
        let page = self.undo_page(win).filter(|p| self.undo.has_doc(p));
        let Some(page) = page else {
            return match (any, id) {
                (_, Some(id)) => self.undo_step(&id, redo, current.as_deref()),
                // A focused box without history, or one that is protected: the key stays here.
                (true, None) => Task::none(),
                (false, None) => match fallback {
                    Some(m) => Task::done(*m),
                    None => Task::none(),
                },
            };
        };
        // The focused box goes first while its step is newer than the document's.
        if let Some(id) = &id {
            if let Some(stamp) = self.undo.top(id, redo) {
                let in_page = page_of(id).as_ref() == Some(&page);
                let first = self
                    .undo
                    .top_doc(&page, redo)
                    .map_or(!in_page, |doc| stamp >= doc);
                if first {
                    if let Some(replay) = self.undo.step(id, redo, current.as_deref()) {
                        return self.run_replay(&replay);
                    }
                }
            }
        }
        // Otherwise the newest step of the page; a stale history is dropped and the next tried.
        for _ in 0..8 {
            let Some(pick) = self.undo.newest(&page, redo) else {
                break;
            };
            let text = if id.as_ref() == Some(&pick) && current.is_some() {
                current.clone()
            } else {
                self.undo_reveal(&pick)
            };
            match self.undo.step(&pick, redo, text.as_deref()) {
                Some(replay) => return self.run_replay(&replay),
                None => self.undo.reset(&pick),
            }
        }
        Task::none()
    }

    /// Shows the section whose box `id` is, so that replaying its step changes that section, and
    /// gives the editor's text. A box of a section that is gone loses its history.
    fn undo_reveal(&mut self, id: &str) -> Option<String> {
        use crate::prd::PrdMsg;
        use crate::workflow::WorkflowMsg;
        let fid = self.active_floor_id()?;
        let (field, scope) = id.split_once('@')?;
        let rest = scope.split_once('/')?.1;
        match field {
            "prd.desc" | "prd.list_item" | "prd.section_title" => {
                let mut parts = rest.split_once('/')?.1.split('/');
                let (sec, idx) = (parts.next()?.to_owned(), parts.next());
                let ui = self.prd_ui.get(&fid)?;
                if !ui.doc.as_ref()?.sections.iter().any(|s| s.id == sec) {
                    self.undo.reset(id);
                    return None;
                }
                if ui.selected_sec.as_deref() != Some(sec.as_str()) {
                    let _ = self.update(Message::Prd(PrdMsg::SelectSection(sec)));
                }
                let ui = self.prd_ui.get(&fid)?;
                match field {
                    "prd.desc" => Some(ui.desc_editor.text()),
                    "prd.list_item" => {
                        Some(ui.list_editors.get(idx?.parse::<usize>().ok()?)?.text())
                    }
                    _ => None,
                }
            }
            "workflow.desc"
            | "workflow.list_item"
            | "workflow.section_title"
            | "workflow.subsection_title" => {
                let sec = rest.split('/').next()?.to_owned();
                let ui = self.workflow_ui.get(&fid)?;
                if !ui.doc.as_ref()?.sections.iter().any(|s| s.id == sec) {
                    self.undo.reset(id);
                    return None;
                }
                if ui.selected_sec.as_deref() != Some(sec.as_str()) {
                    let _ = self.update(Message::Workflow(WorkflowMsg::SelectSection(sec)));
                }
                (field == "workflow.desc")
                    .then(|| self.workflow_ui.get(&fid).map(|u| u.desc_editor.text()))
                    .flatten()
            }
            "prd.template.body" | "prd.template.section_title" => {
                let sel: usize = rest.split_once('/')?.1.parse().ok()?;
                if self.prd_ui.get(&fid)?.extended.template_section != Some(sel) {
                    let _ = self.update(Message::Prd(PrdMsg::TemplateSelectSection(sel)));
                }
                (field == "prd.template.body")
                    .then(|| {
                        self.prd_ui
                            .get(&fid)
                            .map(|u| u.extended.template_body.text())
                    })
                    .flatten()
            }
            "prd.template.markdown" => Some(self.prd_ui.get(&fid)?.extended.template_text.text()),
            _ => None,
        }
    }

    /// Drops the histories of scopes that ended: a PRD that is no longer open and the fields of a
    /// dialog that is no longer shown. Runs after every message but the tick; it does nothing
    /// while no history exists.
    pub(crate) fn undo_scope_sync(&mut self) {
        if self.undo.is_empty() {
            return;
        }
        let prd_ai = &self.prd_ai;
        let prd_ui = &self.prd_ui;
        let workflow_ui = &self.workflow_ui;
        let create_open = matches!(self.modal, Some(Modal::PrdCreate(_)));
        // Which dialogs are open (main window, and a moved window's own dialogs).
        let new_card = matches!(self.modal, Some(Modal::NewCard(_)));
        let prefix = matches!(self.modal, Some(Modal::Prefix(_)));
        let form = matches!(self.modal, Some(Modal::Form(_) | Modal::EditConfirm(_)));
        let handoff = matches!(
            self.modal,
            Some(Modal::HandoffLead(_) | Modal::HandoffWorker(_))
        ) || self.moved_windows.values().any(|w| {
            matches!(
                w.modal,
                Some(
                    crate::moved_win::MovedModal::HandoffLead(_)
                        | crate::moved_win::MovedModal::HandoffWorker(_)
                )
            )
        });
        let open_folder = matches!(self.modal, Some(Modal::OpenFolder(_)));
        let mem_cap = matches!(self.modal, Some(Modal::MemCap(_)));
        let automation = self.auto.ui.dialog.is_some();
        let meeting = self.media.ui.dialog.is_some();
        let queue_edit = self.queue_ui.editing.is_some();
        if !matches!(self.modal, Some(Modal::Jump(_))) {
            self.undo.reset(crate::screens::shortcuts::JUMP_ID);
        }
        self.undo.retain_fields(|field, scope| {
            let dialog = match field.split_once('.').map_or(field, |(head, _)| head) {
                "form" => Some(form),
                "handoff" => Some(handoff),
                "automations" => Some(automation),
                _ => match field {
                    "board.newcard.title" | "board.newcard.deps" => Some(new_card),
                    "board.prefix" => Some(prefix),
                    "tabs.path" => Some(open_folder),
                    "memory.cap" => Some(mem_cap),
                    "meetings.title" => Some(meeting),
                    "queue.edit" => Some(queue_edit),
                    _ => None,
                },
            };
            if dialog == Some(false) {
                return false;
            }
            if field.starts_with("prd.template.") {
                // The builder's boxes live while the same template is in it.
                let Some((fid, rest)) = scope.strip_prefix('f').and_then(|s| s.split_once('/'))
                else {
                    return false;
                };
                return fid
                    .parse::<FloorId>()
                    .ok()
                    .and_then(|f| prd_ui.get(&f))
                    .is_some_and(|u| {
                        u.extended.manage_templates
                            && rest.starts_with(&crate::screens::prd_templates::template_scope(
                                &u.extended,
                            ))
                    });
            }
            if field == "workflow.doc" {
                // A whole-document step lives while that file is the one open. (The PRD's is
                // scoped by its PRD like the PRD's other fields.)
                return scope
                    .strip_prefix('f')
                    .and_then(|s| s.split_once('/'))
                    .and_then(|(f, rest)| {
                        let ui = workflow_ui.get(&f.parse::<FloorId>().ok()?)?;
                        Some(ui.doc.is_some() && rest.ends_with(&format!("/{:?}", ui.target)))
                    })
                    .unwrap_or(false);
            }
            // A PRD's own fields live in `f<floor>/prd:<PRD-N>/...`.
            if let Some((fid, rest)) = scope.strip_prefix('f').and_then(|s| s.split_once('/')) {
                if let Some(pid) = rest
                    .strip_prefix("prd:")
                    .and_then(|r| r.split_once('/'))
                    .map(|(p, _)| p)
                {
                    let open = fid
                        .parse::<FloorId>()
                        .ok()
                        .and_then(|f| prd_ui.get(&f))
                        .and_then(|u| u.open_id.as_deref());
                    return open == Some(pid);
                }
                if field.starts_with("prd.accept.") {
                    return fid
                        .parse::<FloorId>()
                        .ok()
                        .and_then(|f| prd_ai.get(&f))
                        .is_some_and(|a| a.accept.is_some());
                }
                if field.starts_with("prd.regen.") {
                    return fid
                        .parse::<FloorId>()
                        .ok()
                        .and_then(|f| prd_ai.get(&f))
                        .is_some_and(|a| a.regen.is_some());
                }
            }
            if field.starts_with("prd.create.") {
                return create_open;
            }
            true
        });
    }

    /// The scope of a field of floor `fid` (like [`App::undo_scope`], for a floor that may not be
    /// the active one).
    pub(crate) fn undo_scope_in(fid: FloorId, rest: &str) -> String {
        format!("f{fid}/{rest}")
    }

    /// Records, without running anything, a change the app made to a PRD editor: one undoable step.
    /// `rest` is the part of the scope after `f<floor>/prd:`.
    pub(crate) fn prd_editor_external(
        &mut self,
        fid: FloorId,
        field: &'static str,
        rest: &str,
        before: &str,
        after: &str,
        f: impl Fn(Action) -> Message + Send + Sync + 'static,
    ) {
        if before == after {
            return;
        }
        let key = UndoKey::new(field, Self::undo_scope_in(fid, &format!("prd:{rest}")));
        let f = crate::undo::ActionFn(std::sync::Arc::new(f));
        self.undo
            .record_editor_external(&key.id(), before, after, &f, Instant::now());
        self.undo.mark_doc(&key.id());
    }

    /// The history key of the document of `target` as it is open now.
    pub(crate) fn doc_key(&self, target: DocTarget) -> Option<UndoKey> {
        Some(match target {
            DocTarget::Prd(fid) => target.key(self.prd_ui.get(&fid)?.open_id.as_deref()?),
            DocTarget::Workflow(fid) => {
                target.key(&format!("{:?}", self.workflow_ui.get(&fid)?.target))
            }
        })
    }

    /// Can the loaded rewrite of `target` still be taken back as a whole?
    pub(crate) fn can_undo_doc(&self, target: DocTarget) -> bool {
        self.doc_key(target)
            .is_some_and(|k| self.undo.top(&k.id(), false).is_some())
    }

    pub(crate) fn undo_doc(&mut self, target: DocTarget) -> Task<Message> {
        match self.doc_key(target) {
            Some(key) => self.undo_step(&key.id(), false, None),
            None => Task::none(),
        }
    }

    fn doc_snap(&self, target: DocTarget) -> Option<DocSnap> {
        let (doc, selected) = match target {
            DocTarget::Prd(fid) => {
                let ui = self.prd_ui.get(&fid)?;
                (ui.doc.as_ref()?, &ui.selected_sec)
            }
            DocTarget::Workflow(fid) => {
                let ui = self.workflow_ui.get(&fid)?;
                (ui.doc.as_ref()?, &ui.selected_sec)
            }
        };
        Some(DocSnap {
            doc: doc.clone(),
            selected: selected.clone(),
        })
    }

    /// Records, without running anything, a change the app made to a whole document (a loaded
    /// rewrite): undo and redo put one side or the other back through [`UndoMsg::Doc`].
    fn doc_external(&mut self, target: DocTarget, before: DocSnap) {
        let (Some(key), Some(after)) = (self.doc_key(target), self.doc_snap(target)) else {
            return;
        };
        let (before_text, after_text) = (
            crate::workflow::doc_render(&before.doc),
            crate::workflow::doc_render(&after.doc),
        );
        if before_text == after_text {
            return;
        }
        let store: DocStore = std::sync::Arc::new(std::sync::Mutex::new([before, after]));
        let is_after = after_text.clone();
        let f = crate::undo::InputFn(std::sync::Arc::new(move |text: String| {
            Message::Undo(UndoMsg::Doc {
                target,
                store: store.clone(),
                after: text == is_after,
            })
        }));
        self.undo
            .record_doc(&key.id(), &before_text, &after_text, &f, Instant::now());
    }

    /// Puts one side of `store` into the document of `target`, as it was: ids, dirty flags and
    /// all. What the editor held is kept as the other side.
    fn restore_doc(&mut self, target: DocTarget, store: &DocStore, after: bool) {
        let Some(current) = self.doc_snap(target) else {
            return;
        };
        let snap = {
            let mut sides = store.lock().unwrap_or_else(|e| e.into_inner());
            sides[usize::from(!after)] = current;
            sides[usize::from(after)].clone()
        };
        match target {
            DocTarget::Prd(fid) => {
                if let Some(ui) = self.prd_ui.get_mut(&fid) {
                    ui.restore_doc(snap);
                }
            }
            DocTarget::Workflow(fid) => {
                if let Some(ui) = self.workflow_ui.get_mut(&fid) {
                    ui.restore_doc(snap);
                }
            }
        }
    }

    /// Undo or redo one step of the field `id` and run what it replays.
    fn undo_step(&mut self, id: &str, redo: bool, current: Option<&str>) -> Task<Message> {
        match self.undo.step(id, redo, current) {
            Some(replay) => self.run_replay(&replay),
            None => Task::none(),
        }
    }

    fn run_replay(&mut self, replay: &Replay) -> Task<Message> {
        self.undo.replaying = true;
        let tasks: Vec<_> = replay
            .messages()
            .into_iter()
            .map(|m| self.update(m))
            .collect();
        self.undo.replaying = false;
        Task::batch(tasks)
    }
}

impl crate::workflow::WorkflowUi {
    /// Puts a kept document back into the editor: undo or redo of a loaded rewrite.
    pub(crate) fn restore_doc(&mut self, snap: DocSnap) {
        self.structure_dirty = crate::workflow::doc_render(&snap.doc) != self.raw_text;
        self.selected_sec = snap.selected;
        self.doc = Some(snap.doc);
        self.sync_desc_editor();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use crate::ui::{undo_input, undo_key_binding, undo_on_action};
    use crate::undo::{InputFn, UndoKey};
    use iced::widget::text_editor;
    use std::sync::Arc;

    fn app() -> App {
        let (app, _) = App::new(Box::new(FakeBackend::new()));
        app
    }

    /// What the agent filter box sends for a keystroke: the recorded step runs the screen's own
    /// message, so the field changes as before.
    fn type_into_filter(app: &mut App, before: &str, after: &str) {
        let f = InputFn(Arc::new(Message::FilterText));
        let _ = app.update(Message::Undo(UndoMsg::Input {
            id: "agents.filter@f1".into(),
            before: before.into(),
            after: after.into(),
            f,
        }));
    }

    fn undo_key(app: &mut App, redo: bool) {
        let _ = app.update(Message::Undo(UndoMsg::Focused {
            any: true,
            id: Some("agents.filter@f1".into()),
            redo,
            fallback: None,
        }));
    }

    /// A6.1 for a text input: type, Ctrl+Z undoes, Ctrl+Y redoes.
    #[test]
    fn typing_then_undo_and_redo_in_a_text_input() {
        let mut app = app();
        type_into_filter(&mut app, "", "a");
        assert_eq!(app.filter_text, "a", "the screen's own handler still ran");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        type_into_filter(&mut app, "a", "ab");
        assert_eq!(app.filter_text, "ab");
        undo_key(&mut app, false);
        assert_eq!(app.filter_text, "a");
        undo_key(&mut app, false);
        assert_eq!(app.filter_text, "");
        undo_key(&mut app, true);
        assert_eq!(app.filter_text, "a");
        undo_key(&mut app, true);
        assert_eq!(app.filter_text, "ab");
        undo_key(&mut app, true);
        assert_eq!(app.filter_text, "ab", "nothing left to redo");
    }

    /// A6.3: a field with no history (a secret one) is not changed by Ctrl+Z.
    #[test]
    fn a_focused_field_without_history_ignores_ctrl_z() {
        let mut app = app();
        app.filter_text = "keep".into();
        let _ = app.update(Message::Undo(UndoMsg::Focused {
            any: true,
            id: None,
            redo: false,
            fallback: Some(Box::new(Message::FilterText("fallback ran".into()))),
        }));
        assert_eq!(
            app.filter_text, "keep",
            "no fallback while a box has the focus"
        );
    }

    /// A6.4 (m27-fix2): with the terminal focused (no text box has the focus) Ctrl+Z reaches the
    /// terminal as a key and changes no text box, and its history is still there afterwards.
    #[test]
    fn a6_4_the_terminal_key_changes_no_text_box_and_keeps_its_history() {
        let mut app = app();
        type_into_filter(&mut app, "", "abc");
        assert_eq!(app.filter_text, "abc");
        // The terminal publishes the byte; no text box is told to undo.
        let _ = app.update(Message::TermKey(vec![0x1a]));
        assert_eq!(app.filter_text, "abc");
        // Focus lookup finds no text box with history (a terminal is not one): not an undo step.
        let _ = app.update(Message::Undo(UndoMsg::Focused {
            any: false,
            id: None,
            redo: false,
            fallback: None,
        }));
        assert_eq!(app.filter_text, "abc");
        // Back in the text box the history is intact.
        undo_key(&mut app, false);
        assert_eq!(app.filter_text, "");
    }

    /// With no focused box the key goes where it went before undo existed.
    #[test]
    fn no_focused_box_replays_the_fallback() {
        let mut app = app();
        let t = app.update(Message::Undo(UndoMsg::Focused {
            any: false,
            id: None,
            redo: false,
            fallback: Some(Box::new(Message::FilterText("fallback ran".into()))),
        }));
        // The fallback is queued as a task; running it needs a runtime, so only check that one exists.
        assert!(t.units() > 0);
    }

    /// A6.1 for an editor: edits go through `Edited`, Ctrl+Z (the editor's key binding) undoes.
    #[test]
    fn editor_edits_undo_and_redo() {
        use iced::widget::text_editor::{Action, Edit};
        let mut app = app();
        let key = UndoKey::new("test.editor", "f1");
        let f = crate::undo::ActionFn(Arc::new(|a: Action| Message::FilterText(format!("{a:?}"))));
        let mut content: text_editor::Content = text_editor::Content::with_text("hello");
        // Type "!" at the end: the wrapper sends Edited with the text before.
        let before = content.text();
        let _ = app.update(Message::Undo(UndoMsg::Edited {
            id: key.id(),
            before: before.clone(),
            action: Action::Edit(Edit::Insert('!')),
            f: f.clone(),
        }));
        content.perform(Action::Move(text_editor::Motion::DocumentEnd));
        content.perform(Action::Edit(Edit::Insert('!')));
        assert_eq!(content.text(), "hello!");
        // Undo as the key binding sends it.
        let _ = app.update(Message::Undo(UndoMsg::Step {
            id: key.id(),
            redo: false,
            current: content.text(),
        }));
        // The replay's last message was `Edit(Paste("hello"))` through the field's own callback.
        assert!(app.filter_text.contains("Paste"), "{}", app.filter_text);
        assert!(app.filter_text.contains("hello"));
    }

    /// The wrappers build, and the key binding maps Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z.
    #[test]
    fn wrappers_build_and_bind_the_keys() {
        use iced::keyboard::{key::Named, Key, Modifiers};
        use iced::widget::text_editor::{Binding, KeyPress, Status};
        let key = UndoKey::new("test.editor", "f1");
        let _input = undo_input(UndoKey::new("t", "s"), "ph", "value", Message::FilterText);
        let content: text_editor::Content = text_editor::Content::with_text("abc");
        let _cb = undo_on_action(&key, &content, |a| Message::FilterText(format!("{a:?}")));
        let press = |k: Key, m: Modifiers, focused: bool| KeyPress {
            key: k.clone(),
            modified_key: k,
            physical_key: iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            modifiers: m,
            text: None,
            status: if focused {
                Status::Focused { is_hovered: false }
            } else {
                Status::Active
            },
        };
        let redo_of = |b: Option<Binding<Message>>| match b {
            Some(Binding::Custom(Message::Undo(UndoMsg::Step { redo, .. }))) => Some(redo),
            _ => None,
        };
        let z = Key::Character("z".into());
        let y = Key::Character("y".into());
        let ctrl = Modifiers::CTRL;
        assert_eq!(
            redo_of(undo_key_binding(
                &key,
                &content,
                &press(z.clone(), ctrl, true)
            )),
            Some(false)
        );
        assert_eq!(
            redo_of(undo_key_binding(&key, &content, &press(y, ctrl, true))),
            Some(true)
        );
        assert_eq!(
            redo_of(undo_key_binding(
                &key,
                &content,
                &press(z.clone(), ctrl | Modifiers::SHIFT, true)
            )),
            Some(true)
        );
        assert!(undo_key_binding(&key, &content, &press(z.clone(), ctrl, false)).is_none());
        assert!(undo_key_binding(&key, &content, &press(z, Modifiers::empty(), true)).is_none());
        assert!(
            undo_key_binding(&key, &content, &press(Key::Named(Named::Enter), ctrl, true))
                .is_none()
        );
    }

    /// Closing a scope drops its histories. The prefix is the scope a screen builds with
    /// `App::undo_scope` (`f<floor>/`), as the real keys have it.
    #[test]
    fn drop_scope_message_forgets_a_floors_histories() {
        let mut app = app();
        let scope = app.undo_scope("");
        assert!(scope.starts_with('f') && scope.ends_with('/'));
        let key = UndoKey::new("agents.filter", scope.clone());
        let f = InputFn(Arc::new(Message::FilterText));
        let _ = app.update(Message::Undo(UndoMsg::Input {
            id: key.id(),
            before: String::new(),
            after: "x".into(),
            f,
        }));
        assert!(app.undo.has(&key.id()));
        let _ = app.update(Message::Undo(UndoMsg::DropScope(scope)));
        assert!(!app.undo.has(&key.id()));
    }

    /// The ticket prefix box turns text into upper case. The step records what the box ends up
    /// with, so typing "abc" is one history and one Ctrl+Z empties the box.
    #[test]
    fn typing_lower_case_in_the_ticket_prefix_keeps_one_history() {
        use crate::screens::board::normalize_prefix;
        let mut app = app();
        app.modal = Some(Modal::Prefix(String::new()));
        let key = UndoKey::new("board.prefix", app.undo_scope(""));
        let shown = |app: &App| match &app.modal {
            Some(Modal::Prefix(p)) => p.clone(),
            _ => panic!("prefix dialog closed"),
        };
        for ch in ["a", "b", "c"] {
            let before = shown(&app);
            // What `ui::undo_input_with` sends for a keystroke.
            let after = normalize_prefix(format!("{before}{ch}"));
            let _ = app.update(Message::Undo(UndoMsg::Input {
                id: key.id(),
                before,
                after,
                f: InputFn(Arc::new(Message::PrefixEdit)),
            }));
        }
        assert_eq!(shown(&app), "ABC");
        assert_eq!(
            app.undo.undo_len(&key.id()),
            1,
            "typing joined into one step"
        );
        let _ = app.update(Message::Undo(UndoMsg::Focused {
            any: true,
            id: Some(key.id()),
            redo: false,
            fallback: None,
        }));
        assert_eq!(shown(&app), "");
        let _ = app.update(Message::Undo(UndoMsg::Focused {
            any: true,
            id: Some(key.id()),
            redo: true,
            fallback: None,
        }));
        assert_eq!(shown(&app), "ABC");
    }

    /// The old way (the raw text recorded) restarted the history at every lower-case keystroke.
    #[test]
    fn recording_the_raw_text_would_restart_the_prefix_history() {
        let mut u = crate::undo::UndoState::default();
        let f = InputFn(Arc::new(Message::PrefixEdit));
        let t0 = Instant::now();
        u.record_input("p", "", "a", &f, t0);
        // The box shows "A" now, but "a" was recorded: the next edit starts from "A".
        u.record_input("p", "A", "Ab", &f, t0);
        assert_eq!(u.undo_len("p"), 1, "the mismatch restarted the history");
    }

    fn composer_origin(app: &App) -> crate::composer::ComposerOrigin {
        crate::composer::ComposerOrigin::Main {
            tab_key: app.tab_key(),
            floor: app.active_floor_id().unwrap_or(0),
        }
    }

    fn composer_text(app: &mut App, origin: crate::composer::ComposerOrigin) -> String {
        app.draft_mut_in(origin.tab_key(), "lead").text.text()
    }

    /// History recall (Up) in the composer is one undo step.
    #[test]
    fn composer_history_recall_is_one_undo_step() {
        use crate::composer::ComposerMsg;
        let mut app = app();
        let origin = composer_origin(&app);
        let fid = origin.floor();
        app.composer
            .history
            .insert((fid, "lead".into()), vec!["first".into(), "second".into()]);
        let _ = app.update_composer_in(
            origin,
            "lead".into(),
            ComposerMsg::Edit(text_editor::Action::Edit(text_editor::Edit::Paste(
                Arc::new("live draft".to_string()),
            ))),
        );
        let _ = app.update_composer_in(origin, "lead".into(), ComposerMsg::HistoryPrev);
        let recalled = composer_text(&mut app, origin);
        assert_eq!(recalled, "second");
        let id = crate::composer::undo_key(fid, "lead").id();
        let step = |app: &mut App, redo: bool, current: String| {
            let _ = app.update(Message::Undo(UndoMsg::Step {
                id: id.clone(),
                redo,
                current,
            }));
        };
        step(&mut app, false, recalled.clone());
        assert_eq!(composer_text(&mut app, origin), "live draft");
        step(&mut app, true, "live draft".into());
        assert_eq!(composer_text(&mut app, origin), "second");
    }

    /// A voice transcript that lands in the composer is one undo step.
    #[test]
    fn voice_transcript_is_one_undo_step() {
        use crate::voice::VoiceEvent;
        let mut app = app();
        let origin = composer_origin(&app);
        let fid = origin.floor();
        let _ = app.update_composer_in(
            origin,
            "lead".into(),
            crate::composer::ComposerMsg::Edit(text_editor::Action::Edit(
                text_editor::Edit::Paste(Arc::new("typed ".to_string())),
            )),
        );
        app.apply_voice(VoiceEvent::Text {
            target: "lead".into(),
            text: "spoken words".into(),
            audio: std::path::PathBuf::from("voice.wav"),
            size: 1,
            seconds: 2,
            langs: "en".into(),
        });
        let now = composer_text(&mut app, origin);
        assert!(now.contains("spoken words"), "{now}");
        let id = crate::composer::undo_key(fid, "lead").id();
        let _ = app.update(Message::Undo(UndoMsg::Step {
            id: id.clone(),
            redo: false,
            current: now,
        }));
        assert_eq!(composer_text(&mut app, origin), "typed ");
        let _ = app.update(Message::Undo(UndoMsg::Step {
            id,
            redo: true,
            current: "typed ".into(),
        }));
        assert!(composer_text(&mut app, origin).contains("spoken words"));
    }
}
