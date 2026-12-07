//! Tests of `automation.rs`.

use super::*;
use chrono::{FixedOffset, Timelike};

fn tz() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).unwrap()
}
/// A local time in the test zone. 2026-11-16 is a Monday.
fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<FixedOffset> {
    tz().with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}
fn weekly(days: &[u8], minute: u32) -> Schedule {
    Schedule::Weekly {
        days: days.to_vec(),
        minute,
    }
}

#[test]
fn interval_adds_the_gap() {
    let s = Schedule::Interval { every_minutes: 720 };
    assert_eq!(
        next_due(&s, at(2026, 11, 16, 8, 0)),
        at(2026, 11, 16, 20, 0)
    );
    // across midnight
    assert_eq!(
        next_due(&s, at(2026, 11, 16, 20, 30)),
        at(2026, 11, 17, 8, 30)
    );
}

#[test]
fn weekly_fires_on_listed_days_only() {
    let s = weekly(&[1, 2, 3, 4, 5], 540);
    assert_eq!(next_due(&s, at(2026, 11, 16, 8, 0)), at(2026, 11, 16, 9, 0));
    // exactly 09:00 -> strictly after: Tuesday
    assert_eq!(next_due(&s, at(2026, 11, 16, 9, 0)), at(2026, 11, 17, 9, 0));
    // Friday 10:00 -> over the week end to Monday
    assert_eq!(
        next_due(&s, at(2026, 11, 20, 10, 0)),
        at(2026, 11, 23, 9, 0)
    );
    let mut t = at(2026, 11, 16, 0, 0);
    for _ in 0..20 {
        t = next_due(&s, t);
        let wd = t.weekday().num_days_from_sunday();
        assert!((1..=5).contains(&wd), "{t}");
        assert_eq!((t.hour(), t.minute()), (9, 0));
    }
}

#[test]
fn weekly_across_midnight_and_single_day() {
    let s = weekly(&[0], 1439);
    let after = tz().with_ymd_and_hms(2026, 11, 22, 23, 59, 30).unwrap();
    assert_eq!(next_due(&s, after), at(2026, 11, 29, 23, 59));
    assert_eq!(
        next_due(&s, at(2026, 11, 21, 23, 0)),
        at(2026, 11, 22, 23, 59)
    );
}

#[test]
fn late_against_on_time() {
    let due = at(2026, 11, 16, 9, 0);
    assert_eq!(
        classify(&at(2026, 11, 16, 8, 59), &due, 300),
        Timing::NotDue
    );
    assert_eq!(classify(&at(2026, 11, 16, 9, 0), &due, 300), Timing::OnTime);
    assert_eq!(classify(&at(2026, 11, 16, 9, 5), &due, 300), Timing::OnTime);
    let just_late = tz().with_ymd_and_hms(2026, 11, 16, 9, 5, 1).unwrap();
    assert_eq!(classify(&just_late, &due, 300), Timing::Late);
    assert_eq!(classify(&at(2026, 11, 17, 9, 0), &due, 300), Timing::Late);
}

#[test]
fn missed_runs_are_counted() {
    let s = Schedule::Interval { every_minutes: 60 };
    let due = at(2026, 11, 16, 9, 0);
    assert_eq!(missed_count(&s, &due, &at(2026, 11, 16, 8, 0)), 0);
    assert_eq!(missed_count(&s, &due, &at(2026, 11, 16, 9, 30)), 1);
    assert_eq!(missed_count(&s, &due, &at(2026, 11, 16, 12, 0)), 4);
    let w = weekly(&[1, 3], 540);
    assert_eq!(
        missed_count(&w, &at(2026, 11, 16, 9, 0), &at(2026, 11, 20, 8, 0)),
        2
    );
}

