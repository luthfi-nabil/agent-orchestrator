//! Usage-limit enforcement: the 60-minute note throttle, the 5-minute check, the start gate, stale windows, resume and countdown.
#![allow(clippy::all)]

use crate::floor::Floor;
use crate::limits::{note_is_due, reset_countdown, window_is_stale, LIMIT_NOTE_EVERY};
use crate::EngineConfig;
use am_core::limits::{LimitStatus, LimitWindowRecord};
use am_core::queue::PauseKind;
use am_core::registry::NewAgent;
use am_core::FloorLayout;
use chrono::{DateTime, Duration as CDuration, Utc};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static N: AtomicU64 = AtomicU64::new(0);

fn t0() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-11-20T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn iso(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

struct Rig {
    f: Floor,
    ann: String,
    base: Instant,
}

fn rig() -> Rig {
    let p = std::env::temp_dir().join(format!(
        "am-lim-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    // harmless: cleanup of a folder of ours; a leftover is swept at the next start
    let _ = std::fs::remove_dir_all(&p);
    let floor = p.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let settings = serde_json::json!({
        "leadProvider": "fake", "leadModel": "m", "defaultProvider": "fake", "defaultTempModel": "m",
        "providerCommands": { "fake": "cmd.exe", "claude": "cmd.exe" }
    });
    std::fs::write(floor.join("settings.json"), settings.to_string()).unwrap();
    let cfg = EngineConfig {
        start_sessions: false,
        scan_every: 1,
        poll_limits: false,
        ..EngineConfig::default()
    };
    let sink: crate::floor::EventSink = Arc::new(|_| {});
    let mut f = Floor::open(
        "f1".into(),
        PathBuf::from(&p),
        cfg,
        sink,
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        true,
    )
    .expect("open floor");
    let l = FloorLayout::new(&p);
    let ann = f
        .registry
        .add(
            &l,
            NewAgent {
                name: "Ann".into(),
                cwd: p.clone(),
                provider: "claude".into(),
                model: "m".into(),
                role: "worker".into(),
                goal: "work".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    Rig {
        f,
        ann,
        base: Instant::now(),
    }
}

impl Rig {
    /// A reading for claude: one 5h window.
    fn reading(&mut self, pct: u8, resets_at: Option<String>) {
        let rec = self.f.limits.file.get_or_default("claude");
        rec.status = LimitStatus::Ok;
        rec.windows = vec![LimitWindowRecord {
            group: None,
            window: "5h".into(),
            used_pct: pct,
            resets_at,
        }];
    }
    fn paused(&self) -> bool {
        self.f
            .rts
            .get(&self.ann)
            .is_some_and(|r| r.queue.has_pause(PauseKind::Limit))
    }
    fn at(&self, secs: u64) -> Instant {
        self.base + Duration::from_secs(secs)
    }
    fn notes(&self) -> usize {
        self.f.limits.sent_notes.len()
    }
    fn count(&self, word: &str) -> usize {
        self.f
            .limits
            .sent_notes
            .iter()
            .filter(|s| s.contains(word))
            .count()
    }
}

#[test]
fn an_expired_window_at_100_pct_is_ticked_many_times_without_a_re_pause_or_note_storm() {
    let mut r = rig();
    let reset = t0() + CDuration::hours(1);
    r.reading(100, Some(iso(reset)));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(r.paused());
    assert_eq!(r.count("paused by usage limit"), 1);

    // The reset passes (and 60s more); the stored reading still says 100%.
    let mut pauses_seen_after_expiry = 0;
    for i in 0..300u64 {
        let now = reset + CDuration::seconds(61 + 30 * i as i64);
        r.f.tick_limits_at(now, r.at(3600 + 61 + 30 * i));
        if i > 0 && r.paused() {
            pauses_seen_after_expiry += 1;
        }
    }
    assert!(!r.paused(), "the stale window must not re-pause");
    assert_eq!(pauses_seen_after_expiry, 0);
    // One pause note and one resumed note; nothing more however often it ticks.
    assert_eq!(r.count("paused by usage limit"), 1);
    assert_eq!(r.count("resumed"), 1);
    assert_eq!(r.notes(), 2);
}

#[test]
fn a_status_note_goes_to_the_lead_at_most_once_per_sixty_minutes() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert_eq!(r.notes(), 1);

    // Many limit events inside one second, and pause on/off flapping: still one note.
    for i in 0..500u64 {
        r.f.enforce_limits_at(t0(), r.at(0) + Duration::from_millis(i));
        if i % 50 == 0 {
            r.f.pause_remove(&r.ann.clone(), PauseKind::Limit);
        }
    }
    assert!(r.paused());
    assert_eq!(r.count("Agent Ann"), 1);

    // Still inside 60 minutes: quiet (also the resume note).
    r.f.enforce_limits_at(t0(), r.at(3599));
    assert_eq!(r.count("Agent Ann"), 1);
    r.reading(10, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(3599));
    assert!(!r.paused());
    assert_eq!(r.count("Agent Ann"), 1);

    // After 60 minutes the next status change is told again, once.
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(3600));
    assert_eq!(r.count("Agent Ann"), 2);
    for s in 3601..3700 {
        r.f.enforce_limits_at(t0(), r.at(s));
    }
    assert_eq!(r.count("Agent Ann"), 2);
}

#[test]
fn the_lead_is_woken_every_five_minutes_only_while_an_agent_is_held() {
    let mut r = rig();
    // nothing held: no check message
    r.f.limit_check_tick(r.at(0));
    assert_eq!(r.count("Limit check"), 0);
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(1));
    // the first tick after the pause is due (the previous one only set the clock)
    r.f.limit_check_tick(r.at(299));
    assert_eq!(r.count("Limit check"), 0);
    r.f.limit_check_tick(r.at(300));
    assert_eq!(r.count("Limit check"), 1);
    for s in 301..599 {
        r.f.limit_check_tick(r.at(s));
    }
    assert_eq!(r.count("Limit check"), 1);
    r.f.limit_check_tick(r.at(600));
    assert_eq!(r.count("Limit check"), 2);
}

#[test]
fn a_handed_off_agent_no_longer_triggers_the_five_minute_check() {
    let mut r = rig();
    r.f.limit_check_tick(r.at(0));
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(1));
    assert!(r.paused());
    assert!(!r.f.is_limit_check_excluded(&r.ann));
    r.f.registry
        .agents
        .iter_mut()
        .find(|a| a.id == r.ann)
        .unwrap()
        .handed_off_to = Some("successor".into());
    assert!(r.f.is_limit_check_excluded(&r.ann));
    r.f.limit_check_tick(r.at(300));
    assert_eq!(r.count("Limit check"), 0);
}

fn ann_record(r: &Rig) -> am_core::registry::AgentRecord {
    r.f.registry.get(&r.ann).unwrap().clone()
}

#[test]
fn a_start_is_refused_at_the_limit_unless_ignore_limit_is_on() {
    let mut r = rig();
    r.reading(95, Some(iso(t0() + CDuration::hours(2))));
    let rec = ann_record(&r);
    let why = r.f.start_blocked_by_limit(&rec, t0()).expect("blocked");
    assert!(why.starts_with("limit reached (claude)"), "{why}");

    // below the threshold, or a window already past its reset: may start
    r.reading(50, Some(iso(t0() + CDuration::hours(2))));
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
    r.reading(100, Some(iso(t0() - CDuration::minutes(1))));
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());

    // "Ignore limit" for this model lets it start; another model stays blocked
    r.reading(100, Some(iso(t0() + CDuration::hours(2))));
    r.f.cfg.ignore_limit.set("claude", "m", true);
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
    let mut other = rec.clone();
    other.model = "other".into();
    assert!(r.f.start_blocked_by_limit(&other, t0()).is_some());
}

