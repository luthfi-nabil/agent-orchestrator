//! A headless Iced window for tests: builds `App::view` in Iced's `UserInterface`, feeds it
//! events, runs the produced messages through `App::update` and reads widget state back (focus,
//! text box bounds, scroll offsets). Nothing is shown and no real mouse or keyboard is used.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Focusable, Operation, Outcome, Scrollable};
use iced::advanced::{clipboard, widget::Id};
use iced::futures::StreamExt;
use iced::keyboard::{self, key, Key, Modifiers};
use iced::mouse;
use iced::{Event, Font, Pixels, Point, Rectangle, Size, Vector};
use iced_runtime::user_interface::{Cache, UserInterface};

use crate::app::{App, Message};

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// What a walk over the widget tree saw.
#[derive(Default)]
struct Seen {
    /// Every widget that can take the focus: id, bounds, focused.
    focusable: Vec<(Option<Id>, Rectangle, bool)>,
    /// Every scrollable: id, bounds, content bounds, offset.
    scrollables: Vec<(Option<Id>, Rectangle, Rectangle, Vector)>,
    /// Every plain text on screen, with its bounds.
    texts: Vec<(String, Rectangle)>,
}

impl Operation for Seen {
    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        self.focusable
            .push((id.cloned(), bounds, state.is_focused()));
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.scrollables
            .push((id.cloned(), bounds, content_bounds, translation));
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.texts.push((text.to_owned(), bounds));
    }

    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn finish(&self) -> Outcome<()> {
        Outcome::None
    }
}

pub struct Headed {
    renderer: iced::Renderer,
    cache: Cache,
    size: Size,
    win: iced::window::Id,
    cursor: Point,
}

impl Headed {
    pub fn new(app: &mut App) -> Self {
        let win = *app.main_win.get_or_insert_with(iced::window::Id::unique);
        Self::of_window(win)
    }

    pub fn of_window(win: iced::window::Id) -> Self {
        let renderer = block_on(<iced::Renderer as Headless>::new(
            Font::DEFAULT,
            Pixels(14.0),
            Some("tiny-skia"),
        ))
        .expect("software renderer");
        Self {
            renderer,
            cache: Cache::new(),
            size: Size::new(1600.0, 900.0),
            win,
            cursor: Point::ORIGIN,
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.size = Size::new(width, height);
    }

    /// Builds the current view, sends `events` to it and runs the messages in the app. An empty
    /// list is a plain redraw.
    pub fn send(&mut self, app: &mut App, events: &[Event]) -> Vec<Message> {
        let mut messages = Vec::new();
        {
            let mut ui = UserInterface::build(
                app.view(self.win),
                self.size,
                std::mem::take(&mut self.cache),
                &mut self.renderer,
            );
            let _ = ui.update(
                events,
                mouse::Cursor::Available(self.cursor),
                &mut self.renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            self.cache = ui.into_cache();
        }
        for m in &messages {
            let _ = app.update(m.clone());
        }
        messages
    }

    pub fn redraw(&mut self, app: &mut App) {
        self.send(app, &[]);
    }

    fn walk(&mut self, app: &App) -> Seen {
        let mut seen = Seen::default();
        let mut ui = UserInterface::build(
            app.view(self.win),
            self.size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        ui.operate(&self.renderer, &mut seen);
        self.cache = ui.into_cache();
        seen
    }

    /// Bounds of every text box and editor, in tree order.
    pub fn boxes(&mut self, app: &App) -> Vec<Rectangle> {
        self.walk(app).focusable.iter().map(|f| f.1).collect()
    }

    /// The offset of the scrollable `id`.
    pub fn offset(&mut self, app: &App, id: impl Into<Id>) -> Vector {
        let id = id.into();
        self.walk(app)
            .scrollables
            .iter()
            .find(|s| s.0.as_ref() == Some(&id))
            .expect("the scrollable is on screen")
            .3
    }

    /// Bounds of the scrollable `id`.
    pub fn bounds_of(&mut self, app: &App, id: impl Into<Id>) -> Rectangle {
        let id = id.into();
        self.walk(app)
            .scrollables
            .iter()
            .find(|s| s.0.as_ref() == Some(&id))
            .expect("the scrollable is on screen")
            .1
    }

    /// `(bounds, offset)` of every scrollable, in tree order.
    pub fn scrolls(&mut self, app: &App) -> Vec<(Rectangle, Vector)> {
        self.walk(app)
            .scrollables
            .iter()
            .map(|s| (s.1, s.3))
            .collect()
    }

    pub fn texts(&mut self, app: &App) -> Vec<String> {
        self.walk(app).texts.into_iter().map(|t| t.0).collect()
    }

    /// The index (in [`Headed::boxes`]) of the focused box.
    pub fn focused(&mut self, app: &App) -> Option<usize> {
        self.walk(app).focusable.iter().position(|f| f.2)
    }

    pub fn move_to(&mut self, app: &mut App, p: Point) {
        self.cursor = p;
        self.send(
            app,
            &[Event::Mouse(mouse::Event::CursorMoved { position: p })],
        );
    }

    pub fn press(&mut self, app: &mut App) {
        let e = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        self.send(app, &[e]);
    }

    pub fn release(&mut self, app: &mut App) {
        let e = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        self.send(app, &[e]);
    }

    pub fn click(&mut self, app: &mut App, p: Point) {
        self.move_to(app, p);
        self.press(app);
        self.release(app);
    }

    pub fn wheel(&mut self, app: &mut App, p: Point, dy: f32) {
        self.move_to(app, p);
        let e = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        });
        self.send(app, &[e]);
    }

    /// Types `text` into the focused box.
    pub fn type_text(&mut self, app: &mut App, text: &str) {
        for c in text.chars() {
            let k = Key::Character(c.to_string().into());
            let e = Event::Keyboard(keyboard::Event::KeyPressed {
                key: k.clone(),
                modified_key: k,
                physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: Some(c.to_string().into()),
                repeat: false,
            });
            self.send(app, &[e]);
        }
    }

    /// A real key press: the widget tree sees it first; what no widget took goes to the app's
    /// window listener, and the tasks the app returns (the focus lookup of Ctrl+Z) run on the
    /// same widget tree, as the Iced runtime does.
    pub fn key(&mut self, app: &mut App, ch: &str, modifiers: Modifiers) {
        self.press_key(app, Key::Character(ch.into()), modifiers);
    }

    pub fn press_key(&mut self, app: &mut App, k: Key, modifiers: Modifiers) {
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        });
        let mut messages = Vec::new();
        let statuses = {
            let mut ui = UserInterface::build(
                app.view(self.win),
                self.size,
                std::mem::take(&mut self.cache),
                &mut self.renderer,
            );
            let (_, statuses) = ui.update(
                std::slice::from_ref(&event),
                mouse::Cursor::Available(self.cursor),
                &mut self.renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            self.cache = ui.into_cache();
            statuses
        };
        for m in messages {
            let task = app.update(m);
            self.run(app, task);
        }
        if let Some(m) = super::view::window_event(event, statuses[0], self.win) {
            let task = app.update(m);
            self.run(app, task);
        }
        self.redraw(app);
    }

