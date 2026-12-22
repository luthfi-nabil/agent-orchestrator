//! Design tokens copied 1:1 from `app/design/styles.css` (dark default + light).
//! Spacing, radius, type sizes and fixed sizes follow the same names as the CSS.

use iced::widget::{button, container, pick_list, text_editor, text_input};
use iced::{border, overlay, Background, Border, Color, Font, Theme};

// ---- spacing (4 px grid) ----
pub const SP_1: f32 = 4.0;
pub const SP_2: f32 = 8.0;
pub const SP_3: f32 = 12.0;
pub const SP_4: f32 = 16.0;
pub const SP_5: f32 = 20.0;
pub const SP_6: f32 = 24.0;
pub const SP_8: f32 = 32.0;

// ---- radius ----
pub const R_SM: f32 = 4.0;
pub const R_MD: f32 = 6.0;
pub const R_LG: f32 = 8.0;
pub const R_PILL: f32 = 999.0;

// ---- type ----
pub const TS_XS: f32 = 11.0;
pub const TS_SM: f32 = 12.0;
pub const TS_MD: f32 = 14.0;
pub const TS_LG: f32 = 16.0;
pub const TS_XL: f32 = 20.0;
pub const TS_2XL: f32 = 28.0;
pub const TS_TERM: f32 = 13.0;

pub const UI: Font = Font::with_name("Segoe UI");
pub const UI_BOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..Font::with_name("Segoe UI")
};
pub const MONO: Font = Font::with_name("Cascadia Mono");
pub const MONO_BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..Font::with_name("Cascadia Mono")
};

// ---- fixed sizes ----
pub const H_TITLEBAR: f32 = 44.0;
pub const W_SIDEBAR: f32 = 208.0;
pub const H_CONTROL: f32 = 32.0;
pub const H_ROW: f32 = 40.0;
pub const W_DIALOG: f32 = 560.0;