#[test]
fn start_session_stops_with_a_limit_reached_error() {
    let mut r = rig();
    r.f.cfg.start_sessions = true;
    r.reading(100, Some(iso(Utc::now() + CDuration::hours(2))));
    r.f.start_session(&r.ann.clone(), None);
    let e = r.f.rts[&r.ann].start_error.clone().unwrap_or_default();
    assert!(e.contains("limit reached"), "{e}");
    assert!(!r.f.rts[&r.ann].alive());
}

#[test]
fn the_throttle_rule_itself() {
    let a = Instant::now();
    assert!(note_is_due(None, a));
    assert!(!note_is_due(Some(a), a + Duration::from_secs(3599)));
    assert!(note_is_due(Some(a), a + LIMIT_NOTE_EVERY));
    // a clock that went backwards never counts as due
    assert!(!note_is_due(Some(a + Duration::from_secs(10)), a));
}

#[test]
fn the_countdown_format() {
    let now = t0();
    let at = |d: CDuration| iso(now + d);
    assert_eq!(
        reset_countdown(
            Some("2026-11-20T20:00:00Z"),
            DateTime::parse_from_rfc3339("2026-11-20T16:48:00Z")
                .unwrap()
                .with_timezone(&Utc)
        ),
        "resets at 2026-11-20T20:00Z (in 3h 12m)"
    );
    assert_eq!(
        reset_countdown(Some(&at(CDuration::minutes(45))), now),
        "resets at 2026-11-20T10:45Z (in 45m)"
    );
    assert_eq!(
        reset_countdown(Some(&at(CDuration::seconds(20))), now),
        "resets at 2026-11-20T10:00Z (in <1m)"
    );
    assert_eq!(
        reset_countdown(Some(&at(CDuration::hours(26))), now),
        "resets at 2026-11-21T12:00Z (in 1d 2h)"
    );
    assert_eq!(
        reset_countdown(Some(&at(CDuration::minutes(-5))), now),
        "resets at 2026-11-20T09:55Z (already passed)"
    );
    assert_eq!(reset_countdown(None, now), "reset time unknown");
    assert_eq!(reset_countdown(Some("soon"), now), "reset time unknown");
}

#[test]
fn a_window_is_stale_once_its_reset_time_is_past() {
    let w = |r: Option<String>| LimitWindowRecord {
        group: None,
        window: "5h".into(),
        used_pct: 100,
        resets_at: r,
    };
    assert!(window_is_stale(
        &w(Some(iso(t0() - CDuration::seconds(1)))),
        t0()
    ));
    assert!(!window_is_stale(
        &w(Some(iso(t0() + CDuration::seconds(1)))),
        t0()
    ));
    assert!(!window_is_stale(&w(None), t0()));
}