    /// Runs the widget operations and follow-up messages of `task`. Tasks that wait for a real
    /// runtime (windows, timers) stay pending and are left alone.
    fn run(&mut self, app: &mut App, task: iced::Task<Message>) {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        let mut cx = Context::from_waker(Waker::noop());
        // A batch yields `Pending` between its parts, so ask a few times before giving up.
        let mut idle = 0;
        while idle < 32 {
            match stream.poll_next_unpin(&mut cx) {
                Poll::Ready(Some(action)) => {
                    idle = 0;
                    match action {
                        iced_runtime::Action::Widget(operation) => self.operate(app, operation),
                        iced_runtime::Action::Output(m) => {
                            let task = app.update(m);
                            self.run(app, task);
                        }
                        _ => {}
                    }
                }
                Poll::Ready(None) => break,
                Poll::Pending => idle += 1,
            }
        }
    }

    fn operate(&mut self, app: &App, mut operation: Box<dyn Operation>) {
        let mut ui = UserInterface::build(
            app.view(self.win),
            self.size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        loop {
            ui.operate(&self.renderer, operation.as_mut());
            match operation.finish() {
                Outcome::Chain(next) => operation = next,
                _ => break,
            }
        }
        self.cache = ui.into_cache();
    }

    /// Ctrl+Z (`redo == false`) or Ctrl+Y.
    pub fn undo(&mut self, app: &mut App, redo: bool) {
        self.key(app, if redo { "y" } else { "z" }, Modifiers::CTRL);
    }

    /// Clicks the text `label` on screen (a button's caption).
    pub fn click_text(&mut self, app: &mut App, label: &str) {
        let r = self
            .walk(app)
            .texts
            .into_iter()
            .find(|t| t.0 == label)
            .unwrap_or_else(|| panic!("{label:?} is not on screen"))
            .1;
        self.click(app, r.center());
    }

    /// Clicks into the text box or editor whose widget id is `id`.
    pub fn click_box(&mut self, app: &mut App, id: &str) {
        let want = Id::from(id.to_owned());
        let r = self
            .walk(app)
            .focusable
            .into_iter()
            .find(|f| f.0.as_ref() == Some(&want))
            .unwrap_or_else(|| panic!("no box {id:?} on screen"))
            .1;
        self.click(app, r.center());
    }

    /// Clicks outside the window: no box keeps the focus.
    pub fn unfocus(&mut self, app: &mut App) {
        self.click(app, Point::new(-10.0, -10.0));
        assert!(!self.any_focused(app));
    }

    /// Some text box or editor has the focus.
    pub fn any_focused(&mut self, app: &App) -> bool {
        self.walk(app).focusable.iter().any(|f| f.2)
    }

    /// Clicks box after box (the last first, so a dialog's boxes come before the page's) and types
    /// `text` until `changed` says the wanted value changed. Returns the box's centre.
    pub fn type_into(
        &mut self,
        app: &mut App,
        text: &str,
        changed: impl Fn(&App) -> bool,
    ) -> Point {
        let boxes = self.boxes(app);
        for r in boxes.iter().rev() {
            let p = r.center();
            self.click(app, p);
            self.type_text(app, text);
            if changed(app) {
                return p;
            }
        }
        panic!("no box took the text ({} boxes)", boxes.len());
    }
}
