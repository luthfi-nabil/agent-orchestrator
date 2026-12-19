//! Plain-data copy of the terminal grid, safe to hand to a renderer.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    /// 0-15 are the ANSI colours, 16-255 the xterm palette.
    Idx(u8),
    Rgb(u8, u8, u8),
}

impl From<vt100::Color> for Color {
    fn from(c: vt100::Color) -> Self {
        match c {
            vt100::Color::Default => Color::Default,
            vt100::Color::Idx(i) => Color::Idx(i),
            vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cell {
    /// Text of the cell: empty for blank cells and for the right half of a wide character.
    pub text: String,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
    /// The cell holds a double-width character (it covers this and the next cell).
    pub wide: bool,
}

/// Which mouse events the running program asked for (DECSET 9 / 1000 / 1002 / 1003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseMode {
    #[default]
    None,
    /// DECSET 9 (X10): button presses only.
    Press,
    /// DECSET 1000: presses and releases (the wheel arrives as buttons 64/65).
    PressRelease,
    /// DECSET 1002: also motion while a button is held.
    ButtonMotion,
    /// DECSET 1003: all motion.
    AnyMotion,
}

/// How mouse events are written to the program (DECSET 1005 / 1006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseEncoding {
    /// `ESC [ M` + three bytes (value + 32).
    #[default]
    Default,
    Utf8,
    /// `ESC [ < b ; x ; y M` (DECSET 1006).
    Sgr,
}

impl From<vt100::MouseProtocolMode> for MouseMode {
    fn from(m: vt100::MouseProtocolMode) -> Self {
        match m {
            vt100::MouseProtocolMode::None => Self::None,
            vt100::MouseProtocolMode::Press => Self::Press,
            vt100::MouseProtocolMode::PressRelease => Self::PressRelease,
            vt100::MouseProtocolMode::ButtonMotion => Self::ButtonMotion,
            vt100::MouseProtocolMode::AnyMotion => Self::AnyMotion,
        }
    }
}

impl From<vt100::MouseProtocolEncoding> for MouseEncoding {
    fn from(m: vt100::MouseProtocolEncoding) -> Self {
        match m {
            vt100::MouseProtocolEncoding::Default => Self::Default,
            vt100::MouseProtocolEncoding::Utf8 => Self::Utf8,
            vt100::MouseProtocolEncoding::Sgr => Self::Sgr,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub rows: u16,
    pub cols: u16,
    /// Row-major, `rows * cols` cells.
    pub cells: Vec<Cell>,
    pub cursor_row: u16,
    pub cursor_col: u16,
    pub cursor_visible: bool,
    /// Rows scrolled back from the live view (0 = live).
    pub scroll_offset: usize,
    /// Rows of history available.
    pub scrollback_len: usize,
    pub alt_screen: bool,
    pub bracketed_paste: bool,
    pub application_cursor: bool,
    pub mouse_mode: MouseMode,
    pub mouse_encoding: MouseEncoding,
}

impl Snapshot {
    pub fn cell(&self, row: u16, col: u16) -> Option<&Cell> {
        if row < self.rows && col < self.cols {
            self.cells
                .get(row as usize * self.cols as usize + col as usize)
        } else {
            None
        }
    }

    /// Text of one row, trailing blanks trimmed.
    pub fn row_text(&self, row: u16) -> String {
        let mut s = String::new();
        for c in 0..self.cols {
            match self.cell(row, c) {
                Some(cell) if !cell.text.is_empty() => s.push_str(&cell.text),
                Some(_) => s.push(' '),
                None => {}
            }
        }
        s.trim_end().to_owned()
    }

    /// All rows as text, joined by newlines, trailing blank rows trimmed.
    pub fn text(&self) -> String {
        let mut rows: Vec<String> = (0..self.rows).map(|r| self.row_text(r)).collect();
        while rows.last().is_some_and(|r| r.is_empty()) {
            rows.pop();
        }
        rows.join("\n")
    }
}

pub(crate) fn from_screen(screen: &vt100::Screen) -> Snapshot {
    let (rows, cols) = screen.size();
    let (rows, cols) = (rows.get(), cols.get());
    let mut cells = Vec::with_capacity(rows as usize * cols as usize);
    for r in 0..rows {
        for c in 0..cols {
            match screen.cell(r, c) {
                Some(cell) => cells.push(Cell {
                    text: cell.contents().to_owned(),
                    fg: cell.fgcolor().into(),
                    bg: cell.bgcolor().into(),
                    bold: cell.bold(),
                    dim: cell.dim(),
                    italic: cell.italic(),
                    underline: cell.underline(),
                    inverse: cell.inverse(),
                    wide: cell.is_wide(),
                }),
                None => cells.push(Cell::default()),
            }
        }
    }
    let (cursor_row, cursor_col) = screen.cursor_position();
    Snapshot {
        rows,
        cols,
        cells,
        cursor_row,
        cursor_col,
        cursor_visible: !screen.hide_cursor() && screen.scrollback() == 0,
        scroll_offset: screen.scrollback(),
        scrollback_len: screen.scrollback_len(),
        alt_screen: screen.alternate_screen(),
        bracketed_paste: screen.bracketed_paste(),
        application_cursor: screen.application_cursor(),
        mouse_mode: screen.mouse_protocol_mode().into(),
        mouse_encoding: screen.mouse_protocol_encoding().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(bytes: &[u8]) -> Snapshot {
        let mut p = vt100::Parser::new(
            std::num::NonZeroU16::new(5).unwrap(),
            std::num::NonZeroU16::new(20).unwrap(),
            0,
        );
        p.process(bytes);
        from_screen(p.screen())
    }

    #[test]
    fn mouse_reporting_is_off_by_default() {
        let s = snap(b"hello");
        assert_eq!(s.mouse_mode, MouseMode::None);
        assert_eq!(s.mouse_encoding, MouseEncoding::Default);
    }

    #[test]
    fn decset_modes_are_detected() {
        assert_eq!(snap(b"\x1b[?9h").mouse_mode, MouseMode::Press);
        assert_eq!(snap(b"\x1b[?1000h").mouse_mode, MouseMode::PressRelease);
        assert_eq!(snap(b"\x1b[?1002h").mouse_mode, MouseMode::ButtonMotion);
        assert_eq!(snap(b"\x1b[?1003h").mouse_mode, MouseMode::AnyMotion);
        assert_eq!(snap(b"\x1b[?1000h\x1b[?1000l").mouse_mode, MouseMode::None);
    }

    #[test]
    fn encodings_are_detected() {
        let s = snap(b"\x1b[?1002h\x1b[?1006h");
        assert_eq!(s.mouse_mode, MouseMode::ButtonMotion);
        assert_eq!(s.mouse_encoding, MouseEncoding::Sgr);
        assert_eq!(
            snap(b"\x1b[?1000h\x1b[?1005h").mouse_encoding,
            MouseEncoding::Utf8
        );
        assert_eq!(
            snap(b"\x1b[?1000h\x1b[?1006h\x1b[?1006l").mouse_encoding,
            MouseEncoding::Default
        );
    }

    #[test]
    fn mouse_mode_survives_the_alternate_screen_switch() {
        let s = snap(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        assert!(s.alt_screen);
        assert_eq!(s.mouse_mode, MouseMode::PressRelease);
        assert_eq!(s.mouse_encoding, MouseEncoding::Sgr);
    }
}
