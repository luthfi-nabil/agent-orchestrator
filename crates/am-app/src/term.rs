//! Terminal pane (M1-F02): snapshot types, a canvas widget that draws them, and
//! key to byte mapping. The widget is in-house (plan 2.3); it draws whatever
//! `TermSnapshot` the engine streams, so it does not depend on `am-term` types.
//! When `am-term` lands, map its grid into `TermSnapshot` in the engine adapter.

use iced::keyboard::{self, key::Named, Key};
use iced::mouse;
use iced::widget::canvas::{self, Action, Frame, Geometry, Text};
use iced::widget::text::Shaping;
use iced::{Color, Event, Pixels, Point, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::theme::{tint, Tokens, MONO, MONO_BOLD, SP_3, SP_4, TS_TERM};

pub const CELL_W: f32 = 7.7;
pub const CELL_H: f32 = 18.0;
const PAD_X: f32 = SP_4;
const PAD_Y: f32 = SP_3;
/// Width of the scrollbar strip on the right edge, and the shortest thumb.
const SB_W: f32 = 12.0;
const SB_MIN_THUMB: f32 = 24.0;
/// The "jump to bottom" pill shown while the view is scrolled back.
const JUMP_W: f32 = 150.0;
const JUMP_H: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TermColor {
    #[default]
    Default,
    /// 0-15 use the theme palette; 16-255 use the xterm cube / grey ramp.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: TermColor,
    pub bg: TermColor,
    pub bold: bool,
}

impl Cell {
    #[cfg(test)]
    pub fn plain(ch: char) -> Self {
        Self {
            ch,
            fg: TermColor::Default,
            bg: TermColor::Default,
            bold: false,
        }
    }
}

/// Scrollback followed by the visible screen. `lines.len() >= screen_rows`.
#[derive(Debug, Clone, Default)]
pub struct TermSnapshot {
    pub screen_rows: u16,
    pub lines: Vec<Vec<Cell>>,
    /// Cursor position inside the screen part (row 0 = first screen row).
    pub cursor: Option<(u16, u16)>,
    /// The CLI runs on the alternate screen (full-screen UI): it has no scrollback here.
    pub alt_screen: bool,
    /// The program asked for mouse events (DECSET 1000/1002/1003): the wheel goes to it.
    pub mouse_report: bool,
    pub mouse_enc: MouseEnc,
}

/// How mouse events are written to the program (DECSET 1005 / 1006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseEnc {
    /// `ESC [ M` + three bytes (value + 32); cells past 223 cannot be sent.
    #[default]
    Normal,
    /// Like `Normal`, but values past 95 are UTF-8 encoded (DECSET 1005).
    Utf8,
    /// `ESC [ < b ; col ; row M` (DECSET 1006).
    Sgr,
}

/// Largest cell the default (X10) encoding sends, so that the byte stays below 0x80.
const NORMAL_MAX_CELL: u16 = 95;

/// The bytes for `n` wheel events at 1-based cell (`col`, `row`); `up` is button 64, else 65.
pub fn wheel_mouse_bytes(enc: MouseEnc, up: bool, col: u16, row: u16, n: usize) -> Vec<u8> {
    let b: u32 = if up { 64 } else { 65 };
    let (col, row) = (col.max(1), row.max(1));
    let one: Vec<u8> = match enc {
        MouseEnc::Sgr => format!("\x1b[<{b};{col};{row}M").into_bytes(),
        MouseEnc::Normal => {
            // ConPTY reads input as UTF-8, so every byte must stay ASCII (< 0x80):
            // the cell is clamped to 95 (95 + 32 = 127). SGR and UTF-8 are not clamped.
            let v = |x: u16| (u32::from(x.min(NORMAL_MAX_CELL)) + 32) as u8;
            vec![0x1b, b'[', b'M', (b + 32) as u8, v(col), v(row)]
        }
        MouseEnc::Utf8 => {
            let mut out = vec![0x1b, b'[', b'M'];
            for x in [b + 32, u32::from(col) + 32, u32::from(row) + 32] {
                let c = char::from_u32(x.min(2047)).unwrap_or(' ');
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            out
        }
    };
    one.repeat(n)
}

impl TermSnapshot {
    pub fn scrollback_len(&self) -> usize {
        self.lines.len().saturating_sub(self.screen_rows as usize)
    }
}

fn indexed(t: &Tokens, i: u8) -> Color {
    match i {
        0..=15 => t.ansi[i as usize],
        16..=231 => {
            let n = i - 16;
            let lvl = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color::from_rgb8(lvl(n / 36), lvl((n / 6) % 6), lvl(n % 6))
        }
        _ => {
            let g = 8 + (i - 232) * 10;
            Color::from_rgb8(g, g, g)
        }
    }
}

fn resolve(t: &Tokens, c: TermColor, default: Color) -> Color {
    match c {
        TermColor::Default => default,
        TermColor::Indexed(i) => indexed(t, i),
        TermColor::Rgb(r, g, b) => Color::from_rgb8(r, g, b),
    }
}

/// Canvas program. `snapshot` is `None` when no process runs for the agent.
pub struct TermCanvas<'a> {
    pub snapshot: Option<&'a TermSnapshot>,
    pub tokens: Tokens,
    pub focused: bool,
    pub placeholder: &'a str,
    /// Search matches to highlight (the search bar is open and has a query).
    pub find: Option<FindView>,
}

/// Search matches handed to the canvas.
#[derive(Debug, Clone)]
pub struct FindView {
    pub matches: Vec<Match>,
    pub current: usize,
    /// Changes whenever the user moves to another match; the canvas scrolls to it.
    pub seq: u32,
}

/// A position in the snapshot: (line index counted from the oldest scrollback line, column).
pub type Pos = (usize, usize);

#[derive(Debug, Default)]
pub struct TermState {
    last_grid: Option<(u16, u16)>,
    /// Lines scrolled back from the bottom (0 = following the live screen).
    scroll: usize,
    /// Selection: where the drag began and where it is now.
    sel: Option<(Pos, Pos)>,
    dragging: bool,
    seen_seq: u32,
    /// Scrollbar thumb being dragged: pointer offset from the thumb's top edge.
    sb_grab: Option<f32>,
    /// Part of a wheel step not yet used (small deltas add up).
    wheel_rem: f32,
    /// Shift is held: the wheel scrolls the local history even when the CLI takes the mouse.
    shift: bool,
}

