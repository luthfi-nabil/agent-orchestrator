//! Subscriptions and views of the window shell (moved out of `app.rs`, M9-F01).

use super::*;
use iced::widget::{button, column, container, row, stack, Space};

/// What a window event means for the app: shortcuts, Esc, tab cycling, undo and the raw keys.
/// `status` says whether a widget (a text box, the terminal) already took the event.
pub(crate) fn window_event(
    event: iced::Event,
    status: iced::event::Status,
    win: iced::window::Id,
) -> Option<Message> {
    let free = status == iced::event::Status::Ignored;
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            if free {
                if let Some(s) = crate::shortcuts::parse(&key, modifiers) {
                    return Some(Message::WindowShortcut(win, s));
                }
            }
            match key.as_ref() {
                keyboard::Key::Named(keyboard::key::Named::Escape) if free => {
                    Some(Message::WindowEscape(win))
                }
                // Tab shortcuts only when no text box or terminal took the key.
                keyboard::Key::Named(keyboard::key::Named::Tab) if modifiers.control() && free => {
                    Some(Message::WindowCycleTab(win, !modifiers.shift()))
                }
                keyboard::Key::Character(c) if modifiers.control() && free => {
                    match (c.to_lowercase().as_str(), modifiers.shift()) {
                        ("t", false) => Some(Message::WindowOpenFolderShortcut(win)),
                        ("t", true) => Some(Message::WindowReopenLast(win)),
                        ("w", false) => Some(Message::WindowCloseTab(win)),
                        ("z", false) | ("y", false) | ("z", true) => {
                            Some(Message::Undo(crate::undo::UndoMsg::Request {
                                win,
                                redo: c.to_lowercase() == "y" || modifiers.shift(),
                                fallback: crate::app::update::raw_key(
                                    Some(win),
                                    &key,
                                    modifiers,
                                    free,
                                )
                                .map(Box::new),
                            }))
                        }
                        _ => crate::app::update::raw_key(Some(win), &key, modifiers, free),
                    }
                }
                _ => crate::app::update::raw_key(Some(win), &key, modifiers, free),
            }
        }
        iced::Event::Keyboard(keyboard::Event::KeyReleased { key, modifiers, .. }) => {
            Some(Message::Voice(crate::voice::VoiceMsg::KeyUp {
                win: Some(win),
                key,
                modifiers,
            }))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::WindowDragEnd(win))
        }
        iced::Event::Window(iced::window::Event::Focused) => {
            Some(Message::WindowFocusIn(win, true))
        }
        iced::Event::Window(iced::window::Event::Unfocused) => {
            Some(Message::WindowFocusIn(win, false))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResizedIn(win, size))
        }
        iced::Event::Window(iced::window::Event::Moved(p)) => Some(Message::WindowMovedIn(win, p)),
        iced::Event::Window(iced::window::Event::FileDropped(p)) => {
            Some(Message::WindowFileDropped(win, p))
        }
        iced::Event::Window(iced::window::Event::FileHovered(_)) => {
            Some(Message::WindowFileDragOver(win, true))
        }
        iced::Event::Window(iced::window::Event::FilesHoveredLeft) => {
            Some(Message::WindowFileDragOver(win, false))
        }
        _ => None,
    }
}

impl App {
    pub fn subscription(&self) -> Subscription<Message> {
        let tick = iced::time::every(Duration::from_millis(66)).map(|_| Message::Tick);
        let keys = iced::event::listen_with(window_event);
        // The main window asks to quit (a recording asks first); the terminal window docks back.
        let close = iced::window::close_requests().map(Message::CloseRequested);
        Subscription::batch([tick, keys, close])
    }

    // ---------------------------------------------------------------- views

