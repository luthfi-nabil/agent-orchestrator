//! Chat actions (plan-m7 M7-F01 to F04, criteria F17.x). State is `App::chat_ui` (per floor); the
//! engine's answers arrive as `EngineEvent::Chat` and end the "posting" state of a composer.
#![allow(unused_imports)]

use iced::Task;

use crate::app::*;
use crate::bridge::EngineCommand;
use crate::chat::*;
use crate::composer::{ComposerMsg, Notice, NoticeKind, Sending, Target, CHAT_KEY};
use crate::model::*;

impl App {
    fn chat_fid(&self) -> Option<FloorId> {
        self.active_floor_id()
    }

    fn chat_cmd(&mut self, c: EngineCommand) {
        self.send(c);
    }

    /// Ask for the first pages when the chat is in front and has none yet.
    pub(crate) fn chat_ensure_loaded(&mut self) {
        if self.screen != Screen::Chat {
            return;
        }
        let Some(f) = self.chat_fid() else { return };
        if !self.tabs.get(self.active).is_some_and(|t| t.ready) {
            return;
        }
        self.ensure_prompt_history(CHAT_KEY);
        let cf = self.chat_ui.floor(f);
        if cf.requested {
            return;
        }
        cf.requested = true;
        for b in [ChatBox::You, ChatBox::Reports] {
            self.chat_cmd(EngineCommand::ChatLoad {
                box_: b,
                before: None,
                limit: PAGE,
            });
        }
    }

    /// The Chat screen is in front and the window has focus: a box that is at its bottom is read.
    pub(crate) fn chat_mark_visible(&mut self) {
        if self.screen != Screen::Chat || !self.chat_ui.focused {
            return;
        }
        let Some(f) = self.chat_fid() else { return };
        let width = self.window_w;
        let mut cmds = vec![];
        {
            let cf = self.chat_ui.floor(f);
            let thread_w = if cf.thread.is_some() { 420.0 } else { 0.0 };
            let one = width - crate::theme::W_SIDEBAR - thread_w < 890.0;
            let boxes: Vec<ChatBox> = if one {
                vec![cf.one.unwrap_or(ChatBox::You)]
            } else {
                vec![ChatBox::You, ChatBox::Reports]
            };
            // M7-3: replies of the open thread count as read, and they are newer than every row.
            if let Some(last) = cf.open_thread_last_id() {
                let i = ChatFloor::idx(ChatBox::You);
                cf.mark_thread_read(&cf.thread.clone().unwrap_or_default());
                if cf.marked[i].as_deref().is_none_or(|m| m < last.as_str()) {
                    cf.marked[i] = Some(last.clone());
                    cmds.push(EngineCommand::ChatMarkRead {
                        box_: ChatBox::You,
                        upto: last,
                    });
                }
            }
            for b in boxes {
                let i = ChatFloor::idx(b);
                if !cf.at_bottom[i] || !cf.loaded {
                    continue;
                }
                if let Some(last) = cf.last_id(b) {
                    // never move the marker back below a thread reply already sent
                    let last = match cf.marked[i].as_deref() {
                        Some(m) if m > last.as_str() => m.to_owned(),
                        _ => last,
                    };
                    let was = cf.has_unread(b)
                        || cf.pill[i] > 0
                        || (b == ChatBox::You && cf.unread.0 > 0)
                        || (b == ChatBox::Reports && cf.unread.1 > 0);
                    cf.mark_box_read(b);
                    if was && cf.marked[i].as_deref() != Some(last.as_str()) {
                        cf.marked[i] = Some(last.clone());
                        cmds.push(EngineCommand::ChatMarkRead {
                            box_: b,
                            upto: last,
                        });
                    }
                }
            }
        }
        for c in cmds {
            self.chat_cmd(c);
        }
    }