const fn c(hex: u32) -> Color {
    Color {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub bg_app: Color,
    pub bg_surface: Color,
    pub bg_raised: Color,
    pub bg_selected: Color,
    pub bg_sunken: Color,
    pub scrim: Color,
    pub border: Color,
    pub border_strong: Color,
    pub focus: Color,
    pub text: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub text_on_accent: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_weak: Color,
    pub state_active: Color,
    pub state_active_weak: Color,
    pub state_idle: Color,
    pub state_idle_weak: Color,
    pub state_paused: Color,
    pub state_paused_weak: Color,
    pub state_sleep: Color,
    pub state_sleep_weak: Color,
    pub state_sleep_border: Color,
    pub state_handoff: Color,
    pub state_handoff_weak: Color,
    pub state_handoff_border: Color,
    pub state_archived: Color,
    pub state_archived_weak: Color,
    pub kind_lead: Color,
    pub kind_temp: Color,
    pub ok: Color,
    pub warn: Color,
    pub danger: Color,
    pub danger_weak: Color,
    /// Accent of Steer mode only (milestone 6).
    pub steer: Color,
    pub steer_hover: Color,
    pub steer_weak: Color,
    pub act: [Color; 6], // request, inform, note, query, done, refuse
    pub ansi: [Color; 16],
    pub term_fg: Color,
    pub term_cursor: Color,
}

const ANSI: [Color; 16] = [
    c(0x0a0c0f),
    c(0xf87171),
    c(0x34d399),
    c(0xf5b041),
    c(0x60a5fa),
    c(0xc084fc),
    c(0x38bdf8),
    c(0xd1d5db),
    c(0x4b5563),
    c(0xfca5a5),
    c(0x6ee7b7),
    c(0xfcd34d),
    c(0x93c5fd),
    c(0xd8b4fe),
    c(0x7dd3fc),
    c(0xf9fafb),
];

impl Tokens {
    pub fn dark() -> Self {
        Self {
            bg_app: c(0x0f1216),
            bg_surface: c(0x161a20),
            bg_raised: c(0x1d222a),
            bg_selected: c(0x1f2b3a),
            bg_sunken: c(0x0a0c0f),
            scrim: Color {
                a: 0.6,
                ..c(0x05070a)
            },
            border: c(0x2a313b),
            border_strong: c(0x3a4350),
            focus: c(0x38bdf8),
            text: c(0xe6e9ee),
            text_muted: c(0x9aa4b2),
            text_faint: c(0x6b7583),
            text_on_accent: c(0x06121a),
            accent: c(0x38bdf8),
            accent_hover: c(0x67cdfa),
            accent_weak: c(0x12303f),
            state_active: c(0x34d399),
            state_active_weak: c(0x10332a),
            state_idle: c(0x94a3b8),
            state_idle_weak: c(0x222a35),
            state_paused: c(0xf5b041),
            state_paused_weak: c(0x3a2c10),
            state_sleep: c(0x8ea9c4),
            state_sleep_weak: c(0x192330),
            state_sleep_border: c(0x33465c),
            state_handoff: c(0xa5b4fc),
            state_handoff_weak: c(0x1f233b),
            state_handoff_border: c(0x3d4675),
            state_archived: c(0x5b6573),
            state_archived_weak: c(0x1a1e24),
            kind_lead: c(0x38bdf8),
            kind_temp: c(0xa78bfa),
            ok: c(0x34d399),
            warn: c(0xf5b041),
            danger: c(0xf87171),
            danger_weak: c(0x3a1a1c),
            steer: c(0xfb923c),
            steer_hover: c(0xfdaa66),
            steer_weak: c(0x3a2413),
            act: [
                c(0x38bdf8),
                c(0x94a3b8),
                c(0x6b7583),
                c(0xf5b041),
                c(0x34d399),
                c(0xf87171),
            ],
            ansi: ANSI,
            term_fg: c(0xd1d5db),
            term_cursor: c(0x38bdf8),
        }
    }

    pub fn light() -> Self {
        Self {
            bg_app: c(0xf3f5f8),
            bg_surface: c(0xffffff),
            bg_raised: c(0xf7f9fb),
            bg_selected: c(0xe3f1fb),
            bg_sunken: c(0x11151a),
            scrim: Color {
                a: 0.45,
                ..c(0x0f1216)
            },
            border: c(0xdde2e8),
            border_strong: c(0xc3cbd5),
            focus: c(0x0284c7),
            text: c(0x11151a),
            text_muted: c(0x4b5563),
            text_faint: c(0x7b8494),
            text_on_accent: c(0xffffff),
            accent: c(0x0284c7),
            accent_hover: c(0x0369a1),
            accent_weak: c(0xe0f2fe),
            state_active: c(0x059669),
            state_active_weak: c(0xd1fae5),
            state_idle: c(0x64748b),
            state_idle_weak: c(0xeef1f5),
            state_paused: c(0xb45309),
            state_paused_weak: c(0xfef3c7),
            state_sleep: c(0x475f78),
            state_sleep_weak: c(0xe9f0f7),
            state_sleep_border: c(0xb6c6d8),
            state_handoff: c(0x4f46e5),
            state_handoff_weak: c(0xeef2ff),
            state_handoff_border: c(0xc7d2fe),
            state_archived: c(0x9aa3af),
            state_archived_weak: c(0xf1f3f5),
            kind_lead: c(0x0284c7),
            kind_temp: c(0x7c3aed),
            ok: c(0x059669),
            warn: c(0xb45309),
            danger: c(0xdc2626),
            danger_weak: c(0xfee2e2),
            steer: c(0xc2410c),
            steer_hover: c(0x9a3412),
            steer_weak: c(0xffedd5),
            act: [
                c(0x0284c7),
                c(0x64748b),
                c(0x9aa3af),
                c(0xb45309),
                c(0x059669),
                c(0xdc2626),
            ],
            ansi: ANSI,
            term_fg: c(0xd1d5db),
            term_cursor: c(0x38bdf8),
        }
    }

    pub fn for_mode(mode: Mode) -> Self {
        match mode {
            Mode::Dark => Self::dark(),
            Mode::Light => Self::light(),
        }
    }

    /// The iced base theme, so built-in widgets with no custom style stay legible.
    pub fn iced_theme(&self) -> Theme {
        let palette = iced::theme::Palette {
            background: self.bg_app,
            text: self.text,
            primary: self.accent,
            success: self.ok,
            warning: self.warn,
            danger: self.danger,
        };
        Theme::custom("AgentMonitor".to_string(), palette)
    }

    pub fn state_colors(&self, s: crate::model::AgentState) -> (Color, Color) {
        use crate::model::AgentState::*;
        match s {
            Active => (self.state_active, self.state_active_weak),
            Idle => (self.state_idle, self.state_idle_weak),
            Paused => (self.state_paused, self.state_paused_weak),
            Archived => (self.state_archived, self.state_archived_weak),
        }
    }

    pub fn act_color(&self, a: crate::model::Act) -> Color {
        use crate::model::Act::*;
        match a {
            Request | Propose => self.act[0],
            Inform | Agree => self.act[1],
            Note => self.act[2],
            Query => self.act[3],
            Done => self.act[4],
            Refuse => self.act[5],
        }
    }

    pub fn meter_color(&self, pct: u8) -> Color {
        if pct >= 80 {
            self.danger
        } else if pct >= 60 {
            self.warn
        } else {
            self.state_active
        }
    }
}

// ---------------------------------------------------------------------------
// style builders
// ---------------------------------------------------------------------------

pub fn boxed(bg: Color, line: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: line,
            width: 1.0,
            radius: border::radius(radius),
        },
        ..Default::default()
    }
}