#[test]
fn a_fresh_over_threshold_reading_pauses_again_once() {
    let mut r = rig();
    let reset = t0() + CDuration::hours(1);
    r.reading(100, Some(iso(reset)));
    r.f.enforce_limits_at(t0(), r.at(0));
    let after = reset + CDuration::seconds(120);
    r.f.tick_limits_at(after, r.at(3720));
    assert!(!r.paused());
    assert_eq!(r.notes(), 2);

    // The fresh reading: still full, with a new reset in the future.
    let new_reset = after + CDuration::hours(5);
    r.reading(100, Some(iso(new_reset)));
    r.f.enforce_limits_at(after, r.at(3730));
    assert!(r.paused());
    let until = r.f.rts[&r.ann]
        .queue
        .pause_reasons
        .iter()
        .find(|p| p.reason == PauseKind::Limit)
        .and_then(|p| p.until.clone());
    assert_eq!(until, Some(iso(new_reset)));
    assert_eq!(
        r.count("paused by usage limit"),
        1,
        "a second pause inside 60 min of the last note is quiet"
    );

    // Many more ticks on the same reading change nothing.
    for i in 0..200u64 {
        r.f.tick_limits_at(after + CDuration::seconds(10 + i as i64), r.at(3740 + i));
        r.f.enforce_limits_at(after + CDuration::seconds(10 + i as i64), r.at(3740 + i));
    }
    assert!(r.paused());
    assert_eq!(r.notes(), 2);
}

#[test]
fn a_fresh_reading_below_the_threshold_resumes_with_one_note() {
    let mut r = rig();
    r.reading(95, Some(iso(t0() + CDuration::hours(2))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(r.paused());
    r.reading(10, Some(iso(t0() + CDuration::hours(5))));
    for i in 1..20 {
        r.f.enforce_limits_at(t0() + CDuration::seconds(i), r.at(i as u64));
    }
    assert!(!r.paused());
    // the pause note went out at t=0; a resume 1 s later is inside the 60-minute window
    assert_eq!(r.count("resumed"), 0);
    assert_eq!(r.notes(), 1);
}

// ---- L1 review fixes (M1, M2, S1 to S5) ----

use am_core::layout::LEAD_ID;

#[test]
fn ignore_limit_on_means_no_pause_and_no_note_while_running() {
    let mut r = rig();
    r.f.cfg.ignore_limit.set("claude", "m", true);
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    for i in 0..50u64 {
        r.f.enforce_limits_at(t0(), r.at(i));
    }
    assert!(!r.paused());
    assert_eq!(r.notes(), 0);
}

#[test]
fn turning_ignore_limit_on_releases_a_held_agent() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(r.paused());
    r.f.cfg.ignore_limit.set("claude", "m", true);
    r.f.enforce_limits_at(t0(), r.at(1));
    assert!(!r.paused());
}

#[test]
fn a_refused_start_tells_the_lead_once_and_is_remembered() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    let ann = r.ann.clone();
    for i in 0..100u64 {
        r.f.block_start_by_limit(
            &ann,
            "Ann",
            "limit reached (claude)",
            Some("boot".into()),
            r.at(i),
        );
    }
    assert_eq!(r.count("not started"), 1);
    assert_eq!(r.f.limits.refused.get(&ann), Some(&Some("boot".to_owned())));
    r.f.block_start_by_limit(&ann, "Ann", "limit reached (claude)", None, r.at(3600));
    assert_eq!(r.count("not started"), 2);
}

#[test]
fn a_temp_at_the_limit_is_torn_down_and_holds_no_slot() {
    let mut r = rig();
    r.f.cfg.start_sessions = true;
    r.reading(100, Some(iso(Utc::now() + CDuration::hours(2))));
    let cwd = r.f.layout.project().to_path_buf();
    let req = am_core::spawn::SpawnRequest {
        objective: "do a thing".into(),
        cwd,
        name: Some("Tmp".into()),
        provider: Some("claude".into()),
        command: None,
        model: Some("m".into()),
        isolate: Some(false),
        token_cap: None,
        skip_permissions: None,
    };
    let before = r.f.running_temp_count();
    let err = r.f.start_temp(&req, LEAD_ID).expect_err("refused");
    assert!(err.contains("limit reached"), "{err}");
    assert_eq!(r.f.running_temp_count(), before);
    assert_eq!(r.count("Temp not started"), 1);
    // a second request inside 60 minutes still tells the lead (one note per request), no slot held
    let _ = r.f.start_temp(&req, LEAD_ID).expect_err("refused again");
    assert_eq!(r.count("Temp not started"), 2);
    assert_eq!(r.f.running_temp_count(), before);
}

#[test]
fn resume_anyway_opens_the_start_gate_until_it_ends() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    let rec = ann_record(&r);
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_some());
    r.f.limits
        .file
        .get_or_default("claude")
        .resume_override_until = Some(iso(t0() + CDuration::hours(1)));
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
    assert!(r
        .f
        .start_blocked_by_limit(&rec, t0() + CDuration::hours(2))
        .is_some());
}