    /// An answer from the engine.
    pub(crate) fn apply_chat_note(&mut self, floor: FloorId, note: ChatNote) -> Task<Message> {
        let in_front = self.active_floor_id() == Some(floor) && self.screen == Screen::Chat;
        let tab_key = self
            .tabs
            .iter()
            .find(|t| t.id == Some(floor))
            .map(|t| t.key);
        let mut freed: Option<(String, Notice)> = None;
        {
            let cf = self.chat_ui.floor(floor);
            match note {
                ChatNote::Page {
                    box_,
                    posts,
                    has_older,
                } => {
                    let older = cf.loading[ChatFloor::idx(box_)];
                    cf.apply_page(box_, posts, has_older, older);
                }
                ChatNote::Thread { thread, posts } => cf.apply_thread(&thread, posts),
                ChatNote::Post(p) => {
                    let from_user = p.from_user();
                    let thread = p.thread.clone();
                    let landed = cf.apply_post(p);
                    // A reply read in an open pane stays read.
                    if let Some(t) = &thread {
                        if cf.thread.as_deref() == Some(t.as_str()) {
                            for r in &mut cf.thread_rows {
                                r.unread = false;
                            }
                        }
                    }
                    if let Some(b) = landed {
                        let i = ChatFloor::idx(b);
                        let unread_row = cf.rows(b).last().is_some_and(|r| r.unread);
                        if !from_user && unread_row && !cf.at_bottom[i] {
                            cf.pill[i] += 1;
                        }
                    }
                    // The post the user was sending came back: the composer is free.
                    if from_user {
                        if let Some(k) = cf.sending.take() {
                            freed = Some((
                                k,
                                Notice::new(
                                    NoticeKind::Ok,
                                    "Posted. It is delivered when the agent is idle.",
                                ),
                            ));
                        }
                    }
                }
                ChatNote::Unread { you, reports } => cf.unread = (you, reports),
                ChatNote::Refused(reason) => match cf.sending.take() {
                    Some(k) => {
                        freed = Some((
                            k,
                            Notice::new(NoticeKind::Refused, format!("Not posted: {reason}")),
                        ))
                    }
                    None => cf.notice = Some(reason),
                },
                ChatNote::CopyFailed(reason) => {
                    if let Some(k) = cf.sending.take() {
                        freed = Some((
                            k,
                            Notice::new(
                                NoticeKind::Failed,
                                format!("Could not copy an attachment: {reason}"),
                            ),
                        ));
                    }
                }
            }
        }
        if let (Some((k, n)), Some(tk)) = (freed, tab_key) {
            if n.kind == NoticeKind::Ok {
                // Send restarts the box's undo history.
                self.undo.reset(&crate::composer::undo_key(floor, &k).id());
            }
            let d = self.composer.drafts.entry((tk, k)).or_default();
            if n.kind == NoticeKind::Ok {
                let to = d.to.clone();
                d.clear_after_send();
                d.to = to;
            } else {
                d.sending = None;
            }
            d.notice = Some(n);
        }
        if in_front {
            self.chat_mark_visible();
        }
        Task::none()
    }

    fn chat_thread_default_to(&self, thread: &str) -> Vec<String> {
        let Some(f) = self.chat_fid().and_then(|f| self.chat_ui.get(f)) else {
            return vec![];
        };
        match f.find(thread) {
            Some(p) if !p.from_user() && p.from != "app" => vec![p.from.clone()],
            Some(p) if p.to.first().is_some_and(|t| t == "all") => vec!["all".into()],
            Some(p) => p.to.iter().filter(|t| *t != "user").cloned().collect(),
            None => vec![],
        }
    }

    /// Post from the chat box or a thread composer.
    pub(crate) fn chat_send(&mut self, key: &str) {
        let target = Target::from_key(key);
        let tk = self.tab_key();
        let (reply, thread_to) = match &target {
            Target::Thread(p) => (Some(p.clone()), self.chat_thread_default_to(p)),
            _ => (None, vec![]),
        };
        let Some(fid) = self.chat_fid() else { return };
        let confirm_on = self.floor.as_ref().is_none_or(|f| f.chat_confirm);
        let n_agents = self
            .floor
            .as_ref()
            .map_or(0, |f| f.agents.iter().filter(|a| !a.is_archived()).count());
        let d = self
            .composer
            .drafts
            .entry((tk, key.to_string()))
            .or_default();
        if d.sending.is_some() || !d.can_send() {
            return;
        }
        let mut to = d.to.clone();
        if to.is_empty() {
            to = thread_to;
        }
        if to == ["all"] && confirm_on {
            self.chat_ui.floor(fid).confirm = Some(PendingPost {
                key: key.to_string(),
                count: n_agents,
                never: false,
            });
            return;
        }
        self.chat_do_post(key, to, reply, vec![]);
    }

