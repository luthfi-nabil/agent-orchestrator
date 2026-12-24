//! `Message::BoardDrag` and the window hooks (M27 F5, owned by m27-fe2): card drag and drop.
use crate::app::*;
use crate::board_drag::*;
use crate::bridge::EngineCommand;
use crate::model::CardStatus;
use iced::widget::scrollable::AbsoluteOffset;
use iced::Task;

impl App {
    /// Window hooks (Esc, mouse release, focus loss) end or cancel a drag. The task of the update
    /// is dropped: a hook only changes state and sends a command.
    pub(crate) fn board_drag_hook(&mut self, msg: DragMsg) {
        let _ = self.update_board_drag(msg);
    }

    /// Is the board of the floor the drag started in on screen right now?
    fn drag_board_visible(&self, d: &Drag) -> bool {
        self.screen == Screen::Board
            && self.board_ui.view_mode == crate::screens::board::BoardViewMode::Columns
            && self.active_floor_id() == Some(d.floor)
            && self.is_main_win(d.win)
    }

    fn drag_cancel(&mut self, notice: Option<String>) {
        self.board_drag.drag = None;
        if notice.is_some() {
            self.board_drag.notice = notice;
        }
    }

    /// Cancel the drag when the card is gone or has another status than `from` (an outside edit).
    fn drag_stale(&self, d: &Drag) -> Option<String> {
        let b = &self.floor.as_ref()?.board;
        match b.card(&d.card) {
            None => Some(format!("{} no longer exists. Not moved.", d.card)),
            Some(c) if c.status != d.from => Some(format!(
                "{} moved to {} elsewhere. Not moved.",
                d.card,
                c.status.label()
            )),
            Some(_) => None,
        }
    }

    pub(crate) fn update_board_drag(&mut self, msg: DragMsg) -> Task<Message> {
        match msg {
            DragMsg::Arm { card, from } => {
                let Some(win) = self.main_win.or(self.moved_windows.keys().next().copied()) else {
                    return Task::none();
                };
                let Some(floor) = self.active_floor_id() else {
                    return Task::none();
                };
                if self.board_ui.view_mode != crate::screens::board::BoardViewMode::Columns {
                    return Task::none();
                }
                // A new arm replaces an old drag.
                self.board_drag.notice = None;
                self.board_drag.drag = Some(Drag {
                    card,
                    from,
                    win,
                    floor,
                    start: None,
                    pos: iced::Point::ORIGIN,
                    active: false,
                    over: Some(from),
                    edge: None,
                });
            }
            DragMsg::Move(p) => {
                if let Some(d) = self.board_drag.drag.as_mut() {
                    d.pos = p;
                    let start = *d.start.get_or_insert(p);
                    if !d.active {
                        let dist = ((p.x - start.x).powi(2) + (p.y - start.y).powi(2)).sqrt();
                        if dist >= START_DISTANCE {
                            d.active = true;
                        }
                    }
                }
            }
            DragMsg::ColMove { col, y, h } => {
                if let Some(d) = self.board_drag.drag.as_mut() {
                    d.over = Some(col);
                    d.edge = match edge_dir(y, h) {
                        0 => None,
                        dir => Some((col, dir)),
                    };
                }
            }
            DragMsg::ColExit(col) => {
                if let Some(d) = self.board_drag.drag.as_mut() {
                    if d.over == Some(col) {
                        d.over = None;
                    }
                    if d.edge.is_some_and(|(c, _)| c == col) {
                        d.edge = None;
                    }
                }
            }
            DragMsg::BoardExit => {
                if self.board_drag.dragging() {
                    self.drag_cancel(Some("Drag cancelled: the pointer left the board.".into()));
                } else if self.board_drag.drag.is_some() {
                    // Pressed but not moved: the pointer slipped away. Forget it.
                    self.drag_cancel(None);
                }
            }
            DragMsg::Hover(h) => self.board_drag.hover = h,
            DragMsg::DismissNotice => self.board_drag.notice = None,
            DragMsg::WindowEnd(win) => {
                // A release in another window (a moved folder, the pop-out) is not ours: the
                // drag stays armed in its own window.
                if self.board_drag.drag.as_ref().is_none_or(|d| d.win != win) {
                    return Task::none();
                }
                let Some(d) = self.board_drag.drag.take() else {
                    return Task::none();
                };
                if !self.drag_board_visible(&d) {
                    return Task::none();
                }
                if !d.active {
                    // A click: select the card as before.
                    self.board_ui.selected = Some(d.card);
                    self.board_ui.title_draft = None;
                    return Task::none();
                }
                match d.over {
                    Some(to) if to != d.from => {
                        if let Some(n) = self.drag_stale(&d) {
                            self.board_drag.notice = Some(n);
                        } else {
                            self.send_drop(&d.card, d.from, to);
                        }
                    }
                    // Released on the home column or outside a column: nothing changes.
                    _ => {}
                }
            }
            DragMsg::Escape(win) => {
                if self.board_drag.drag.as_ref().is_some_and(|d| d.win == win) {
                    let active = self.board_drag.dragging();
                    self.drag_cancel(
                        active.then(|| "Drag cancelled (Esc). Nothing changed.".into()),
                    );
                }
            }
            DragMsg::Unfocused(win) => {
                if self.board_drag.drag.as_ref().is_some_and(|d| d.win == win) {
                    self.drag_cancel(None);
                }
            }
        }
        Task::none()
    }