#[test]
fn no_five_minute_check_while_the_lead_is_limit_paused() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(r.paused());
    r.f.ensure_runtime(LEAD_ID);
    r.f.pause_add(LEAD_ID, PauseKind::Limit, None, None);
    for s in (0..3600).step_by(60) {
        r.f.limit_check_tick(r.at(s));
    }
    assert_eq!(r.count("Limit check"), 0);
    r.f.pause_remove(LEAD_ID, PauseKind::Limit);
    r.f.limit_check_tick(r.at(3600));
    assert_eq!(r.count("Limit check"), 1);
}

#[test]
fn a_refused_agent_is_started_again_once_the_gate_opens() {
    let mut r = rig();
    r.f.cfg.start_sessions = true;
    r.reading(100, Some(iso(Utc::now() + CDuration::hours(5))));
    let ann = r.ann.clone();
    r.f.limits.refused.insert(ann.clone(), None);
    // still at the limit: stays refused
    r.f.tick_limits_at(Utc::now(), r.at(0));
    assert!(r.f.limits.refused.contains_key(&ann));
    // the user turns on "Ignore limit" for the model: the retry takes it off the list (and
    // starts it; start_session itself reads the real clock)
    r.f.cfg.ignore_limit.set("claude", "m", true);
    r.f.tick_limits_at(Utc::now(), r.at(1));
    assert!(!r.f.limits.refused.contains_key(&ann));
    // an archived or gone agent is dropped from the list
    r.f.limits.refused.insert("nobody".into(), None);
    r.f.tick_limits_at(Utc::now(), r.at(2));
    assert!(r.f.limits.refused.is_empty());
}

#[test]
fn a_throttled_resume_is_told_once_when_no_agent_is_held_any_more() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert_eq!(r.count("paused by usage limit"), 1);
    r.reading(10, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(30));
    assert!(!r.paused());
    assert_eq!(
        r.count("resumed"),
        0,
        "throttled: the pause note was sent a moment ago"
    );
    r.f.limit_check_tick(r.at(300));
    assert_eq!(r.count("no agents held"), 1);
    for s in (301..1800).step_by(30) {
        r.f.limit_check_tick(r.at(s));
    }
    assert_eq!(r.count("no agents held"), 1);
}

#[test]
fn readings_wobbling_around_the_threshold_do_not_flap_the_pause() {
    let mut r = rig();
    let reset = iso(t0() + CDuration::hours(5));
    r.reading(91, Some(reset.clone()));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(r.paused());
    // statusline says 89, /usage says 91, again and again: the pause holds, one note
    for i in 0..500u64 {
        r.reading(if i % 2 == 0 { 89 } else { 91 }, Some(reset.clone()));
        r.f.enforce_limits_at(t0(), r.at(i / 100));
        assert!(r.paused(), "flapped at {i}");
    }
    assert_eq!(r.notes(), 1);
    // a real drop releases it
    r.reading(60, Some(reset));
    r.f.enforce_limits_at(t0(), r.at(10));
    assert!(!r.paused());
}

#[test]
fn an_unchanged_status_line_reading_is_not_written_or_enforced_again() {
    let mut r = rig();
    let w = vec![LimitWindowRecord {
        group: None,
        window: "5h".into(),
        used_pct: 95,
        resets_at: Some(iso(Utc::now() + CDuration::hours(5))),
    }];
    r.f.on_statusline_limits(w.clone());
    let n = std::fs::read_to_string(r.f.layout.log())
        .unwrap_or_default()
        .lines()
        .count();
    for _ in 0..200 {
        r.f.on_statusline_limits(w.clone());
    }
    assert_eq!(
        std::fs::read_to_string(r.f.layout.log())
            .unwrap_or_default()
            .lines()
            .count(),
        n,
        "no event log churn on an unchanged reading"
    );
}

// ---- Tester black-box tests (L1, 2026-11-19): count what really reaches the lead's queue ----

/// Messages delivered to the lead's queue (real deliveries, not the test-only `sent_notes` list).
fn lead_msgs(r: &Rig) -> usize {
    let a = r.f.layout.agent(LEAD_ID);
    [a.inbox(), a.inbox_done(), a.inbox_cancelled()]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|rd| rd.filter_map(|e| e.ok()))
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .count()
}