    /// The daemon asks for one view per window: the terminal window or the main window.
    pub fn view(&self, win: iced::window::Id) -> Element<'_, Message> {
        if self.usage_win == Some(win) {
            return screens::usage::window(self);
        }
        if self.overlay.win == Some(win) {
            return screens::overlay::window(self);
        }
        if let Some(mw) = self.moved_windows.get(&win) {
            return screens::floor_win::window(self, mw);
        }
        match self.popout.as_ref().filter(|p| p.win == win) {
            Some(p) => screens::popout::window(self, p),
            None => self.main_view(),
        }
    }

    fn main_view(&self) -> Element<'_, Message> {
        let t = self.t;
        let base: Element<'_, Message> =
            if self.tabs.is_empty() && !matches!(self.screen, Screen::Bots | Screen::EventLog) {
                screens::welcome::view(self)
            } else {
                self.shell()
            };
        let mut layers = stack![base];
        if let Some(menu) = self.tab_menu {
            layers = layers.push(screens::tabs::menu_layer(self, menu));
        }
        if let Some(modal) = &self.modal {
            let dialog: Element<'_, Message> = match modal {
                Modal::Resume(a) => screens::guard_m5::resume_dialog(self, a),
                Modal::FleetJson => screens::fleet::json_dialog(self),
                Modal::RemoveAgent { id, name } => screens::floor::remove_dialog(self, id, name),
                Modal::Clear(c) => screens::memory::clear_dialog(self, c),
                Modal::MemCap(v) => screens::memory::cap_dialog(self, v),
                Modal::RemoveSkill(n) => screens::skills::remove_dialog(self, n),
                Modal::Form(f) => screens::form::view(self, f),
                Modal::EditConfirm(c) => screens::form::confirm_dialog(self, c),
                Modal::OpenFolder(p) => screens::tabs::open_dialog(self, p),
                Modal::CloseTab(key) => screens::tabs::close_dialog(self, *key),
                Modal::CloseRecording(key) => screens::recbar::close_dialog(self, *key),
                Modal::QuitRecording => screens::recbar::quit_dialog(self),
                Modal::QuitWithMoved => screens::tabs::quit_with_moved_dialog(self),
                Modal::NewCard(c) => screens::board::new_card_dialog(self, c),
                Modal::Prefix(p) => screens::board::prefix_dialog(self, p),
                Modal::Shortcuts => screens::shortcuts::sheet(self),
                Modal::Jump(q) => screens::shortcuts::jump(self, q),
                Modal::About => screens::about::view(self),
                Modal::WorkflowSaveReview => screens::workflow::save_review_modal(self),
                Modal::PrdCreate(s) => screens::prd::create_modal(self, s),
                Modal::PrdDelete(s) => screens::prd::delete_modal(self, s),
                Modal::PrdAi => screens::prd_ai::modal(self),
                Modal::PrdTemplateDelete(n) => screens::prd_templates::delete_modal(self, n),
                Modal::SleepConfirm {
                    floor,
                    agent,
                    provider,
                } => screens::detail::sleep_confirm_dialog(self, *floor, agent, provider),
                Modal::HandoffLead(m) => screens::handoff::lead_modal(self, m),
                Modal::HandoffWorker(m) => screens::handoff::worker_modal(self, m),
                Modal::StartHandedOffConfirm(c) => {
                    screens::handoff::start_handed_off_modal(self, c)
                }
            };
            let scrim = t.scrim;
            layers = layers.push(iced::widget::opaque(
                container(dialog)
                    .center(Length::Fill)
                    .padding(SP_6)
                    .style(move |_| fill(scrim)),
            ));
        }
        if let Some(o) = screens::composer::drag_overlay(self) {
            layers = layers.push(o);
        }
        let bg = t.bg_app;
        if self.faults.drawer {
            layers = layers.push(screens::faults::drawer(self));
        }
        let mut root = column![];
        if let Some(b) = screens::faults::stopped_banner(self) {
            root = root.push(b);
        }
        if let Some(n) = screens::faults::recovery_notice(self) {
            root = root.push(n);
        }
        root = root.push(container(layers).width(Length::Fill).height(Length::Fill));
        if let Some(s) = screens::faults::strip(self) {
            root = root.push(s);
        }
        if let Some(e) = &self.error {
            root = root.push(
                container(
                    row![
                        label(format!("⚠ {e}"), TS_SM, t.danger),
                        grow(),
                        btn_sm(&t, "Dismiss", Btn::Ghost, Some(Message::DismissError)),
                    ]
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([SP_2, SP_4]))
                .width(Length::Fill)
                .style(move |_| boxed(t.danger_weak, t.danger, 0.0)),
            );
        }
        container(root)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| fill(bg))
            .into()
    }

    fn shell(&self) -> Element<'_, Message> {
        let t = self.t;
        let body = row![
            self.sidebar(),
            container(Space::new())
                .width(Length::Fixed(1.0))
                .height(Length::Fill)
                .style(move |_| fill(t.border)),
            self.content_with_drawer(),
        ];
        let mut shell = column![
            self.titlebar(),
            hline(&t),
            screens::tabs::bar(self),
            hline(&t)
        ];
        if let Some(rec) = screens::recbar::bar(self) {
            shell = shell.push(rec).push(hline(&t));
        }
        shell
            .push(self.with_banner(body.height(Length::Fill).into()))
            .into()
    }

    fn with_banner<'a>(&'a self, e: Element<'a, Message>) -> Element<'a, Message> {
        match screens::guard_m5::banner(self) {
            Some(b) => column![b, e].height(Length::Fill).into(),
            None => e,
        }
    }

    /// The screen, with the live terminal drawer docked under it when one is open.
    fn content_with_drawer(&self) -> Element<'_, Message> {
        let portion = if self.drawer.is_some() { 6 } else { 1 };
        let body = container(self.content())
            .width(Length::Fill)
            .height(Length::FillPortion(portion));
        match self.drawer.as_ref().and_then(|id| self.agent(id)) {
            Some(a) => {
                let t = self.t;
                column![
                    body,
                    container(Space::new())
                        .width(Length::Fill)
                        .height(Length::Fixed(2.0))
                        .style(move |_| fill(t.accent)),
                    container(screens::floor::drawer(self, a))
                        .width(Length::Fill)
                        .height(Length::FillPortion(5)),
                ]
                .into()
            }
            None => body.into(),
        }
    }

    fn titlebar(&self) -> Element<'_, Message> {
        let t = self.t;
        let floor = self.floor.as_ref();
        let active = floor.map_or(0, |f| {
            f.agents
                .iter()
                .filter(|a| a.state == AgentState::Active)
                .count()
        });
        let idle = floor.map_or(0, |f| {
            f.agents
                .iter()
                .filter(|a| a.state == AgentState::Idle)
                .count()
        });
        let temps_running = floor.map_or(0, |f| {
            f.agents
                .iter()
                .filter(|a| a.kind == AgentKind::Temp && !a.is_archived())
                .count()
        });
        let cap = floor.map_or(0, |f| f.temps.cap);
        let tokens = floor.map_or(0, |f| f.tokens_today);
        let mark = container(label("AM", TS_XS, t.text_on_accent).font(UI_BOLD))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(20.0))
            .center_x(Length::Fixed(20.0))
            .center_y(Length::Fixed(20.0))
            .style(move |_| boxed(t.accent, t.accent, R_SM));

        let mut r = row![mark, bold("Agent Monitor", TS_MD, t.text), vsep(&t)]
            .spacing(SP_2)
            .align_y(Alignment::Center);
        if let Some(f) = floor {
            r = r.push(
                container(
                    row![
                        label("▸", TS_SM, t.text_faint),
                        label(f.folder_name.clone(), TS_SM, t.text),
                        mono(
                            ellipsize(&f.folder_path.display().to_string(), 48),
                            TS_XS,
                            t.text_faint
                        ),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([0.0, SP_3]))
                .height(Length::Fixed(28.0))
                .align_y(Alignment::Center)
                .style(move |_| boxed(t.bg_raised, t.border, R_MD)),
            );
        }
        if !self.moved_windows.is_empty() {
            let n = self.moved_windows.len();
            let chip_label = if n == 1 {
                "● 1 folder in another window".to_string()
            } else {
                format!("● {n} folders in other windows")
            };
            let menu_open = self.tab_menu == Some(TabMenu::Moved);
            r = r.push(
                button(vcenter(
                    label(chip_label, TS_XS, t.accent)
                        .font(UI_BOLD)
                        .wrapping(iced::widget::text::Wrapping::None),
                ))
                .height(Length::Fixed(26.0))
                .padding(Padding::from([0.0, SP_2]))
                .style(move |_, _| iced::widget::button::Style {
                    background: Some(iced::Background::Color(if menu_open {
                        t.bg_selected
                    } else {
                        t.accent_weak
                    })),
                    text_color: t.accent,
                    border: iced::Border {
                        color: t.accent,
                        width: 1.0,
                        radius: iced::border::radius(R_PILL),
                    },
                    ..Default::default()
                })
                .on_press(Message::TabMenu(Some(TabMenu::Moved))),
            );
        }
        if let Some(m) = self.backend.mode_label() {
            r = r.push(tag(m, t.warn));
        }
        if let Some(status) = self.bots.header() {
            r = r.push(btn_sm(
                &t,
                status,
                Btn::Default,
                Some(Message::Nav(Screen::Bots)),
            ));
        }
        let stat = |dot: iced::Color,
                    pre: &'static str,
                    n: String,
                    post: &'static str|
         -> Element<'_, Message> {
            row![
                label("●", TS_SM, dot),
                label(pre, TS_SM, t.text_muted),
                bold(n, TS_SM, t.text),
                label(post, TS_SM, t.text_muted)
            ]
            .spacing(SP_1)
            .align_y(Alignment::Center)
            .into()
        };
        r = r
            .push(grow())
            .push(stat(t.state_active, "", active.to_string(), " active"))
            .push(stat(t.state_idle, "", idle.to_string(), " idle"))
            .push(stat(
                t.kind_temp,
                "temps ",
                format!("{temps_running}/{cap}"),
                "",
            ))
            .push(
                row![
                    label(
                        format!(
                            "counted · {}",
                            floor.map(|f| f.guard.period.short()).unwrap_or("last 5 h")
                        ),
                        TS_SM,
                        t.text_muted
                    ),
                    bold(
                        fmt_tokens(floor.and_then(|f| f.guard.floor_used).unwrap_or(tokens)),
                        TS_SM,
                        t.text
                    )
                ]
                .spacing(SP_1),
            )
            .push(vsep(&t))
            .push(btn_sm(
                &t,
                "ⓘ",
                Btn::Ghost,
                Some(Message::Shortcut(crate::shortcuts::Shortcut::Sheet)),
            ))
            .push(btn_sm(&t, "About", Btn::Ghost, Some(Message::OpenAbout)))
            .push(btn_sm(&t, "◐", Btn::Ghost, Some(Message::ToggleTheme)));
        let bg = t.bg_surface;
        container(r.spacing(SP_3))
            .padding(Padding::from([0.0, SP_4]))
            .height(Length::Fixed(H_TITLEBAR))
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .style(move |_| fill(bg))
            .into()
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let t = self.t;
        let floor = self.floor.as_ref();
        let n_agents = floor.map_or(0, |f| f.agents.len());
        let n_msgs = floor.map_or(0, |f| f.messages.len());
        let on = |s: &Screen| match (&self.screen, s) {
            (Screen::Detail(_), Screen::Agents) => true,
            (a, b) => a == b,
        };
        let item = |glyph: &'static str,
                    name: &'static str,
                    side: Option<(String, bool)>,
                    scr: Screen|
         -> Element<'_, Message> {
            let selected = on(&scr);
            let kind = if selected { Btn::Selected } else { Btn::Ghost };
            let mut r = row![
                container(label(glyph, TS_MD, t.text_muted))
                    .width(Length::Fixed(16.0))
                    .center_x(Length::Fixed(16.0)),
                label(name, TS_MD, if selected { t.text } else { t.text_muted }),
                grow(),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            if let Some((s, alert)) = side {
                r = r.push(if alert {
                    screens::tabs::pill(s, t.danger, t.danger_weak)
                } else {
                    label(s, TS_XS, t.text_faint).into()
                });
            }
            button(vcenter(r))
                .width(Length::Fill)
                .height(Length::Fixed(34.0))
                .padding(Padding::from([0.0, SP_3]))
                .style(move |_, s| {
                    let mut st = button_style(&t, kind, s);
                    st.border.width = 0.0;
                    st
                })
                .on_press(Message::Nav(scr))
                .into()
        };
        let plain = |s: String| -> Option<(String, bool)> { Some((s, false)) };
        let _later =
            |glyph: &'static str, name: &'static str, ms: &'static str| -> Element<'_, Message> {
                container(
                    row![
                        container(label(glyph, TS_MD, t.text_faint))
                            .width(Length::Fixed(16.0))
                            .center_x(Length::Fixed(16.0)),
                        label(name, TS_MD, t.text_faint),
                        grow(),
                        tag(ms, t.text_faint),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                )
                .height(Length::Fixed(34.0))
                .padding(Padding::from([0.0, SP_3]))
                .align_y(Alignment::Center)
                .into()
            };
        let nav_label = |s: &'static str| -> Element<'_, Message> {
            container(label(s.to_uppercase(), TS_XS, t.text_faint))
                .padding(Padding {
                    top: SP_3,
                    right: SP_3,
                    bottom: SP_1,
                    left: SP_3,
                })
                .into()
        };
        let foot = floor.map(|f| {
            column![
                label("Floor", TS_XS, t.text_faint),
                mono(".agentmonitor\\", TS_XS, t.text_faint),
                row![
                    label("Ticket prefix ", TS_XS, t.text_faint),
                    mono(f.ticket_prefix.clone(), TS_XS, t.text_faint),
                    btn_sm(&t, "edit", Btn::Ghost, Some(Message::PrefixOpen)),
                ]
                .spacing(SP_1)
                .align_y(Alignment::Center),
                vgap(SP_2),
                btn_sm(&t, "Close tab", Btn::Ghost, Some(Message::CloseActiveTab)),
            ]
            .spacing(2)
        });
        let open_cards = floor.map_or(0, |f| {
            f.board
                .cards
                .iter()
                .filter(|c| c.status != CardStatus::Done)
                .count()
        });
        let open_asks = floor.map_or(0, |f| f.board.open_asks());
        let ask_side: Option<(String, bool)> =
            (open_asks > 0).then(|| (format!("? {open_asks}"), true));
        let not_logged_in = self
            .providers
            .iter()
            .filter(|p| p.login == LoginState::NotLoggedIn)
            .count();
        let prov_side: Option<(String, bool)> =
            (not_logged_in > 0).then(|| (format!("! {not_logged_in}"), true));
        let tripped = floor.map_or(0, |f| {
            f.guard.tripped().len() + f.guard.banner.iter().count()
        });
        let auto_n = self.auto_attention();
        let auto_side: Option<(String, bool)> = (auto_n > 0).then(|| (format!("! {auto_n}"), true));
        let media_side: Option<(String, bool)> = self
            .media
            .data
            .recording
            .as_ref()
            .map(|r| (format!("● {}", crate::media::clock(r.seconds)), true));
        let guard_side: Option<(String, bool)> =
            (tripped > 0).then(|| (format!("! {tripped}"), true));
        // Chat: the You count in the accent colour, Done reports muted (plan-m7 2.9).
        let chat_item: Element<'_, Message> = {
            let selected = self.screen == Screen::Chat;
            let (you, rep) = floor.map_or((0, 0), |f| f.chat_unread);
            let mut r = row![
                container(label("✉", TS_MD, t.text_muted))
                    .width(Length::Fixed(16.0))
                    .center_x(Length::Fixed(16.0)),
                label("Chat", TS_MD, if selected { t.text } else { t.text_muted }),
                grow(),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            if you > 0 {
                r = r.push(screens::tabs::pill(
                    you.to_string(),
                    t.accent,
                    t.accent_weak,
                ));
            }
            if rep > 0 {
                r = r.push(screens::tabs::pill(
                    rep.to_string(),
                    t.text_muted,
                    t.bg_raised,
                ));
            }
            let kind = if selected { Btn::Selected } else { Btn::Ghost };
            button(vcenter(r))
                .width(Length::Fill)
                .height(Length::Fixed(34.0))
                .padding(Padding::from([0.0, SP_3]))
                .style(move |_, s| {
                    let mut st = button_style(&t, kind, s);
                    st.border.width = 0.0;
                    st
                })
                .on_press(Message::Nav(Screen::Chat))
                .into()
        };
        let wf_flagged = floor.is_some_and(|f| {
            !f.workflow.has_any_file || f.workflow.half_covered || f.workflow.drift_count > 0
        });
        let workflow_item: Element<'_, Message> = {
            let selected = self.screen == Screen::Workflow;
            let mut r = row![
                container(
                    label("⚑", TS_MD, if wf_flagged { t.warn } else { t.text_muted })
                        .font(if wf_flagged { UI_BOLD } else { UI })
                )
                .width(Length::Fixed(16.0))
                .center_x(Length::Fixed(16.0)),
                label(
                    "Workflow",
                    TS_MD,
                    if selected { t.text } else { t.text_muted }
                ),
                grow(),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            if wf_flagged {
                r = r.push(label("⚑", TS_XS, t.warn).font(UI_BOLD));
            }
            let kind = if selected { Btn::Selected } else { Btn::Ghost };
            button(vcenter(r))
                .width(Length::Fill)
                .height(Length::Fixed(34.0))
                .padding(Padding::from([0.0, SP_3]))
                .style(move |_, s| {
                    let mut st = button_style(&t, kind, s);
                    st.border.width = 0.0;
                    st
                })
                .on_press(Message::Nav(Screen::Workflow))
                .into()
        };
        let n_prds = floor.map_or(0, |f| f.prds.items.len());
        let prd_side = (n_prds > 0).then(|| {
            let active_draft = floor.map_or(0, |f| f.prds.active_draft_count());
            if active_draft > 0 && active_draft != n_prds {
                (format!("{active_draft}/{n_prds}"), false)
            } else {
                (n_prds.to_string(), false)
            }
        });
        let mut col = column![
            nav_label("Floor"),
            item("▦", "Agents", plain(n_agents.to_string()), Screen::Agents),
            chat_item,
            item("▤", "Messages", plain(n_msgs.to_string()), Screen::Messages),
            item("☰", "Board", plain(open_cards.to_string()), Screen::Board),
            item("¶", "Plan", None, Screen::Plan),
            item("◫", "PRDs", prd_side, Screen::Prds),
            workflow_item,
            item("?", "Ask me", ask_side, Screen::Ask),
            nav_label("Control"),
            item("⛨", "Guardrails", guard_side, Screen::Guardrails),
            item("◉", "Fleet status", None, Screen::Fleet),
            item("≡", "Event log", None, Screen::EventLog),
            item("◉", "Meetings", media_side, Screen::Meetings),
            item("⏱", "Automations", auto_side, Screen::Automations),
            item("⇄", "Secrets & webhooks", None, Screen::Connections),
            nav_label("Settings"),
            item("◎", "Connections", None, Screen::Bots),
            item("⚙", "Providers", prov_side, Screen::Providers),
            item("🎙", "Recording and speech", None, Screen::Media),
            Space::new().height(Length::Fill),
        ]
        .spacing(2);
        if let Some(f) = foot {
            col = col.push(container(f).padding(SP_3));
        }
        let bg = t.bg_surface;
        container(iced::widget::scrollable(col))
            .width(Length::Fixed(W_SIDEBAR))
            .height(Length::Fill)
            .padding(Padding::from([SP_3, SP_2]))
            .style(move |_| fill(bg))
            .into()
    }

    fn content(&self) -> Element<'_, Message> {
        if self.screen == Screen::Bots {
            return screens::bots::view(self);
        }
        if self.screen == Screen::EventLog && (self.bots.audit || self.tabs.is_empty()) {
            return screens::bots::audit(self);
        }
        // Providers are app-wide: they show even while a floor is still starting.
        if self.screen == Screen::Providers {
            return screens::providers::view(self);
        }
        if self.screen == Screen::Media {
            return screens::media::view(self);
        }
        if self.floor.is_none() {
            let t = self.t;
            let name = self
                .tabs
                .get(self.active)
                .map(|t| t.name.clone())
                .unwrap_or_default();
            return container(label(format!("Starting {name}…"), TS_MD, t.text_faint))
                .center(Length::Fill)
                .into();
        }
        match &self.screen {
            Screen::Agents => screens::floor::view(self),
            Screen::Messages => screens::messages::floor_view(self),
            Screen::Chat => screens::chat::view(self),
            Screen::Guardrails => screens::guardrails::view(self),
            Screen::Detail(id) => screens::detail::view(self, id),
            Screen::Board => screens::board::view(self),
            Screen::Plan => screens::plan::view(self),
            Screen::Prds => screens::prd::view(self),
            Screen::Workflow => screens::workflow::view(self),
            Screen::Ask => screens::ask::view(self),
            Screen::EventLog => screens::eventlog::view(self),
            Screen::Fleet => screens::fleet::view(self),
            Screen::Automations => screens::automations::view(self),
            Screen::Connections => screens::connections::view(self),
            Screen::Meetings => screens::meetings::view(self),
            Screen::Bots | Screen::Providers | Screen::Media => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::event::Status;
    use iced::keyboard::Modifiers;

    fn ctrl(c: &str, m: Modifiers) -> iced::Event {
        let k = keyboard::Key::Character(c.into());
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers: m,
            text: None,
            repeat: false,
        })
    }

    /// A6.4 (m27-fix2): Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z become an undo request only when no widget
    /// took the key. A focused terminal captures them (see `term.rs`), so they never become one.
    #[test]
    fn a6_4_a_captured_ctrl_z_is_never_an_undo_request_and_a_free_one_is() {
        let win = iced::window::Id::unique();
        for (c, m) in [
            ("z", Modifiers::CTRL),
            ("y", Modifiers::CTRL),
            ("Z", Modifiers::CTRL | Modifiers::SHIFT),
        ] {
            let taken = window_event(ctrl(c, m), Status::Captured, win);
            assert!(
                !matches!(taken, Some(Message::Undo(_))),
                "{c}: a captured key is not ours"
            );
            match window_event(ctrl(c, m), Status::Ignored, win) {
                Some(Message::Undo(crate::undo::UndoMsg::Request { redo, .. })) => {
                    assert_eq!(redo, c != "z", "{c}");
                }
                other => panic!("{c}: a free key asks for undo, got {other:?}"),
            }
        }
    }
}
