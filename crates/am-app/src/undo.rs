//! Undo/redo history of text boxes (M27 F7, plan-m27.md section 4). Memory only: nothing here is
//! ever written to disk.
//!
//! How it works without per-screen code:
//! * `ui::undo_input` / `ui::undo_editor` wrap the widget's callback. Every edit reaches
//!   [`UndoMsg::Input`] / [`UndoMsg::Edited`]; `App::update_undo` records the step and then runs the
//!   screen's own message, so the screen's handler still does its job.
//! * Undo replays the field's own callback: for an input `f(before)`, for an editor
//!   `f(SelectAll)` then `f(Edit(Paste(before)))`. No getter or setter per field is needed.
//! * Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z: an editor catches them in its key binding; for a text input the
//!   window listener sends [`UndoMsg::Request`] and the app asks which widget has focus.
//! * An editor page (a PRD, the template builder, the workflow editor) that holds a document
//!   step (a loaded rewrite, a regenerated template) is one timeline: a focused box undoes its
//!   own newer steps, and otherwise the newest step of the page goes first ([`page_of`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::widget::text_editor::{Action, Edit};
use iced::window;

use crate::app::Message;

/// Steps kept per field.
pub const MAX_STEPS: usize = 200;
/// Bytes kept across the whole app (16 MiB); the least recently used field is dropped first.
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
/// A value longer than this is not recorded (the field's history resets).
pub const MAX_VALUE_BYTES: usize = 1024 * 1024;
/// Typing within this pause joins into one step.
pub const JOIN_WINDOW: Duration = Duration::from_secs(1);

/// The text each box showed when the view was last built. A step whose history last saw another
/// text is stale: the box now holds another object's text (or the app replaced it). Iced runs
/// `view` and `update` on one thread, so a thread local is enough; tests are one thread each.
#[derive(Default)]
struct Shown {
    text: HashMap<String, String>,
    /// Editors edited since the last view: their result is read when the view is built.
    pending: HashSet<String>,
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::new(Shown::default());
}

/// The view shows `value` in the text input `id`.
pub fn shown_input(id: &str, value: &str) {
    SHOWN.with_borrow_mut(|s| match s.text.get_mut(id) {
        Some(t) if t == value => {}
        Some(t) => value.clone_into(t),
        None => {
            s.text.insert(id.to_owned(), value.to_owned());
        }
    });
}

/// The view shows the editor `id`; `text` is only asked for after an edit.
pub fn shown_editor(id: &str, text: impl FnOnce() -> String) {
    SHOWN.with_borrow_mut(|s| {
        if s.pending.remove(id) {
            s.text.insert(id.to_owned(), text());
        }
    });
}

/// The text of `id` is about to change; what the last view showed is out of date.
fn forget_shown(id: &str) {
    SHOWN.with_borrow_mut(|s| {
        s.text.remove(id);
        s.pending.remove(id);
    });
}

fn shown(id: &str) -> Option<String> {
    SHOWN.with_borrow(|s| s.text.get(id).cloned())
}

/// Editor texts differ only in the final line break depending on how they were put in.
fn same_text(a: &str, b: &str) -> bool {
    a.trim_end_matches('\n') == b.trim_end_matches('\n')
}

/// Which field a history belongs to: a fixed field name and a scope that says which object it
/// edits, e.g. `("prd.section.body", "floor3/PRD-4/s7")`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UndoKey {
    pub field: &'static str,
    pub scope: String,
    /// A widget id that other code already focuses by name (the terminal search box).
    raw: Option<String>,
}

impl UndoKey {
    pub fn new(field: &'static str, scope: impl Into<String>) -> Self {
        Self {
            field,
            scope: scope.into(),
            raw: None,
        }
    }

    /// A key whose id is exactly `id`, for a box that other code focuses by that id.
    pub fn raw(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            field: "raw",
            scope: id.clone(),
            raw: Some(id),
        }
    }

    /// The widget id and history key of the field.
    pub fn id(&self) -> String {
        match &self.raw {
            Some(id) => id.clone(),
            None => format!("{}@{}", self.field, self.scope),
        }
    }
}

/// A whole document that an undo step replaces: the open PRD or the workflow document of a floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocTarget {
    Prd(crate::model::FloorId),
    Workflow(crate::model::FloorId),
}

impl DocTarget {
    /// The history key of the document; `object` names the open PRD or the workflow file.
    pub fn key(self, object: &str) -> UndoKey {
        match self {
            DocTarget::Prd(f) => UndoKey::new("prd.doc", format!("f{f}/prd:{object}/")),
            DocTarget::Workflow(f) => {
                UndoKey::new("workflow.doc", format!("f{f}/workflow-doc/{object}"))
            }
        }
    }
}