fn add_agent(r: &mut Rig, name: &str) -> String {
    let l = FloorLayout::new(r.f.layout.project());
    let cwd = r.f.layout.project().to_path_buf();
    r.f.registry
        .add(
            &l,
            NewAgent {
                name: name.into(),
                cwd,
                provider: "claude".into(),
                model: "m".into(),
                role: "worker".into(),
                goal: "work".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
}

#[test]
fn bb_flood_of_50_limit_events_in_one_second_delivers_one_note_to_the_lead() {
    let mut r = rig();
    r.f.ensure_runtime(LEAD_ID);
    let reset = iso(Utc::now() + CDuration::hours(5));
    let before = lead_msgs(&r);
    for i in 0..50u64 {
        // mix of every path that can raise a limit event, all inside one second
        r.reading(100, Some(reset.clone()));
        let now = Utc::now();
        let at = r.at(0) + Duration::from_millis(i * 20);
        match i % 3 {
            0 => r.f.enforce_limits_at(now, at),
            1 => r.f.tick_limits_at(now, at),
            _ => {
                r.f.on_statusline_limits(vec![LimitWindowRecord {
                    group: None,
                    window: "5h".into(),
                    used_pct: 100,
                    resets_at: Some(reset.clone()),
                }]);
                r.f.enforce_limits_at(now, at);
            }
        }
    }
    assert!(r.paused());
    // Status notes ("Agent Ann ...") are throttled to one; the separate 5-minute "Limit check"
    // inform may also fire once on the first tick after a cold start (see report, observation O1).
    assert_eq!(
        r.count("Agent Ann"),
        1,
        "one status note for 50 events in 1 s"
    );
    let total = lead_msgs(&r) - before;
    assert!(
        total <= 2,
        "pause note + at most one check inform, got {total}"
    );
    assert_eq!(
        total,
        r.notes(),
        "no message reached the lead outside the two known paths"
    );
}

#[test]
fn bb_flood_with_pause_resume_flapping_still_one_note_per_agent() {
    let mut r = rig();
    r.f.ensure_runtime(LEAD_ID);
    let bob = add_agent(&mut r, "Bob");
    let reset = iso(Utc::now() + CDuration::hours(5));
    let before = lead_msgs(&r);
    for i in 0..50u64 {
        let pct = if i % 2 == 0 { 100 } else { 10 }; // hard flap, far outside the hysteresis band
        r.reading(pct, Some(reset.clone()));
        r.f.enforce_limits_at(Utc::now(), r.at(0) + Duration::from_millis(i * 20));
    }
    let sent = lead_msgs(&r) - before;
    assert_eq!(
        sent, 2,
        "exactly one note per agent (Ann, Bob), not per event; got {sent}"
    );
    let _ = bob;
}

#[test]
fn bb_two_hours_of_ticks_with_a_held_agent_bounds_lead_traffic() {
    let mut r = rig();
    r.f.ensure_runtime(LEAD_ID);
    let reset = iso(t0() + CDuration::hours(10));
    r.reading(100, Some(reset));
    let before = lead_msgs(&r);
    // every 10 s for 2 h (720 ticks), pause held throughout
    for s in (0..7200u64).step_by(10) {
        r.f.tick_limits_at(t0() + CDuration::seconds(s as i64), r.at(s));
        r.f.enforce_limits_at(t0() + CDuration::seconds(s as i64), r.at(s));
    }
    let sent = lead_msgs(&r) - before;
    // status notes: t=0 and t=3600 at most (+ one at 7200 excluded); checks: every 5 min = 24 (+- 1)
    assert!(sent <= 2 + 25, "too many messages to the lead: {sent}");
    assert!(sent >= 20, "the 5-minute check did not run: {sent}");
}

#[test]
fn bb_ignore_limit_agent_keeps_running_and_start_not_refused_through_start_session() {
    let mut r = rig();
    r.f.cfg.start_sessions = true;
    r.f.cfg.ignore_limit.set("claude", "m", true);
    r.reading(100, Some(iso(Utc::now() + CDuration::hours(2))));
    r.f.start_session(&r.ann.clone(), None);
    let e = r.f.rts[&r.ann].start_error.clone().unwrap_or_default();
    assert!(
        !e.contains("limit reached"),
        "Ignore limit must not refuse the start: {e}"
    );
    r.f.enforce_limits_at(Utc::now(), r.at(0));
    assert!(!r.paused());
}

#[test]
fn bb_refused_temps_free_their_cap_slot_every_time() {
    let mut r = rig();
    r.f.cfg.start_sessions = true;
    r.reading(100, Some(iso(Utc::now() + CDuration::hours(2))));
    let cwd = r.f.layout.project().to_path_buf();
    let req = am_core::spawn::SpawnRequest {
        objective: "x".into(),
        cwd,
        name: Some("T".into()),
        provider: Some("claude".into()),
        command: None,
        model: Some("m".into()),
        isolate: Some(false),
        token_cap: None,
        skip_permissions: None,
    };
    let before = r.f.running_temp_count();
    for _ in 0..20 {
        let _ = r.f.start_temp(&req, LEAD_ID);
        assert_eq!(
            r.f.running_temp_count(),
            before,
            "a refused temp leaked a cap slot"
        );
    }
}

#[test]
fn bb2_ignore_limit_by_record_model_holds_when_the_cli_reports_another_id() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(2))));
    let ann = r.ann.clone();
    r.f.ensure_runtime(&ann);
    for seen in ["claude-opus-5-5[1m]", "opus", ""] {
        r.f.rts.get_mut(&r.ann).unwrap().model_seen = Some(seen.to_owned());
        r.f.cfg.ignore_limit.set("claude", "m", true);
        r.f.enforce_limits_at(t0(), r.at(0));
        assert!(
            !r.paused(),
            "seen {seen:?}: paused although the record's model ignores"
        );
    }
    // and the other way: only the seen id has it on
    r.f.cfg.ignore_limit.set("claude", "m", false);
    r.f.cfg
        .ignore_limit
        .set("claude", "claude-opus-5-5[1m]", true);
    r.f.rts.get_mut(&r.ann).unwrap().model_seen = Some("claude-opus-5-5[1m]".into());
    r.f.enforce_limits_at(t0(), r.at(1));
    assert!(!r.paused());
}

