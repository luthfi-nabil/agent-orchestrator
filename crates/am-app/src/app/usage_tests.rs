//! Usage window, composer resize, agent-row look and dialog height (UI fixes of 2026-11-19).

use super::*;
use crate::screens::{composer, usage};

fn app_with_floor() -> App {
    let (mut app, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    app.open_path(std::env::temp_dir());
    for _ in 0..3 {
        let _ = app.update(Message::Tick);
    }
    app
}

#[test]
fn the_usage_window_opens_once_draws_and_closes() {
    let mut app = app_with_floor();
    assert!(app.usage_win.is_none());
    let _ = app.update(Message::UsageOpen);
    let w = app.usage_win.expect("a window was opened");
    // A second press brings the same window forward; it never opens another.
    let _ = app.update(Message::UsageOpen);
    assert_eq!(app.usage_win, Some(w));
    let _ = app.view(w);
    assert_eq!(app.title(w), "Usage · Agent Monitor");
    // The window X closes it; the main window is not asked to quit.
    let _ = app.update(Message::CloseRequested(w));
    assert!(app.usage_win.is_none());
    assert!(app.modal.is_none());
}

#[test]
fn usage_lists_every_provider_with_used_and_remaining() {
    let mut app = app_with_floor();
    let all = usage::collect(&app);
    assert_eq!(all.len(), app.providers.len());
    for u in &all {
        for w in &u.windows {
            assert_eq!(w.used as u16 + w.left as u16, 100);
        }
        // A reading that is not live shows no bars, never an invented 0 %.
        if matches!(
            u.state,
            usage::UsageState::Na(_) | usage::UsageState::NoReading
        ) {
            assert!(u.windows.is_empty(), "{:?}", u.provider);
        }
    }
    // Same data in the compact panel and the window.
    let _ = usage::compact(&app);
    let _ = usage::window(&app);
    // Live: a new reading shows in the next collect without reopening anything.
    let p = app.providers[0].cfg.provider;
    let f = app.floor.as_mut().unwrap();
    f.guard.limits.retain(|l| l.provider != p);
    f.guard.limits.push(ProviderLimit {
        provider: p,
        status: LimitStatus::Ok,
        plan: None,
        read_ago: Some(5),
        source: None,
        warn_pct: 80,
        pause_pct: 90,
        windows: vec![LimitWindow {
            group: None,
            window: "5h".into(),
            used_pct: 37,
            resets_in: "2 h".into(),
            resets_at: Some("12:19".into()),
        }],
    });
    let u = usage::collect(&app)
        .into_iter()
        .find(|u| u.provider == p)
        .unwrap();
    assert_eq!(u.state, usage::UsageState::Live);
    assert_eq!(u.windows[0].used, 37);
    assert_eq!(u.windows[0].left, 63);
}

#[test]
fn a_stale_reading_is_marked_and_an_error_has_no_bars() {
    let mut app = app_with_floor();
    let p = app.providers[0].cfg.provider;
    let f = app.floor.as_mut().unwrap();
    f.guard.limits.retain(|l| l.provider != p);
    f.guard.limits.push(ProviderLimit {
        provider: p,
        status: LimitStatus::Ok,
        plan: Some("Pro".into()),
        read_ago: Some(1800),
        source: None,
        warn_pct: 80,
        pause_pct: 90,
        windows: vec![LimitWindow {
            group: None,
            window: "weekly".into(),
            used_pct: 120,
            resets_in: "1 d".into(),
            resets_at: None,
        }],
    });
    let u = usage::collect(&app)
        .into_iter()
        .find(|u| u.provider == p)
        .unwrap();
    assert_eq!(u.state, usage::UsageState::Stale(30));
    assert_eq!(u.windows[0].used, 100, "over 100 is held to 100");
    assert_eq!(u.windows[0].left, 0);
    let f = app.floor.as_mut().unwrap();
    f.guard.limits.last_mut().unwrap().status = LimitStatus::Error;
    let u = usage::collect(&app)
        .into_iter()
        .find(|u| u.provider == p)
        .unwrap();
    assert!(matches!(u.state, usage::UsageState::Na(_)));
    assert!(u.windows.is_empty());
}

#[test]
fn the_composer_grip_resizes_within_limits_and_double_click_resets() {
    let mut app = app_with_floor();
    let _ = app.update(Message::WindowResized(iced::Size::new(1200.0, 800.0)));
    assert_eq!(app.composer_h, None);
    let _ = app.update(Message::ComposerResizeStart);
    // The first move only anchors the drag.
    let _ = app.update(Message::ComposerResizeMove(500.0));
    assert_eq!(app.composer_h, None);
    // Up grows by the distance moved.
    let start = app.composer_drag.unwrap().1;
    let _ = app.update(Message::ComposerResizeMove(450.0));
    assert_eq!(app.composer_h, Some(start + 50.0));
    // Down shrinks, never under the minimum.
    let _ = app.update(Message::ComposerResizeMove(900.0));
    assert_eq!(app.composer_h, Some(composer::BOX_MIN_H));
    // Up, far: held to the maximum and half of the window.
    let _ = app.update(Message::ComposerResizeMove(-5000.0));
    assert_eq!(app.composer_h, Some(400.0));
    let _ = app.update(Message::DragEnd);
    assert!(app.composer_drag.is_none());
    assert_eq!(
        app.composer_h,
        Some(400.0),
        "the height stays after the drag"
    );
    // A move with no drag changes nothing.
    let _ = app.update(Message::ComposerResizeMove(100.0));
    assert_eq!(app.composer_h, Some(400.0));
    // The box and the overlay draw while dragging.
    let _ = app.update(Message::ComposerResizeStart);
    assert!(composer::drag_overlay(&app).is_some());
    let _ = app.view(iced::window::Id::unique());
    let _ = app.update(Message::ComposerResizeReset);
    assert_eq!(app.composer_h, None);
    assert!(composer::drag_overlay(&app).is_none());
}

#[test]
fn composer_height_limits() {
    assert_eq!(composer::clamp_height(5.0, 900.0), composer::BOX_MIN_H);
    assert_eq!(composer::clamp_height(9999.0, 2000.0), composer::BOX_MAX_H);
    assert_eq!(composer::clamp_height(9999.0, 600.0), 300.0);
    assert_eq!(composer::clamp_height(f32::NAN, 600.0), composer::BOX_MIN_H);
    // Still usable in a tiny window.
    assert_eq!(composer::clamp_height(200.0, 40.0), composer::BOX_MIN_H);
    assert_eq!(composer::auto_height(0), 30.0);
    assert_eq!(composer::auto_height(50), 130.0);
}

#[test]
fn a_dialog_never_reaches_past_the_window_so_its_footer_stays_visible() {
    use crate::ui::{modal_height, MODAL_MARGIN_Y, MODAL_MIN_H};
    for win_h in (300..=1600).step_by(20) {
        for cap in [520.0, 580.0, 640.0, 700.0, 720.0, 760.0] {
            let h = modal_height(win_h as f32, cap);
            assert!(h <= cap);
            assert!(
                h + MODAL_MARGIN_Y <= win_h as f32 || h == MODAL_MIN_H,
                "win {win_h} cap {cap} -> {h}"
            );
        }
    }
}

#[test]
fn agent_rows_and_detail_draw_with_and_without_skip() {
    let mut app = app_with_floor();
    let id = app.floor.as_ref().unwrap().agents[0].id.clone();
    for skip in [true, false] {
        if let Some(a) = app
            .floor
            .as_mut()
            .unwrap()
            .agents
            .iter_mut()
            .find(|a| a.id == id)
        {
            a.skip_effective = skip;
            a.skip_launched = Some(skip);
        }
        let a = app.agent(&id).unwrap().clone();
        // The icon exists only for an agent that skips permissions; no words either way.
        assert_eq!(crate::screens::skip::skip_badge(&app, &a).is_some(), skip);
        let _ = app.update(Message::SelectAgent(id.clone()));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::OpenDetail(id.clone()));
        let _ = app.view(iced::window::Id::unique());
        let _ = app.update(Message::Nav(Screen::Agents));
    }
}
