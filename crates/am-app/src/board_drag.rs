//! Board drag and drop state (M27 F5, plan-m27.md section 3, mockup `design/board-dnd-m27.html`).
//!
//! A card is a `mouse_area`: a press arms a drag, the pointer must move 6 px before it starts
//! (so a click still selects the card), the columns report the pointer, and a release over another
//! column sends `BoardDrop { card, from, to }`. The engine moves the card only if it still has the
//! status `from`.

use iced::{window, Point};

use crate::model::{CardStatus, FloorId};

/// The pointer must move this far (px) before an armed press becomes a drag.
pub const START_DISTANCE: f32 = 6.0;
/// A pointer this close (px) to the top or bottom edge of a column scrolls it.
pub const EDGE_ZONE: f32 = 24.0;
/// Pixels scrolled per tick (66 ms) while at an edge.
pub const EDGE_STEP: f32 = 12.0;

/// Messages of a card drag.
#[derive(Debug, Clone)]
pub enum DragMsg {
    /// A press on a card of `from`.
    Arm { card: String, from: CardStatus },
    /// The pointer moved inside the board area (board coordinates).
    Move(Point),
    /// The pointer moved inside column `col`: `y` from its top, `h` its height.
    ColMove { col: CardStatus, y: f32, h: f32 },
    /// The pointer left column `col`.
    ColExit(CardStatus),
    /// The pointer left the board area.
    BoardExit,
    /// The pointer is over a card (hover look), or left it.
    Hover(Option<String>),
    /// Close the notice under the board header.
    DismissNotice,
    /// A mouse release anywhere in `win` (the window-wide listener): ends or cancels a drag.
    WindowEnd(window::Id),
    /// Esc in `win`.
    Escape(window::Id),
    /// `win` lost focus.
    Unfocused(window::Id),
}

/// A drag in progress.
#[derive(Debug, Clone)]
pub struct Drag {
    pub card: String,
    pub from: CardStatus,
    pub win: window::Id,
    pub floor: FloorId,
    /// Where the pointer was at the first move after the press.
    pub start: Option<Point>,
    /// The pointer in board coordinates.
    pub pos: Point,
    /// Past the start distance: the ghost shows.
    pub active: bool,
    /// The column under the pointer.
    pub over: Option<CardStatus>,
    /// A column at whose edge the pointer rests, and the direction (-1 up, 1 down).
    pub edge: Option<(CardStatus, i8)>,
}

/// The drag in progress, if any.
#[derive(Debug, Default)]
pub struct DragState {
    pub drag: Option<Drag>,
    /// Hovered card (look only).
    pub hover: Option<String>,
    /// A message under the board header (a cancelled or refused drop).
    pub notice: Option<String>,
}

impl DragState {
    /// Is a drag past the start distance running?
    pub fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.active)
    }

    /// Is `card` the one being pressed or dragged?
    pub fn is_armed(&self, card: &str) -> bool {
        self.drag.as_ref().is_some_and(|d| d.card == card)
    }

    /// Is `card` lifted out of its column (drawn as a dashed placeholder)?
    pub fn is_lifted(&self, card: &str) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|d| d.active && d.card == card)
    }

    /// The column to highlight as the drop target.
    pub fn target(&self) -> Option<CardStatus> {
        self.drag
            .as_ref()
            .filter(|d| d.active)
            .and_then(|d| d.over)
            .filter(|o| self.drag.as_ref().is_some_and(|d| d.from != *o))
    }

    /// The column that is the card's home while dragging (dashed outline).
    pub fn home(&self) -> Option<CardStatus> {
        self.drag.as_ref().filter(|d| d.active).map(|d| d.from)
    }
}

/// The edge scroll for a pointer at `y` in a column of height `h`: -1 near the top, 1 near the
/// bottom, 0 between.
pub fn edge_dir(y: f32, h: f32) -> i8 {
    if h <= EDGE_ZONE * 2.0 {
        0
    } else if y < EDGE_ZONE {
        -1
    } else if y > h - EDGE_ZONE {
        1
    } else {
        0
    }
}

/// The widget id of a column's scrollable.
pub fn column_scroll_id(st: CardStatus) -> iced::widget::Id {
    iced::widget::Id::new(match st {
        CardStatus::Todo => "board-col-todo",
        CardStatus::Doing => "board-col-doing",
        CardStatus::Blocked => "board-col-blocked",
        CardStatus::Done => "board-col-done",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_zone_is_24px_and_needs_a_tall_enough_column() {
        assert_eq!(edge_dir(5.0, 400.0), -1);
        assert_eq!(edge_dir(23.9, 400.0), -1);
        assert_eq!(edge_dir(24.0, 400.0), 0);
        assert_eq!(edge_dir(200.0, 400.0), 0);
        assert_eq!(edge_dir(376.1, 400.0), 1);
        assert_eq!(edge_dir(400.0, 400.0), 1);
        assert_eq!(edge_dir(10.0, 40.0), 0, "a tiny column never scrolls");
    }
}