#[test]
fn bb2_start_gate_agrees_with_the_resume_margin_while_a_sibling_is_held() {
    let mut r = rig();
    let reset = iso(t0() + CDuration::hours(5));
    r.reading(91, Some(reset.clone()));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(r.paused());
    let rec = ann_record(&r);
    r.reading(87, Some(reset.clone()));
    assert!(
        r.f.start_blocked_by_limit(&rec, t0()).is_some(),
        "start at 87 beside a held agent"
    );
    r.reading(84, Some(reset.clone()));
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
    // nobody held: the plain threshold applies
    r.f.resume_from_limit(&r.ann.clone(), "test", r.at(10));
    r.reading(87, Some(reset));
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
}

#[test]
fn bb2_resume_margin_is_clamped_for_low_thresholds() {
    assert_eq!(crate::limits::resume_margin(90), 5);
    assert_eq!(crate::limits::resume_margin(5), 2);
    assert!(0u8 + crate::limits::resume_margin(4) < 4);
}

#[test]
fn bb2_every_refused_temp_tells_the_lead() {
    let mut r = rig();
    r.f.cfg.start_sessions = true;
    r.reading(100, Some(iso(Utc::now() + CDuration::hours(2))));
    let cwd = r.f.layout.project().to_path_buf();
    let req = am_core::spawn::SpawnRequest {
        objective: "x".into(),
        cwd,
        name: Some("T".into()),
        provider: Some("claude".into()),
        command: None,
        model: Some("m".into()),
        isolate: Some(false),
        token_cap: None,
        skip_permissions: None,
    };
    for _ in 0..3 {
        assert!(r.f.start_temp(&req, LEAD_ID).is_err());
    }
    assert_eq!(r.count("Temp not started"), 3);
}

// ---- AMN-67 Part 2: exclude finished temps and archived/missing agents from limit checks ----

fn add_temp(r: &mut Rig, name: &str) -> String {
    let l = FloorLayout::new(r.f.layout.project());
    let cwd = r.f.layout.project().to_path_buf();
    r.f.registry
        .add(
            &l,
            NewAgent {
                name: name.into(),
                cwd,
                provider: "claude".into(),
                model: "m".into(),
                role: "worker".into(),
                goal: "work".into(),
                is_temp: true,
                ..Default::default()
            },
        )
        .unwrap()
        .id
}

fn set_tasks(r: &mut Rig, cards: &[(&str, &str, &str)]) {
    let tasks: Vec<_> = cards
        .iter()
        .map(|(id, assignee, status)| {
            serde_json::json!({
                "id": id,
                "title": format!("Task {id}"),
                "status": status,
                "assignee": assignee,
            })
        })
        .collect();
    let body = serde_json::json!({ "tasks": tasks }).to_string();
    std::fs::write(r.f.layout.tasks(), body).unwrap();
    r.f.scan_tasks();
}

fn latest_lead_body(r: &Rig) -> String {
    let inbox = r.f.layout.agent(LEAD_ID).inbox();
    let mut files: Vec<_> = std::fs::read_dir(inbox)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let last = files.pop().expect("lead inbox message");
    let raw = std::fs::read_to_string(last).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    v["body"].as_str().unwrap_or("").to_owned()
}

#[test]
fn paused_temp_with_done_card_produces_no_limit_check_wakes() {
    let mut r = rig();
    let tmp = add_temp(&mut r, "m11-fix3");
    set_tasks(&mut r, &[("AMN-62", &tmp, "done")]);
    r.f.ensure_runtime(&tmp);
    r.f.pause_add(&tmp, PauseKind::Limit, None, None);

    r.f.limit_check_tick(r.at(0));
    r.f.limit_check_tick(r.at(300));
    assert_eq!(r.count("Limit check"), 0);

    // Fallback when `last_view` is not yet populated (loads `tasks.json` directly).
    r.f.board.last_view = None;
    r.f.limit_check_tick(r.at(600));
    assert_eq!(r.count("Limit check"), 0);
}

#[test]
fn moving_held_temp_card_to_done_stops_subsequent_limit_checks() {
    let mut r = rig();
    let tmp = add_temp(&mut r, "m11-fix3");
    set_tasks(&mut r, &[("AMN-62", &tmp, "doing")]);
    r.f.ensure_runtime(&tmp);
    r.f.pause_add(&tmp, PauseKind::Limit, None, None);

    r.f.limit_check_tick(r.at(0));
    assert_eq!(r.count("Limit check"), 1);

    set_tasks(&mut r, &[("AMN-62", &tmp, "done")]);
    r.f.limit_check_tick(r.at(300));
    r.f.limit_check_tick(r.at(600));
    assert_eq!(r.count("Limit check"), 1);
}