    fn send_drop(&mut self, card: &str, from: CardStatus, to: CardStatus) {
        self.send(EngineCommand::BoardDrop {
            card: card.to_owned(),
            from: crate::cmd::status_to_core(from),
            to: crate::cmd::status_to_core(to),
        });
    }

    /// Called every tick: scroll the column the pointer rests at the edge of, and cancel a drag
    /// whose card changed from outside.
    pub(crate) fn board_drag_tick(&mut self) -> Task<Message> {
        let Some(d) = self.board_drag.drag.clone() else {
            return Task::none();
        };
        if !self.drag_board_visible(&d) {
            // The screen, tab or view changed under the drag.
            self.drag_cancel(None);
            return Task::none();
        }
        if d.active {
            if let Some(n) = self.drag_stale(&d) {
                self.drag_cancel(Some(n));
                return Task::none();
            }
        }
        match d.edge {
            Some((col, dir)) if d.active => iced::widget::operation::scroll_by(
                column_scroll_id(col),
                AbsoluteOffset {
                    x: 0.0,
                    y: f32::from(dir) * EDGE_STEP,
                },
            ),
            _ => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use iced::window::Id;
    use iced::Point;

    struct Rig {
        app: App,
        win: Id,
        dir: std::path::PathBuf,
    }

    impl Rig {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "am-m27-drag-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let (mut app, _) = App::new(Box::new(FakeBackend::new()));
            let win = Id::unique();
            app.main_win = Some(win);
            app.win_save = false;
            app.open_path(dir.clone());
            for _ in 0..4 {
                let _ = app.update(Message::Tick);
            }
            let _ = app.update(Message::Nav(Screen::Board));
            Self { app, win, dir }
        }

        fn tick(&mut self) {
            let _ = self.app.update(Message::Tick);
        }

        fn msg(&mut self, m: DragMsg) {
            let _ = self.app.update(Message::BoardDrag(m));
        }

        /// A card that is in the Todo column.
        fn todo_card(&self) -> String {
            self.app
                .floor
                .as_ref()
                .unwrap()
                .board
                .cards
                .iter()
                .find(|c| c.status == CardStatus::Todo)
                .expect("demo board has a todo card")
                .id
                .clone()
        }

        fn status(&self, id: &str) -> CardStatus {
            self.app
                .floor
                .as_ref()
                .unwrap()
                .board
                .card(id)
                .unwrap()
                .status
        }

        fn drag_to(&mut self, card: &str, from: CardStatus, to: CardStatus) {
            self.msg(DragMsg::Arm {
                card: card.into(),
                from,
            });
            self.msg(DragMsg::Move(Point::new(100.0, 100.0)));
            self.msg(DragMsg::Move(Point::new(300.0, 120.0)));
            self.msg(DragMsg::ColMove {
                col: to,
                y: 80.0,
                h: 400.0,
            });
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A5.1: dragging a card to another column moves it, and the target is highlighted meanwhile.
    #[test]
    fn dragging_to_another_column_moves_the_card() {
        let mut r = Rig::new("move");
        let id = r.todo_card();
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        assert!(r.app.board_drag.dragging());
        assert_eq!(r.app.board_drag.target(), Some(CardStatus::Doing));
        assert!(r.app.board_drag.is_lifted(&id));
        r.msg(DragMsg::WindowEnd(r.win));
        r.tick();
        assert!(r.app.board_drag.drag.is_none());
        assert_eq!(r.status(&id), CardStatus::Doing);
    }

    /// A5.1: a click without movement selects the card and moves nothing.
    #[test]
    fn click_without_movement_selects_the_card() {
        let mut r = Rig::new("click");
        let id = r.todo_card();
        r.msg(DragMsg::Arm {
            card: id.clone(),
            from: CardStatus::Todo,
        });
        r.msg(DragMsg::Move(Point::new(50.0, 50.0)));
        r.msg(DragMsg::Move(Point::new(53.0, 52.0))); // 3.6 px: below the 6 px start distance
        assert!(!r.app.board_drag.dragging());
        r.msg(DragMsg::WindowEnd(r.win));
        r.tick();
        assert_eq!(r.app.board_ui.selected.as_deref(), Some(id.as_str()));
        assert_eq!(r.status(&id), CardStatus::Todo);
    }

    /// A5.2: Esc, a focus loss and a release outside a column cancel with no change.
    #[test]
    fn esc_focus_loss_and_release_outside_cancel() {
        let mut r = Rig::new("cancel");
        let id = r.todo_card();

        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.msg(DragMsg::Escape(r.win));
        assert!(r.app.board_drag.drag.is_none());
        assert!(r.app.board_drag.notice.is_some());
        r.msg(DragMsg::WindowEnd(r.win));
        r.tick();
        assert_eq!(r.status(&id), CardStatus::Todo);

        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.msg(DragMsg::Unfocused(r.win));
        assert!(r.app.board_drag.drag.is_none());

        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.msg(DragMsg::ColExit(CardStatus::Doing)); // pointer between columns
        r.msg(DragMsg::WindowEnd(r.win));
        r.tick();
        assert_eq!(r.status(&id), CardStatus::Todo);

        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.msg(DragMsg::BoardExit);
        assert!(r.app.board_drag.drag.is_none());
        r.msg(DragMsg::WindowEnd(r.win));
        r.tick();
        assert_eq!(r.status(&id), CardStatus::Todo);
    }

    /// Releasing on the home column changes nothing.
    #[test]
    fn release_on_the_home_column_is_no_move() {
        let mut r = Rig::new("home");
        let id = r.todo_card();
        r.drag_to(&id, CardStatus::Todo, CardStatus::Todo);
        assert_eq!(r.app.board_drag.target(), None, "home is not a target");
        r.msg(DragMsg::WindowEnd(r.win));
        r.tick();
        assert_eq!(r.status(&id), CardStatus::Todo);
    }

    /// A5.3: the card changed from outside during the drag: refused, the outside value stays.
    #[test]
    fn card_moved_elsewhere_during_the_drag_is_not_moved() {
        let mut r = Rig::new("stale");
        let id = r.todo_card();
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        // The outside edit arrives through the board snapshot.
        r.app
            .floor
            .as_mut()
            .unwrap()
            .board
            .cards
            .iter_mut()
            .find(|c| c.id == id)
            .unwrap()
            .status = CardStatus::Blocked;
        r.msg(DragMsg::WindowEnd(r.win));
        let n = r.app.board_drag.notice.clone().expect("notice");
        assert!(n.contains("moved to blocked elsewhere"), "{n}");
        assert_eq!(r.status(&id), CardStatus::Blocked);
    }

    /// The tick cancels a drag whose card disappeared, and one on another screen.
    #[test]
    fn tick_cancels_a_stale_drag() {
        let mut r = Rig::new("tick");
        let id = r.todo_card();
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.app
            .floor
            .as_mut()
            .unwrap()
            .board
            .cards
            .retain(|c| c.id != id);
        let _ = r.app.board_drag_tick();
        assert!(r.app.board_drag.drag.is_none());
        assert!(r
            .app
            .board_drag
            .notice
            .as_deref()
            .unwrap()
            .contains("no longer exists"));

        let id = r.app.floor.as_ref().unwrap().board.cards[0].id.clone();
        let from = r.status(&id);
        r.msg(DragMsg::Arm { card: id, from });
        let _ = r.app.update(Message::Nav(Screen::Plan));
        let _ = r.app.board_drag_tick();
        assert!(
            r.app.board_drag.drag.is_none(),
            "leaving the Board screen cancels"
        );
    }

    /// A5.5: the By-PRD view has no drag.
    #[test]
    fn by_prd_view_has_no_drag() {
        let mut r = Rig::new("byprd");
        r.app.board_ui.view_mode = crate::screens::board::BoardViewMode::ByPrd;
        let id = r.todo_card();
        r.msg(DragMsg::Arm {
            card: id,
            from: CardStatus::Todo,
        });
        assert!(r.app.board_drag.drag.is_none());
    }

    /// A5.4: a pointer at the edge of a column scrolls it, in the right direction; a hold in the
    /// middle does not.
    #[test]
    fn edge_scroll_follows_the_pointer_zone() {
        let mut r = Rig::new("edge");
        let id = r.todo_card();
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.msg(DragMsg::ColMove {
            col: CardStatus::Doing,
            y: 5.0,
            h: 400.0,
        });
        assert_eq!(
            r.app.board_drag.drag.as_ref().unwrap().edge,
            Some((CardStatus::Doing, -1))
        );
        r.msg(DragMsg::ColMove {
            col: CardStatus::Doing,
            y: 395.0,
            h: 400.0,
        });
        assert_eq!(
            r.app.board_drag.drag.as_ref().unwrap().edge,
            Some((CardStatus::Doing, 1))
        );
        r.msg(DragMsg::ColMove {
            col: CardStatus::Doing,
            y: 200.0,
            h: 400.0,
        });
        assert_eq!(r.app.board_drag.drag.as_ref().unwrap().edge, None);
    }

    /// A5.4 (m27-fix2): while the pointer rests at a column edge, every tick asks for one scroll
    /// of that column, also after earlier scrolling; at the middle, outside the column, after the
    /// drag ended or after the column was left it asks for nothing.
    #[test]
    fn edge_auto_scroll_ticks_scroll_while_resting_and_stop_when_not() {
        let mut r = Rig::new("edge-ticks");
        let id = r.todo_card();
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        let units = |r: &mut Rig| r.app.board_drag_tick().units();
        assert_eq!(units(&mut r), 0, "middle of the column: no scroll");
        for (y, dir) in [(5.0, -1), (395.0, 1), (10.0, -1)] {
            r.msg(DragMsg::ColMove {
                col: CardStatus::Doing,
                y,
                h: 400.0,
            });
            assert_eq!(
                r.app.board_drag.drag.as_ref().unwrap().edge,
                Some((CardStatus::Doing, dir))
            );
            for _ in 0..3 {
                assert_eq!(
                    units(&mut r),
                    1,
                    "resting at the edge scrolls on every tick"
                );
            }
        }
        r.msg(DragMsg::ColExit(CardStatus::Doing));
        assert_eq!(units(&mut r), 0, "pointer left the column");
        r.msg(DragMsg::ColMove {
            col: CardStatus::Doing,
            y: 5.0,
            h: 400.0,
        });
        assert_eq!(units(&mut r), 1);
        r.msg(DragMsg::WindowEnd(r.win));
        assert_eq!(units(&mut r), 0, "no drag, no scroll");
        // A too short column has no edge zone: nothing to scroll.
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.msg(DragMsg::ColMove {
            col: CardStatus::Doing,
            y: 5.0,
            h: 40.0,
        });
        assert_eq!(units(&mut r), 0);
    }

    /// A5.4 (m27-fix2): a folder moved into its own window does not disturb a drag in the main
    /// window (its Esc, focus loss and release belong to that window), and the drag still drops.
    /// The board itself is drawn in the main window only: a moved window has "Task board" as an
    /// open-in-main link, so no drag can start there (read in `screens/floor_win.rs`).
    #[test]
    fn a_moved_folder_window_does_not_cancel_or_end_a_drag_in_the_main_window() {
        let mut r = Rig::new("moved");
        let dir2 = r.dir.with_extension("second");
        std::fs::create_dir_all(&dir2).unwrap();
        r.app.open_path(dir2.clone());
        for _ in 0..4 {
            r.tick();
        }
        let key2 = r.app.tabs[1].key;
        r.app.activate(0);
        let _ = r.app.update(Message::MoveTabToWindow(key2));
        let moved = r.app.moved_win_of_tab(key2).expect("moved window").win;
        assert_ne!(moved, r.win);
        let _ = r.app.update(Message::Nav(Screen::Board));
        let id = r.todo_card();
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        r.msg(DragMsg::ColMove {
            col: CardStatus::Doing,
            y: 5.0,
            h: 400.0,
        });
        assert!(r.app.board_drag.dragging());
        // The moved window gets its own Esc, focus loss and mouse release: the drag lives on.
        r.msg(DragMsg::Escape(moved));
        r.msg(DragMsg::Unfocused(moved));
        r.msg(DragMsg::WindowEnd(moved));
        assert!(
            r.app.board_drag.dragging(),
            "events of another window are not ours"
        );
        assert_eq!(r.app.board_drag_tick().units(), 1, "edge scroll still runs");
        // The release in the main window drops the card.
        r.msg(DragMsg::WindowEnd(r.win));
        r.tick();
        assert_eq!(r.status(&id), CardStatus::Doing);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// The board and the ghost build in every drag state (no panic in the layout code).
    #[test]
    fn board_view_builds_while_dragging() {
        let mut r = Rig::new("view");
        let id = r.todo_card();
        let _ = crate::screens::board::view(&r.app);
        r.drag_to(&id, CardStatus::Todo, CardStatus::Doing);
        let _ = crate::screens::board::view(&r.app);
        r.app.board_drag.notice = Some("x".into());
        let _ = crate::screens::board::view(&r.app);
    }
}
