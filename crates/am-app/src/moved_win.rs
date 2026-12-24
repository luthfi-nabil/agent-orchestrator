//! Reduced floor window state, messages, screen clamping, and `app.json` geometry persistence
//! (M24b Step 2, plan-m24b.md §5.1–§5.2; criteria M24b.4a, M24b.7a, M24b.7c).

use std::path::Path;

use am_core::appstate::{lock_app_json, AppState, MovedWinPlace};
use iced::widget::pane_grid;

use crate::app::{DetailTab, PaneKind, Screen, TabKey, TermFindState};
use crate::composer::ComposerMsg;
use crate::model::FloorId;
use crate::win;
use crate::winstate;

/// Minimum and default dimensions for a reduced floor window (no sidebar, no tab bar).
/// Matches mockup State 4 narrow width (460 px).
pub const MOVED_MIN_W: f32 = 460.0;
pub const MOVED_MIN_H: f32 = 420.0;
pub const MOVED_DEFAULT_W: f32 = 1040.0;
pub const MOVED_DEFAULT_H: f32 = 760.0;
/// Width below which the compact agent list hides the "Provider · Model" column (State 4).
pub const MOVED_NARROW_W: f32 = 620.0;
/// Debounce ticks (~530 ms at 66 ms/tick) before writing geometry changes to `app.json`.
pub const SAVE_AFTER_TICKS: u32 = 8;
/// Duration of the accent highlight on a rejoined tab (State 6).
pub const REJOIN_HIGHLIGHT_SECS: u64 = 2;

/// Window-local modal inside a moved floor window (close-folder, sleep, and handoff dialogs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovedModal {
    CloseTab,
    CloseRecording,
    SleepConfirm { agent: String, provider: String },
    HandoffLead(Box<crate::handoff::LeadHandoffModal>),
    HandoffWorker(Box<crate::handoff::WorkerHandoffModal>),
    StartHandedOffConfirm(crate::handoff::HandedOffStartConfirm),
}

/// Target chosen from the floor window's "Open in main window ▸" menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenInMainTarget {
    Screen(Screen),
    DetailTab {
        agent: String,
        tab: DetailTab,
    },
    /// M25: Focus main on this floor and open `Screen::Prds` (or specific `PRD-N`).
    Prd(Option<String>),
    /// M25: Focus main on this floor, open `Screen::Prds`, and open Create PRD modal.
    PrdCreate,
}

/// Messages originating inside a specific moved floor window.
#[derive(Debug, Clone)]
pub enum FloorWinMsg {
    /// The pinned names / header / body of this window's list moved (M27 F6).
    AgentsScroll(crate::agents_scroll::AgentsScrollMsg),
    SelectAgent(String),
    PaneResized(pane_grid::ResizeEvent),
    MoveBack,
    ToggleOpenInMain,
    CloseOpenInMain,
    OpenInMain(OpenInMainTarget),
    StartFresh(String),
    Restore(String),
    Restart(String),
    SleepAgent(String),
    SleepConfirmGo,
    WakeAgent(String),
    StartAllAgents,
    OpenHandoffLead,
    OpenHandoffWorker(String),
    StartHandedOffAsk(String),
    StartHandedOffConfirmGo,
    Handoff(crate::handoff::HandoffMsg),
    QueuePauseToggle(String),
    PopOut(String),
    TermKey(Vec<u8>),
    TermFocus(bool),
    TermResized {
        cols: u16,
        rows: u16,
    },
    TermPaste,
    TermPasteText(Option<String>),
    TermCopy(String),
    TermFindOpen,
    TermFindClose,
    TermFindQuery(String),
    TermFindStep(bool),
    Composer(String, ComposerMsg),
    ComposerResizeStart,
    ComposerResizeMove(f32),
    ComposerResizeReset,
    CloseModal,
    CloseTabConfirmed,
    CloseRecordingStop,
    Maximized(bool),
}

/// Runtime UI state of one folder currently shown in its own reduced floor window.
pub struct MovedFloorWin {
    pub win: iced::window::Id,
    pub tab_key: TabKey,
    pub floor: FloorId,
    /// Selected agent in THIS floor window (completely independent of `App::selected`).
    pub selected: Option<String>,
    /// Own split pane (List + Terminal) so resizing panes in Window B never alters Window A.
    pub panes: pane_grid::State<PaneKind>,
    pub term_focused: bool,
    pub term_grid: (u16, u16),
    pub term_find: TermFindState,
    pub open_in_main_open: bool,
    pub modal: Option<MovedModal>,
    /// Window size and persisted geometry (clamped via `winstate` / `win::monitors`).
    pub win_size: iced::Size,
    pub window_w: f32,
    pub place: MovedWinPlace,
    pub(crate) normal_size: (f32, f32),
    pub place_dirty: Option<u32>,
    /// Composer height drag scoped to this window.
    pub composer_drag: Option<(Option<f32>, f32)>,
    /// False while opened hidden waiting for HWND to apply `WDA_EXCLUDEFROMCAPTURE` (S12).
    pub shown: bool,
    /// Scroll state of this window's Agents list (own offsets, own widget ids; M27 F6).
    pub scroll: crate::agents_scroll::AgentsScrollState,
}

