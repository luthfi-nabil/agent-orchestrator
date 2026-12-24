//! Agents list scrolling state (M27 F6, plan-m27.md section 5, mockup `design/agents-scroll-m27.html`).
//!
//! Below `screens::floor::MIN_TABLE_W` the list is split into a pinned names pane (vertical scroll
//! only, no bar), a header (horizontal, no bar) and the body (both directions). The body is the
//! source: its offset drives the other two; a wheel turn over a pane that has no bar is passed on
//! to the body.

use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::Id;
use iced::window;
use iced::Task;

use crate::app::Message;

/// Offsets that differ by less than this (px) are the echo of our own `scroll_to`.
pub const EPSILON: f32 = 0.5;

/// Messages of the pinned + scrolling Agents list.
#[derive(Debug, Clone)]
pub enum AgentsScrollMsg {
    /// The body's scroll offset changed in `win`.
    Scrolled {
        #[allow(dead_code)] // the window the body lives in; one table per window
        win: window::Id,
        x: f32,
        y: f32,
    },
    /// The pinned names pane scrolled (wheel over it).
    Names { y: f32 },
    /// The header scrolled (shift + wheel over it).
    Header { x: f32 },
    /// The pointer is over the row of agent `id` (shared hover of both panes), or left it.
    Hover(Option<String>),
}

/// Scroll state of one Agents list: the main window's, or the list of one moved folder window
/// (each has its own state and its own widget ids).
#[derive(Debug, Default)]
pub struct AgentsScrollState {
    pub x: f32,
    pub y: f32,
    pub hover: Option<String>,
    /// Ends every widget id of this list; empty for the main window.
    suffix: String,
}

pub fn body_id() -> Id {
    Id::new("agents-body")
}

pub fn names_id() -> Id {
    Id::new("agents-names")
}

pub fn header_id() -> Id {
    Id::new("agents-header")
}

impl AgentsScrollState {
    /// The state of the list of the moved window of tab `key`.
    pub fn for_window(key: impl std::fmt::Display) -> Self {
        Self {
            suffix: format!("-{key}"),
            ..Self::default()
        }
    }

    pub fn body(&self) -> Id {
        Id::from(format!("agents-body{}", self.suffix))
    }

    pub fn names(&self) -> Id {
        Id::from(format!("agents-names{}", self.suffix))
    }

    pub fn header(&self) -> Id {
        Id::from(format!("agents-header{}", self.suffix))
    }

    /// Apply an offset of the body. Returns what the other panes must scroll to.
    pub fn body_moved(&mut self, x: f32, y: f32) -> Task<Message> {
        if (x - self.x).abs() < EPSILON && (y - self.y).abs() < EPSILON {
            return Task::none();
        }
        let dx = (x - self.x).abs() >= EPSILON;
        let dy = (y - self.y).abs() >= EPSILON;
        self.x = x;
        self.y = y;
        let mut tasks = vec![];
        if dy {
            tasks.push(iced::widget::operation::scroll_to(
                self.names(),
                AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            ));
        }
        if dx {
            tasks.push(iced::widget::operation::scroll_to(
                self.header(),
                AbsoluteOffset {
                    x: Some(x),
                    y: None,
                },
            ));
        }
        Task::batch(tasks)
    }

    /// The names pane moved by itself: pass it on to the body.
    pub fn names_moved(&mut self, y: f32) -> Task<Message> {
        if (y - self.y).abs() < EPSILON {
            return Task::none();
        }
        self.y = y;
        iced::widget::operation::scroll_to(
            self.body(),
            AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        )
    }

    /// The header moved by itself: pass it on to the body.
    pub fn header_moved(&mut self, x: f32) -> Task<Message> {
        if (x - self.x).abs() < EPSILON {
            return Task::none();
        }
        self.x = x;
        iced::widget::operation::scroll_to(
            self.body(),
            AbsoluteOffset {
                x: Some(x),
                y: None,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_under_half_a_pixel_is_an_echo() {
        let mut s = AgentsScrollState::default();
        let _ = s.body_moved(100.0, 40.0);
        assert_eq!((s.x, s.y), (100.0, 40.0));
        let _ = s.body_moved(100.3, 40.2);
        assert_eq!((s.x, s.y), (100.0, 40.0), "ignored");
        let _ = s.names_moved(40.4);
        assert_eq!(s.y, 40.0, "the names pane echo is ignored");
        let _ = s.names_moved(80.0);
        assert_eq!(s.y, 80.0, "a real wheel turn over the names moves the body");
        let _ = s.header_moved(10.0);
        assert_eq!(s.x, 10.0);
    }
}