/// A document as it was, ids and dirty flags included.
#[derive(Debug, Clone)]
pub struct DocSnap {
    pub doc: crate::workflow::WorkflowDoc,
    pub selected: Option<String>,
}

/// The two sides of a document step: before and after. The side that is left is stored again
/// when the other is put back, so nothing done in between is lost.
pub type DocStore = Arc<std::sync::Mutex<[DocSnap; 2]>>;

/// The editor page a history belongs to, when it belongs to one: `f1/prd:PRD-4`, `f1/tpl2` or
/// `f1/workflow`.
pub fn page_of(id: &str) -> Option<String> {
    let (field, scope) = id.split_once('@')?;
    let mut parts = scope.split('/');
    let (floor, second) = (parts.next()?, parts.next()?);
    if field.starts_with("workflow.") {
        Some(format!("{floor}/workflow"))
    } else if field.starts_with("prd.template.") || second.starts_with("prd:") {
        Some(format!("{floor}/{second}"))
    } else {
        None
    }
}

/// The callback of a text input: text in, the screen's message out.
#[derive(Clone)]
pub struct InputFn(pub Arc<dyn Fn(String) -> Message + Send + Sync>);

/// The callback of a text editor: action in, the screen's message out.
#[derive(Clone)]
pub struct ActionFn(pub Arc<dyn Fn(Action) -> Message + Send + Sync>);

impl fmt::Debug for InputFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InputFn")
    }
}

impl fmt::Debug for ActionFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ActionFn")
    }
}

/// Messages of the undo core.
#[derive(Debug, Clone)]
pub enum UndoMsg {
    /// Ctrl+Z (`redo == false`) or Ctrl+Y / Ctrl+Shift+Z (`redo == true`) pressed free in `win`.
    /// `fallback` is what the key meant before undo existed; it is sent when no text box is focused.
    Request {
        #[allow(dead_code)] // the window the key came from
        win: window::Id,
        redo: bool,
        fallback: Option<Box<Message>>,
    },
    /// The answer of the focus lookup of a `Request`: the id of the focused widget that has one.
    Focused {
        /// Some widget with an id has the focus.
        any: bool,
        /// Its history key, when it has a history.
        id: Option<String>,
        redo: bool,
        fallback: Option<Box<Message>>,
    },
    /// A text input changed from `before` to `after`.
    Input {
        id: String,
        before: String,
        after: String,
        f: InputFn,
    },
    /// An editor action that edits text; `before` is the whole text before the action.
    Edited {
        id: String,
        before: String,
        action: Action,
        f: ActionFn,
    },
    /// An editor action that moves the cursor (it ends the current typing step).
    Moved {
        id: String,
        action: Action,
        f: ActionFn,
    },
    /// Ctrl+Z / Ctrl+Y caught by a focused editor; `current` is the editor's whole text now.
    Step {
        id: String,
        redo: bool,
        current: String,
    },
    /// Put one side of `store` into the whole document of `target` (undo or redo of a loaded
    /// rewrite).
    Doc {
        target: DocTarget,
        store: DocStore,
        after: bool,
    },
    /// The "Undo suggested rewrite" button.
    DocUndo(DocTarget),
    /// Forget every history whose scope starts with `prefix` (a closed tab: `f<id>/`).
    DropScope(String),
}

impl crate::app::App {
    /// A scope string for an [`UndoKey`]: the active floor and `rest` (the object the field edits,
    /// e.g. `"PRD-4/s7"`). Histories of a floor start with `f<id>/` and are dropped when its tab
    /// closes (`UndoMsg::DropScope("f<id>/")`).
    pub fn undo_scope(&self, rest: &str) -> String {
        format!("f{}/{rest}", self.active_floor_id().unwrap_or(0))
    }
}

/// What an undo or redo asks the app to replay, in order.
#[derive(Debug, Clone)]
pub enum Replay {
    Input(InputFn, String),
    Editor(ActionFn, String),
}

impl Replay {
    /// The messages that put the field into `text`.
    pub fn messages(&self) -> Vec<Message> {
        match self {
            Replay::Input(f, text) => vec![(f.0)(text.clone())],
            Replay::Editor(f, text) => {
                let clear = if text.is_empty() {
                    Action::Edit(Edit::Backspace)
                } else {
                    Action::Edit(Edit::Paste(Arc::new(text.clone())))
                };
                vec![(f.0)(Action::SelectAll), (f.0)(clear)]
            }
        }
    }
}