impl MovedFloorWin {
    pub fn build_panes() -> pane_grid::State<PaneKind> {
        pane_grid::State::with_configuration(pane_grid::Configuration::Split {
            axis: pane_grid::Axis::Horizontal,
            ratio: 0.35,
            a: Box::new(pane_grid::Configuration::Pane(PaneKind::List)),
            b: Box::new(pane_grid::Configuration::Pane(PaneKind::Terminal)),
        })
    }

    pub fn new(
        win: iced::window::Id,
        tab_key: TabKey,
        floor: FloorId,
        selected: Option<String>,
        place: MovedWinPlace,
        shown: bool,
    ) -> Self {
        Self {
            win,
            tab_key,
            floor,
            selected,
            panes: Self::build_panes(),
            term_focused: false,
            term_grid: (120, 32),
            term_find: TermFindState::default(),
            open_in_main_open: false,
            modal: None,
            win_size: iced::Size::new(place.w, place.h),
            window_w: place.w,
            normal_size: (place.w, place.h),
            place,
            place_dirty: None,
            composer_drag: None,
            shown,
            scroll: crate::agents_scroll::AgentsScrollState::for_window(tab_key),
        }
    }
}

fn title_strip_visible_on_rect(x: f32, y: f32, w: f32, r: win::Rect) -> bool {
    let (rx, ry, rw, rh) = r;
    if rw <= 0 || rh <= 0 {
        return false;
    }
    let visible_w = (x + w).min((rx + rw) as f32) - x.max(rx as f32);
    let visible_h = (y + 60.0).min((ry + rh) as f32) - y.max(ry as f32);
    visible_w >= 100.0 && visible_h >= 40.0
}

fn monitors_union(monitors: &[win::Rect]) -> Option<winstate::Screen> {
    let mut iter = monitors
        .iter()
        .copied()
        .filter(|(_, _, w, h)| *w > 0 && *h > 0);
    let (x0, y0, w0, h0) = iter.next()?;
    let mut min_x = x0;
    let mut min_y = y0;
    let mut max_x = x0 + w0;
    let mut max_y = y0 + h0;
    for (x, y, w, h) in iter {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x + w);
        max_y = max_y.max(y + h);
    }
    Some((min_x, min_y, max_x - min_x, max_y - min_y))
}

/// Clamp saved moved-window size & position to connected monitors / virtual screen.
pub fn fit_moved_window(
    saved: Option<MovedWinPlace>,
    monitors: &[win::Rect],
    vscreen: Option<winstate::Screen>,
) -> MovedWinPlace {
    let mut place = saved.unwrap_or(MovedWinPlace {
        w: MOVED_DEFAULT_W,
        h: MOVED_DEFAULT_H,
        x: None,
        y: None,
        maximized: false,
    });
    if !place.w.is_finite() || !place.h.is_finite() || place.w <= 0.0 || place.h <= 0.0 {
        place.w = MOVED_DEFAULT_W;
        place.h = MOVED_DEFAULT_H;
    }
    place.w = place.w.max(MOVED_MIN_W);
    place.h = place.h.max(MOVED_MIN_H);

    let bounds = vscreen.or_else(|| monitors_union(monitors));
    if let Some((_, _, sw, sh)) = bounds {
        if sw > 0 && sh > 0 {
            place.w = place.w.min((sw as f32).max(MOVED_MIN_W));
            place.h = place.h.min((sh as f32).max(MOVED_MIN_H));
        }
    }

    let pos_ok = match (place.x, place.y) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
            if !monitors.is_empty() {
                monitors
                    .iter()
                    .any(|&r| title_strip_visible_on_rect(x, y, place.w, r))
            } else if let Some(vs) = vscreen {
                title_strip_visible_on_rect(x, y, place.w, vs)
            } else {
                true
            }
        }
        _ => false,
    };
    if !pos_ok {
        place.x = None;
        place.y = None;
    }
    place
}

/// Load a folder's remembered moved-window placement from `app.json`.
pub fn load_moved_place(path: &Path, folder: &str) -> Option<MovedWinPlace> {
    AppState::load(path)
        .ok()
        .and_then(|st| st.moved_window_for(folder))
}

