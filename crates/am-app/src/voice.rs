//! Voice input in the composer: state and pure rules (milestone 10, M10-F05; plan-m10.md 2.10;
//! criteria F16.8a to F16.8h; mockup `mock-meetings.js` `voice()`). No widgets and no engine calls:
//! `screens/composer.rs` draws the button, `app/update/voice.rs` acts, `fake_media.rs` answers in
//! the demo, `engine_backend` maps the engine's shapes onto these.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::keyboard::{key::Named, Key, Modifiers};

use crate::app::TabKey;
use crate::model::FloorId;

/// A hold shorter than this does nothing (F16.8h).
pub const MIN_HOLD: Duration = Duration::from_millis(300);
/// A press and release inside this time is a click: recording goes on until the second click.
pub const CLICK_MAX: Duration = Duration::from_millis(400);

/// How the recording was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// The shortcut: released with the key.
    Shortcut,
    /// The button: released with the mouse, or latched by a click.
    Mouse,
}

/// Which window, tab, floor, and composer box owns a voice input session (M24b).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceTarget {
    pub win: Option<iced::window::Id>,
    pub tab_key: TabKey,
    pub floor: FloorId,
    pub key: String,
}

#[derive(Debug, Clone)]
pub enum Stage {
    Idle,
    /// The microphone is open. `latched`: started by a click, stopped by the next one.
    Held {
        target: VoiceTarget,
        via: Via,
        latched: bool,
        since: Instant,
        secs: u32,
        level: u8,
    },
    /// The speech model is being loaded (first use after idle).
    Loading {
        target: VoiceTarget,
    },
    /// The sound is being transcribed.
    Busy {
        target: VoiceTarget,
        secs: u32,
    },
}

impl Stage {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    /// The composer target this stage belongs to.
    pub fn target(&self) -> Option<&VoiceTarget> {
        match self {
            Self::Idle => None,
            Self::Held { target, .. } | Self::Loading { target } | Self::Busy { target, .. } => {
                Some(target)
            }
        }
    }

    pub fn matches(&self, tab_key: TabKey, key: &str) -> bool {
        self.target()
            .is_some_and(|t| t.tab_key == tab_key && t.key == key)
    }

    pub fn matches_win(
        &self,
        win: Option<iced::window::Id>,
        main_win: Option<iced::window::Id>,
    ) -> bool {
        let Some(t) = self.target() else {
            return false;
        };
        match (t.win, win) {
            (Some(tw), Some(w)) => tw == w,
            (None, Some(w)) => main_win.is_none_or(|m| m == w),
            (Some(tw), None) => main_win == Some(tw),
            (None, None) => true,
        }
    }
}

/// The line under a composer after a voice input.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// Text was put in the box: seconds of speech and the languages heard.
    Added {
        secs: u32,
        langs: String,
    },
    Nothing {
        secs: u32,
    },
    Failed(String),
}

#[derive(Debug, Default)]
pub struct VoiceUi {
    pub stage: Stage,
    pub notes: HashMap<(TabKey, String), Note>,
}

impl Default for Stage {
    fn default() -> Self {
        Self::Idle
    }
}

/// What the engine tells the composers (`EngineEvent::Voice`; plan-m10.md 2.13).
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceEvent {
    Recording {
        level: u8,
        seconds: u32,
    },
    Loading,
    Text {
        target: String,
        text: String,
        /// The draft WAV file, kept as the `audio` chip.
        audio: PathBuf,
        size: u64,
        seconds: u32,
        /// Languages heard, `id, en`.
        langs: String,
    },
    Nothing {
        seconds: u32,
    },
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub enum VoiceMsg {
    /// A key nothing else took (the app's key listener).
    KeyDown {
        win: Option<iced::window::Id>,
        key: Key,
        modifiers: Modifiers,
    },
    KeyUp {
        win: Option<iced::window::Id>,
        key: Key,
        modifiers: Modifiers,
    },
    /// The button was pressed in the composer with this target.
    MouseDown(VoiceTarget),
    MouseUp,
}

/// Why the button cannot record now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Off {
    /// No model on this PC: the button says so and opens the settings (F16.8g).
    NoModel,
    /// A meeting is recording: the microphone is in use (F16.8g).
    Meeting,
}

