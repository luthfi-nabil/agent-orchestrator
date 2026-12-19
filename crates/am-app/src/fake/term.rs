//! Demo terminal (moved out of `fake.rs`, M9-F01).

use super::*;

pub(super) const SCROLLBACK: usize = 2000;

pub(super) struct FakeTerm {
    pub(super) lines: Vec<Vec<Cell>>,
    pub(super) input: String,
    pub(super) cols: u16,
    pub(super) rows: u16,
}

pub(super) fn span(out: &mut Vec<Cell>, s: &str, color: Option<u8>, bold: bool) {
    for ch in s.chars() {
        out.push(Cell {
            ch,
            fg: color.map_or(TermColor::Default, TermColor::Indexed),
            bg: TermColor::Default,
            bold,
        });
    }
}

/// `[("text", Some(color))...]` to a line of cells.
pub(super) fn line(parts: &[(&str, Option<u8>)]) -> Vec<Cell> {
    let mut out = Vec::new();
    for (s, c) in parts {
        span(&mut out, s, *c, false);
    }
    out
}

impl FakeTerm {
    pub(super) fn new() -> Self {
        Self {
            lines: Vec::new(),
            input: String::new(),
            cols: 120,
            rows: 32,
        }
    }

    pub(super) fn push(&mut self, l: Vec<Cell>) {
        self.lines.push(l);
        if self.lines.len() > SCROLLBACK {
            self.lines.remove(0);
        }
    }

    pub(super) fn banner(&mut self, a: &AgentInfo) {
        self.push(line(&[(
            &format!(
                "╭─ {} · {} · {} ─────────────────────────╮",
                a.provider.name().to_lowercase(),
                a.model,
                a.id
            ),
            Some(8),
        )]));
        self.push(line(&[(
            "  demo terminal: the real PTY arrives with am-term",
            Some(8),
        )]));
    }

    pub(super) fn feed(&mut self, bytes: &[u8]) -> bool {
        let s = String::from_utf8_lossy(bytes).into_owned();
        let mut chars = s.chars().peekable();
        let mut changed = false;
        while let Some(c) = chars.next() {
            match c {
                '\x1b' => {
                    // skip one escape sequence
                    if chars.peek() == Some(&'[') {
                        chars.next();
                        for n in chars.by_ref() {
                            if n.is_ascii_alphabetic() || n == '~' {
                                break;
                            }
                        }
                    } else {
                        chars.next();
                    }
                }
                '\r' | '\n' => {
                    let typed = std::mem::take(&mut self.input);
                    self.push(line(&[("> ", Some(6)), (&typed, None)]));
                    if !typed.trim().is_empty() {
                        self.push(line(&[
                            ("● ", Some(15)),
                            (&format!("(demo) received: {typed}"), None),
                        ]));
                    }
                    changed = true;
                }
                '\x7f' | '\x08' => {
                    self.input.pop();
                    changed = true;
                }
                c if !c.is_control() => {
                    self.input.push(c);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }

    pub(super) fn snapshot(&self) -> TermSnapshot {
        let rows = self.rows as usize;
        let mut lines = self.lines.clone();
        let mut prompt = line(&[("> ", Some(6))]);
        span(&mut prompt, &self.input, None, false);
        let cursor_col = prompt.len() as u16;
        lines.push(prompt);
        // Pad so the screen part is exactly `rows` high.
        while lines.len() < rows {
            lines.insert(0, Vec::new());
        }
        let screen_start = lines.len() - rows;
        let cursor_row = (lines.len() - 1 - screen_start) as u16;
        TermSnapshot {
            screen_rows: self.rows,
            lines,
            alt_screen: false,
            mouse_report: false,
            mouse_enc: Default::default(),
            cursor: Some((cursor_col.min(self.cols.saturating_sub(1)), cursor_row)),
        }
    }
}
