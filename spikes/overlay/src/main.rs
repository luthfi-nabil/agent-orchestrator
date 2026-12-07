//! M11-F01 spike: two windows on Iced 0.14 `daemon`. Throw-away.
//! `spike-overlay --auto` runs the scripted measurements and writes `spike-results.txt`.
//! Without `--auto` it is an interactive playground (buttons in the main window).
use iced::widget::{button, column, container, mouse_area, row, text, Space};
use iced::window::{self, Level, Position, Settings};
use iced::{time, Color, Element, Length, Point, Size, Subscription, Task, Theme};
use std::time::{Duration, Instant};

mod win;

const OV_POS: (f32, f32) = (300.0, 300.0);
const OV_SIZE: (f32, f32) = (320.0, 200.0);

fn main() -> iced::Result {
    if std::env::args().any(|a| a == "--plain") {
        // Stand-in "other app": a plain solid window the spike owns.
        return iced::application(|| (), |_: &mut (), _: ()| {}, other_view)
        .title(|_: &()| "SpikeOther".to_string())
        .window(Settings { size: Size::new(400.0, 300.0), position: Position::Specific(Point::new(900.0, 100.0)), ..Settings::default() })
        .run();
    }
    iced::daemon(boot, update, view)
        .title(|s: &State, id| if id == s.main { "Spike main".to_string() } else { "Spike overlay".to_string() })
        .theme(|_: &State, _| Theme::Dark)
        .style(|_: &State, _| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: Color::WHITE })
        .subscription(subscription)
        .run()
}

#[derive(Debug, Clone)]
enum Msg {
    Opened(window::Id),
    MainHwnd(u64),
    OvHwnd(u64),
    Tick(Instant),
    Frame(Instant),
    Closed(window::Id),
    OpenOverlay,
    CloseOverlay,
    ToggleHide,
    ToggleSolid,
    TogglePass,
    Opacity(f32),
    MainClick,
    OvClick,
    OvDrag,
    OvResize,
    Fullscreen(bool),
    OvShown,
}

struct State {
    main: window::Id,
    overlay: Option<window::Id>,
    main_hwnd: isize,
    ov_hwnd: isize,
    opacity: f32,
    solid: bool,
    hidden: bool,
    pass: bool,
    noact: bool,
    main_clicks: u32,
    ov_clicks: u32,
    counter: u64,
    auto: bool,
    step: u32,
    step_at: Instant,
    start: Instant,
    frames: u64,
    last_frame: Option<Instant>,
    max_gap: Duration,
    other: isize,
    child: Option<std::process::Child>,
    pre: (u32, u32),
    frames_on: bool,
    hold: Option<bool>,
    reapplied: u32,
    log: Vec<String>,
    shots: String,
    perf0: Option<(u64, f64, Instant)>,
}

fn boot() -> (State, Task<Msg>) {
    let auto = std::env::args().any(|a| a == "--auto" || a == "--hold" || a == "--dragtest");
    let (main, open) = window::open(Settings {
        size: Size::new(700.0, 500.0),
        position: Position::Specific(Point::new(100.0, 100.0)),
        ..Settings::default()
    });
    let shots = std::env::var("SPIKE_SHOTS").unwrap_or_else(|_| ".".into());
    let st = State {
        main, overlay: None, main_hwnd: 0, ov_hwnd: 0, opacity: 0.5, solid: false, hidden: false,
        pass: false, noact: false, main_clicks: 0, ov_clicks: 0, counter: 0, auto, step: 0,
        step_at: Instant::now(), start: Instant::now(), frames: 0, last_frame: None,
        max_gap: Duration::ZERO, other: 0, child: None, pre: (0, 0), frames_on: true, reapplied: 0, hold: std::env::args().skip_while(|a| a != "--hold").nth(1).map(|v| v == "hidden"), log: vec![], shots, perf0: None,
    };
    (st, open.map(Msg::Opened))
}

fn ov_settings(visible: bool) -> Settings {
    Settings {
        visible,
        size: Size::new(OV_SIZE.0, OV_SIZE.1),
        position: Position::Specific(Point::new(OV_POS.0, OV_POS.1)),
        transparent: true,
        decorations: false,
        level: Level::AlwaysOnTop,
        resizable: true,
        min_size: Some(Size::new(200.0, 120.0)),
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific { skip_taskbar: true, ..Default::default() },
        ..Settings::default()
    }
}