#[test]
fn a_clock_set_back_is_repaired() {
    let s = Schedule::Interval { every_minutes: 60 };
    let now = at(2026, 11, 16, 9, 0);
    assert!(repair_due(&s, &at(2026, 11, 16, 9, 59), &now).is_none());
    assert!(repair_due(&s, &at(2026, 11, 16, 10, 1), &now).is_none());
    assert_eq!(
        repair_due(&s, &at(2026, 11, 17, 9, 0), &now),
        Some(at(2026, 11, 16, 10, 0))
    );
    let w = weekly(&[1], 540);
    assert!(repair_due(&w, &at(2026, 11, 23, 9, 0), &now).is_none());
    assert!(repair_due(&w, &at(2026, 12, 7, 9, 0), &now).is_some());
}

#[test]
fn schedule_rules() {
    assert!(Schedule::Interval { every_minutes: 14 }.validate().is_err());
    assert!(Schedule::Interval { every_minutes: 15 }.validate().is_ok());
    assert!(Schedule::Interval {
        every_minutes: 10_080
    }
    .validate()
    .is_ok());
    assert!(Schedule::Interval {
        every_minutes: 10_081
    }
    .validate()
    .is_err());
    assert!(weekly(&[], 10).validate().is_err());
    assert!(weekly(&[7], 10).validate().is_err());
    assert!(weekly(&[1], 1440).validate().is_err());
    assert_eq!(weekly(&[3, 1, 3], 5).normalized(), weekly(&[1, 3], 5));
    assert_eq!(weekly(&[1, 2], 540).describe(), "Mon, Tue at 09:00");
    assert_eq!(
        Schedule::Interval { every_minutes: 720 }.describe(),
        "every 12 hours"
    );
    assert_eq!(
        Schedule::Interval {
            every_minutes: 1440
        }
        .describe(),
        "every 1 day"
    );
}

