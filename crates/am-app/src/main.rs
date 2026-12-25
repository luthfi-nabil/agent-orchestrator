//! Agent Monitor UI (Iced). Run with `cargo run -p am-app`.

// Release builds are windowed: started from Explorer they open no console (the hook and secret
// helper modes live in `am-helper.exe`; `agent-monitor hook` still forwards for one version).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// The bridge, model and theme expose the full surface the engine adapter and later
// milestones use; unused items are expected until then.
// (no crate-level allow(dead_code): M9-F00)

mod activity;
mod activity_map;
mod agents_scroll;
mod ai_job;
mod app;
mod appcapture;
mod assist;
mod attach;
mod auto_map;
mod automations;
mod board_drag;
mod bots;
mod bridge;
mod chat;
mod chat_map;
mod cmd;
mod composer;
mod composer_map;
mod engine_backend;
mod fake;
mod fake_activity;
mod fake_ai_job;
mod fake_assist;
mod fake_auto;
#[allow(
    dead_code,
    reason = "M28-U consumes the demo control lane after API freeze"
)]
mod fake_bots;
mod fake_chat;
mod fake_handoff;
mod fake_media;
mod fake_meeting;
mod fake_mem;
mod fake_prd;
mod fake_workflow;
mod faults;
mod guard_map;
mod handoff;
mod media;
mod meeting;
mod model;
mod moved_win;
mod overlay;
mod prd;
mod prd_ai;
mod prd_map;
mod screens;
mod shortcuts;
mod term;
mod theme;
mod ui;
mod uiprefs;
mod undo;
mod voice;
mod win;
mod winstate;
mod workflow;
mod workflow_map;

use app::App;

const APP_ICON_RGBA: &[u8] = include_bytes!("../../../assets/icon-64.rgba");
const APP_ICON_SIZE: u32 = 64;

/// Embedded 64x64 RGBA window/taskbar icon shared by main and secondary windows.
pub(crate) fn window_icon() -> Option<iced::window::Icon> {
    iced::window::icon::from_rgba(APP_ICON_RGBA.to_vec(), APP_ICON_SIZE, APP_ICON_SIZE).ok()
}

/// Size, position and maximised state of the last run (H6e); at least 1100 x 700 and on a screen.
fn window_settings(demo: bool) -> iced::window::Settings {
    let screen = winstate::virtual_screen();
    let saved = if demo {
        winstate::WinState::default()
    } else {
        winstate::load(&winstate::default_path())
    }
    .clamped(screen);
    iced::window::Settings {
        size: iced::Size::new(saved.w, saved.h),
        position: match saved.position_on(screen) {
            Some((x, y)) => iced::window::Position::Specific(iced::Point::new(x, y)),
            None => iced::window::Position::Centered,
        },
        maximized: saved.maximized,
        min_size: Some(iced::Size::new(winstate::MIN_W, winstate::MIN_H)),
        icon: window_icon(),
        // The app decides: a running recording asks first (M10-F03).
        exit_on_close_request: false,
        ..Default::default()
    }
}

fn main() -> iced::Result {
    // Helper mode: `agent-monitor hook <event>` records an agent CLI's hook / status-line JSON.
    // Runs before any window exists and prints nothing else.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("hook") {
        std::process::exit(am_engine::hook::run(
            args.get(2).map(String::as_str).unwrap_or(""),
        ));
    }
    // Helper mode: `agent-monitor secret run NAME -- <command>` runs a command with a saved
    // secret in its environment (plan-m8.md 1.7). Prints nothing of its own.
    if args.get(1).map(String::as_str) == Some("secret") {
        std::process::exit(am_engine::secrets::run_helper(&args[2..]));
    }
    // One running app at a time: a second start brings the first window to the front and exits
    // before it touches `app.json` (H3h). The demo backend may run beside a real app.
    let _instance = if std::env::var_os("AM_DEMO").is_some() {
        None
    } else {
        match am_engine::single_instance::acquire("AgentMonitor") {
            am_engine::single_instance::Instance::First(g) => Some(g),
            am_engine::single_instance::Instance::Already => {
                am_engine::single_instance::focus_window("Agent Monitor");
                return Ok(());
            }
        }
    };
    // `AM_RENDERER=software` draws on the CPU when the GPU path fails (blank window): troubleshooting.
    if std::env::var("AM_RENDERER").is_ok_and(|v| v.eq_ignore_ascii_case("software")) {
        std::env::set_var("ICED_BACKEND", "tiny-skia");
    }
    // App log and crash file (the release build has no console): `%APPDATA%\AgentMonitor\logs`.
    if let Err(e) = am_engine::applog::init(&am_engine::applog::default_dir(), None) {
        eprintln!("cannot start the app log: {e}");
    }
    // Real engine by default; `AM_DEMO=1` runs the in-memory demo backend.
    let demo = std::env::var_os("AM_DEMO").is_some();
    // A daemon, not a single-window application: the terminal can be popped out into a second
    // window. The app opens the main window itself and quits through `iced::exit()` (the close
    // request of the main window is answered in `App::update`).
    iced::daemon(
        move || {
            let backend: Box<dyn bridge::Backend> = if demo {
                fake_bots::reset();
                Box::new(fake::FakeBackend::new())
            } else {
                Box::new(engine_backend::EngineBackend::new())
            };
            let (mut app, task) = App::new(backend);
            let settings = window_settings(demo);
            app.win_size = settings.size;
            app.window_w = settings.size.width;
            let (main, open) = iced::window::open(settings);
            app.main_win = Some(main);
            (
                app,
                iced::Task::batch([open.map(|_| app::Message::MainOpened), task]),
            )
        },
        App::update,
        App::view,
    )
    .title(App::title)
    .theme(App::theme)
    .style(App::style)
    .subscription(App::subscription)
    .default_font(theme::UI)
    .antialiasing(true)
    .run()
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn embedded_window_icon_loads() {
        assert_eq!(
            APP_ICON_RGBA.len(),
            (APP_ICON_SIZE * APP_ICON_SIZE * 4) as usize
        );
        assert!(window_icon().is_some());
    }
}