    fn chat_do_post(
        &mut self,
        key: &str,
        to: Vec<String>,
        reply: Option<String>,
        chosen: Vec<usize>,
    ) {
        let tk = self.tab_key();
        let Some(fid) = self.chat_fid() else { return };
        let prd_res: Result<Option<String>, &'static str> = if reply.is_some() {
            Ok(None)
        } else {
            let prds = self.floor_snapshot_by_id(fid).map(|f| &f.prds);
            let pref = prds.map(|p| p.pref_for("chat")).unwrap_or_default();
            if pref.mode == crate::prd::PromptInjectMode::PrdDev {
                match pref
                    .prd_id
                    .as_deref()
                    .and_then(|id| prds.and_then(|p| p.find(id)))
                {
                    Some(s) if s.status.is_targetable() && !s.file_missing => {
                        Ok(Some(s.id.clone()))
                    }
                    Some(_) => {
                        Err("Target PRD is archived/done or missing — switch PRD or use Normal.")
                    }
                    None => {
                        Err("No active or draft PRD selected — create one or switch to Normal.")
                    }
                }
            } else {
                Ok(None)
            }
        };
        let d = self
            .composer
            .drafts
            .entry((tk, key.to_string()))
            .or_default();
        let prd_id = match prd_res {
            Ok(p) => p,
            Err(why) => {
                d.notice = Some(Notice::new(NoticeKind::Refused, why));
                return;
            }
        };
        let text = d.text_trimmed();
        let atts = d.attachments();
        d.notice = None;
        d.sending = Some(Sending {
            files: atts.iter().filter(|a| a.kind != AttKind::Folder).count(),
        });
        self.chat_ui.floor(fid).sending = Some(key.to_string());
        self.chat_cmd(crate::cmd::chat_post_with_prd(
            to, text, &atts, reply, chosen, prd_id,
        ));
    }

    pub(crate) fn update_chat(&mut self, m: ChatMsg) -> Task<Message> {
        let Some(fid) = self.chat_fid() else {
            return Task::none();
        };
        match m {
            ChatMsg::Compose(key, c) => return self.update_composer_for(key, c),
            ChatMsg::Filter(f) => self.chat_ui.floor(fid).tag = f,
            ChatMsg::Agent(a) => self.chat_ui.floor(fid).agent = a,
            ChatMsg::RAgent(a) => self.chat_ui.floor(fid).r_agent = a,
            ChatMsg::RWork(w) => self.chat_ui.floor(fid).r_work = w,
            ChatMsg::ClearFilters => self.chat_ui.floor(fid).clear_filters(),
            ChatMsg::Switch(b) => {
                self.chat_ui.floor(fid).one = Some(b);
                self.chat_mark_visible();
            }
            ChatMsg::Scrolled(b, at) => {
                self.chat_ui.floor(fid).at_bottom[ChatFloor::idx(b)] = at;
                if at {
                    self.chat_mark_visible();
                }
            }
            ChatMsg::ThreadScrolled => {}
            ChatMsg::Pill(b) => {
                self.chat_ui.floor(fid).at_bottom[ChatFloor::idx(b)] = true;
                self.chat_mark_visible();
                return iced::widget::operation::snap_to_end(crate::screens::chat::scroll_id(
                    Some(b),
                ));
            }
            ChatMsg::Older(b) => {
                let cf = self.chat_ui.floor(fid);
                let i = ChatFloor::idx(b);
                if cf.loading[i] {
                    return Task::none();
                }
                cf.loading[i] = true;
                let before = cf.rows(b).first().map(|p| p.id.clone());
                self.chat_cmd(EngineCommand::ChatLoad {
                    box_: b,
                    before,
                    limit: PAGE,
                });
            }
            ChatMsg::OpenThread(id, _focus) => {
                let cf = self.chat_ui.floor(fid);
                cf.thread = Some(id.clone());
                cf.thread_rows = cf.find(&id).cloned().into_iter().collect();
                cf.mark_thread_read(&id);
                self.chat_cmd(EngineCommand::ChatLoadThread { thread: id });
                return iced::widget::operation::snap_to_end(crate::screens::chat::scroll_id(None));
            }
            ChatMsg::CloseThread => {
                let cf = self.chat_ui.floor(fid);
                cf.thread = None;
                cf.thread_rows.clear();
            }
            ChatMsg::More(id) => {
                self.chat_ui.floor(fid).expanded.insert(id);
            }
            ChatMsg::Option(post, i) => {
                let multi = self
                    .chat_ui
                    .get(fid)
                    .and_then(|c| c.find(&post))
                    .and_then(|p| p.ask.as_ref())
                    .is_some_and(|a| a.multi);
                if multi {
                    let set = self.chat_ui.floor(fid).picked.entry(post).or_default();
                    if !set.remove(&i) {
                        set.insert(i);
                    }
                } else {
                    self.chat_cmd(crate::cmd::chat_post(
                        vec![],
                        String::new(),
                        &[],
                        Some(post),
                        vec![i],
                    ));
                }
            }
            ChatMsg::OptionsSend(post) => {
                let mut chosen: Vec<usize> = self
                    .chat_ui
                    .floor(fid)
                    .picked
                    .remove(&post)
                    .map(|s| s.into_iter().collect())
                    .unwrap_or_default();
                chosen.sort_unstable();
                if !chosen.is_empty() {
                    self.chat_cmd(crate::cmd::chat_post(
                        vec![],
                        String::new(),
                        &[],
                        Some(post),
                        chosen,
                    ));
                }
            }
            ChatMsg::Dismiss(post) => self.chat_cmd(EngineCommand::ChatClose { post }),
            ChatMsg::OpenAtt(path) => open_path(&path, false),
            ChatMsg::ShowAtt(path) => open_path(&path, true),
            ChatMsg::Card(card) => return self.update(Message::BoardSelectOpen(card)),
            ChatMsg::ConfirmFloor(yes) => {
                let pending = self.chat_ui.floor(fid).confirm.take();
                if let (true, Some(p)) = (yes, pending) {
                    if p.never {
                        if let Some(f) = self.floor.as_mut() {
                            f.chat_confirm = false;
                        }
                        self.backend
                            .send(fid, am_engine::EngineCommand::SetChatConfirmFloor(false));
                    }
                    let reply = match Target::from_key(&p.key) {
                        Target::Thread(t) => Some(t),
                        _ => None,
                    };
                    self.chat_do_post(&p.key, vec!["all".into()], reply, vec![]);
                }
            }
            ChatMsg::NeverAsk(on) => {
                if let Some(p) = self.chat_ui.floor(fid).confirm.as_mut() {
                    p.never = on;
                }
            }
            ChatMsg::Show(post) => {
                self.screen = Screen::Chat;
                self.chat_ensure_loaded();
                return self.update_chat(ChatMsg::OpenThread(post, false));
            }
            ChatMsg::DismissNotice => self.chat_ui.floor(fid).notice = None,
        }
        Task::none()
    }
}