#[derive(Clone)]
enum Target {
    Input(InputFn),
    Editor(ActionFn),
}

struct Step {
    /// Names the box step, so a regeneration can say which edit caused it.
    uid: u64,
    /// When the step was last changed (the order of what the user did).
    seq: u64,
    /// When the step was last undone (redo goes in the reverse order).
    undone: u64,
    /// Reachable without its box focused: it changed the document from outside a box.
    doc: bool,
    /// The box step a regeneration mirrors.
    cause: Option<u64>,
    before: String,
    /// Known for inputs at once; for editors learned at the next edit or at the undo.
    after: Option<String>,
    at: Instant,
    /// May take the next small edit into this step.
    joinable: bool,
    /// An app-made regeneration (template Markdown) that takes the next one within [`JOIN_WINDOW`].
    regen: bool,
    target: Target,
}

#[derive(Default)]
struct Hist {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// Text the field had after the last recorded edit (inputs only), to spot outside changes.
    last_after: Option<String>,
    bytes: usize,
    used: u64,
}

impl Hist {
    fn recount(&mut self) {
        let one = |s: &Step| s.before.len() + s.after.as_ref().map_or(0, String::len);
        self.bytes =
            self.undo.iter().map(one).sum::<usize>() + self.redo.iter().map(one).sum::<usize>();
    }

    fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.last_after = None;
        self.bytes = 0;
    }
}

/// In-memory history, per field key. Never written to disk.
#[derive(Default)]
pub struct UndoState {
    hist: HashMap<String, Hist>,
    clock: u64,
    /// An undo or redo is replaying: what the app regenerates now is not a new step.
    pub replaying: bool,
    /// The box step recorded by the message being handled.
    last_box: Option<u64>,
    /// The window of the Ctrl+Z whose focus lookup is running.
    pub key_win: Option<window::Id>,
}

impl fmt::Debug for UndoState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UndoState")
            .field("fields", &self.hist.len())
            .field("bytes", &self.total_bytes())
            .finish()
    }
}

/// The scope part of a history key `field@scope`.
fn scope_of(id: &str) -> Option<&str> {
    id.split_once('@').map(|(_, scope)| scope)
}

fn char_delta(a: &str, b: &str) -> usize {
    a.chars().count().abs_diff(b.chars().count())
}

impl UndoState {
    /// Total bytes held across all fields.
    pub fn total_bytes(&self) -> usize {
        self.hist.values().map(|h| h.bytes).sum()
    }