pub fn fill(bg: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        ..Default::default()
    }
}

pub fn tint(color: Color, a: f32) -> Color {
    Color { a, ..color }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Default,
    Primary,
    Danger,
    /// The Steer send button (orange).
    Steer,
    Ghost,
    /// Selected state of a segmented control or tab.
    Selected,
    /// Row of a table: no chrome, hover tint only.
    Row,
}

pub fn button_style(t: &Tokens, kind: Btn, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let disabled = matches!(status, button::Status::Disabled);
    let (mut bg, mut fg, mut line) = match kind {
        Btn::Default => (Some(t.bg_raised), t.text, t.border_strong),
        Btn::Primary => (Some(t.accent), t.text_on_accent, t.accent),
        Btn::Danger => (Some(t.bg_raised), t.danger, t.border_strong),
        Btn::Steer => (Some(t.steer), t.text_on_accent, t.steer),
        Btn::Ghost => (None, t.text_muted, Color::TRANSPARENT),
        Btn::Selected => (Some(t.bg_selected), t.text, t.border),
        Btn::Row => (None, t.text, Color::TRANSPARENT),
    };
    if hovered {
        match kind {
            Btn::Default => line = t.text_faint,
            Btn::Primary => {
                bg = Some(t.accent_hover);
                line = t.accent_hover;
            }
            Btn::Danger => line = t.danger,
            Btn::Steer => {
                bg = Some(t.steer_hover);
                line = t.steer_hover;
            }
            Btn::Ghost => {
                bg = Some(t.bg_raised);
                fg = t.text;
            }
            Btn::Selected => {}
            Btn::Row => bg = Some(t.bg_raised),
        }
    }
    if disabled {
        fg = tint(fg, 0.45);
        line = tint(line, 0.45);
        bg = bg.map(|b| tint(b, 0.45));
    }
    button::Style {
        background: bg.map(Background::Color),
        text_color: fg,
        border: Border {
            color: line,
            width: if line == Color::TRANSPARENT { 0.0 } else { 1.0 },
            radius: border::radius(R_MD),
        },
        ..Default::default()
    }
}

pub fn input_style(t: &Tokens, status: text_input::Status, invalid: bool) -> text_input::Style {
    let line = match status {
        text_input::Status::Focused { .. } => t.focus,
        _ if invalid => t.danger,
        text_input::Status::Hovered => t.text_faint,
        _ => {
            if invalid {
                t.danger
            } else {
                t.border_strong
            }
        }
    };
    text_input::Style {
        background: Background::Color(t.bg_raised),
        border: Border {
            color: line,
            width: 1.0,
            radius: border::radius(R_MD),
        },
        icon: t.text_muted,
        placeholder: t.text_faint,
        value: t.text,
        selection: tint(t.accent, 0.35),
    }
}

pub fn pick_style(t: &Tokens, status: pick_list::Status) -> pick_list::Style {
    let line = match status {
        pick_list::Status::Opened { .. } => t.focus,
        pick_list::Status::Hovered => t.text_faint,
        pick_list::Status::Active => t.border_strong,
    };
    pick_list::Style {
        text_color: t.text,
        placeholder_color: t.text_faint,
        handle_color: t.text_muted,
        background: Background::Color(t.bg_raised),
        border: Border {
            color: line,
            width: 1.0,
            radius: border::radius(R_MD),
        },
    }
}

pub fn menu_style(t: &Tokens) -> overlay::menu::Style {
    overlay::menu::Style {
        background: Background::Color(t.bg_raised),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: border::radius(R_MD),
        },
        text_color: t.text,
        selected_text_color: t.text,
        selected_background: Background::Color(t.bg_selected),
        shadow: Default::default(),
    }
}

pub fn editor_style(t: &Tokens, status: text_editor::Status, invalid: bool) -> text_editor::Style {
    let line = match status {
        text_editor::Status::Focused { .. } => t.focus,
        _ if invalid => t.danger,
        _ => t.border_strong,
    };
    text_editor::Style {
        background: Background::Color(t.bg_raised),
        border: Border {
            color: line,
            width: 1.0,
            radius: border::radius(R_MD),
        },
        placeholder: t.text_faint,
        value: t.text,
        selection: tint(t.accent, 0.35),
    }
}
