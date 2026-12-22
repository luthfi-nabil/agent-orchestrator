//! M2-B09..B11 manual check against a real CLI (uses one short turn of the subscription).
//! Usage: provider_live <provider> <workdir> [command]
//! Flow: login check -> launch with the one-time-code brief -> answer a trust dialog once ->
//! wait for brief proof (hook n/a, screen or ack file) -> print the result and kill the CLI.
use am_core::registry::{AgentRecord, PermissionMode};
use am_core::FloorLayout;
use am_engine::brief::{new_code, prepare, BriefAction, BriefState, BriefTracker};
use am_engine::provider::LaunchCtx;
use am_engine::provider_login::SystemRunner;
use am_engine::provider_screen::ScreenState;
use am_engine::ProviderRegistry;
use am_term::{PtySession, SpawnConfig};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (name, work) = (a[1].clone(), PathBuf::from(&a[2]));
    let reg = ProviderRegistry::default();
    let provider = reg.get(&name);
    println!(
        "provider={} caps={:?}",
        provider.name(),
        provider.capabilities()
    );

    let t = Instant::now();
    let login = provider.check_login(a.get(3).map(String::as_str).unwrap_or(""), &SystemRunner);
    println!("login={login:?} ({} ms)", t.elapsed().as_millis());
    if login.blocks_start() {
        println!("NOT STARTED: not logged in");
        return;
    }

    let floor = std::env::temp_dir().join(format!("am-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&floor);
    let layout = FloorLayout::new(&floor);
    std::fs::create_dir_all(layout.agent("live").dir()).unwrap();
    let rec = AgentRecord {
        id: "live".into(),
        name: "Live".into(),
        cwd: work.clone(),
        provider: name.clone(),
        model: String::new(),
        role: "r".into(),
        goal: "g".into(),
        archived: false,
        is_temp: false,
        permission_mode: PermissionMode::Bypass,
        parent: None,
        branch: None,
        token_cap: None,
        command: None,
        allow_api_keys: false,
        skip_permissions: None,
        duty: String::new(),
        created_at: String::new(),
        ..Default::default()
    };
    let code = new_code();
    let plan = prepare(
        &layout,
        "live",
        "This is a connectivity test. Do nothing else. Reply with the single word READY.",
        &code,
    )
    .unwrap();
    let ctx = LaunchCtx {
        layout: &layout,
        agent: &rec,
        resume: false,
        command: a.get(3).cloned(),
        hook_exe: Path::new("agent-monitor"),
        session_id: None,
    };
    let spec = provider
        .launch_with_brief(&ctx, Some(&plan.launch_prompt))
        .unwrap();
    println!("launch: {} {:?}", spec.program, spec.args);

    let mut cfg = SpawnConfig::new(spec.program.clone());
    cfg.args = spec.args.clone();
    cfg.cwd = Some(work);
    cfg.env = spec.env.clone();
    cfg.env_remove = spec.env_remove.clone();
    cfg.rows = 40;
    cfg.cols = 120;
    let s = PtySession::spawn(cfg).unwrap();

    let mut tracker = BriefTracker::with_timeout(code.clone(), Duration::from_secs(40));
    tracker.mark_sent(Instant::now());
    let mut trust_answered = false;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(90) && tracker.state() != BriefState::Unconfirmed {
        std::thread::sleep(Duration::from_millis(500));
        let screen = s.text();
        let st = provider.screen_state(&screen);
        if st == ScreenState::TrustPrompt && !trust_answered {
            println!("[{}s] trust dialog -> Enter", start.elapsed().as_secs());
            s.write_user(b"\r").unwrap();
            trust_answered = true;
            continue;
        }
        if st == ScreenState::LoginRequired {
            println!("[{}s] LOGIN REQUIRED on screen", start.elapsed().as_secs());
            break;
        }
        if let Ok(c) = std::fs::read_to_string(layout.agent("live").ack()) {
            tracker.observe_ack(&c);
        }
        tracker.observe_screen(&screen);
        if tracker.is_ready() {
            println!(
                "[{}s] brief proof: {:?}",
                start.elapsed().as_secs(),
                tracker.state()
            );
            break;
        }
        if tracker.tick(Instant::now()) != BriefAction::None {
            println!("[{}s] no proof yet", start.elapsed().as_secs());
        }
    }
    std::thread::sleep(Duration::from_secs(3));
    let screen = s.text();
    println!(
        "final state={:?} screen_state={:?} ack_file={}\n--- screen ---\n{}",
        tracker.state(),
        provider.screen_state(&screen),
        layout.agent("live").ack().exists(),
        screen
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    );
    s.kill();
}