    /// The keys of every field that has a history.
    pub fn ids(&self) -> impl Iterator<Item = String> + '_ {
        self.hist.keys().cloned()
    }

    /// No history at all.
    pub fn is_empty(&self) -> bool {
        self.hist.is_empty()
    }

    /// Does `id` have any history?
    #[cfg(test)]
    pub fn has(&self, id: &str) -> bool {
        self.hist
            .get(id)
            .is_some_and(|h| !h.undo.is_empty() || !h.redo.is_empty())
    }

    #[cfg(test)]
    pub fn undo_len(&self, id: &str) -> usize {
        self.hist.get(id).map_or(0, |h| h.undo.len())
    }

    #[cfg(test)]
    pub fn redo_len(&self, id: &str) -> usize {
        self.hist.get(id).map_or(0, |h| h.redo.len())
    }

    /// Forget every history whose scope starts with `prefix`. A key is `field@scope` (see
    /// [`UndoKey::id`]), so `f3/` matches the fields of floor 3 and not those of floor 30.
    /// Keys without a scope (raw ids) never match.
    pub fn drop_scope(&mut self, prefix: &str) {
        self.hist
            .retain(|k, _| !scope_of(k).is_some_and(|s| s.starts_with(prefix)));
    }

    /// Keep only the histories for which `keep(field, scope)` is true.
    pub fn retain_fields(&mut self, mut keep: impl FnMut(&str, &str) -> bool) {
        self.hist.retain(|k, _| match k.split_once('@') {
            Some((field, scope)) => keep(field, scope),
            None => true,
        });
    }

    /// Forget one field's history.
    pub fn reset(&mut self, id: &str) {
        self.hist.remove(id);
        forget_shown(id);
    }

    /// Forget the histories of boxes keyed by a bare widget id (search boxes).
    pub fn drop_raw(&mut self) {
        self.hist.retain(|k, _| k.contains('@'));
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn page_hists<'a>(&'a self, page: &'a str) -> impl Iterator<Item = (&'a String, &'a Hist)> {
        self.hist
            .iter()
            .filter(move |(k, _)| page_of(k).as_deref() == Some(page))
    }

    /// Does the page hold a document step, to undo or to redo?
    pub fn has_doc(&self, page: &str) -> bool {
        self.page_hists(page)
            .any(|(_, h)| h.undo.iter().chain(&h.redo).any(|s| s.doc))
    }

    /// A box step already taken back (or put back) through the regeneration that mirrors it.
    fn mirrored(&self, uid: u64, redo: bool) -> bool {
        self.hist.values().any(|h| {
            if redo {
                h.undo.iter().any(|s| s.cause == Some(uid))
            } else {
                h.redo.iter().any(|s| s.cause == Some(uid))
            }
        })
    }

    fn next_step(&self, h: &Hist, redo: bool) -> Option<(u64, bool)> {
        let s = if redo { h.redo.last() } else { h.undo.back() }?;
        let stamp = if redo { s.undone } else { s.seq };
        (!self.mirrored(s.uid, redo)).then_some((stamp, s.doc))
    }

    /// When the step `id` would undo (or redo) now was made (or undone).
    pub fn top(&self, id: &str, redo: bool) -> Option<u64> {
        let h = self.hist.get(id)?;
        self.next_step(h, redo).map(|s| s.0)
    }

    /// The stamp of the page's newest document step in that direction.
    pub fn top_doc(&self, page: &str, redo: bool) -> Option<u64> {
        self.page_hists(page)
            .flat_map(|(_, h)| -> Box<dyn Iterator<Item = &Step> + '_> {
                if redo {
                    Box::new(h.redo.iter())
                } else {
                    Box::new(h.undo.iter())
                }
            })
            .filter(|s| s.doc)
            .map(|s| if redo { s.undone } else { s.seq })
            .max()
    }

    /// The field of the page whose step comes first; a document step wins a tie.
    pub fn newest(&self, page: &str, redo: bool) -> Option<String> {
        self.page_hists(page)
            .filter_map(|(k, h)| self.next_step(h, redo).map(|s| (s, k)))
            .max_by_key(|(s, _)| *s)
            .map(|(_, k)| k.clone())
    }

    /// A new edit on a page with a document step: nothing on the page can be redone over it.
    fn new_edit(&mut self, id: &str) {
        let Some(page) = page_of(id) else { return };
        if !self.has_doc(&page) {
            return;
        }
        for (k, h) in &mut self.hist {
            if page_of(k).as_deref() == Some(page.as_str()) {
                h.redo.clear();
                h.recount();
            }
        }
    }

    /// Ends the message: an edit that regenerated nothing causes nothing later.
    pub fn end_message(&mut self) {
        self.last_box = None;
    }

    /// The newest step of `id` changed the document from outside its box.
    pub fn mark_doc(&mut self, id: &str) {
        if let Some(top) = self.hist.get_mut(id).and_then(|h| h.undo.back_mut()) {
            top.doc = true;
        }
    }

    /// A whole document was replaced: one step, and no typing joins across it.
    pub fn record_doc(&mut self, id: &str, before: &str, after: &str, f: &InputFn, now: Instant) {
        if before.len() > MAX_VALUE_BYTES || after.len() > MAX_VALUE_BYTES {
            self.reset(id);
            return;
        }
        for h in self.hist.values_mut() {
            if let Some(top) = h.undo.back_mut() {
                top.joinable = false;
            }
        }
        let seq = self.tick();
        let h = self.touch(id);
        h.redo.clear();
        h.undo.push_back(Step {
            uid: seq,
            seq,
            undone: 0,
            doc: true,
            cause: None,
            before: before.to_owned(),
            after: Some(after.to_owned()),
            at: now,
            joinable: false,
            regen: false,
            target: Target::Input(f.clone()),
        });
        h.last_after = None;
        self.trim(id);
        // Nothing on the page can be redone over the new document.
        self.new_edit(id);
    }

    /// The text of a regenerated editor went back (or forth) with a replay.
    pub fn follow_regen(&mut self, id: &str, now_text: &str) {
        let stamp = self.clock;
        let Some(h) = self.hist.get_mut(id) else {
            return;
        };
        if h.undo
            .back()
            .is_some_and(|s| s.regen && same_text(&s.before, now_text))
        {
            if let Some(mut s) = h.undo.pop_back() {
                s.undone = stamp;
                h.redo.push(s);
            }
        } else if h
            .redo
            .last()
            .is_some_and(|s| s.regen && s.after.as_deref().is_some_and(|a| same_text(a, now_text)))
        {
            if let Some(s) = h.redo.pop() {
                h.undo.push_back(s);
            }
        }
    }

    fn touch(&mut self, id: &str) -> &mut Hist {
        self.clock += 1;
        let c = self.clock;
        let h = self.hist.entry(id.to_owned()).or_default();
        h.used = c;
        h
    }

    fn trim(&mut self, id: &str) {
        if let Some(h) = self.hist.get_mut(id) {
            while h.undo.len() > MAX_STEPS {
                h.undo.pop_front();
            }
            h.recount();
        }
        while self.total_bytes() > MAX_TOTAL_BYTES {
            let victim = self
                .hist
                .iter()
                .filter(|(k, _)| k.as_str() != id)
                .min_by_key(|(_, h)| h.used)
                .map(|(k, _)| k.clone());
            match victim {
                Some(k) => {
                    self.hist.remove(&k);
                }
                None => {
                    // Only this field is left and it alone is over the cap.
                    self.hist.remove(id);
                    break;
                }
            }
        }
    }

    /// A text input went from `before` to `after` by typing or an outside action.
    pub fn record_input(&mut self, id: &str, before: &str, after: &str, f: &InputFn, now: Instant) {
        if before.len() > MAX_VALUE_BYTES || after.len() > MAX_VALUE_BYTES {
            self.reset(id);
            return;
        }
        forget_shown(id);
        self.new_edit(id);
        let seq = self.tick();
        let mut uid = seq;
        let h = self.touch(id);
        if h.last_after.as_deref().is_some_and(|la| la != before) {
            // Something else changed the text: restart from the new text.
            h.clear();
        }
        h.redo.clear();
        let small = char_delta(before, after) <= 1;
        let joined = match h.undo.back_mut() {
            Some(top)
                if small
                    && top.joinable
                    && now.saturating_duration_since(top.at) < JOIN_WINDOW
                    && !top
                        .after
                        .as_deref()
                        .unwrap_or("")
                        .ends_with(char::is_whitespace) =>
            {
                top.after = Some(after.to_owned());
                top.at = now;
                top.seq = seq;
                uid = top.uid;
                top.target = Target::Input(f.clone());
                true
            }
            _ => false,
        };
        if !joined {
            h.undo.push_back(Step {
                uid,
                seq,
                undone: 0,
                doc: false,
                cause: None,
                before: before.to_owned(),
                after: Some(after.to_owned()),
                at: now,
                joinable: small,
                regen: false,
                target: Target::Input(f.clone()),
            });
        }
        h.last_after = Some(after.to_owned());
        self.last_box = Some(uid);
        self.trim(id);
    }

    /// An editor edit with `action` is about to run on text `before`.
    pub fn record_edit(&mut self, id: &str, before: &str, edit: &Edit, f: &ActionFn, now: Instant) {
        if before.len() > MAX_VALUE_BYTES {
            self.reset(id);
            return;
        }
        let (small, break_after) = match edit {
            Edit::Insert(c) => (true, c.is_whitespace()),
            Edit::Backspace | Edit::Delete => (true, false),
            Edit::Enter => (true, true),
            Edit::Paste(_) | Edit::Indent | Edit::Unindent => (false, true),
        };
        forget_shown(id);
        SHOWN.with_borrow_mut(|s| s.pending.insert(id.to_owned()));
        self.new_edit(id);
        let seq = self.tick();
        let mut uid = seq;
        let h = self.touch(id);
        h.redo.clear();
        let joined = match h.undo.back_mut() {
            Some(top)
                if small && top.joinable && now.saturating_duration_since(top.at) < JOIN_WINDOW =>
            {
                top.at = now;
                top.seq = seq;
                uid = top.uid;
                top.joinable = !break_after;
                top.target = Target::Editor(f.clone());
                true
            }
            _ => false,
        };
        if !joined {
            if let Some(top) = h.undo.back_mut() {
                // What the last step produced is what this edit starts from.
                if top.after.is_none() {
                    top.after = Some(before.to_owned());
                }
            }
            h.undo.push_back(Step {
                uid,
                seq,
                undone: 0,
                doc: false,
                cause: None,
                before: before.to_owned(),
                after: None,
                at: now,
                joinable: small && !break_after,
                regen: false,
                target: Target::Editor(f.clone()),
            });
        }
        self.last_box = Some(uid);
        self.trim(id);
    }

    /// The cursor moved in an editor: the next edit starts a new step.
    pub fn cursor_moved(&mut self, id: &str) {
        if let Some(top) = self.hist.get_mut(id).and_then(|h| h.undo.back_mut()) {
            top.joinable = false;
        }
    }

    /// A change the app made to an editor itself (history recall, voice transcript): one step of its
    /// own. `before` and `after` are the whole text of the editor.
    pub fn record_editor_external(
        &mut self,
        id: &str,
        before: &str,
        after: &str,
        f: &ActionFn,
        now: Instant,
    ) {
        if before.len() > MAX_VALUE_BYTES || after.len() > MAX_VALUE_BYTES {
            self.reset(id);
            return;
        }
        self.new_edit(id);
        let seq = self.tick();
        let h = self.touch(id);
        h.redo.clear();
        if let Some(top) = h.undo.back_mut() {
            top.joinable = false;
            if top.after.is_none() {
                top.after = Some(before.to_owned());
            }
        }
        h.undo.push_back(Step {
            uid: seq,
            seq,
            undone: 0,
            doc: false,
            cause: None,
            before: before.to_owned(),
            after: Some(after.to_owned()),
            at: now,
            joinable: false,
            regen: false,
            target: Target::Editor(f.clone()),
        });
        self.trim(id);
    }

    /// The text of an editor that the app regenerates from another view of the same data (the
    /// template Markdown after a section edit). Changes close together join into one step.
    pub fn record_editor_regen(
        &mut self,
        id: &str,
        before: &str,
        after: &str,
        f: &ActionFn,
        now: Instant,
    ) {
        if before == after {
            return;
        }
        if before.len() > MAX_VALUE_BYTES || after.len() > MAX_VALUE_BYTES {
            self.reset(id);
            return;
        }
        let cause = self.last_box.take();
        self.new_edit(id);
        let seq = self.tick();
        let h = self.touch(id);
        h.redo.clear();
        if let Some(top) = h.undo.back_mut() {
            // A box step keeps one regeneration; app-made ones join when close together.
            if top.regen
                && top.cause == cause
                && top.after.as_deref() == Some(before)
                && (cause.is_some() || now.duration_since(top.at) < JOIN_WINDOW)
            {
                top.after = Some(after.to_owned());
                top.seq = seq;
                top.at = now;
                self.trim(id);
                return;
            }
            top.joinable = false;
            if top.after.is_none() {
                top.after = Some(before.to_owned());
            }
        }
        h.undo.push_back(Step {
            uid: seq,
            seq,
            undone: 0,
            doc: true,
            cause,
            before: before.to_owned(),
            after: Some(after.to_owned()),
            at: now,
            joinable: false,
            regen: true,
            target: Target::Editor(f.clone()),
        });
        self.trim(id);
    }

    /// Undo (`redo == false`) or redo one step of `id`. `current` is the editor's text now, when
    /// the caller knows it. Returns what to replay, or `None` when there is nothing to do.
    pub fn step(&mut self, id: &str, redo: bool, current: Option<&str>) -> Option<Replay> {
        let seen = shown(id);
        let h = self.hist.get_mut(id)?;
        // Stale: the box does not hold the text this step expects to replace.
        let stale = match if redo { h.redo.last() } else { h.undo.back() } {
            Some(Step {
                target: Target::Input(_),
                before,
                ..
            }) => {
                let expected = if redo {
                    Some(before.as_str())
                } else {
                    h.last_after.as_deref()
                };
                seen.as_deref().zip(expected).is_some_and(|(s, e)| s != e)
            }
            Some(Step {
                target: Target::Editor(_),
                before,
                after,
                ..
            }) => {
                let expected = if redo {
                    Some(before.as_str())
                } else {
                    after.as_deref().or(seen.as_deref())
                };
                current.zip(expected).is_some_and(|(c, e)| !same_text(c, e))
            }
            None => false,
        };
        if stale {
            h.clear();
            return None;
        }
        forget_shown(id);
        let stamp = self.tick();
        let h = self.hist.get_mut(id)?;
        if !redo {
            let mut step = h.undo.pop_back()?;
            if let Target::Editor(_) = step.target {
                let Some(cur) = current else {
                    // Cannot be undone safely without the text now; keep the step.
                    h.undo.push_back(step);
                    return None;
                };
                step.after = Some(cur.to_owned());
            }
            let replay = match &step.target {
                Target::Input(f) => Replay::Input(f.clone(), step.before.clone()),
                Target::Editor(f) => Replay::Editor(f.clone(), step.before.clone()),
            };
            if matches!(step.target, Target::Input(_)) {
                h.last_after = Some(step.before.clone());
            }
            step.joinable = false;
            step.undone = stamp;
            h.redo.push(step);
            h.recount();
            Some(replay)
        } else {
            let mut step = h.redo.pop()?;
            let after = step.after.clone()?;
            let replay = match &step.target {
                Target::Input(f) => {
                    h.last_after = Some(after.clone());
                    Replay::Input(f.clone(), after)
                }
                Target::Editor(f) => Replay::Editor(f.clone(), after),
            };
            step.joinable = false;
            h.undo.push_back(step);
            h.recount();
            Some(replay)
        }
    }
}