#[test]
fn paused_temp_with_open_card_or_no_cards_still_produces_limit_check_wake() {
    for status in ["todo", "doing", "blocked"] {
        let mut r = rig();
        let tmp = add_temp(&mut r, "tmp-open");
        set_tasks(&mut r, &[("AMN-1", &tmp, status)]);
        r.f.ensure_runtime(&tmp);
        r.f.pause_add(&tmp, PauseKind::Limit, None, None);
        r.f.limit_check_tick(r.at(0));
        r.f.limit_check_tick(r.at(300));
        assert_eq!(
            r.count("Limit check"),
            2,
            "temp with {status} card must still be reported"
        );
    }

    // One done card + one open card: still working.
    let mut r = rig();
    let tmp = add_temp(&mut r, "tmp-mixed");
    set_tasks(&mut r, &[("AMN-1", &tmp, "done"), ("AMN-2", &tmp, "doing")]);
    r.f.ensure_runtime(&tmp);
    r.f.pause_add(&tmp, PauseKind::Limit, None, None);
    r.f.limit_check_tick(r.at(0));
    assert_eq!(r.count("Limit check"), 1);

    // Temp with zero assigned cards: still reported.
    let mut r = rig();
    let tmp = add_temp(&mut r, "tmp-nocard");
    r.f.ensure_runtime(&tmp);
    r.f.pause_add(&tmp, PauseKind::Limit, None, None);
    r.f.limit_check_tick(r.at(0));
    assert_eq!(r.count("Limit check"), 1);
}

#[test]
fn paused_done_temp_alongside_held_agent_lists_only_working_agent() {
    let mut r = rig();
    let done_tmp = add_temp(&mut r, "m11-fix3");
    let active_tmp = add_temp(&mut r, "m11-active");
    set_tasks(
        &mut r,
        &[
            ("AMN-62", &done_tmp, "done"),
            ("AMN-63", &active_tmp, "doing"),
        ],
    );
    let ann = r.ann.clone();
    r.f.ensure_runtime(&ann);
    r.f.ensure_runtime(&done_tmp);
    r.f.ensure_runtime(&active_tmp);
    r.f.pause_add(&ann, PauseKind::Limit, None, None);
    r.f.pause_add(&done_tmp, PauseKind::Limit, None, None);
    r.f.pause_add(&active_tmp, PauseKind::Limit, None, None);

    r.f.limit_check_tick(r.at(0));
    assert_eq!(r.count("Limit check: 2 agent(s)"), 1);
    let body = latest_lead_body(&r);
    assert!(body.contains(&ann), "permanent agent missing from: {body}");
    assert!(
        body.contains(&active_tmp),
        "active temp missing from: {body}"
    );
    assert!(
        !body.contains(&done_tmp),
        "done temp must not be listed in: {body}"
    );
}

#[test]
fn archived_or_missing_agent_with_leftover_limit_pause_is_excluded() {
    let mut r = rig();
    let ann = r.ann.clone();
    r.f.ensure_runtime(&ann);
    r.f.pause_add(&ann, PauseKind::Limit, None, None);
    r.f.registry.get_mut(&ann).unwrap().archived = true;

    r.f.ensure_runtime("ghost");
    r.f.pause_add("ghost", PauseKind::Limit, None, None);

    r.f.limit_check_tick(r.at(0));
    r.f.limit_check_tick(r.at(300));
    assert_eq!(r.count("Limit check"), 0);
}

#[test]
fn done_temp_suppresses_new_limit_pause_and_resume_unannounced_notes() {
    let mut r = rig();
    let ann = r.ann.clone();
    r.f.registry.get_mut(&ann).unwrap().archived = true;
    let tmp = add_temp(&mut r, "m11-fix3");
    set_tasks(&mut r, &[("AMN-62", &tmp, "doing")]);

    // Pause while `doing`: initial pause note is sent, then resume is throttled.
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert_eq!(r.count("paused by usage limit"), 1);

    r.reading(10, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(30));
    assert_eq!(r.count("resumed"), 0);

    // Temp's card moves to `done` before the 5-minute check: no "no agents held" inform.
    set_tasks(&mut r, &[("AMN-62", &tmp, "done")]);
    r.f.limit_check_tick(r.at(300));
    assert_eq!(r.count("no agents held"), 0);

    // A fresh limit hit after 60 minutes does not send a new pause note for the done temp.
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(3700));
    assert_eq!(r.count("paused by usage limit"), 1);
}

#[test]
fn limit_check_tick_skips_while_lead_is_sleeping_until_lead_wakes() {
    let mut r = rig();
    r.reading(100, Some(iso(t0() + CDuration::hours(5))));
    r.f.enforce_limits_at(t0(), r.at(1));
    assert!(r.paused());

    // Mark lead asleep: 5-minute limit check must NOT wake lead or queue a note while asleep.
    r.f.registry
        .get_mut(am_core::layout::LEAD_ID)
        .unwrap()
        .sleeping = true;
    r.f.limit_check_tick(r.at(300));
    r.f.limit_check_tick(r.at(600));
    assert_eq!(r.count("Limit check"), 0);

    // Once lead wakes, subsequent 5-minute checks resume sending to lead.
    r.f.registry
        .get_mut(am_core::layout::LEAD_ID)
        .unwrap()
        .sleeping = false;
    r.f.limit_check_tick(r.at(900));
    assert_eq!(r.count("Limit check"), 1);
}

// ---- HFU-5 (HF-Codex-Usage): a Codex agent is held by the same limit enforcement ----