#[test]
fn schedule_json_shape() {
    let s: Schedule = serde_json::from_str(r#"{"kind":"interval","everyMinutes":720}"#).unwrap();
    assert_eq!(s, Schedule::Interval { every_minutes: 720 });
    let w: Schedule =
        serde_json::from_str(r#"{"kind":"weekly","days":[1,2],"minute":540}"#).unwrap();
    assert_eq!(w, weekly(&[1, 2], 540));
    assert!(serde_json::to_string(&s).unwrap().contains("everyMinutes"));
}

fn draft(label: &str) -> MissionDraft {
    MissionDraft {
        label: label.into(),
        to: String::new(),
        body: "Run your board update.".into(),
        schedule: Schedule::Interval { every_minutes: 60 },
        enabled: true,
    }
}

#[test]
fn store_add_limits_and_defaults() {
    let mut s = AutomationStore::new("D:\\p");
    let now = at(2026, 11, 16, 9, 0);
    let id = s
        .add_mission(&draft("A"), Approval::Approved, "user", now)
        .unwrap();
    let m = s.mission(&id).unwrap();
    assert_eq!(m.to, "lead", "empty target means the orchestrator");
    assert_eq!(m.next_due_at, "2026-11-16T03:00:00.000Z");
    assert!(m.is_live());
    for i in 1..MAX_MISSIONS {
        s.add_mission(&draft(&format!("M{i}")), Approval::Approved, "lead", now)
            .unwrap();
    }
    let e = s
        .add_mission(&draft("21st"), Approval::Approved, "lead", now)
        .unwrap_err();
    assert!(e.to_string().contains("at most 20"), "{e}");
    // a refused entry does not count
    s.mission_mut(&id).unwrap().approval = Approval::Refused;
    assert!(s
        .add_mission(&draft("fits"), Approval::Approved, "lead", now)
        .is_ok());
}

#[test]
fn webhook_cap_and_validation() {
    let mut s = AutomationStore::new("D:\\p");
    let now = at(2026, 11, 16, 9, 0);
    let d = WebhookDraft {
        name: "Support desk".into(),
        description: String::new(),
        to: "api-dev".into(),
        prompt: "Draft a reply.".into(),
        auth: WebhookAuth::Hmac,
        hold: false,
        enabled: true,
    };
    for _ in 0..MAX_WEBHOOKS {
        s.add_webhook(&d, Approval::Approved, "lead", now).unwrap();
    }
    assert!(s.add_webhook(&d, Approval::Approved, "lead", now).is_err());
    let bad = WebhookDraft {
        to: "temp:abc".into(),
        ..d.clone()
    };
    assert!(
        bad.validate().is_err(),
        "temp:<agent id> is not in version 1"
    );
    assert!(WebhookDraft {
        name: " ".into(),
        ..d.clone()
    }
    .validate()
    .is_err());
    let w = &s.webhooks[0];
    assert_eq!(w.url(4319), format!("http://127.0.0.1:4319/hook/{}", w.id));
    assert!(w.id.starts_with("wh_") && w.id.len() == 15);
}

#[test]
fn label_text_and_target_rules() {
    let d = draft("x");
    assert!(MissionDraft {
        label: "".into(),
        ..d.clone()
    }
    .validate()
    .is_err());
    assert!(MissionDraft {
        body: "x".repeat(MAX_TEXT + 1),
        ..d.clone()
    }
    .validate()
    .is_err());
    assert!(MissionDraft {
        to: "a b".into(),
        ..d.clone()
    }
    .validate()
    .is_err());
    assert!(MissionDraft {
        to: "temp".into(),
        ..d.clone()
    }
    .validate()
    .is_ok());
    assert!(MissionDraft {
        schedule: Schedule::Interval { every_minutes: 5 },
        ..d
    }
    .validate()
    .is_err());
}

#[test]
fn patch_approval_rules() {
    let mut s = AutomationStore::new("D:\\p");
    let id = s
        .add_mission(
            &draft("A"),
            Approval::Approved,
            "lead",
            at(2026, 11, 16, 9, 0),
        )
        .unwrap();
    let m = s.mission(&id).unwrap().clone();
    let p = |f: fn(&mut MissionPatch)| {
        let mut p = MissionPatch::default();
        f(&mut p);
        p
    };
    assert!(!p(|p| p.label = Some("B".into())).needs_approval(&m));
    assert!(!p(|p| p.enabled = Some(false)).needs_approval(&m));
    assert!(!MissionPatch {
        body: Some(m.body.clone()),
        ..Default::default()
    }
    .needs_approval(&m));
    assert!(p(|p| p.body = Some("new".into())).needs_approval(&m));
    assert!(p(|p| p.to = Some("x".into())).needs_approval(&m));
    assert!(p(|p| p.schedule = Some(Schedule::Interval { every_minutes: 30 })).needs_approval(&m));
    let mut off_m = m.clone();
    off_m.enabled = false;
    assert!(p(|p| p.enabled = Some(true)).needs_approval(&off_m));

    let w = Webhook {
        id: "wh_x".into(),
        name: "n".into(),
        description: "".into(),
        to: "lead".into(),
        prompt: "p".into(),
        auth: WebhookAuth::Bearer,
        hold: true,
        enabled: true,
        approval: Approval::Approved,
        created_by: "lead".into(),
        created_at: "".into(),
        last_call: None,
        calls: vec![],
        refused_at: None,
        extra: Map::new(),
    };
    let wp = |f: fn(&mut WebhookPatch)| {
        let mut p = WebhookPatch::default();
        f(&mut p);
        p
    };
    assert!(!wp(|p| p.hold = Some(true)).needs_approval(&w));
    assert!(wp(|p| p.hold = Some(false)).needs_approval(&w));
    assert!(wp(|p| p.auth = Some(WebhookAuth::Hmac)).needs_approval(&w));
    assert!(!wp(|p| p.name = Some("z".into())).needs_approval(&w));
}

#[test]
fn schedule_change_recomputes_due_and_clears_pending() {
    let mut s = AutomationStore::new("D:\\p");
    let now = at(2026, 11, 16, 9, 0);
    let id = s
        .add_mission(&draft("A"), Approval::Approved, "lead", now)
        .unwrap();
    let m = s.mission_mut(&id).unwrap();
    m.pending = Some(Pending {
        due_at: "x".into(),
        missed: 2,
    });
    let p = MissionPatch {
        schedule: Some(Schedule::Interval { every_minutes: 30 }),
        ..Default::default()
    };
    m.apply(&p, now).unwrap();
    assert_eq!(m.next_due_at, "2026-11-16T02:30:00.000Z");
    assert!(m.pending.is_none());
    // an invalid patch changes nothing
    let bad = MissionPatch {
        label: Some("ok".into()),
        body: Some("".into()),
        ..Default::default()
    };
    assert!(m.apply(&bad, now).is_err());
    assert_eq!(m.label, "A");
}

#[test]
fn history_keeps_newest_twenty() {
    let mut s = AutomationStore::new("D:\\p");
    let id = s
        .add_mission(
            &draft("A"),
            Approval::Approved,
            "lead",
            at(2026, 11, 16, 9, 0),
        )
        .unwrap();
    let m = s.mission_mut(&id).unwrap();
    for i in 0..25 {
        m.push_run(RunRecord {
            at: format!("t{i}"),
            ..Default::default()
        });
    }
    assert_eq!(m.runs.len(), HISTORY_KEEP);
    assert_eq!(m.runs[0].at, "t24");
    assert_eq!(m.last_run.as_ref().unwrap().at, "t24");
    assert!(s.floor_copy().missions[0].runs.is_empty());
    assert!(s.floor_copy().missions[0].last_run.is_some());
}

#[test]
fn refused_entries_go_after_seven_days() {
    let mut s = AutomationStore::new("D:\\p");
    let now = at(2026, 11, 16, 9, 0);
    let a = s
        .add_mission(&draft("A"), Approval::Refused, "lead", now)
        .unwrap();
    let b = s
        .add_mission(&draft("B"), Approval::Refused, "lead", now)
        .unwrap();
    let t0 = Utc.with_ymd_and_hms(2026, 11, 1, 0, 0, 0).unwrap();
    s.mission_mut(&a).unwrap().refused_at = Some(fmt_time(t0));
    s.mission_mut(&b).unwrap().refused_at = Some(fmt_time(t0 + Duration::days(8)));
    assert_eq!(
        s.purge_refused(t0 + Duration::days(8) + Duration::hours(1)),
        1
    );
    assert!(s.mission(&a).is_none() && s.mission(&b).is_some());
}

#[test]
fn store_roundtrip_and_old_file_loads() {
    let d = crate::testutil::tempdir();
    let p = store_path(&d, "D:\\Koding\\Project");
    let mut s = AutomationStore::new("D:\\Koding\\Project");
    s.add_mission(
        &draft("A"),
        Approval::Waiting,
        "lead",
        at(2026, 11, 16, 9, 0),
    )
    .unwrap();
    s.save(&p).unwrap();
    assert_eq!(AutomationStore::load(&p, "x").unwrap(), s);
    assert!(AutomationStore::load(&d.join("none.json"), "F")
        .unwrap()
        .missions
        .is_empty());
    std::fs::write(
        &p,
        r#"{"missions":[{"id":"m_1","label":"L","body":"b","schedule":{"kind":"interval","everyMinutes":60},"futureField":3}]}"#,
    )
    .unwrap();
    let l = AutomationStore::load(&p, "F").unwrap();
    assert_eq!(l.folder, "F");
    assert!(l.missions[0].enabled && l.missions[0].approval == Approval::Approved);
    assert_eq!(l.missions[0].extra["futureField"], 3);
    // a broken file is an error, not a reset
    std::fs::write(&p, "{ nope").unwrap();
    assert!(AutomationStore::load(&p, "F").is_err());
}

#[test]
fn floor_key_ignores_spelling() {
    assert_eq!(floor_key("D:\\Koding\\P"), floor_key("d:/koding/p/"));
    assert_ne!(floor_key("D:\\Koding\\P"), floor_key("D:\\Koding\\Q"));
    assert_eq!(floor_key("D:\\a").len(), 16);
}