#[cfg(test)]
mod tests {
    /// A7.4: every text box goes through the `ui::undo_*` wrappers (or `ui::plain_*` for a secret).
    /// A bare `text_input(` / `text_editor(` / `te(` call outside `ui.rs` loses Ctrl+Z.
    #[test]
    fn no_screen_builds_a_bare_text_box() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        walk(&root, &mut files);
        let mut bad = vec![];
        for p in files {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if name == "ui.rs" || name == "undo.rs" {
                continue;
            }
            let src = std::fs::read_to_string(&p).unwrap();
            for (n, line) in src.lines().enumerate() {
                let t = line.trim_start();
                if t.starts_with("//") || line.contains("// undo-wired") {
                    continue;
                }
                for pat in ["text_input(", "text_editor(", "te("] {
                    let mut from = 0;
                    while let Some(at) = line[from..].find(pat) {
                        let abs = from + at;
                        let prev = line[..abs].chars().next_back();
                        let ident = prev.is_some_and(|c| c.is_alphanumeric() || c == '_');
                        if !ident
                            && (!line[..abs].ends_with("::") || line[..abs].ends_with("widget::"))
                        {
                            bad.push(format!("{}:{}: {}", p.display(), n + 1, t));
                        }
                        from = abs + pat.len();
                    }
                }
            }
        }
        assert!(bad.is_empty(), "bare text boxes:\n{}", bad.join("\n"));
    }

    use super::*;

    fn infn() -> InputFn {
        InputFn(Arc::new(Message::FilterText))
    }

    fn text_of(r: &Replay) -> String {
        match r {
            Replay::Input(_, t) | Replay::Editor(_, t) => t.clone(),
        }
    }

    #[test]
    fn typing_joins_and_undoes_in_steps() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        u.record_input("a", "", "h", &f, t0);
        u.record_input("a", "h", "he", &f, t0 + Duration::from_millis(100));
        u.record_input("a", "he", "hel", &f, t0 + Duration::from_millis(200));
        assert_eq!(u.undo_len("a"), 1, "fast typing is one step");
        // A pause longer than a second starts a new step.
        u.record_input("a", "hel", "hell", &f, t0 + Duration::from_millis(1500));
        assert_eq!(u.undo_len("a"), 2);
        assert_eq!(text_of(&u.step("a", false, None).unwrap()), "hel");
        assert_eq!(text_of(&u.step("a", false, None).unwrap()), "");
        assert!(u.step("a", false, None).is_none());
        assert_eq!(text_of(&u.step("a", true, None).unwrap()), "hel");
        assert_eq!(text_of(&u.step("a", true, None).unwrap()), "hell");
        assert!(u.step("a", true, None).is_none());
    }

    #[test]
    fn word_boundary_and_paste_break_steps() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        u.record_input("a", "", "a", &f, t0);
        u.record_input("a", "a", "a ", &f, t0);
        u.record_input("a", "a ", "a b", &f, t0); // after a space: a new step
        assert_eq!(u.undo_len("a"), 2);
        u.record_input("a", "a b", "a bcdef", &f, t0); // paste: its own step
        assert_eq!(u.undo_len("a"), 3);
        u.record_input("a", "a bcdef", "a bcdefg", &f, t0); // after a paste: not joined
        assert_eq!(u.undo_len("a"), 4);
    }

    #[test]
    fn outside_change_restarts_the_stack() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        u.record_input("a", "", "x", &f, t0);
        // The field was reloaded from disk with other text.
        u.record_input("a", "loaded", "loadedy", &f, t0 + Duration::from_secs(5));
        assert_eq!(u.undo_len("a"), 1);
        assert_eq!(text_of(&u.step("a", false, None).unwrap()), "loaded");
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        u.record_input("a", "", "abc", &f, t0);
        u.step("a", false, None).unwrap();
        assert_eq!(u.redo_len("a"), 1);
        u.record_input("a", "", "z", &f, t0 + Duration::from_secs(3));
        assert_eq!(u.redo_len("a"), 0);
    }

    #[test]
    fn keeps_the_newest_200_steps() {
        let mut u = UndoState::default();
        let f = infn();
        let mut t = Instant::now();
        let mut s = String::new();
        for i in 0..250 {
            t += Duration::from_secs(2);
            let before = s.clone();
            s = format!("{s}{}", if i % 2 == 0 { "ab" } else { "cd" });
            u.record_input("a", &before, &s, &f, t);
        }
        assert_eq!(u.undo_len("a"), MAX_STEPS);
        // The oldest kept step starts at the 50th value.
        let mut last = String::new();
        while let Some(r) = u.step("a", false, None) {
            last = text_of(&r);
        }
        assert_eq!(last.len(), 100, "step 51 began from a 50 x 2-char text");
    }

    #[test]
    fn huge_value_resets_and_is_not_recorded() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        u.record_input("a", "", "x", &f, t0);
        let big = "z".repeat(MAX_VALUE_BYTES + 1);
        u.record_input("a", "x", &big, &f, t0 + Duration::from_secs(2));
        assert!(!u.has("a"));
    }

    #[test]
    fn total_cap_drops_the_least_recently_used_field() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        let chunk = "q".repeat(900 * 1024);
        for i in 0..20 {
            let id = format!("f{i}");
            u.record_input(&id, "", &chunk, &f, t0);
        }
        assert!(u.total_bytes() <= MAX_TOTAL_BYTES);
        assert!(!u.has("f0"), "oldest field dropped first");
        assert!(u.has("f19"));
    }

    #[test]
    fn external_change_is_one_step() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        u.record_input("a", "", "typed", &f, t0);
        u.record_doc("a", "typed", "REWRITTEN", &f, t0);
        u.record_input("a", "REWRITTEN", "REWRITTENx", &f, t0);
        assert_eq!(u.undo_len("a"), 3, "external step does not join typing");
        u.step("a", false, None).unwrap();
        assert_eq!(text_of(&u.step("a", false, None).unwrap()), "typed");
    }

    #[test]
    fn editor_steps_use_the_text_at_undo_time() {
        let mut u = UndoState::default();
        let f = ActionFn(Arc::new(|_| Message::Tick));
        let t0 = Instant::now();
        u.record_edit("e", "", &Edit::Insert('a'), &f, t0);
        u.record_edit("e", "a", &Edit::Insert('b'), &f, t0);
        assert_eq!(u.undo_len("e"), 1);
        // Needs the current text.
        assert!(u.step("e", false, None).is_none());
        let r = u.step("e", false, Some("ab")).unwrap();
        assert_eq!(text_of(&r), "");
        assert_eq!(r.messages().len(), 2);
        let r = u.step("e", true, None).unwrap();
        assert_eq!(text_of(&r), "ab");
    }

    #[test]
    fn stale_editor_history_is_dropped() {
        let mut u = UndoState::default();
        let f = ActionFn(Arc::new(|_| Message::Tick));
        let t0 = Instant::now();
        u.record_edit("e", "a", &Edit::Paste(Arc::new("bc".into())), &f, t0);
        u.record_edit("e", "abc", &Edit::Paste(Arc::new("d".into())), &f, t0);
        // The first step's result is known (abc); the field now holds something else.
        u.step("e", false, Some("abcd")).unwrap();
        assert!(u.step("e", false, Some("totally other")).is_none());
        assert!(!u.has("e"));
    }

    #[test]
    fn editor_external_step_is_one_step_and_undoes_to_the_old_text() {
        let mut u = UndoState::default();
        let f = ActionFn(Arc::new(|_| Message::Tick));
        let t0 = Instant::now();
        u.record_edit("e", "", &Edit::Insert('a'), &f, t0);
        u.record_editor_external("e", "a", "recalled prompt", &f, t0);
        assert_eq!(u.undo_len("e"), 2);
        let r = u.step("e", false, Some("recalled prompt")).unwrap();
        assert_eq!(text_of(&r), "a");
        let r = u.step("e", true, None).unwrap();
        assert_eq!(text_of(&r), "recalled prompt");
    }

    #[test]
    fn drop_scope_forgets_matching_fields() {
        let mut u = UndoState::default();
        let f = infn();
        let t0 = Instant::now();
        u.record_input("x@floor3/a", "", "1", &f, t0);
        u.record_input("x@floor4/a", "", "1", &f, t0);
        u.drop_scope("floor3/");
        assert!(!u.has("x@floor3/a"));
        assert!(u.has("x@floor4/a"));
        // `f3/` must not take the fields of floor 30 with it.
        u.record_input("y@f30/a", "", "1", &f, t0);
        u.record_input("y@f3/a", "", "1", &f, t0);
        u.drop_scope("f3/");
        assert!(u.has("y@f30/a"));
        assert!(!u.has("y@f3/a"));
    }
}