/// Hand a path to the system: open it with its default program, or show it selected in the
/// file manager. Never goes through `cmd` (M7-5): a name such as `Q&A.pdf` or `x&calc&.png`
/// is one argument to the shell, not a command line.
pub(crate) fn open_path(path: &str, show: bool) {
    let _ = open_path_with(path, show, &|t| open::that_detached(t));
}

/// [`open_path`] with the opener passed in, so a test can see what it is given.
pub(crate) fn open_path_with(
    path: &str,
    show: bool,
    opener: &dyn Fn(&str) -> std::io::Result<()>,
) -> std::io::Result<()> {
    if show {
        #[cfg(windows)]
        {
            return std::process::Command::new("explorer")
                .arg(format!("/select,{path}"))
                .spawn()
                .map(|_| ());
        }
        #[cfg(not(windows))]
        {
            // no "select" form: open the folder that holds it
            let dir = std::path::Path::new(path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_owned());
            return opener(&dir);
        }
    }
    opener(path)
}

/// Open a link of a post in the browser. Only web and mail links: a link written by an agent
/// never starts a local file or program.
pub(crate) fn open_link(url: &str) {
    if is_safe_link(url) {
        let _ = open::that_detached(url);
    }
}

pub(crate) fn is_safe_link(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    (u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:"))
        && !u.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::TagFilter;

    fn app() -> App {
        let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
        app.open_path(std::env::temp_dir());
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
        }
        let _ = app.update(Message::Nav(Screen::Chat));
        for _ in 0..4 {
            let _ = app.update(Message::Tick);
        }
        app
    }

    fn type_text(app: &mut App, key: &str, s: &str) {
        use iced::widget::text_editor;
        let _ = app.update(Message::Chat(ChatMsg::Compose(
            key.into(),
            ComposerMsg::Edit(text_editor::Action::Edit(text_editor::Edit::Paste(
                std::sync::Arc::new(s.to_string()),
            ))),
        )));
    }

    fn send(app: &mut App, key: &str) {
        let _ = app.update(Message::Chat(ChatMsg::Compose(
            key.into(),
            ComposerMsg::Send,
        )));
    }

    fn cf(app: &App) -> &ChatFloor {
        app.chat_ui.get(app.active_floor_id().unwrap()).unwrap()
    }

    fn ticks(app: &mut App, n: usize) {
        for _ in 0..n {
            let _ = app.update(Message::Tick);
        }
    }

    #[test]
    fn open_gives_the_path_to_the_system_opener_untouched() {
        // M7-5: names with shell characters are one argument, never a command line
        for name in [r"C:\x\Q&A.pdf", r"C:\x\x&calc&.png", r"C:\x\100%^done.txt"] {
            let seen = std::cell::RefCell::new(String::new());
            open_path_with(name, false, &|t| {
                *seen.borrow_mut() = t.to_owned();
                Ok(())
            })
            .unwrap();
            assert_eq!(seen.borrow().as_str(), name);
        }
    }

    #[test]
    fn only_web_and_mail_links_are_opened() {
        assert!(is_safe_link("https://example.com/a?b=1&c=2"));
        assert!(is_safe_link("http://x.y"));
        assert!(is_safe_link("mailto:a@b.c"));
        assert!(!is_safe_link("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_safe_link("calc.exe"));
        assert!(!is_safe_link("javascript:alert(1)"));
    }

    #[test]
    fn opening_the_chat_loads_both_boxes() {
        let app = app();
        let c = cf(&app);
        assert!(c.loaded);
        assert!(!c.you.is_empty());
        assert!(!c.reports.is_empty());
    }

    #[test]
    fn a_post_with_no_chip_goes_to_the_orchestrator_and_shows_its_delivery() {
        let mut app = app();
        type_text(&mut app, CHAT_KEY, "please start the audit log");
        send(&mut app, CHAT_KEY);
        ticks(&mut app, 3);
        let c = cf(&app);
        let p = c
            .you
            .iter()
            .find(|p| p.body == "please start the audit log")
            .expect("posted");
        assert_eq!(p.deliveries.len(), 1);
        assert_eq!(p.deliveries[0].agent, "lead");
        let d = app
            .composer
            .drafts
            .get(&(app.tab_key(), CHAT_KEY.to_string()))
            .unwrap();
        assert!(d.sending.is_none() && d.text_trimmed().is_empty());
    }

    #[test]
    fn an_empty_post_is_not_sent() {
        let mut app = app();
        let n = cf(&app).you.len();
        send(&mut app, CHAT_KEY);
        ticks(&mut app, 2);
        assert_eq!(cf(&app).you.len(), n);
    }

    #[test]
    fn address_chips_pick_agents_and_whole_floor_excludes_them() {
        let mut app = app();
        let key = CHAT_KEY.to_string();
        let tog = |app: &mut App, who: &str| {
            let _ = app.update(Message::Chat(ChatMsg::Compose(
                CHAT_KEY.into(),
                ComposerMsg::ToggleTo(who.into()),
            )));
        };
        tog(&mut app, "api-dev");
        tog(&mut app, "ui-dev");
        assert_eq!(app.draft_mut(&key).to, ["api-dev", "ui-dev"]);
        tog(&mut app, "all");
        assert_eq!(app.draft_mut(&key).to, ["all"]);
        tog(&mut app, "api-dev");
        assert_eq!(app.draft_mut(&key).to, ["api-dev"]);
    }

    #[test]
    fn a_whole_floor_post_waits_for_the_yes_and_the_dialog_can_be_cancelled() {
        let mut app = app();
        let key = CHAT_KEY.to_string();
        let _ = app.update(Message::Chat(ChatMsg::Compose(
            key.clone(),
            ComposerMsg::ToggleTo("all".into()),
        )));
        type_text(&mut app, CHAT_KEY, "stand-up in 5");
        send(&mut app, CHAT_KEY);
        assert!(cf(&app).confirm.is_some());
        assert!(app.draft_mut(&key).sending.is_none());
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Chat(ChatMsg::ConfirmFloor(false)));
        assert!(cf(&app).confirm.is_none());
        assert!(
            !app.draft_mut(&key).text_trimmed().is_empty(),
            "the draft is kept"
        );
        send(&mut app, CHAT_KEY);
        let _ = app.update(Message::Chat(ChatMsg::ConfirmFloor(true)));
        ticks(&mut app, 3);
        let p = cf(&app)
            .you
            .iter()
            .find(|p| p.body == "stand-up in 5")
            .expect("posted")
            .clone();
        assert!(p.deliveries.len() > 1);
        assert_eq!(p.to, ["all"]);
    }

    #[test]
    fn a_reply_in_a_thread_answers_an_open_question_and_ask_me_follows() {
        let mut app = app();
        let q = cf(&app)
            .you
            .iter()
            .find(|p| p.is_open_question())
            .expect("a question")
            .clone();
        let _ = app.update(Message::Chat(ChatMsg::OpenThread(q.id.clone(), true)));
        ticks(&mut app, 2);
        assert_eq!(cf(&app).thread.as_deref(), Some(q.id.as_str()));
        let key = format!("thread:{}", q.id);
        type_text(&mut app, &key, "Round per line.");
        send(&mut app, &key);
        ticks(&mut app, 3);
        let c = cf(&app);
        assert_eq!(c.find(&q.id).unwrap().q, QState::Answered);
        assert!(c.thread_rows.len() >= 2);
        let card = q.ask.as_ref().unwrap().card.clone();
        let asks = &app.floor.as_ref().unwrap().board.asks;
        assert!(asks.iter().any(|a| a.card == card && !a.is_open()));
    }

    #[test]
    fn an_option_button_answers_a_card_question_with_the_chosen_index() {
        let mut app = app();
        let q = cf(&app)
            .you
            .iter()
            .find(|p| p.is_open_question() && p.ask.as_ref().is_some_and(|a| !a.options.is_empty()))
            .expect("a question with options")
            .clone();
        let _ = app.update(Message::Chat(ChatMsg::Option(q.id.clone(), 0)));
        ticks(&mut app, 3);
        assert_eq!(cf(&app).find(&q.id).unwrap().q, QState::Answered);
        let a = app
            .floor
            .as_ref()
            .unwrap()
            .board
            .asks
            .iter()
            .find(|a| a.card == q.ask.as_ref().unwrap().card)
            .unwrap();
        assert_eq!(a.chosen, vec![0]);
    }

    #[test]
    fn unread_counts_fall_when_a_box_is_read_at_its_bottom_with_focus() {
        let mut app = app();
        let before = cf(&app).unread;
        assert!(before.0 + before.1 > 0);
        // No focus, no read.
        let _ = app.update(Message::Chat(ChatMsg::Scrolled(ChatBox::You, true)));
        ticks(&mut app, 2);
        assert_eq!(cf(&app).unread, before);
        app.chat_ui.focused = true;
        let _ = app.update(Message::Chat(ChatMsg::Scrolled(ChatBox::You, true)));
        let _ = app.update(Message::Chat(ChatMsg::Scrolled(ChatBox::Reports, true)));
        ticks(&mut app, 3);
        assert_eq!(cf(&app).unread, (0, 0));
    }

    #[test]
    fn a_post_arriving_while_scrolled_up_raises_the_pill_not_the_marker() {
        let mut app = app();
        let fid = app.active_floor_id().unwrap();
        app.chat_ui.focused = true;
        let _ = app.update(Message::Chat(ChatMsg::Scrolled(ChatBox::You, false)));
        let mut r = crate::chat::test_row("n9", "api-dev");
        r.unread = true;
        let _ = app.apply_chat_note(fid, ChatNote::Post(r));
        assert_eq!(cf(&app).pill[0], 1);
        assert!(cf(&app).has_unread(ChatBox::You));
        let _ = app.update(Message::Chat(ChatMsg::Pill(ChatBox::You)));
        assert_eq!(cf(&app).pill[0], 0);
    }

    #[test]
    fn a_refused_post_frees_the_composer_with_the_reason() {
        let mut app = app();
        let fid = app.active_floor_id().unwrap();
        type_text(&mut app, CHAT_KEY, "x");
        send(&mut app, CHAT_KEY);
        let _ = app.apply_chat_note(fid, ChatNote::Refused("queue full".into()));
        let d = app.draft_mut(CHAT_KEY);
        assert!(d.sending.is_none());
        assert_eq!(d.text_trimmed(), "x");
    }

    #[test]
    fn a_chat_question_is_answered_from_ask_me_as_a_reply_and_keeps_its_own_key() {
        let mut app = app();
        let fid = app.active_floor_id().unwrap();
        let mut q = crate::chat::test_row("cq1", "qa");
        q.q = QState::Open;
        q.tag = Tag::Question;
        let _ = app.apply_chat_note(fid, ChatNote::Post(q));
        let item = AskItem {
            card: String::new(),
            card_title: String::new(),
            card_status: CardStatus::Todo,
            index: 0,
            agent: "qa".into(),
            q: "Keep the demo tenant?".into(),
            options: vec![],
            recommended: None,
            multi: false,
            asked_at: None,
            answer: None,
            answered_at: None,
            chosen: vec![],
            delivery: None,
            proof: None,
            chat: true,
            post: Some("cq1".into()),
        };
        assert_eq!(item.key(), ("chat:cq1".to_string(), 0));
        app.floor.as_mut().unwrap().board.asks.insert(0, item);
        let _ = app.update(Message::AskOpen {
            card: "chat:cq1".into(),
            index: 0,
        });
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::AskQuick("Yes, go ahead.".into()));
        let _ = app.update(Message::AskSend);
        ticks(&mut app, 3);
        assert!(cf(&app)
            .you
            .iter()
            .any(|p| p.from_user() && p.body == "Yes, go ahead."));
    }

    #[test]
    fn filters_and_every_state_draw_without_panicking() {
        let mut app = app();
        let _ = app.view(iced::window::Id::unique());
        for f in TagFilter::ALL {
            let _ = app.update(Message::Chat(ChatMsg::Filter(f)));
            let _ = app.view(iced::window::Id::unique());
        }
        let _ = app.update(Message::Chat(ChatMsg::ClearFilters));
        let _ = app.update(Message::Chat(ChatMsg::Compose(
            CHAT_KEY.into(),
            ComposerMsg::Picker(true),
        )));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Chat(ChatMsg::Switch(ChatBox::Reports)));
        let id = cf(&app).you.first().unwrap().id.clone();
        let _ = app.update(Message::Chat(ChatMsg::OpenThread(id, false)));
        ticks(&mut app, 1);
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Chat(ChatMsg::CloseThread));
        let _ = app.update(Message::WindowResized(iced::Size::new(700.0, 600.0)));
        let _ = app.view(iced::window::Id::unique());
    }
}