fn codex_agent(r: &mut Rig) -> String {
    let cwd = r.f.registry.get(&r.ann).unwrap().cwd.clone();
    let layout = FloorLayout::new(&cwd);
    r.f.registry
        .add(
            &layout,
            NewAgent {
                name: "Cody".into(),
                cwd,
                provider: "codex".into(),
                model: "gpt-x".into(),
                role: "worker".into(),
                goal: "work".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
}

fn codex_reading(r: &mut Rig, five_h: u8, weekly: u8, resets: Option<String>) {
    let rec = r.f.limits.file.get_or_default("codex");
    rec.status = LimitStatus::Ok;
    rec.windows = vec![
        LimitWindowRecord {
            group: None,
            window: "5h".into(),
            used_pct: five_h,
            resets_at: resets.clone(),
        },
        LimitWindowRecord {
            group: None,
            window: "weekly".into(),
            used_pct: weekly,
            resets_at: resets,
        },
    ];
}

fn paused_id(r: &Rig, id: &str) -> bool {
    r.f.rts
        .get(id)
        .is_some_and(|rt| rt.queue.has_pause(PauseKind::Limit))
}

#[test]
fn hfu5_codex_agent_at_or_over_90_pct_is_paused_and_start_refused_below_is_not() {
    let mut r = rig();
    let cody = codex_agent(&mut r);
    // 89% 5h: nothing held
    codex_reading(&mut r, 89, 31, Some(iso(t0() + CDuration::hours(2))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(!paused_id(&r, &cody));
    let rec = r.f.registry.get(&cody).unwrap().clone();
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
    // 90% 5h: the codex agent is paused, the claude agent (no claude reading) is not
    codex_reading(&mut r, 90, 31, Some(iso(t0() + CDuration::hours(2))));
    r.f.enforce_limits_at(t0(), r.at(1));
    assert!(paused_id(&r, &cody), "codex agent must be paused at 90%");
    assert!(!r.paused(), "claude agent must not follow codex");
    let why =
        r.f.start_blocked_by_limit(&rec, t0())
            .expect("start refused");
    assert!(why.starts_with("limit reached (codex)"), "{why}");
    // weekly window alone at 95% also holds it
    codex_reading(&mut r, 10, 95, Some(iso(t0() + CDuration::hours(2))));
    r.f.enforce_limits_at(t0(), r.at(2));
    assert!(paused_id(&r, &cody));
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_some());
    // a reading dropping below 90% releases it
    codex_reading(&mut r, 20, 30, Some(iso(t0() + CDuration::hours(2))));
    r.f.enforce_limits_at(t0(), r.at(3));
    assert!(!paused_id(&r, &cody));
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
}

#[test]
fn hfu5_codex_window_past_its_reset_counts_as_reset() {
    let mut r = rig();
    let cody = codex_agent(&mut r);
    codex_reading(&mut r, 100, 31, Some(iso(t0() - CDuration::minutes(1))));
    r.f.enforce_limits_at(t0(), r.at(0));
    assert!(
        !paused_id(&r, &cody),
        "an expired window is stale and never pauses"
    );
    let rec = r.f.registry.get(&cody).unwrap().clone();
    assert!(r.f.start_blocked_by_limit(&rec, t0()).is_none());
}

/// HFU-4 live (run by hand: `cargo test -p am-engine --lib hfu4_live -- --ignored --nocapture`).
/// Uses the real installed codex CLI: only initialize, initialized, account/rateLimits/read.
#[test]
#[ignore]
fn hfu4_live_codex_poll_reaches_fleet_json() {
    let mut r = rig();
    let _ = codex_agent(&mut r);
    r.f.refresh_limits("codex");
    let t0 = Instant::now();
    while r
        .f
        .limits
        .file
        .providers
        .get("codex")
        .is_none_or(|p| p.status == LimitStatus::NoReading)
        && t0.elapsed() < Duration::from_secs(40)
    {
        std::thread::sleep(Duration::from_millis(200));
        r.f.tick_limits_at(Utc::now(), Instant::now());
    }
    let snap = r.f.build_fleet_snapshot();
    let json = serde_json::to_string_pretty(&snap.limits).unwrap();
    println!("FLEET_LIMITS {json}");
    let codex: Vec<_> = snap
        .limits
        .iter()
        .filter(|l| l.provider == "codex")
        .collect();
    assert!(codex
        .iter()
        .any(|l| l.window.as_deref() == Some("5h") && l.resets_at.is_some()));
    assert!(codex
        .iter()
        .any(|l| l.window.as_deref() == Some("weekly") && l.resets_at.is_some()));
    println!(
        "SOURCE {:?}",
        r.f.limits
            .file
            .providers
            .get("codex")
            .and_then(|p| p.source.clone())
    );
    // fleet.json on disk
    r.f.flush_fleet(true);
    let fp = r.f.layout.fleet();
    println!("FLEET_FILE {} exists={}", fp.display(), fp.exists());
    if let Ok(t) = std::fs::read_to_string(&fp) {
        let v: serde_json::Value = serde_json::from_str(&t).unwrap();
        println!(
            "FLEET_JSON_CODEX {}",
            serde_json::to_string(
                &v["limits"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| l["provider"] == "codex")
                    .collect::<Vec<_>>()
            )
            .unwrap()
        );
    }
}