/// Persist a folder's moved-window placement into `app.json` under `lock_app_json()`.
pub fn save_moved_place(path: &Path, folder: &str, place: MovedWinPlace) -> Result<(), String> {
    let _app_json = lock_app_json();
    let mut st = AppState::load(path).map_err(|e| e.to_string())?;
    st.set_moved_window(folder, place);
    st.save(path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_moved_window_clamps_minimums_maximums_and_drops_offscreen_on_unplugged_or_l_shaped_monitors(
    ) {
        let primary = (0, 0, 1920, 1080);

        // Default when None or non-finite.
        let def = fit_moved_window(None, &[primary], Some(primary));
        assert_eq!(def.w, MOVED_DEFAULT_W);
        assert_eq!(def.h, MOVED_DEFAULT_H);
        assert_eq!((def.x, def.y), (None, None));

        // Clamps minimums.
        let small = fit_moved_window(
            Some(MovedWinPlace {
                w: 200.0,
                h: 180.0,
                x: Some(40.0),
                y: Some(40.0),
                maximized: false,
            }),
            &[primary],
            Some(primary),
        );
        assert_eq!((small.w, small.h), (MOVED_MIN_W, MOVED_MIN_H));
        assert_eq!((small.x, small.y), (Some(40.0), Some(40.0)));

        // Clamps maximums to screen size.
        let huge = fit_moved_window(
            Some(MovedWinPlace {
                w: 5000.0,
                h: 4000.0,
                x: Some(0.0),
                y: Some(0.0),
                maximized: true,
            }),
            &[primary],
            Some(primary),
        );
        assert_eq!((huge.w, huge.h), (1920.0, 1080.0));
        assert!(huge.maximized);

        // Unplugged right-hand monitor: position becomes None (Centered).
        let unplugged = fit_moved_window(
            Some(MovedWinPlace {
                w: 900.0,
                h: 700.0,
                x: Some(2200.0),
                y: Some(120.0),
                maximized: false,
            }),
            &[primary],
            Some(primary),
        );
        assert_eq!((unplugged.x, unplugged.y), (None, None));

        // L-shaped dual monitors: top-right quadrant (1920..3840, 0..1080) is empty even though
        // the virtual screen bounding box covers (0, 0, 3840, 2160).
        let m1 = (0, 0, 1920, 1080);
        let m2 = (1920, 1080, 1920, 1080);
        let vscreen = Some((0, 0, 3840, 2160));
        let dead_corner = fit_moved_window(
            Some(MovedWinPlace {
                w: 800.0,
                h: 600.0,
                x: Some(2100.0),
                y: Some(100.0),
                maximized: false,
            }),
            &[m1, m2],
            vscreen,
        );
        assert_eq!(
            (dead_corner.x, dead_corner.y),
            (None, None),
            "empty quadrant in L-shaped monitor layout must reset to Centered"
        );

        // Valid spot on second monitor is preserved.
        let on_m2 = fit_moved_window(
            Some(MovedWinPlace {
                w: 800.0,
                h: 600.0,
                x: Some(2000.0),
                y: Some(1150.0),
                maximized: false,
            }),
            &[m1, m2],
            vscreen,
        );
        assert_eq!((on_m2.x, on_m2.y), (Some(2000.0), Some(1150.0)));
    }

    #[test]
    fn save_and_load_moved_place_roundtrip_preserves_other_app_json_keys() {
        let dir = std::env::temp_dir().join(format!(
            "am-m24b-place-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.json");
        std::fs::write(
            &path,
            r#"{
  "tabs": ["D:\\Proj\\Alpha"],
  "active": "D:\\Proj\\Alpha",
  "overlay": { "x": 100, "y": 200 },
  "customKey": "keep-me"
}"#,
        )
        .unwrap();

        let place = MovedWinPlace {
            w: 980.0,
            h: 720.0,
            x: Some(140.0),
            y: Some(80.0),
            maximized: false,
        };
        save_moved_place(&path, r"D:\Proj\Alpha", place).unwrap();

        // Matches across Windows path spellings via same_folder.
        assert_eq!(load_moved_place(&path, "d:/proj/alpha/"), Some(place));

        let st = AppState::load(&path).unwrap();
        assert_eq!(st.tabs, vec![r"D:\Proj\Alpha"]);
        assert_eq!(st.active.as_deref(), Some(r"D:\Proj\Alpha"));
        assert_eq!(
            st.extra.get("customKey").and_then(|v| v.as_str()),
            Some("keep-me")
        );
        assert!(st.extra.contains_key("overlay"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
