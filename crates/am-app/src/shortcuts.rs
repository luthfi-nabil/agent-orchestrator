//! Keyboard shortcuts (milestone 9, plan-m9.md 2.8; mockup `design/shortcuts.html`).
//! `parse` turns a key press into a [`Shortcut`]; `SHEET` is the list the `F1` sheet shows and
//! `docs/user/shortcuts.md` repeats. Keys typed while a terminal has focus belong to the CLI,
//! except the ones marked `terminal` here.

use iced::keyboard::{key::Named, Key, Modifiers};

use crate::app::Screen;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shortcut {
    /// Ctrl+1..9
    Screen(Screen),
    /// Ctrl+N
    NewAgent,
    /// Ctrl+K
    Jump,
    /// Ctrl+L
    Composer,
    /// F1
    Sheet,
    /// Ctrl+Shift+E
    Errors,
    /// Tab and Shift+Tab move the focus between text boxes.
    Focus(bool),
    /// `/` on the Activity tab: the search box.
    ActivitySearch,
}

/// Screens of Ctrl+1 to Ctrl+9, as on the sheet.
pub const SCREENS: [Screen; 9] = [
    Screen::Agents,
    Screen::Board,
    Screen::Plan,
    Screen::Ask,
    Screen::Chat,
    Screen::Guardrails,
    Screen::Fleet,
    Screen::EventLog,
    Screen::Automations,
];

impl Shortcut {
    /// Works while a terminal has the focus (the others are left to the CLI).
    pub fn works_in_terminal(&self) -> bool {
        matches!(self, Self::Screen(_) | Self::Composer)
    }
}