impl Off {
    pub fn word(self) -> &'static str {
        match self {
            Self::NoModel => "download the speech model",
            Self::Meeting => "off: recording a meeting",
        }
    }
}

/// `7` seconds as `0:07`.
pub fn mmss(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// The name of a key as a shortcut writes it (`Space`, `K`, `F5`).
pub fn key_word(key: &Key) -> Option<String> {
    match key {
        Key::Named(Named::Space) => Some("Space".into()),
        Key::Named(Named::Control | Named::Alt | Named::Shift | Named::Super | Named::AltGraph) => {
            None
        }
        Key::Named(n) => Some(format!("{n:?}")),
        Key::Character(c) => Some(c.to_uppercase()),
        Key::Unidentified => None,
    }
}

fn parts(ptt: &str) -> (bool, bool, bool, String) {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key = String::new();
    for p in ptt.split('+') {
        match p.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            _ => key = p.trim().to_owned(),
        }
    }
    (ctrl, alt, shift, key)
}

/// Is this key press the push-to-talk shortcut? The modifiers must be held and the key must match.
pub fn ptt_down(ptt: &str, key: &Key, mods: Modifiers) -> bool {
    let (c, a, s, k) = parts(ptt);
    let Some(name) = key_word(key) else {
        return false;
    };
    name.eq_ignore_ascii_case(&k)
        && (!c || mods.control())
        && (!a || mods.alt())
        && (!s || mods.shift())
}

/// Does this key release end a hold? The shortcut's key went up, or a modifier of it let go.
pub fn ptt_up(ptt: &str, key: &Key, mods: Modifiers) -> bool {
    let (c, a, s, k) = parts(ptt);
    if let Some(name) = key_word(key) {
        if name.eq_ignore_ascii_case(&k) {
            return true;
        }
    }
    (c && !mods.control()) || (a && !mods.alt()) || (s && !mods.shift())
}

/// The sentence under the box after a voice input.
pub fn note_text(n: &Note) -> String {
    match n {
        Note::Added { secs, langs } => format!(
            "Text added from {} of speech{}. Check it, then send. Nothing is sent by itself.",
            mmss(*secs),
            if langs.is_empty() {
                String::new()
            } else {
                format!(" ({langs})")
            }
        ),
        Note::Nothing { secs } => format!(
            "Nothing heard. No speech was found in {}. No text was added and no file was kept.",
            mmss(*secs)
        ),
        Note::Failed(why) => format!("Voice input failed: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_shortcut_matches_only_with_its_modifiers() {
        let space = Key::Named(Named::Space);
        assert!(ptt_down(
            "Ctrl+Alt+Space",
            &space,
            Modifiers::CTRL | Modifiers::ALT
        ));
        assert!(!ptt_down("Ctrl+Alt+Space", &space, Modifiers::CTRL));
        assert!(!ptt_down(
            "Ctrl+Alt+Space",
            &Key::Character("a".into()),
            Modifiers::CTRL | Modifiers::ALT
        ));
        assert!(ptt_down(
            "Ctrl+Shift+K",
            &Key::Character("k".into()),
            Modifiers::CTRL | Modifiers::SHIFT
        ));
    }

    #[test]
    fn a_hold_ends_when_the_key_or_a_modifier_goes_up() {
        let space = Key::Named(Named::Space);
        assert!(ptt_up(
            "Ctrl+Alt+Space",
            &space,
            Modifiers::CTRL | Modifiers::ALT
        ));
        assert!(ptt_up(
            "Ctrl+Alt+Space",
            &Key::Named(Named::Alt),
            Modifiers::CTRL
        ));
        assert!(!ptt_up(
            "Ctrl+Alt+Space",
            &Key::Character("x".into()),
            Modifiers::CTRL | Modifiers::ALT
        ));
    }

    #[test]
    fn the_lines_under_the_box_read_as_the_mockup() {
        assert_eq!(mmss(7), "0:07");
        assert!(note_text(&Note::Added {
            secs: 7,
            langs: "Indonesian, English".into()
        })
        .contains("0:07 of speech (Indonesian, English)"));
        assert!(note_text(&Note::Nothing { secs: 3 }).starts_with("Nothing heard."));
        assert!(note_text(&Note::Failed("no device".into())).contains("failed"));
    }
}