fn subscription(s: &State) -> Subscription<Msg> {
    let mut subs = vec![window::close_events().map(Msg::Closed)];
    if s.auto { subs.push(time::every(Duration::from_millis(100)).map(Msg::Tick)); }
    if s.frames_on { subs.push(window::frames().map(Msg::Frame)); }
    Subscription::batch(subs)
}

impl State {
    fn say(&mut self, l: impl Into<String>) {
        let l = format!("[{:6.2}s] {}", self.start.elapsed().as_secs_f32(), l.into());
        println!("{l}");
        self.log.push(l);
    }
    fn next(&mut self) { self.step += 1; self.step_at = Instant::now(); }
    fn after(&self, ms: u64) -> bool { self.step_at.elapsed() >= Duration::from_millis(ms) }
    fn sample(&mut self, label: &str) {
        let r = win::rect(self.ov_hwnd);
        let pts = [("bg", 20, r.3 - r.1 - 40), ("bar", 40, 62), ("edge-out", -15, 60)];
        let mut out = String::new();
        for (n, dx, dy) in pts {
            let (x, y) = (r.0 + dx, r.1 + dy);
            let c = win::pixel(x, y);
            out += &format!(" {n}({x},{y})=#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
        }
        self.say(format!("SAMPLE {label}: rect={r:?}{out}"));
    }
    fn perf_start(&mut self) { self.perf0 = Some((self.frames, win::cpu_seconds(), Instant::now())); }
    fn perf_end(&mut self, label: &str) {
        if let Some((f0, c0, t0)) = self.perf0.take() {
            let wall = t0.elapsed().as_secs_f64();
            let cpu = win::cpu_seconds() - c0;
            let fr = self.frames - f0;
            self.say(format!("PERF {label}: wall={wall:.2}s frames={fr} ({:.1}/s) cpu={:.0} ms ({:.1}% of one core) -> {:.2} ms cpu/frame",
                fr as f64 / wall, cpu * 1000.0, cpu / wall * 100.0, if fr > 0 { cpu * 1000.0 / fr as f64 } else { 0.0 }));
        }
    }
    fn ov_task_open(&mut self, visible: bool) -> Task<Msg> {
        let (id, t) = window::open(ov_settings(visible));
        self.overlay = Some(id);
        t.map(Msg::Opened)
    }
}

fn update(s: &mut State, m: Msg) -> Task<Msg> {
    match m {
        Msg::Opened(id) => {
            if id == s.main { return window::raw_id::<Msg>(id).map(Msg::MainHwnd); }
            if Some(id) == s.overlay { return window::raw_id::<Msg>(id).map(Msg::OvHwnd); }
        }
        Msg::MainHwnd(h) => { s.main_hwnd = h as isize; }
        Msg::OvHwnd(h) => {
            s.ov_hwnd = h as isize;
            let fg = win::foreground();
            s.say(format!("overlay created hwnd={h:#x}; foreground at that moment={fg:#x}; fg_is_overlay={}", fg == s.ov_hwnd));
            if s.hidden { win::set_affinity(s.ov_hwnd, true); }
            if s.noact { return window::set_mode::<Msg>(s.overlay.unwrap(), window::Mode::Windowed).map(|_| Msg::OvShown); }
        }
        Msg::OvShown => { if s.noact { win::set_noactivate(s.ov_hwnd); } }
        Msg::Closed(id) => { if Some(id) == s.overlay { s.overlay = None; s.ov_hwnd = 0; } }
        Msg::Frame(now) => {
            s.frames += 1;
            if let Some(l) = s.last_frame { s.max_gap = s.max_gap.max(now - l); }
            s.last_frame = Some(now);
            s.counter += 1;
        }
        Msg::OpenOverlay => { if s.overlay.is_none() { return s.ov_task_open(true); } }
        Msg::CloseOverlay => { if let Some(id) = s.overlay { return window::close(id); } }
        Msg::ToggleHide => { s.hidden = !s.hidden; if s.ov_hwnd != 0 { win::set_affinity(s.ov_hwnd, s.hidden); } }
        Msg::ToggleSolid => s.solid = !s.solid,
        Msg::TogglePass => {
            s.pass = !s.pass;
            if let Some(id) = s.overlay {
                return if s.pass { window::enable_mouse_passthrough(id) } else { window::disable_mouse_passthrough(id) };
            }
        }
        Msg::Opacity(o) => s.opacity = o,
        Msg::MainClick => s.main_clicks += 1,
        Msg::OvClick => s.ov_clicks += 1,
        Msg::OvDrag => { s.ov_clicks += 1; if let Some(id) = s.overlay { return window::drag(id); } }
        Msg::OvResize => { if let Some(id) = s.overlay { return window::drag_resize(id, window::Direction::SouthEast); } }
        Msg::Fullscreen(on) => return window::set_mode(s.main, if on { window::Mode::Fullscreen } else { window::Mode::Windowed }),
        Msg::Tick(_) => {
            if s.noact && s.ov_hwnd != 0 && win::exstyle(s.ov_hwnd) & 0x0800_0000 == 0 { win::set_noactivate(s.ov_hwnd); s.reapplied += 1; }
            return if s.hold.is_some() { hold_step(s) } else if std::env::args().any(|a| a == "--dragtest") { drag_step(s) } else { auto_step(s) };
        }
    }
    Task::none()
}

fn drag_step(s: &mut State) -> Task<Msg> {
    match s.step {
        0 => { if s.after(1500) { win::focus(s.main_hwnd); s.next(); return s.ov_task_open(true); } }
        1 => {
            if s.after(1500) {
                let r = win::rect(s.ov_hwnd);
                s.say(format!("[dragtest] before drag rect={r:?}"));
                s.pre = (s.ov_clicks, s.main_clicks);
                win::drag_mouse(r.0 + 30, r.1 + 120, 120, 80);
                s.next();
            }
        }
        2 => {
            if s.after(1200) {
                s.say(format!("[dragtest] after drag (+120,+80 asked) rect={:?} presses +{}", win::rect(s.ov_hwnd), s.ov_clicks - s.pre.0));
                let r = win::rect(s.ov_hwnd);
                s.say(format!("[dragtest] before resize rect={r:?}"));
                win::drag_mouse(r.2 - 24, r.3 - 24, 100, 60);
                s.next();
            }
        }
        3 => {
            if s.after(1200) {
                s.say(format!("[dragtest] after resize (+100,+60 asked) rect={:?}", win::rect(s.ov_hwnd)));
                s.say(format!("[dragtest] fg is main={}", win::foreground() == s.main_hwnd));
                s.next();
                return window::enable_mouse_passthrough(s.overlay.unwrap());
            }
        }
        4 => { if s.after(600) { s.next(); return window::disable_mouse_passthrough(s.overlay.unwrap()); } }
        5 => {
            if s.after(800) {
                let r = win::rect(s.ov_hwnd);
                s.say(format!("[dragtest] after lock+unlock: exstyle={:#x} before drag rect={r:?}", win::exstyle(s.ov_hwnd)));
                s.pre = (s.ov_clicks, s.main_clicks);
                win::drag_mouse(r.0 + 30, r.1 + 120, -60, -40);
                s.next();
            }
        }
        6 => {
            if s.after(1200) {
                s.say(format!("[dragtest] after lock+unlock drag (-60,-40 asked) rect={:?} presses +{}", win::rect(s.ov_hwnd), s.ov_clicks - s.pre.0));
                return iced::exit();
            }
        }
        _ => {}
    }
    Task::none()
}

fn hold_step(s: &mut State) -> Task<Msg> {
    let hide = s.hold.unwrap();
    match s.step {
        0 => { if s.after(1500) { win::focus(s.main_hwnd); s.noact = true; s.hidden = hide; s.next(); return s.ov_task_open(false); } }
        1 => { if s.after(25000) { s.say("hold done"); return iced::exit(); } }
        _ => {}
    }
    Task::none()
}

fn auto_step(s: &mut State) -> Task<Msg> {
    let shots = s.shots.clone();
    match s.step {
        0 => {
            if s.after(1500) {
                win::focus(s.main_hwnd);
                s.say(format!("monitors={} main dpi scale={:.2} {}", win::monitors(), win::dpi(s.main_hwnd), win::build()));
                s.child = win::spawn_other();
                s.next();
            }
        }
        1 => {
            if s.after(2000) {
                s.other = win::find_window("SpikeOther");
                win::focus(s.other);
                std::thread::sleep(Duration::from_millis(300));
                s.say(format!("other app hwnd={:#x}; fg is other={}", s.other, win::foreground() == s.other));
                s.next();
                return s.ov_task_open(true);
            }
        }
        2 => {
            if s.after(1500) {
                let h = s.ov_hwnd;
                s.say(format!("PLAIN OPEN (visible at creation): exstyle={:#x} visible={} rect={:?} fg_is_overlay={} fg_is_other={}",
                    win::exstyle(h), win::visible(h), win::rect(h), win::foreground() == h, win::foreground() == s.other));
                let tb = win::taskbar_buttons("Spike");
                s.say(format!("taskbar (skip_taskbar=true), buttons containing 'Spike': {tb}"));
                win::focus(s.main_hwnd);
                s.next();
            }
        }
        3 => {
            if s.after(800) {
                s.sample("transparent50, not hidden");
                let r = win::rect(s.ov_hwnd);
                win::shot(&format!("{shots}/shot-1-visible.png"), r.0 - 40, r.1 - 40, 400, 280);
                s.next();
            }
        }
        4 => {
            s.hidden = true;
            let ok = win::set_affinity(s.ov_hwnd, true);
            s.say(format!("SetWindowDisplayAffinity(EXCLUDEFROMCAPTURE) on the transparent overlay -> ok={ok} readback={:#x} err={}", win::get_affinity(s.ov_hwnd), win::last_error()));
            s.next();
        }
        5 => {
            if s.after(1000) {
                s.sample("transparent50 + hidden");
                let r = win::rect(s.ov_hwnd);
                win::shot(&format!("{shots}/shot-2-hidden-transparent.png"), r.0 - 40, r.1 - 40, 400, 280);
                s.solid = true;
                s.next();
            }
        }
        6 => {
            if s.after(1000) {
                s.sample("solid + hidden");
                s.hidden = false;
                win::set_affinity(s.ov_hwnd, false);
                s.next();
            }
        }
        7 => { if s.after(1000) { s.sample("solid + not hidden"); s.solid = false; s.next(); } }
        8 => { if s.after(600) { s.sample("transparent50 + not hidden (again)"); s.opacity = 0.2; s.next(); } }
        9 => { if s.after(600) { s.sample("opacity 0.2"); s.opacity = 0.85; s.next(); } }
        10 => { if s.after(600) { s.sample("opacity 0.85"); s.opacity = 0.5; s.next(); } }
        11 => {
            if s.after(300) {
                let r = win::rect(s.ov_hwnd);
                let (x, y) = (r.0 + 30, r.1 + 120);
                let w = win::window_from_point(x, y);
                s.say(format!("WindowFromPoint(unlocked): overlay={} main={}", w == s.ov_hwnd, w == s.main_hwnd));
                s.pre = (s.ov_clicks, s.main_clicks);
                win::click(x, y);
                s.next();
            }
        }
        12 => {
            if s.after(500) {
                s.say(format!("click, unlocked: overlay presses +{} main clicks +{}", s.ov_clicks - s.pre.0, s.main_clicks - s.pre.1));
                s.pass = true;
                s.next();
                return window::enable_mouse_passthrough(s.overlay.unwrap());
            }
        }
        13 => {
            if s.after(500) {
                let r = win::rect(s.ov_hwnd);
                let (x, y) = (r.0 + 30, r.1 + 120);
                let w = win::window_from_point(x, y);
                s.say(format!("WindowFromPoint(locked): overlay={} main={} exstyle={:#x}", w == s.ov_hwnd, w == s.main_hwnd, win::exstyle(s.ov_hwnd)));
                s.pre = (s.ov_clicks, s.main_clicks);
                win::click(r.2 + 60, r.1 + 120);
                std::thread::sleep(Duration::from_millis(400));
                s.say(format!("CONTROL click on main beside the overlay: main clicks +{}", s.main_clicks - s.pre.1));
                win::click(x, y);
                s.next();
            }
        }
        14 => {
            if s.after(500) {
                s.say(format!("click, LOCKED: overlay presses +{} main clicks +{}", s.ov_clicks - s.pre.0, s.main_clicks - s.pre.1));
                s.pass = false;
                s.next();
                return window::disable_mouse_passthrough(s.overlay.unwrap());
            }
        }
        15 => {
            if s.after(600) {
                let r = win::rect(s.ov_hwnd);
                let w = win::window_from_point(r.0 + 30, r.1 + 120);
                s.say(format!("before drag: rect={r:?} exstyle={:#x} WindowFromPoint overlay={} (after disabling pass-through)", win::exstyle(s.ov_hwnd), w == s.ov_hwnd));
                s.pre = (s.ov_clicks, s.main_clicks);
                win::drag_mouse(r.0 + 30, r.1 + 120, 120, 80);
                s.next();
            }
        }
        16 => {
            if s.after(1200) {
                s.say(format!("after body drag (+120,+80 requested): rect={:?} overlay presses +{}", win::rect(s.ov_hwnd), s.ov_clicks - s.pre.0));
                s.next();
            }
        }
        17 => {
            let r = win::rect(s.ov_hwnd);
            s.say(format!("before resize: rect={r:?}"));
            let g = (12.0 * win::dpi(s.ov_hwnd)) as i32;
            win::drag_mouse(r.2 - g, r.3 - g, 100, 60);
            s.next();
        }
        18 => {
            if s.after(1200) {
                s.say(format!("after grip resize (+100,+60 requested): rect={:?}", win::rect(s.ov_hwnd)));
                s.next();
            }
        }
        19 => {
            let id = s.overlay.unwrap();
            s.next();
            return window::close::<Msg>(id);
        }
        20 => {
            if s.after(800) {
                win::focus(s.other);
                std::thread::sleep(Duration::from_millis(300));
                s.say(format!("STEALTH OPEN (created hidden, WS_EX_NOACTIVATE + affinity set, then shown); fg before is other={}", win::foreground() == s.other));
                s.noact = true;
                s.hidden = true;
                s.next();
                return s.ov_task_open(false);
            }
        }
        21 => {
            if s.after(1500) {
                let fg = win::foreground();
                s.say(format!("after stealth open: fg is other={} fg is overlay={} visible={} exstyle={:#x} affinity={:#x}", fg == s.other, fg == s.ov_hwnd, win::visible(s.ov_hwnd), win::exstyle(s.ov_hwnd), win::get_affinity(s.ov_hwnd)));
                s.next();
            }
        }
        22 => {
            if s.after(1000) {
                let fg = win::foreground();
                s.say(format!("after 1 s of redraws every frame: fg is other={} fg is overlay={}", fg == s.other, fg == s.ov_hwnd));
                let r = win::rect(s.ov_hwnd);
                s.pre = (s.ov_clicks, s.main_clicks);
                win::click(r.0 + 30, r.1 + 120);
                s.next();
            }
        }
        23 => {
            if s.after(600) {
                let fg = win::foreground();
                s.say(format!("after a click ON the NOACTIVATE overlay: fg is other={} fg is overlay={} (overlay got press +{})", fg == s.other, fg == s.ov_hwnd, s.ov_clicks - s.pre.0));
                s.hidden = false;
                win::set_affinity(s.ov_hwnd, false);
                win::focus(s.main_hwnd);
                s.say("main -> borderless Fullscreen; overlay must stay above");
                s.next();
                return window::set_mode(s.main, window::Mode::Fullscreen);
            }
        }
        24 => {
            if s.after(1500) {
                s.sample("over borderless fullscreen main");
                s.next();
                return window::set_mode(s.main, window::Mode::Windowed);
            }
        }
        25 => {
            if s.after(1200) {
                win::move_to(s.ov_hwnd, 2700, 1000);
                s.next();
            }
        }
        26 => {
            if s.after(1500) {
                let r = win::rect(s.ov_hwnd);
                s.say(format!("moved to screen 3 (x=2560, 1600x900): rect={r:?} dpi scale={:.2} size={}x{}", win::dpi(s.ov_hwnd), r.2 - r.0, r.3 - r.1));
                s.sample("on screen 3");
                win::move_to(s.ov_hwnd, -900, 300);
                s.next();
            }
        }
        27 => {
            if s.after(1500) {
                let r = win::rect(s.ov_hwnd);
                s.say(format!("moved to screen 1 (x=-1080, portrait 1080x1920): rect={r:?} dpi scale={:.2} size={}x{}", win::dpi(s.ov_hwnd), r.2 - r.0, r.3 - r.1));
                s.sample("on screen 1");
                win::move_to(s.ov_hwnd, 300, 300);
                s.next();
            }
        }
        28 => { if s.after(1500) { s.perf_start(); s.next(); } }
        29 => {
            if s.after(6000) {
                s.perf_end("overlay open (transparent) + main, both redrawing every frame");
                s.next();
                return window::close::<Msg>(s.overlay.unwrap());
            }
        }
        30 => { if s.after(1500) { s.perf_start(); s.next(); } }
        31 => {
            if s.after(6000) {
                s.perf_end("main only, redrawing every frame");
                s.frames_on = false;
                s.next();
                return s.ov_task_open(true);
            }
        }
        32 => { if s.after(2500) { s.perf_start(); s.next(); } }
        33 => {
            if s.after(6000) {
                s.perf_end("IDLE (no frame subscription), overlay open + main");
                s.next();
                return window::close::<Msg>(s.overlay.unwrap());
            }
        }
        34 => { if s.after(1500) { s.perf_start(); s.next(); } }
        35 => {
            if s.after(6000) {
                s.perf_end("IDLE, main only");
                s.say(format!("NOACTIVATE had to be re-applied {} times by the tick check", s.reapplied));
                if let Some(c) = s.child.as_mut() { let _ = c.kill(); }
                let _ = std::fs::write("spike-results.txt", s.log.join("\n"));
                return iced::exit();
            }
        }
        _ => {}
    }
    Task::none()
}

fn view(s: &State, id: window::Id) -> Element<'_, Msg> {
    if Some(id) == s.overlay { return overlay_view(s); }
    let bar = row![
        button("Open overlay").on_press(Msg::OpenOverlay),
        button("Close overlay").on_press(Msg::CloseOverlay),
        button(if s.hidden { "Hidden: ON" } else { "Hidden: off" }).on_press(Msg::ToggleHide),
        button(if s.solid { "Solid" } else { "See-through" }).on_press(Msg::ToggleSolid),
        button(if s.pass { "Locked" } else { "Unlocked" }).on_press(Msg::TogglePass),
        button("-").on_press(Msg::Opacity((s.opacity - 0.1).max(0.1))),
        button("+").on_press(Msg::Opacity((s.opacity + 0.1).min(1.0))),
        button("Fullscreen").on_press(Msg::Fullscreen(true)),
        button("Windowed").on_press(Msg::Fullscreen(false)),
    ].spacing(6);
    let body = column![
        bar,
        text(format!("opacity {:.0}%  main clicks {}  overlay presses {}  frames {}", s.opacity * 100.0, s.main_clicks, s.ov_clicks, s.frames)).size(16),
    ].spacing(10).padding(12);
    mouse_area(
        container(body).width(Length::Fill).height(Length::Fill)
            .style(|_| container::Style::default().background(Color::from_rgb(0.1, 0.2, 0.7))),
    ).on_press(Msg::MainClick).into()
}

fn overlay_view(s: &State) -> Element<'_, Msg> {
    let a = if s.solid { 1.0 } else { s.opacity };
    let inner = column![
        text(format!("Topic line  #{}", s.counter)).size(18).color(Color::WHITE),
        container(text("Solid suggestion text").size(16).color(Color::BLACK))
            .padding(6).width(Length::Fill)
            .style(|_| container::Style::default().background(Color::from_rgb(1.0, 0.9, 0.1))),
        Space::new().height(Length::Fill),
        row![Space::new().width(Length::Fill),
            mouse_area(container(text("◢").size(14)).width(24).height(24)).on_press(Msg::OvResize)],
    ].spacing(8);
    mouse_area(
        container(inner).padding(12).width(Length::Fill).height(Length::Fill)
            .style(move |_| container::Style::default().background(Color { r: 0.9, g: 0.1, b: 0.1, a })),
    ).on_press(Msg::OvDrag).on_release(Msg::OvClick).into()
}

fn other_view(_: &()) -> Element<'_, ()> {
    container(text("other app").size(24)).width(Length::Fill).height(Length::Fill)
        .style(|_| container::Style::default().background(Color::from_rgb(0.15, 0.5, 0.2))).into()
}