pub fn parse(key: &Key, m: Modifiers) -> Option<Shortcut> {
    match key.as_ref() {
        Key::Named(Named::F1) if !m.control() && !m.alt() => Some(Shortcut::Sheet),
        Key::Named(Named::Tab) if !m.control() && !m.alt() => Some(Shortcut::Focus(!m.shift())),
        Key::Character("/") if !m.control() && !m.alt() => Some(Shortcut::ActivitySearch),
        Key::Character(c) if m.control() && !m.alt() => {
            let c = c.to_lowercase();
            match (c.as_str(), m.shift()) {
                (",", false) => Some(Shortcut::Screen(Screen::Bots)),
                ("n", false) => Some(Shortcut::NewAgent),
                ("k", false) => Some(Shortcut::Jump),
                ("l", false) => Some(Shortcut::Composer),
                ("e", true) => Some(Shortcut::Errors),
                (d, false) => d
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=9).contains(n))
                    .map(|n| Shortcut::Screen(SCREENS[n - 1].clone())),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The terminal lets these through instead of typing them into the CLI.
pub fn passes_through_terminal(key: &Key, m: Modifiers) -> bool {
    if m.control() && matches!(key.as_ref(), Key::Named(Named::Tab)) {
        return true;
    }
    parse(key, m).is_some_and(|s| s.works_in_terminal())
}

pub struct Row {
    pub keys: &'static str,
    pub what: &'static str,
    /// Also works while a terminal has the focus.
    pub terminal: bool,
}

const fn row(keys: &'static str, what: &'static str, terminal: bool) -> Row {
    Row {
        keys,
        what,
        terminal,
    }
}

/// Groups of the `F1` sheet, as in the mockup.
pub const SHEET: &[(&str, &[Row])] = &[
    (
        "Screens",
        &[
            row("Ctrl+1", "Agents", true),
            row("Ctrl+2", "Board", true),
            row("Ctrl+3", "Plan", true),
            row("Ctrl+4", "Ask me", true),
            row("Ctrl+5", "Chat", true),
            row("Ctrl+6", "Guardrails", true),
            row("Ctrl+7", "Fleet status", true),
            row("Ctrl+8", "Event log", true),
            row("Ctrl+9", "Automations", true),
        ],
    ),
    (
        "Folders",
        &[
            row("Ctrl+,", "Connections", true),
            row("Ctrl+Tab", "Next folder tab", true),
            row("Ctrl+Shift+Tab", "Previous folder tab", true),
            row("Ctrl+T", "Open a folder in a new tab", false),
            row(
                "Ctrl+W",
                "Close this tab (asks first when agents run)",
                false,
            ),
        ],
    ),
    (
        "Agents",
        &[
            row("Ctrl+N", "New agent", false),
            row("Ctrl+K", "Jump to an agent by name", false),
            row("Ctrl+L", "Go to the message box (composer)", true),
            row("Ctrl+Shift+F", "Find in the terminal", true),
            row("/", "Search the Activity tab", false),
        ],
    ),
    (
        "Moving around",
        &[
            row("Tab / Shift+Tab", "Next / previous text box", false),
            row("Enter", "Activate, send or confirm", false),
            row("Esc", "Close the dialog, drawer or menu", false),
        ],
    ),
    (
        "Text boxes",
        &[
            row("Ctrl+Z", "Undo in the focused text box", false),
            row(
                "Ctrl+Y / Ctrl+Shift+Z",
                "Redo in the focused text box",
                false,
            ),
        ],
    ),
    (
        "Help and errors",
        &[
            row("F1", "This sheet", false),
            row("Ctrl+Shift+E", "Errors on this floor", false),
        ],
    ),
];

/// Case-insensitive match of the jump box over (id, name) pairs, best first: a name that starts
/// with the text, then one that contains it.
pub fn jump_matches<'a>(names: &'a [(String, String)], q: &str) -> Vec<&'a (String, String)> {
    let q = q.trim().to_lowercase();
    let mut starts: Vec<&(String, String)> = vec![];
    let mut has: Vec<&(String, String)> = vec![];
    for n in names {
        let l = n.1.to_lowercase();
        if q.is_empty() || l.starts_with(&q) {
            starts.push(n);
        } else if l.contains(&q) || n.0.to_lowercase().contains(&q) {
            has.push(n);
        }
    }
    starts.extend(has);
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn ctrl_digits_pick_the_screens_of_the_sheet() {
        assert_eq!(
            parse(&ch("1"), Modifiers::CTRL),
            Some(Shortcut::Screen(Screen::Agents))
        );
        assert_eq!(
            parse(&ch("9"), Modifiers::CTRL),
            Some(Shortcut::Screen(Screen::Automations))
        );
        assert_eq!(parse(&ch("0"), Modifiers::CTRL), None);
        assert_eq!(
            parse(&ch("1"), Modifiers::empty()),
            None,
            "plain digits are typed"
        );
    }

    #[test]
    fn the_other_shortcuts_parse() {
        assert_eq!(parse(&ch("n"), Modifiers::CTRL), Some(Shortcut::NewAgent));
        assert_eq!(parse(&ch("K"), Modifiers::CTRL), Some(Shortcut::Jump));
        assert_eq!(parse(&ch("l"), Modifiers::CTRL), Some(Shortcut::Composer));
        assert_eq!(
            parse(&ch("e"), Modifiers::CTRL | Modifiers::SHIFT),
            Some(Shortcut::Errors)
        );
        assert_eq!(
            parse(&Key::Named(Named::F1), Modifiers::empty()),
            Some(Shortcut::Sheet)
        );
        assert_eq!(
            parse(&Key::Named(Named::Tab), Modifiers::SHIFT),
            Some(Shortcut::Focus(false))
        );
        // Ctrl+Tab is the folder tab cycle, handled elsewhere.
        assert_eq!(parse(&Key::Named(Named::Tab), Modifiers::CTRL), None);
    }

    #[test]
    fn a_terminal_keeps_every_key_but_the_terminal_marked_ones() {
        assert!(passes_through_terminal(&ch("3"), Modifiers::CTRL));
        assert!(passes_through_terminal(&ch("l"), Modifiers::CTRL));
        assert!(passes_through_terminal(
            &Key::Named(Named::Tab),
            Modifiers::CTRL
        ));
        assert!(
            !passes_through_terminal(&ch("n"), Modifiers::CTRL),
            "Ctrl+N is the CLI key"
        );
        assert!(!passes_through_terminal(&ch("c"), Modifiers::CTRL));
        assert!(!passes_through_terminal(
            &Key::Named(Named::Tab),
            Modifiers::empty()
        ));
    }

    #[test]
    fn every_sheet_key_that_parses_is_listed() {
        let listed: Vec<&str> = SHEET
            .iter()
            .flat_map(|g| g.1.iter().map(|r| r.keys))
            .collect();
        for k in [
            "Ctrl+1",
            "Ctrl+9",
            "Ctrl+N",
            "Ctrl+K",
            "Ctrl+L",
            "F1",
            "Ctrl+Shift+E",
            "Ctrl+Tab",
            "Ctrl+Z",
        ] {
            assert!(listed.contains(&k), "{k}");
        }
    }

    #[test]
    fn the_jump_box_ranks_prefixes_first() {
        let names = vec![
            ("api-dev".to_string(), "Api Dev".to_string()),
            ("docs".to_string(), "Docs writer".to_string()),
            ("qa".to_string(), "Rapid QA".to_string()),
        ];
        let m = jump_matches(&names, "api");
        assert_eq!(m[0].0, "api-dev");
        assert_eq!(m[1].0, "qa");
        assert_eq!(m.len(), 2);
        assert_eq!(jump_matches(&names, "").len(), 3);
    }
}
