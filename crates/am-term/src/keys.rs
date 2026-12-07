//! Key press to terminal byte sequence.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Tab,
    BackTab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Insert,
    /// F1..=F12
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// Bytes to write to the PTY. `app_cursor` is the terminal's application-cursor mode
/// (`Snapshot::application_cursor`).
pub fn encode(key: Key, mods: Mods, app_cursor: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let alt_prefix = |v: &mut Vec<u8>| {
        if mods.alt {
            v.push(0x1b);
        }
    };
    match key {
        Key::Char(c) => {
            alt_prefix(&mut out);
            if mods.ctrl && c.is_ascii_alphabetic() {
                out.push((c.to_ascii_lowercase() as u8) - b'a' + 1);
            } else if mods.ctrl && matches!(c, '@' | ' ') {
                out.push(0);
            } else if mods.ctrl && c == '[' {
                out.push(0x1b);
            } else if mods.ctrl && c == '\\' {
                out.push(0x1c);
            } else if mods.ctrl && c == ']' {
                out.push(0x1d);
            } else {
                let mut b = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            }
        }
        Key::Enter => {
            alt_prefix(&mut out);
            out.push(b'\r');
        }
        Key::Backspace => {
            alt_prefix(&mut out);
            out.push(0x7f);
        }
        Key::Tab => out.push(b'\t'),
        Key::BackTab => out.extend_from_slice(b"\x1b[Z"),
        Key::Escape => out.push(0x1b),
        Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End => {
            let letter = match key {
                Key::Up => b'A',
                Key::Down => b'B',
                Key::Right => b'C',
                Key::Left => b'D',
                Key::Home => b'H',
                _ => b'F',
            };
            let m = modifier_param(mods);
            if m > 1 {
                out.extend_from_slice(format!("\x1b[1;{m}{}", letter as char).as_bytes());
            } else if app_cursor {
                out.extend_from_slice(&[0x1b, b'O', letter]);
            } else {
                out.extend_from_slice(&[0x1b, b'[', letter]);
            }
        }
        Key::PageUp => tilde(&mut out, 5, mods),
        Key::PageDown => tilde(&mut out, 6, mods),
        Key::Delete => tilde(&mut out, 3, mods),
        Key::Insert => tilde(&mut out, 2, mods),
        Key::F(n) => {
            let m = modifier_param(mods);
            match n {
                1..=4 => {
                    let l = [b'P', b'Q', b'R', b'S'][n as usize - 1] as char;
                    if m > 1 {
                        out.extend_from_slice(format!("\x1b[1;{m}{l}").as_bytes());
                    } else {
                        out.extend_from_slice(format!("\x1bO{l}").as_bytes());
                    }
                }
                5..=12 => {
                    let code = [15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5];
                    tilde(&mut out, code, mods);
                }
                _ => {}
            }
        }
    }
    out
}

fn modifier_param(m: Mods) -> u8 {
    1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl)
}

fn tilde(out: &mut Vec<u8>, code: u8, mods: Mods) {
    let m = modifier_param(mods);
    if m > 1 {
        out.extend_from_slice(format!("\x1b[{code};{m}~").as_bytes());
    } else {
        out.extend_from_slice(format!("\x1b[{code}~").as_bytes());
    }
}

/// Remove everything that could act as terminal input instead of text: ESC (so `ESC[201~` cannot
/// end a bracketed paste early), every C0 control except `\n` and `\t`, DEL and the C1 controls.
/// `\r` is dropped too; line breaks are `\n` (a `\r\n` pair becomes one `\n`).
pub fn sanitize_paste(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

/// Wrap app-injected text (wake, clear). With bracketed paste on, the program can tell paste
/// from typing. The text is sanitised first (review M2); user pastes do not come through here.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let clean = sanitize_paste(text);
    let text = clean.as_str();
    if bracketed {
        let mut v = b"\x1b[200~".to_vec();
        v.extend_from_slice(text.as_bytes());
        v.extend_from_slice(b"\x1b[201~");
        v
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_keys() {
        let n = Mods::default();
        assert_eq!(encode(Key::Char('a'), n, false), b"a");
        assert_eq!(encode(Key::Char('é'), n, false), "é".as_bytes());
        assert_eq!(encode(Key::Enter, n, false), b"\r");
        assert_eq!(encode(Key::Backspace, n, false), vec![0x7f]);
        assert_eq!(encode(Key::Up, n, false), b"\x1b[A");
        assert_eq!(encode(Key::Up, n, true), b"\x1bOA");
        assert_eq!(encode(Key::F(1), n, false), b"\x1bOP");
        assert_eq!(encode(Key::F(5), n, false), b"\x1b[15~");
        assert_eq!(encode(Key::PageUp, n, false), b"\x1b[5~");
    }

    #[test]
    fn modifiers() {
        let ctrl = Mods {
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(encode(Key::Char('c'), ctrl, false), vec![3]);
        let alt = Mods {
            alt: true,
            ..Default::default()
        };
        assert_eq!(encode(Key::Char('b'), alt, false), b"\x1bb");
        assert_eq!(encode(Key::Right, ctrl, false), b"\x1b[1;5C");
    }

    #[test]
    fn paste() {
        assert_eq!(paste_bytes("a\nb", true), b"\x1b[200~a\nb\x1b[201~");
        assert_eq!(paste_bytes("a\r\nb", false), b"a\rb");
    }

    #[test]
    fn paste_cannot_escape_bracketed_mode_or_inject_controls() {
        let evil = "hi\x1b[201~\x03\x1b[Z\r\x08\x7f\u{9b}x\tok\nend";
        let s = String::from_utf8(paste_bytes(evil, true)).unwrap();
        // exactly one end marker: the injected one is gone
        assert_eq!(s.matches("\x1b[201~").count(), 1);
        assert!(s.starts_with("\x1b[200~") && s.ends_with("\x1b[201~"));
        let inner = &s["\x1b[200~".len()..s.len() - "\x1b[201~".len()];
        assert_eq!(inner, "hi[201~[Zx\tok\nend");
        let raw = paste_bytes(evil, false);
        assert!(!raw.contains(&0x03) && !raw.contains(&0x1b) && !raw.contains(&0x08));
    }
}