/// Most mouse events sent for one wheel movement (a fast fling must not flood the CLI).
const MAX_WHEEL_EVENTS: usize = 10;

/// Whole lines to move for a wheel delta of `dy` lines; the fraction stays in `rem`.
pub fn wheel_steps(rem: &mut f32, dy: f32) -> i32 {
    if !dy.is_finite() {
        return 0;
    }
    let total = *rem + dy;
    let whole = total.trunc();
    *rem = total - whole;
    whole as i32
}

/// Top and length (px) of the scrollbar thumb inside a track `track_h` tall, or `None` when
/// everything fits and there is nothing to scroll. `scroll` counts lines back from the bottom.
pub fn thumb(total: usize, rows_fit: usize, scroll: usize, track_h: f32) -> Option<(f32, f32)> {
    if total <= rows_fit || track_h <= 0.0 {
        return None;
    }
    let len = (track_h * rows_fit as f32 / total as f32).clamp(SB_MIN_THUMB.min(track_h), track_h);
    let end = total.saturating_sub(scroll);
    let start = end.saturating_sub(rows_fit);
    let frac = start as f32 / (total - rows_fit) as f32;
    Some((((track_h - len) * frac).clamp(0.0, track_h - len), len))
}

/// Lines back from the bottom for a thumb whose top edge is at `top` px (inverse of [`thumb`]).
pub fn scroll_for_thumb(
    total: usize,
    rows_fit: usize,
    track_h: f32,
    top: f32,
    max_scroll: usize,
) -> usize {
    let Some((_, len)) = thumb(total, rows_fit, 0, track_h) else {
        return 0;
    };
    let room = (track_h - len).max(1.0);
    let frac = (top / room).clamp(0.0, 1.0);
    let start = (frac * (total - rows_fit) as f32).round() as usize;
    total.saturating_sub(start + rows_fit).min(max_scroll)
}

/// The pill that jumps back to the live screen, in canvas coordinates.
fn jump_rect(bounds: Rectangle) -> Rectangle {
    Rectangle::new(
        Point::new(
            bounds.width - SB_W - JUMP_W - 8.0,
            bounds.height - JUMP_H - 8.0,
        ),
        Size::new(JUMP_W, JUMP_H),
    )
}

/// One search hit: line index, first column, length in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    pub col: usize,
    pub len: usize,
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Every case-insensitive hit of `query` in the scrollback and the screen, top to bottom.
pub fn find_matches(snap: &TermSnapshot, query: &str) -> Vec<Match> {
    let needle: Vec<char> = query.chars().map(lower).collect();
    if needle.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for (li, line) in snap.lines.iter().enumerate() {
        let hay: Vec<char> = line.iter().map(|c| lower(c.ch)).collect();
        if hay.len() < needle.len() {
            continue;
        }
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            if hay[i..i + needle.len()] == needle[..] {
                out.push(Match {
                    line: li,
                    col: i,
                    len: needle.len(),
                });
                i += needle.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Order two positions top-left first.
pub fn ordered(a: Pos, b: Pos) -> (Pos, Pos) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// The text between two positions, both cells included; trailing blanks of a line are cut.
pub fn selection_text(snap: &TermSnapshot, a: Pos, b: Pos) -> String {
    let (a, b) = ordered(a, b);
    let mut out: Vec<String> = vec![];
    for li in a.0..=b.0.min(snap.lines.len().saturating_sub(1)) {
        let Some(line) = snap.lines.get(li) else {
            break;
        };
        let from = if li == a.0 { a.1 } else { 0 };
        let to = if li == b.0 {
            (b.1 + 1).min(line.len())
        } else {
            line.len()
        };
        let text: String = if from < to {
            line[from..to].iter().map(|c| c.ch).collect()
        } else {
            String::new()
        };
        out.push(text.trim_end().to_string());
    }
    out.join("\n")
}

/// The scroll offset (lines back from the bottom) that puts `line` in the middle of the pane.
pub fn scroll_to_line(total: usize, rows_fit: usize, line: usize) -> usize {
    let end = (line + rows_fit / 2 + 1).min(total);
    total.saturating_sub(end)
}

/// Cell under a point inside the canvas; `scroll` as in `TermState`.
fn cell_at(snap: &TermSnapshot, bounds: Rectangle, scroll: usize, p: Point) -> Pos {
    let rows_fit = (((bounds.height - 2.0 * PAD_Y) / CELL_H).floor().max(1.0)) as usize;
    let total = snap.lines.len();
    let end = total.saturating_sub(scroll.min(snap.scrollback_len()));
    let start = end.saturating_sub(rows_fit);
    let vis = ((p.y - PAD_Y) / CELL_H).floor().max(0.0) as usize;
    let line = (start + vis).min(end.saturating_sub(1));
    let col = ((p.x - PAD_X) / CELL_W).floor().max(0.0) as usize;
    (line, col)
}

impl canvas::Program<Message> for TermCanvas<'_> {
    type State = TermState;

    fn update(
        &self,
        state: &mut TermState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        // Report the grid size whenever the pane size changes (F02: resize).
        let cols = (((bounds.width - 2.0 * PAD_X) / CELL_W).floor().max(20.0)) as u16;
        let rows = (((bounds.height - 2.0 * PAD_Y) / CELL_H).floor().max(4.0)) as u16;
        if state.last_grid != Some((cols, rows)) {
            state.last_grid = Some((cols, rows));
            return Some(Action::publish(Message::TermResized { cols, rows }));
        }
        // Follow a search jump: the user moved to another match.
        if let Some(f) = &self.find {
            if f.seq != state.seen_seq {
                state.seen_seq = f.seq;
                if let (Some(m), Some(snap)) = (f.matches.get(f.current), self.snapshot) {
                    state.scroll = scroll_to_line(snap.lines.len(), rows as usize, m.line)
                        .min(snap.scrollback_len());
                }
            }
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.snapshot.is_some()
                    && cursor.position_in(bounds).is_some_and(|p| {
                        (state.scroll > 0 && jump_rect(bounds).contains(p))
                            || p.x >= bounds.width - SB_W
                    }) =>
            {
                let snap = self.snapshot?;
                let p = cursor.position_in(bounds)?;
                if state.scroll > 0 && jump_rect(bounds).contains(p) {
                    state.scroll = 0;
                } else if let Some((top, len)) =
                    thumb(snap.lines.len(), rows as usize, state.scroll, bounds.height)
                {
                    // On the thumb: grab it. On the track: put the thumb's middle there.
                    let grab = if p.y >= top && p.y <= top + len {
                        p.y - top
                    } else {
                        len / 2.0
                    };
                    state.sb_grab = Some(grab);
                    state.scroll = scroll_for_thumb(
                        snap.lines.len(),
                        rows as usize,
                        bounds.height,
                        p.y - grab,
                        snap.scrollback_len(),
                    );
                }
                Some(if self.focused {
                    Action::request_redraw().and_capture()
                } else {
                    Action::publish(Message::TermFocus(true)).and_capture()
                })
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.sb_grab.is_some() => {
                let (snap, grab) = (self.snapshot?, state.sb_grab?);
                // Keep following the pointer when it leaves the canvas: use the absolute y.
                let y = cursor.position().map_or(0.0, |abs| abs.y - bounds.y);
                state.scroll = scroll_for_thumb(
                    snap.lines.len(),
                    rows as usize,
                    bounds.height,
                    y - grab,
                    snap.scrollback_len(),
                );
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.sb_grab.is_some() =>
            {
                state.sb_grab = None;
                Some(Action::request_redraw())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let over = cursor.is_over(bounds);
                if over {
                    if let (Some(snap), Some(p)) = (self.snapshot, cursor.position_in(bounds)) {
                        let c = cell_at(snap, bounds, state.scroll, p);
                        state.sel = Some((c, c));
                        state.dragging = true;
                    }
                } else {
                    state.sel = None;
                }
                if over != self.focused {
                    return Some(Action::publish(Message::TermFocus(over)));
                }
                Some(Action::request_redraw())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.dragging => {
                if let (Some(snap), Some(p), Some((a, _))) =
                    (self.snapshot, cursor.position_in(bounds), state.sel)
                {
                    let c = cell_at(snap, bounds, state.scroll, p);
                    state.sel = Some((a, c));
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                // A click without a drag selects nothing.
                if state.sel.is_some_and(|(a, b)| a == b) {
                    state.sel = None;
                }
                Some(Action::request_redraw())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
                if cursor.is_over(bounds) =>
            {
                // Right click copies the selection (like Windows Terminal), then clears it.
                if let (Some(snap), Some((a, b))) = (self.snapshot, state.sel.take()) {
                    return Some(
                        Action::publish(Message::TermCopy(selection_text(snap, a, b)))
                            .and_capture(),
                    );
                }
                None
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let max = self.snapshot.map(|s| s.scrollback_len()).unwrap_or(0);
                let shift = state.shift;
                let mouse_on = self.snapshot.is_some_and(|s| s.mouse_report) && !shift;
                // Mouse reporting: one event per notch (the CLI scrolls several lines each);
                // a touchpad sends pixels, which add up to one event per line.
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } if mouse_on => *y,
                    mouse::ScrollDelta::Lines { y, .. } => *y * 3.0,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / CELL_H,
                };
                if mouse_on {
                    let snap = self.snapshot?;
                    let n = wheel_steps(&mut state.wheel_rem, dy);
                    if n == 0 {
                        return Some(Action::capture());
                    }
                    let p = cursor.position_in(bounds)?;
                    let col = (((p.x - PAD_X) / CELL_W).floor().max(0.0) as u16 + 1).min(cols);
                    let row = (((p.y - PAD_Y) / CELL_H).floor().max(0.0) as u16 + 1)
                        .min(snap.screen_rows.max(1));
                    let bytes = wheel_mouse_bytes(
                        snap.mouse_enc,
                        n > 0,
                        col,
                        row,
                        (n.unsigned_abs() as usize).min(MAX_WHEEL_EVENTS),
                    );
                    // The CLI scrolls now: show the live screen, not old local history.
                    state.scroll = 0;
                    state.sel = None;
                    return Some(Action::publish(Message::TermKey(bytes)).and_capture());
                }
                // A full-screen CLI (alternate screen) that does not take mouse events: the wheel
                // goes to it as arrow keys, as other terminals do. Its screen has no history.
                if !shift && self.snapshot.is_some_and(|s| s.alt_screen) {
                    let n = wheel_steps(&mut state.wheel_rem, dy);
                    if n != 0 {
                        let arrow = if n > 0 { "\x1b[A" } else { "\x1b[B" };
                        let bytes = arrow.repeat(n.unsigned_abs() as usize).into_bytes();
                        state.scroll = 0;
                        state.sel = None;
                        return Some(Action::publish(Message::TermKey(bytes)).and_capture());
                    }
                    return Some(Action::capture());
                }
                // Small deltas (a touchpad) add up instead of rounding away.
                let steps = wheel_steps(&mut state.wheel_rem, dy);
                let next = (state.scroll as i64 + steps as i64).clamp(0, max as i64) as usize;
                if next != state.scroll {
                    state.scroll = next;
                    return Some(Action::request_redraw().and_capture());
                }
                Some(Action::capture())
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                text,
                ..
            }) if self.focused => {
                if let Key::Character(c) = key {
                    let c = c.to_lowercase();
                    // Ctrl+Shift+C always copies; Ctrl+C copies while text is selected.
                    if modifiers.control() && c == "c" && (modifiers.shift() || state.sel.is_some())
                    {
                        if let (Some(snap), Some((a, b))) = (self.snapshot, state.sel.take()) {
                            return Some(
                                Action::publish(Message::TermCopy(selection_text(snap, a, b)))
                                    .and_capture(),
                            );
                        }
                        return Some(Action::capture());
                    }
                    if modifiers.control() && modifiers.shift() && c == "v" {
                        return Some(Action::publish(Message::TermPaste).and_capture());
                    }
                    // Ctrl+Shift+F opens the search; plain Ctrl+F stays a terminal key.
                    if modifiers.control() && modifiers.shift() && c == "f" {
                        return Some(Action::publish(Message::TermFindOpen).and_capture());
                    }
                }
                // Shift+PageUp / PageDown / Home / End walk the scrollback; they never reach the CLI.
                if modifiers.shift() && !modifiers.control() && !modifiers.alt() {
                    let max = self.snapshot.map_or(0, |s| s.scrollback_len());
                    let page = (rows as usize).saturating_sub(1).max(1);
                    let next = match key {
                        Key::Named(Named::PageUp) => Some((state.scroll + page).min(max)),
                        Key::Named(Named::PageDown) => Some(state.scroll.saturating_sub(page)),
                        Key::Named(Named::Home) => Some(max),
                        Key::Named(Named::End) => Some(0),
                        _ => None,
                    };
                    if let Some(n) = next {
                        state.scroll = n;
                        return Some(Action::request_redraw().and_capture());
                    }
                }
                // Screen switches, the folder tab cycle and Ctrl+L are the app's (shortcuts.rs).
                if crate::shortcuts::passes_through_terminal(key, *modifiers) {
                    return None;
                }
                // Only a key that reaches the CLI snaps back to the live screen. A modifier on its
                // own (the Shift of Shift+PageUp) must not: it used to reset the view to the bottom
                // before the PageUp arrived, so the view could never go further than one page.
                let bytes = key_bytes(key, *modifiers, text.as_deref())?;
                state.scroll = 0;
                state.sel = None;
                Some(Action::publish(Message::TermKey(bytes)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &TermState,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = &self.tokens;
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), t.bg_sunken);

        let Some(snap) = self.snapshot else {
            frame.fill_text(Text {
                content: self.placeholder.to_string(),
                position: Point::new(PAD_X, PAD_Y),
                color: t.ansi[8],
                size: Pixels(TS_TERM),
                font: MONO,
                shaping: Shaping::Advanced,
                ..Text::default()
            });
            return vec![frame.into_geometry()];
        };

        let rows_fit = (((bounds.height - 2.0 * PAD_Y) / CELL_H).floor().max(1.0)) as usize;
        let total = snap.lines.len();
        let scroll = state.scroll.min(snap.scrollback_len());
        let end = total.saturating_sub(scroll);
        let start = end.saturating_sub(rows_fit);

        for (vis_row, line) in snap.lines[start..end].iter().enumerate() {
            let y = PAD_Y + vis_row as f32 * CELL_H;
            // Backgrounds first, then text in runs of equal style.
            let mut col = 0usize;
            while col < line.len() {
                let cell = line[col];
                if cell.bg != TermColor::Default {
                    let mut w = 1;
                    while col + w < line.len() && line[col + w].bg == cell.bg {
                        w += 1;
                    }
                    frame.fill_rectangle(
                        Point::new(PAD_X + col as f32 * CELL_W, y),
                        Size::new(w as f32 * CELL_W, CELL_H),
                        resolve(t, cell.bg, t.bg_sunken),
                    );
                    col += w;
                } else {
                    col += 1;
                }
            }
            let mut col = 0usize;
            while col < line.len() {
                let first = line[col];
                let mut end_col = col + 1;
                while end_col < line.len()
                    && line[end_col].fg == first.fg
                    && line[end_col].bold == first.bold
                {
                    end_col += 1;
                }
                let content: String = line[col..end_col].iter().map(|c| c.ch).collect();
                if !content.trim().is_empty() {
                    frame.fill_text(Text {
                        content,
                        position: Point::new(PAD_X + col as f32 * CELL_W, y + 1.0),
                        color: resolve(t, first.fg, t.term_fg),
                        size: Pixels(TS_TERM),
                        font: if first.bold { MONO_BOLD } else { MONO },
                        shaping: Shaping::Advanced,
                        ..Text::default()
                    });
                }
                col = end_col;
            }
        }

        // Search hits and the selection, drawn over the text as translucent bars.
        let in_view = |line: usize| line >= start && line < end;
        if let Some(f) = &self.find {
            for (i, m) in f.matches.iter().enumerate() {
                if in_view(m.line) {
                    let color = if i == f.current {
                        tint(t.ansi[11], 0.55)
                    } else {
                        tint(t.ansi[3], 0.30)
                    };
                    frame.fill_rectangle(
                        Point::new(
                            PAD_X + m.col as f32 * CELL_W,
                            PAD_Y + (m.line - start) as f32 * CELL_H,
                        ),
                        Size::new(m.len as f32 * CELL_W, CELL_H),
                        color,
                    );
                }
            }
        }
        if let Some((a, b)) = state.sel {
            let (a, b) = ordered(a, b);
            for li in a.0.max(start)..=b.0.min(end.saturating_sub(1)) {
                if li >= end || li < start {
                    continue;
                }
                let len = snap.lines[li].len().max(1);
                let from = if li == a.0 { a.1 } else { 0 };
                let to = if li == b.0 { (b.1 + 1).min(len) } else { len };
                if from < to {
                    frame.fill_rectangle(
                        Point::new(
                            PAD_X + from as f32 * CELL_W,
                            PAD_Y + (li - start) as f32 * CELL_H,
                        ),
                        Size::new((to - from) as f32 * CELL_W, CELL_H),
                        tint(t.accent, 0.40),
                    );
                }
            }
        }

        // Cursor: only while following the live screen.
        if scroll == 0 {
            if let Some((cx, cy)) = snap.cursor {
                let row_abs = snap.scrollback_len() + cy as usize;
                if row_abs >= start && row_abs < end {
                    let y = PAD_Y + (row_abs - start) as f32 * CELL_H;
                    let origin = Point::new(PAD_X + cx as f32 * CELL_W, y + 1.0);
                    if self.focused {
                        frame.fill_rectangle(
                            origin,
                            Size::new(CELL_W, CELL_H - 2.0),
                            t.term_cursor,
                        );
                    } else {
                        frame.stroke_rectangle(
                            origin,
                            Size::new(CELL_W, CELL_H - 2.0),
                            canvas::Stroke::default()
                                .with_color(t.term_cursor)
                                .with_width(1.0),
                        );
                    }
                }
            }
        }
        // Scrollbar: a track and a thumb on the right edge, drawn only when there is history.
        if let Some((top, len)) = thumb(total, rows_fit, scroll, bounds.height) {
            let x = bounds.width - SB_W + 3.0;
            frame.fill_rectangle(
                Point::new(x, 0.0),
                Size::new(SB_W - 6.0, bounds.height),
                tint(t.ansi[8], 0.12),
            );
            let hot = state.sb_grab.is_some();
            frame.fill_rectangle(
                Point::new(x, top),
                Size::new(SB_W - 6.0, len),
                if hot {
                    tint(t.accent, 0.85)
                } else {
                    tint(t.ansi[7], 0.45)
                },
            );
        }
        if scroll > 0 {
            let r = jump_rect(bounds);
            frame.fill_rectangle(r.position(), r.size(), tint(t.accent, 0.92));
            frame.fill_text(Text {
                content: format!("↓ Bottom · {scroll} back"),
                position: Point::new(r.x + 10.0, r.y + 4.0),
                color: t.text_on_accent,
                size: Pixels(11.0),
                font: MONO_BOLD,
                shaping: Shaping::Advanced,
                ..Text::default()
            });
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &TermState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let over_sb = cursor
            .position_in(bounds)
            .is_some_and(|p| p.x >= bounds.width - SB_W);
        if state.sb_grab.is_some() {
            mouse::Interaction::Grabbing
        } else if over_sb {
            mouse::Interaction::Pointer
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::default()
        }
    }
}

/// Bytes a terminal sends for a key press. `None` = not a terminal key.
pub fn key_bytes(key: &Key, mods: keyboard::Modifiers, text: Option<&str>) -> Option<Vec<u8>> {
    let csi = |s: &str| Some(format!("\x1b[{s}").into_bytes());
    match key {
        Key::Named(n) => match n {
            Named::Enter => Some(b"\r".to_vec()),
            Named::Backspace => Some(vec![0x7f]),
            Named::Tab => {
                if mods.shift() {
                    csi("Z")
                } else {
                    Some(b"\t".to_vec())
                }
            }
            Named::Escape => Some(vec![0x1b]),
            Named::Space => {
                if mods.control() {
                    Some(vec![0])
                } else {
                    Some(b" ".to_vec())
                }
            }
            Named::ArrowUp => csi("A"),
            Named::ArrowDown => csi("B"),
            Named::ArrowRight => csi("C"),
            Named::ArrowLeft => csi("D"),
            Named::Home => csi("H"),
            Named::End => csi("F"),
            Named::Delete => csi("3~"),
            Named::Insert => csi("2~"),
            Named::PageUp => csi("5~"),
            Named::PageDown => csi("6~"),
            Named::F1 => Some(b"\x1bOP".to_vec()),
            Named::F2 => Some(b"\x1bOQ".to_vec()),
            Named::F3 => Some(b"\x1bOR".to_vec()),
            Named::F4 => Some(b"\x1bOS".to_vec()),
            Named::F5 => csi("15~"),
            Named::F6 => csi("17~"),
            Named::F7 => csi("18~"),
            Named::F8 => csi("19~"),
            Named::F9 => csi("20~"),
            Named::F10 => csi("21~"),
            Named::F11 => csi("23~"),
            Named::F12 => csi("24~"),
            _ => None,
        },
        Key::Character(c) => {
            if mods.control() && !mods.alt() {
                let ch = c.chars().next()?.to_ascii_lowercase();
                if ch.is_ascii_lowercase() {
                    return Some(vec![(ch as u8) - b'a' + 1]);
                }
                return match ch {
                    '[' => Some(vec![0x1b]),
                    '\\' => Some(vec![0x1c]),
                    ']' => Some(vec![0x1d]),
                    _ => None,
                };
            }
            let s = text.unwrap_or(c.as_str());
            if s.is_empty() {
                return None;
            }
            let mut out = Vec::new();
            if mods.alt() {
                out.push(0x1b);
            }
            out.extend_from_slice(s.as_bytes());
            Some(out)
        }
        _ => None,
    }
}

/// Wrap pasted text for the PTY (bracketed paste, plan 3.2).
pub fn paste_bytes(text: &str) -> Vec<u8> {
    let mut v = b"\x1b[200~".to_vec();
    v.extend_from_slice(text.replace("\r\n", "\n").replace('\n', "\r").as_bytes());
    v.extend_from_slice(b"\x1b[201~");
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::Modifiers;

    #[test]
    fn enter_and_arrows() {
        assert_eq!(
            key_bytes(&Key::Named(Named::Enter), Modifiers::empty(), None),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            key_bytes(&Key::Named(Named::ArrowUp), Modifiers::empty(), None),
            Some(b"\x1b[A".to_vec())
        );
    }

    #[test]
    fn ctrl_c_is_etx() {
        let k = Key::Character("c".into());
        assert_eq!(key_bytes(&k, Modifiers::CTRL, Some("c")), Some(vec![3]));
    }

    #[test]
    fn plain_text_passes_through_utf8() {
        let k = Key::Character("é".into());
        assert_eq!(
            key_bytes(&k, Modifiers::empty(), Some("é")),
            Some("é".as_bytes().to_vec())
        );
    }

    #[test]
    fn paste_is_bracketed() {
        assert_eq!(paste_bytes("a\nb"), b"\x1b[200~a\rb\x1b[201~".to_vec());
    }

    fn snap(lines: &[&str]) -> TermSnapshot {
        TermSnapshot {
            screen_rows: 2,
            lines: lines
                .iter()
                .map(|l| l.chars().map(Cell::plain).collect())
                .collect(),
            cursor: None,
            alt_screen: false,
            mouse_report: false,
            mouse_enc: MouseEnc::Normal,
        }
    }

    /// A snapshot with `n` history lines and a 5-row screen.
    fn long(n: usize, alt: bool) -> TermSnapshot {
        TermSnapshot {
            screen_rows: 5,
            lines: (0..n + 5).map(|_| vec![Cell::plain('x')]).collect(),
            cursor: None,
            alt_screen: alt,
            mouse_report: false,
            mouse_enc: MouseEnc::Normal,
        }
    }

    fn mouse_snap(n: usize, alt: bool, enc: MouseEnc) -> TermSnapshot {
        TermSnapshot {
            mouse_report: true,
            mouse_enc: enc,
            ..long(n, alt)
        }
    }

    const BOUNDS: Rectangle = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 600.0,
        height: 180.0,
    };

    /// Feed one event to the canvas like iced does; returns the state, the message it published
    /// and whether the event was captured.
    fn drive(
        snap: &TermSnapshot,
        focused: bool,
        state: &mut TermState,
        event: Event,
        at: Option<Point>,
    ) -> (Option<Message>, bool) {
        let canvas = TermCanvas {
            snapshot: Some(snap),
            tokens: crate::theme::Tokens::for_mode(crate::theme::Mode::Dark),
            focused,
            placeholder: "",
            find: None,
        };
        let cursor = at.map_or(mouse::Cursor::Unavailable, mouse::Cursor::Available);
        // The first event of a canvas reports its grid size; do that before the real event.
        let _ = canvas::Program::update(
            &canvas,
            state,
            &Event::Window(iced::window::Event::Focused),
            BOUNDS,
            cursor,
        );
        match canvas::Program::update(&canvas, state, &event, BOUNDS, cursor) {
            Some(a) => {
                let (m, _, st) = a.into_inner();
                (m, st == iced::event::Status::Captured)
            }
            None => (None, false),
        }
    }

    fn wheel(y: f32) -> Event {
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y },
        })
    }

    fn key(k: Key, m: Modifiers) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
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

    /// A6.4 (m27-fix2): with the terminal focused, Ctrl+Z is the terminal's key (SUB, 0x1a): the
    /// canvas publishes it and captures the event, so the window listener never sees a free
    /// Ctrl+Z to turn into an undo request. Ctrl+Y and Ctrl+Shift+Z go the same way.
    #[test]
    fn a6_4_ctrl_z_with_the_terminal_focused_goes_to_the_terminal_and_is_captured() {
        let s = snap(&["x"]);
        for (k, m, byte) in [
            ("z", Modifiers::CTRL, 0x1a_u8),
            ("y", Modifiers::CTRL, 0x19),
            ("Z", Modifiers::CTRL | Modifiers::SHIFT, 0x1a),
        ] {
            let mut st = TermState::default();
            let (msg, captured) = drive(&s, true, &mut st, key(Key::Character(k.into()), m), None);
            assert!(captured, "{k}: the terminal must take the key");
            match msg {
                Some(Message::TermKey(b)) => assert_eq!(b, vec![byte], "{k}"),
                other => panic!("{k}: expected TermKey, got {other:?}"),
            }
        }
    }

    #[test]
    fn the_wheel_scrolls_back_and_forward_inside_the_canvas_only() {
        let s = long(100, false);
        let mut st = TermState::default();
        let inside = Some(Point::new(100.0, 50.0));
        let (_, captured) = drive(&s, false, &mut st, wheel(2.0), inside);
        assert!(captured);
        assert_eq!(st.scroll, 6, "one notch = 3 lines, up goes back");
        let _ = drive(&s, false, &mut st, wheel(-1.0), inside);
        assert_eq!(st.scroll, 3);
        // Never past the history, never below the live screen.
        let _ = drive(&s, false, &mut st, wheel(1000.0), inside);
        assert_eq!(st.scroll, 100);
        let _ = drive(&s, false, &mut st, wheel(-1000.0), inside);
        assert_eq!(st.scroll, 0);
        // A pointer outside the canvas does not scroll it.
        let _ = drive(
            &s,
            false,
            &mut st,
            wheel(2.0),
            Some(Point::new(900.0, 50.0)),
        );
        assert_eq!(st.scroll, 0);
    }

    #[test]
    fn small_wheel_deltas_add_up_instead_of_rounding_away() {
        let s = long(100, false);
        let mut st = TermState::default();
        let inside = Some(Point::new(100.0, 50.0));
        let px = |y: f32| {
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y },
            })
        };
        for _ in 0..30 {
            let _ = drive(&s, false, &mut st, px(2.0), inside);
        }
        // 30 x 2 px = 60 px = 3.3 lines.
        assert_eq!(st.scroll, 3);
    }

    #[test]
    fn shift_page_up_walks_back_page_by_page_and_a_bare_shift_does_not_reset() {
        let s = long(100, false);
        let mut st = TermState::default();
        let shift = Modifiers::SHIFT;
        for want in [7, 14, 21] {
            // The Shift key goes down before every PageUp, as on a real keyboard.
            let _ = drive(
                &s,
                true,
                &mut st,
                key(Key::Named(Named::Shift), shift),
                None,
            );
            let (m, captured) = drive(
                &s,
                true,
                &mut st,
                key(Key::Named(Named::PageUp), shift),
                None,
            );
            assert!(m.is_none(), "Shift+PageUp never reaches the CLI");
            assert!(captured);
            assert_eq!(st.scroll, want);
        }
        let _ = drive(
            &s,
            true,
            &mut st,
            key(Key::Named(Named::PageDown), shift),
            None,
        );
        assert_eq!(st.scroll, 14);
        let _ = drive(&s, true, &mut st, key(Key::Named(Named::End), shift), None);
        assert_eq!(st.scroll, 0);
        let _ = drive(&s, true, &mut st, key(Key::Named(Named::Home), shift), None);
        assert_eq!(st.scroll, 100);
        // A real key goes to the CLI and snaps back to the live screen.
        let (m, _) = drive(
            &s,
            true,
            &mut st,
            key(Key::Named(Named::Enter), Modifiers::empty()),
            None,
        );
        assert!(matches!(m, Some(Message::TermKey(_))));
        assert_eq!(st.scroll, 0);
    }

    #[test]
    fn the_scrollbar_track_and_thumb_scroll_and_the_bottom_pill_returns() {
        let s = long(100, false);
        let mut st = TermState::default();
        let on_bar = |y: f32| Some(Point::new(BOUNDS.width - 4.0, y));
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        // Click near the top of the track: far back in the history.
        let _ = drive(&s, false, &mut st, press.clone(), on_bar(5.0));
        assert!(st.scroll > 80, "scroll {}", st.scroll);
        assert!(st.sb_grab.is_some());
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let _ = drive(&s, false, &mut st, release, on_bar(5.0));
        assert!(st.sb_grab.is_none());
        // The "Bottom" pill goes back to the live screen.
        let r = jump_rect(BOUNDS);
        let _ = drive(
            &s,
            false,
            &mut st,
            press,
            Some(Point::new(r.x + 5.0, r.y + 5.0)),
        );
        assert_eq!(st.scroll, 0);
    }

    #[test]
    fn on_the_alternate_screen_the_wheel_goes_to_the_cli_as_arrow_keys() {
        let s = long(0, true);
        let mut st = TermState::default();
        let inside = Some(Point::new(100.0, 50.0));
        let (m, captured) = drive(&s, false, &mut st, wheel(1.0), inside);
        assert!(captured);
        match m {
            Some(Message::TermKey(b)) => assert_eq!(b, b"\x1b[A\x1b[A\x1b[A".to_vec()),
            other => panic!("expected arrow keys, got {other:?}"),
        }
        let (m, _) = drive(&s, false, &mut st, wheel(-1.0), inside);
        assert!(matches!(m, Some(Message::TermKey(b)) if b == b"\x1b[B\x1b[B\x1b[B".to_vec()));
        // A normal screen with no history swallows the wheel and sends nothing.
        let s = long(0, false);
        let (m, _) = drive(&s, false, &mut st, wheel(1.0), inside);
        assert!(m.is_none());
    }

    #[test]
    fn wheel_mouse_bytes_sgr_and_normal() {
        assert_eq!(
            wheel_mouse_bytes(MouseEnc::Sgr, true, 5, 3, 1),
            b"\x1b[<64;5;3M".to_vec()
        );
        assert_eq!(
            wheel_mouse_bytes(MouseEnc::Sgr, false, 120, 40, 2),
            b"\x1b[<65;120;40M\x1b[<65;120;40M".to_vec()
        );
        // Normal: ESC [ M, then button+32, col+32, row+32 as bytes.
        assert_eq!(
            wheel_mouse_bytes(MouseEnc::Normal, true, 1, 1, 1),
            vec![0x1b, b'[', b'M', 96, 33, 33]
        );
        assert_eq!(
            wheel_mouse_bytes(MouseEnc::Normal, false, 10, 2, 1),
            vec![0x1b, b'[', b'M', 97, 42, 34]
        );
        // Coordinates are 1-based, and a byte tops out at 255.
        assert_eq!(
            wheel_mouse_bytes(MouseEnc::Sgr, true, 0, 0, 1),
            b"\x1b[<64;1;1M".to_vec()
        );
        // S2: the default encoding stays ASCII (< 0x80) so ConPTY reads it as UTF-8.
        let b = wheel_mouse_bytes(MouseEnc::Normal, true, 500, 300, 1);
        assert_eq!(b, vec![0x1b, b'[', b'M', 96, 127, 127]);
        assert!(b.iter().all(|x| *x < 0x80));
        // SGR is not clamped.
        assert_eq!(
            wheel_mouse_bytes(MouseEnc::Sgr, true, 500, 300, 1),
            b"\x1b[<64;500;300M".to_vec()
        );
        // UTF-8: values past 95 take two bytes.
        let b = wheel_mouse_bytes(MouseEnc::Utf8, true, 200, 1, 1);
        assert_eq!(String::from_utf8(b[3..].to_vec()).unwrap(), "`\u{e8}!");
    }

    #[test]
    fn with_mouse_reporting_the_wheel_goes_to_the_cli_at_the_pointer_cell() {
        // History exists (max > 0), yet the wheel is forwarded, not used for local scrollback.
        let s = mouse_snap(100, true, MouseEnc::Sgr);
        let mut st = TermState::default();
        // x: PAD_X + 2 cells + a bit -> column 3; y: PAD_Y + 1 row + a bit -> row 2.
        let at = Some(Point::new(PAD_X + 2.0 * CELL_W + 1.0, PAD_Y + CELL_H + 1.0));
        let (m, captured) = drive(&s, false, &mut st, wheel(1.0), at);
        assert!(captured);
        match m {
            Some(Message::TermKey(b)) => assert_eq!(b, b"\x1b[<64;3;2M".to_vec()),
            other => panic!("expected a mouse report, got {other:?}"),
        }
        assert_eq!(st.scroll, 0, "local scrollback untouched");
        let (m, _) = drive(&s, false, &mut st, wheel(-2.0), at);
        assert!(
            matches!(m, Some(Message::TermKey(b)) if b == b"\x1b[<65;3;2M\x1b[<65;3;2M".to_vec())
        );
        // X10 / normal encoding.
        let s = mouse_snap(0, false, MouseEnc::Normal);
        let (m, _) = drive(&s, false, &mut st, wheel(1.0), at);
        assert!(matches!(m, Some(Message::TermKey(b)) if b == vec![0x1b, b'[', b'M', 96, 35, 34]));
    }

    #[test]
    fn sending_the_wheel_to_the_cli_returns_the_view_to_the_live_screen() {
        let at = Some(Point::new(100.0, 50.0));
        // Mouse reporting branch.
        let s = mouse_snap(100, true, MouseEnc::Sgr);
        let mut st = TermState {
            scroll: 5,
            ..TermState::default()
        };
        let (m, _) = drive(&s, false, &mut st, wheel(1.0), at);
        assert!(matches!(m, Some(Message::TermKey(_))));
        assert_eq!(st.scroll, 0);
        // Alternate screen arrow branch.
        let s = long(0, true);
        let mut st = TermState {
            scroll: 5,
            ..TermState::default()
        };
        let (m, _) = drive(&s, false, &mut st, wheel(1.0), at);
        assert!(matches!(m, Some(Message::TermKey(_))));
        assert_eq!(st.scroll, 0);
    }

    #[test]
    fn touchpad_pixels_add_up_to_line_steps_with_mouse_reporting() {
        let s = mouse_snap(0, true, MouseEnc::Sgr);
        let mut st = TermState::default();
        let at = Some(Point::new(100.0, 50.0));
        let px = |y: f32| {
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y },
            })
        };
        let mut sent = 0;
        for _ in 0..30 {
            if let (Some(Message::TermKey(b)), _) = drive(&s, false, &mut st, px(2.0), at) {
                sent += b.windows(6).filter(|w| w.starts_with(b"\x1b[<64")).count();
            }
        }
        // 60 px = 3.3 lines: three events, not thirty.
        assert_eq!(sent, 3);
    }

    #[test]
    fn shift_wheel_scrolls_local_history_even_with_mouse_reporting() {
        let s = mouse_snap(100, false, MouseEnc::Sgr);
        let mut st = TermState::default();
        let at = Some(Point::new(100.0, 50.0));
        let _ = drive(
            &s,
            false,
            &mut st,
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::SHIFT)),
            at,
        );
        let (m, _) = drive(&s, false, &mut st, wheel(1.0), at);
        assert!(m.is_none());
        assert_eq!(st.scroll, 3);
    }

    #[test]
    fn without_mouse_reporting_history_scrolls_locally_and_alt_screen_uses_arrows() {
        // Normal screen with history: local scrollback, nothing sent.
        let s = long(100, false);
        let mut st = TermState::default();
        let at = Some(Point::new(100.0, 50.0));
        let (m, _) = drive(&s, false, &mut st, wheel(1.0), at);
        assert!(m.is_none());
        assert_eq!(st.scroll, 3);
        // Alt screen with earlier history and no mouse reporting: still arrows (the old
        // `max == 0` guard let the history swallow the wheel).
        let s = long(50, true);
        let mut st = TermState::default();
        let (m, _) = drive(&s, false, &mut st, wheel(1.0), at);
        assert!(matches!(m, Some(Message::TermKey(b)) if b == b"\x1b[A\x1b[A\x1b[A".to_vec()));
        assert_eq!(st.scroll, 0);
    }

    #[test]
    fn wheel_steps_keep_the_remainder() {
        let mut rem = 0.0;
        assert_eq!(wheel_steps(&mut rem, 0.4), 0);
        assert_eq!(wheel_steps(&mut rem, 0.4), 0);
        assert_eq!(wheel_steps(&mut rem, 0.4), 1);
        assert_eq!(wheel_steps(&mut rem, -2.5), -2);
        assert_eq!(wheel_steps(&mut rem, f32::NAN), 0);
    }

    #[test]
    fn find_is_case_insensitive_top_to_bottom() {
        let s = snap(&["Error: boom", "no hit", "an ERROR and error"]);
        let m = find_matches(&s, "error");
        assert_eq!(
            m,
            vec![
                Match {
                    line: 0,
                    col: 0,
                    len: 5
                },
                Match {
                    line: 2,
                    col: 3,
                    len: 5
                },
                Match {
                    line: 2,
                    col: 13,
                    len: 5
                },
            ]
        );
        assert!(find_matches(&s, "").is_empty());
        assert!(find_matches(&s, "zzz").is_empty());
    }

    #[test]
    fn selection_text_spans_rows_and_cuts_blanks() {
        let s = snap(&["hello world   ", "second line", "third"]);
        assert_eq!(selection_text(&s, (0, 6), (0, 10)), "world");
        assert_eq!(selection_text(&s, (0, 6), (1, 5)), "world\nsecond");
        // dragged backwards gives the same text
        assert_eq!(selection_text(&s, (1, 5), (0, 6)), "world\nsecond");
        assert_eq!(selection_text(&s, (2, 0), (2, 99)), "third");
    }

    #[test]
    fn scroll_to_line_centres_the_hit() {
        // 100 lines, 20 rows fit, hit on line 10: show lines ~0..21, so scroll back 79
        assert_eq!(scroll_to_line(100, 20, 10), 79);
        // a hit in the last rows needs no scroll back
        assert_eq!(scroll_to_line(100, 20, 98), 0);
    }

    #[test]
    fn scrollbar_thumb_is_at_the_bottom_when_following_and_moves_up() {
        assert_eq!(thumb(20, 20, 0, 400.0), None);
        let (top0, len) = thumb(200, 20, 0, 400.0).unwrap();
        assert!((len - 40.0).abs() < 0.01);
        assert!(
            (top0 + len - 400.0).abs() < 0.01,
            "following = thumb at the bottom"
        );
        let (top_max, _) = thumb(200, 20, 180, 400.0).unwrap();
        assert!(top_max.abs() < 0.01, "oldest line = thumb at the top");
    }

    #[test]
    fn dragging_the_thumb_maps_back_to_a_scroll_offset() {
        let max = 180;
        assert_eq!(scroll_for_thumb(200, 20, 400.0, 360.0, max), 0);
        assert_eq!(scroll_for_thumb(200, 20, 400.0, 0.0, max), 180);
        let mid = scroll_for_thumb(200, 20, 400.0, 180.0, max);
        assert!((85..=95).contains(&mid), "{mid}");
        let (top, _) = thumb(200, 20, 50, 400.0).unwrap();
        assert!(scroll_for_thumb(200, 20, 400.0, top, max).abs_diff(50) <= 1);
    }

    #[test]
    fn xterm_cube_colors() {
        let t = Tokens::dark();
        assert_eq!(indexed(&t, 16), Color::from_rgb8(0, 0, 0));
        assert_eq!(indexed(&t, 231), Color::from_rgb8(255, 255, 255));
    }

    #[test]
    fn scrollbar_edge_cases_keep_the_thumb_inside_the_track() {
        // a tiny track and a huge history: the thumb never passes the track nor the minimum
        let (top, len) = thumb(100_000, 24, 0, 100.0).unwrap();
        assert!(len >= SB_MIN_THUMB.min(100.0) && top + len <= 100.0 + 0.01);
        let (top, len) = thumb(100_000, 24, 99_976, 100.0).unwrap();
        assert!(top >= 0.0 && top + len <= 100.0 + 0.01);
        // scrolled further than there is history (a screen that shrank): still inside the track
        let (top, len) = thumb(50, 20, 10_000, 300.0).unwrap();
        assert!(top >= 0.0 && top + len <= 300.0 + 0.01);
        // an empty track draws nothing
        assert_eq!(thumb(200, 20, 0, 0.0), None);
        assert_eq!(scroll_for_thumb(20, 20, 400.0, 10.0, 0), 0);
    }

    #[test]
    fn a_drag_never_scrolls_past_the_history_or_the_cap() {
        // pointer far below and far above the track
        assert_eq!(scroll_for_thumb(200, 20, 400.0, 10_000.0, 180), 0);
        assert_eq!(scroll_for_thumb(200, 20, 400.0, -500.0, 180), 180);
        // the cap (lines kept) is honoured even when the thumb maps higher
        assert_eq!(scroll_for_thumb(200, 20, 400.0, 0.0, 60), 60);
    }
}
