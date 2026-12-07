//! Demo data for the Activity tab (M12-F01): the same agents as `design/mock-activity.js`.
//! A full agent (Claude Code), the orchestrator, a partial agent (any other provider), an
//! archived agent with nothing yet, paging, search and a live turn that adds entries as the
//! demo runs, so "n new" and the stay-at-bottom rule can be tried with `AM_DEMO=1`.

use std::collections::HashMap;

use crate::activity::*;
use crate::model::{AgentKind, Provider};

/// The demo answers pages of this size, so "Load older" shows up with a small seed.
pub const DEMO_PAGE: usize = 40;
/// Ticks (66 ms) between the live steps.
const LIVE_EVERY: u64 = 75;

struct Gen {
    seq: u64,
    items: Vec<ActivityEntry>,
}

impl Gen {
    fn new(start: u64) -> Self {
        Self {
            seq: start,
            items: vec![],
        }
    }

    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn push(&mut self, e: ActivityEntry) {
        self.items.push(e);
    }

    #[allow(clippy::too_many_arguments)]
    fn tool(
        &mut self,
        turn: u32,
        t: &str,
        name: &str,
        input: &str,
        ok: Option<bool>,
        ms: u64,
        error: Option<&str>,
        files: &[(&str, FileOp)],
    ) {
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: t.into(),
            turn: Some(turn),
            src: Src::Hook,
            running: false,
            ms: Some(ms),
            ok,
            detail: Detail::Tool {
                tool: name.into(),
                input: input.into(),
                files: files
                    .iter()
                    .map(|(p, op)| FileChange {
                        path: (*p).into(),
                        op: *op,
                    })
                    .collect(),
                error: error.map(Into::into),
                interrupt: false,
                cut: input.chars().count() >= 1890,
            },
        });
    }

    fn ok(&mut self, turn: u32, t: &str, name: &str, input: &str, ms: u64) {
        let files: Vec<(&str, FileOp)> = match name {
            "Write" => vec![(input, FileOp::Write)],
            "Edit" => vec![(input, FileOp::Edit)],
            _ => vec![],
        };
        self.tool(turn, t, name, input, Some(true), ms, None, &files);
    }

    fn fail(&mut self, turn: u32, t: &str, input: &str, ms: u64, error: &str) {
        self.tool(turn, t, "Bash", input, Some(false), ms, Some(error), &[]);
    }

    fn msg_in(
        &mut self,
        turn: Option<u32>,
        t: &str,
        from: &str,
        act: &str,
        work: &str,
        subject: &str,
    ) {
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: t.into(),
            turn,
            src: Src::App,
            running: false,
            ms: None,
            ok: None,
            detail: Detail::MsgIn {
                msg: format!("m-{seq}"),
                from: from.into(),
                act: act.into(),
                subject: subject.into(),
                work: work.into(),
            },
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn msg_out(
        &mut self,
        turn: Option<u32>,
        t: &str,
        to: &str,
        act: &str,
        work: &str,
        subject: &str,
        failed: Option<&str>,
    ) {
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: t.into(),
            turn,
            src: Src::App,
            running: false,
            ms: None,
            ok: None,
            detail: Detail::MsgOut {
                msg: format!("m-{seq}"),
                to: to.into(),
                act: act.into(),
                subject: subject.into(),
                work: work.into(),
                failed: failed.map(Into::into),
            },
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn delivery(
        &mut self,
        t: &str,
        source: Source,
        kind_text: &str,
        steer: bool,
        proof: Proof,
        failed: bool,
        ms: u64,
        item: &str,
        error: Option<&str>,
        note: Option<&str>,
    ) {
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: t.into(),
            turn: None,
            src: Src::App,
            running: false,
            ms: Some(ms),
            ok: None,
            detail: Detail::Delivery {
                item: item.into(),
                source,
                kind_text: kind_text.into(),
                steer,
                proof,
                failed,
                error: error.map(Into::into),
                note: note.map(Into::into),
            },
        });
    }

    fn guard(
        &mut self,
        turn: Option<u32>,
        t: &str,
        what: &str,
        level: &str,
        rule: &str,
        detail: &str,
    ) {
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: t.into(),
            turn,
            src: Src::App,
            running: false,
            ms: None,
            ok: None,
            detail: Detail::Guard {
                what: what.into(),
                level: level.into(),
                rule: rule.into(),
                detail: detail.into(),
            },
        });
    }

    fn session(&mut self, t: &str, what: &str, detail: &str) {
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: t.into(),
            turn: None,
            src: Src::App,
            running: false,
            ms: None,
            ok: None,
            detail: Detail::Session {
                what: what.into(),
                detail: detail.into(),
            },
        });
    }

    fn gap(&mut self, why: &str, from: &str, to: &str) {
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: from.into(),
            turn: None,
            src: Src::App,
            running: false,
            ms: None,
            ok: None,
            detail: Detail::Gap {
                why: why.into(),
                from: from.into(),
                to: to.into(),
            },
        });
    }

    /// A turn row; its counts are taken from the calls pushed after it (`body` pushes them).
    #[allow(clippy::too_many_arguments)]
    fn turn(
        &mut self,
        n: u32,
        t: &str,
        ms: Option<u64>,
        end: Option<TurnEnd>,
        by: TurnBy,
        source: Option<Source>,
        kind_text: &str,
        steer: bool,
        prompt: Option<&str>,
        tokens: Option<u64>,
        screen: bool,
        body: impl FnOnce(&mut Gen),
    ) {
        let head_at = self.items.len();
        let seq = self.next();
        self.push(ActivityEntry {
            seq,
            time: t.into(),
            turn: Some(n),
            src: if screen { Src::Screen } else { Src::Hook },
            running: end.is_none(),
            ms,
            ok: None,
            detail: Detail::Turn {
                n,
                by,
                source,
                kind_text: kind_text.into(),
                steer,
                prompt: prompt.map(Into::into),
                end,
                tools: 0,
                failed: 0,
                files: 0,
                tokens,
            },
        });
        body(self);
        let kids: Vec<ActivityEntry> = self.items[head_at + 1..].to_vec();
        let refs: Vec<&ActivityEntry> = kids.iter().collect();
        let head = self.items[head_at].clone();
        let (t_, f_, fl_) = {
            let mut h = head.clone();
            if let Detail::Turn { end, .. } = &mut h.detail {
                *end = None;
            }
            turn_counts(&h, &refs)
        };
        if let Detail::Turn {
            tools,
            failed,
            files,
            ..
        } = &mut self.items[head_at].detail
        {
            *tools = t_;
            *failed = f_;
            *files = fl_;
        }
    }
}

fn older_turn(g: &mut Gen, n: u32, start: &str) {
    const TOOLS: [(&str, &str); 7] = [
        ("Read", "Cargo.toml"),
        ("Grep", "\"axum\" in ."),
        ("Read", "src\\main.rs"),
        ("Edit", "src\\main.rs"),
        ("Bash", "cargo check"),
        ("Read", "README.md"),
        ("Glob", "migrations/*.sql"),
    ];
    const PROMPTS: [&str; 8] = [
        "Read the repo and say what is here",
        "Add the health route",
        "Set up sqlx",
        "Add the invoices table",
        "List what is missing for INV-14",
        "Wire the router",
        "Add tracing",
        "Run clippy and fix",
    ];
    let k = 2 + (n % 3) as usize;
    g.turn(
        n,
        start,
        Some((k as u64 * 40 + 30) * 1000),
        Some(TurnEnd::Stop),
        if n % 2 == 1 {
            TurnBy::Typed
        } else {
            TurnBy::Queue
        },
        Some(Source::User),
        "prompt",
        false,
        Some(PROMPTS[(n as usize - 1) % 8]),
        Some(2000 + n as u64 * 700),
        false,
        |g| {
            for i in 0..k {
                let (name, input) = TOOLS[(n as usize + i) % TOOLS.len()];
                g.ok(
                    n,
                    &format!("08:{:02}:{:02}", (n * 3) % 60, 8 + i * 9),
                    name,
                    input,
                    60 + i as u64 * 140,
                );
            }
        },
    );
}

fn full(g: &mut Gen) {
    g.session(
        "06:58:02",
        "start",
        "Session started (claude --model sonnet-5.5) · brief confirmed by hook",
    );
    g.delivery(
        "06:58:04",
        Source::App,
        "start brief (code 3M8D)",
        false,
        Proof::Ack,
        false,
        2100,
        "q-0001",
        None,
        None,
    );
    for (n, t) in [
        (1, "06:58:05"),
        (2, "07:12:44"),
        (3, "07:30:10"),
        (4, "07:51:29"),
        (5, "08:10:12"),
        (6, "08:24:40"),
    ] {
        older_turn(g, n, t);
    }
    g.msg_in(
        None,
        "08:31:02",
        "lead",
        "inform",
        "INV-12",
        "Schema review passed",
    );
    older_turn(g, 7, "08:40:05");
    older_turn(g, 8, "08:58:30");
    g.msg_in(
        None,
        "09:12:03",
        "lead",
        "request",
        "INV-14",
        "Invoice totals endpoint",
    );
    g.delivery(
        "09:12:39",
        Source::Agent("lead".into()),
        "1 message",
        false,
        Proof::Hook,
        false,
        600,
        "q-0091",
        None,
        None,
    );
    g.turn(9, "09:12:40", Some(1_571_000), Some(TurnEnd::Stop), TurnBy::Queue, Some(Source::Agent("lead".into())), "request INV-14", false,
        Some("New messages (1): from lead · request · INV-14 \"Invoice totals endpoint\""), Some(41_200), false, |g| {
            g.ok(9, "09:12:44", "Read", "src\\routes\\mod.rs", 90);
            g.ok(9, "09:12:47", "Read", "src\\invoice.rs", 80);
            g.ok(9, "09:12:55", "Grep", "\"struct Invoice\" in src", 210);
            g.ok(9, "09:13:20", "Glob", "src/**/*.rs", 40);
            g.ok(9, "09:15:02", "Write", "src\\routes\\totals.rs", 120);
            g.ok(9, "09:15:40", "Edit", "src\\routes\\mod.rs", 150);
            g.ok(9, "09:17:11", "Write", "src\\totals.rs", 110);
            let heredoc = format!("cat <<'EOF' > scripts\\seed_invoices.sql\n{}…", "INSERT INTO invoices (id, customer_id, net, vat_rate) VALUES (1000, 1, 120.50, 0.1100);\n".repeat(22));
            g.ok(9, "09:18:30", "Bash", &heredoc.chars().take(1890).collect::<String>(), 300);
            g.ok(9, "09:19:02", "Bash", "cargo build -p invoice-api", 31_200);
            g.ok(9, "09:21:15", "Bash", "cargo test -p invoice-api -- --nocapture --test-threads=1 totals::rounds_half_even totals::sums_line_items totals::vat_per_line", 9_400);
            g.ok(9, "09:25:10", "Edit", "tests\\api.rs", 140);
            g.ok(9, "09:31:44", "Bash", "cargo test -p invoice-api", 6_810);
            g.msg_out(Some(9), "09:38:44", "lead", "done", "INV-14", "Invoice totals endpoint: done", None);
        });
    g.msg_in(
        None,
        "10:05:17",
        "ui-dev",
        "query",
        "INV-14",
        "Totals rounding: half-even or half-up?",
    );
    g.delivery(
        "10:05:20",
        Source::Agent("ui-dev".into()),
        "1 message",
        false,
        Proof::Hook,
        false,
        500,
        "q-0094",
        None,
        None,
    );
    g.turn(
        10,
        "10:05:21",
        Some(263_000),
        Some(TurnEnd::Stop),
        TurnBy::Queue,
        Some(Source::Agent("ui-dev".into())),
        "query INV-14",
        false,
        Some("New messages (1): from ui-dev · query · INV-14"),
        Some(6_900),
        false,
        |g| {
            g.ok(10, "10:05:30", "Read", "src\\totals.rs", 70);
            g.ok(10, "10:06:02", "Grep", "\"round\" in src", 180);
            g.msg_out(
                Some(10),
                "10:09:41",
                "ui-dev",
                "inform",
                "INV-14",
                "Rounding is half-even",
                None,
            );
        },
    );
    g.turn(
        11,
        "10:11:02",
        Some(88_000),
        Some(TurnEnd::Unknown),
        TurnBy::Typed,
        None,
        "prompt",
        false,
        Some("check the migration before you go on"),
        Some(3_100),
        false,
        |g| {
            g.ok(11, "10:11:09", "Read", "migrations\\0008_vat_rate.sql", 60);
            g.ok(11, "10:11:40", "Bash", "cargo sqlx migrate info", 1_900);
            g.tool(
                11,
                "10:12:21",
                "Bash",
                "cargo sqlx migrate run",
                None,
                0,
                None,
                &[],
            );
            if let Some(e) = g.items.last_mut() {
                e.ms = None;
            }
        },
    );
    g.gap("app-closed", "10:12:30", "10:19:05");
    g.session("10:19:05", "restart", "App started again · session resumed (claude -c) · turn 11 and 1 call closed as \"not known\"");
    g.delivery("10:24:10", Source::User, "prompt", false, Proof::None, true, 12_000, "q-0097",
        Some("Text stayed in the input box after Enter and one retry (screen check). The queue paused."), None);
    g.delivery(
        "10:26:38",
        Source::User,
        "prompt (Retry)",
        false,
        Proof::Hook,
        false,
        700,
        "q-0097",
        None,
        None,
    );
    g.turn(12, "10:26:40", Some(718_000), Some(TurnEnd::Stop), TurnBy::Queue, Some(Source::User), "prompt", false,
        Some("Fix the gross total rounding (off by 0.01), then smoke-test the route on localhost."), Some(22_600), false, |g| {
            g.ok(12, "10:26:44", "Read", "src\\totals.rs", 100);
            g.ok(12, "10:26:51", "Grep", "\"round_half_even\" in src", 200);
            g.ok(12, "10:27:30", "Edit", "src\\totals.rs", 300);
            g.ok(12, "10:28:02", "Write", "tests\\totals_rounding.rs", 100);
            g.fail(12, "10:28:10", "cargo test -p invoice-api", 6_800,
                "Exit code 101\n\nrunning 43 tests\ntest totals::rounds_half_even ... FAILED\n\nthread 'totals::rounds_half_even' panicked at src/totals.rs:41:9:\nassertion `left == right` failed\n  left: \"12.34\"\n right: \"12.35\"\n\ntest result: FAILED. 42 passed; 1 failed");
            g.ok(12, "10:31:47", "Edit", "src\\totals.rs", 200);
            g.ok(12, "10:32:15", "Bash", "curl -s -H \"Authorization: Bearer ***\" http://localhost:8080/invoices/42/totals", 400);
            g.tool(12, "10:33:02", "Task", "Check rounding edge cases in the totals tests", None, 0, None, &[]);
            if let Some(e) = g.items.last_mut() {
                e.ms = None;
            }
            g.msg_out(Some(12), "10:38:20", "lead", "done", "INV-14", "Rounding fixed: gross total matches", None);
            g.msg_out(Some(12), "10:38:31", "qa-bot", "request", "INV-14", "Smoke test the totals route", Some("unknown recipient \"qa-bot\""));
        });
    g.msg_in(
        None,
        "10:39:58",
        "lead",
        "request",
        "INV-16",
        "Pagination on /invoices",
    );
    g.msg_in(
        None,
        "10:39:59",
        "lead",
        "note",
        "INV-16",
        "Reviewer queued after INV-16",
    );
    g.delivery(
        "10:40:01",
        Source::Agent("lead".into()),
        "2 messages (request + note)",
        false,
        Proof::Hook,
        false,
        500,
        "q-0099",
        None,
        None,
    );
    g.turn(13, "10:40:02", Some(387_000), Some(TurnEnd::Interrupted), TurnBy::Queue, Some(Source::Agent("lead".into())), "request + note INV-16", false,
        Some("New messages (2): from lead · request · INV-16 \"Pagination on /invoices\" …"), Some(12_400), false, |g| {
            g.ok(13, "10:40:10", "Read", "src\\routes\\invoices.rs", 90);
            g.ok(13, "10:41:22", "Edit", "src\\routes\\invoices.rs", 250);
            let err = "error: set `DATABASE_URL` to use query macros online, or run `cargo sqlx prepare` to update the query cache";
            g.fail(13, "10:42:05", "cargo sqlx prepare", 2_100, err);
            g.fail(13, "10:43:11", "cargo sqlx prepare", 2_000, err);
            g.fail(13, "10:44:08", "cargo sqlx prepare", 2_000, err);
            g.guard(Some(13), "10:44:12", "breaker", "steer", "same failing command 3 times in 5 min", "cargo sqlx prepare · a steer message was sent to api-dev");
            g.fail(13, "10:44:40", "cargo sqlx prepare --database-url postgres://app:***@localhost:5432/invoices", 108_600, "Interrupted by the user (Esc), before a Steer.");
            if let Some(Detail::Tool { interrupt, .. }) = g.items.last_mut().map(|e| &mut e.detail) {
                *interrupt = true;
            }
        });
    g.delivery(
        "10:46:29",
        Source::User,
        "prompt",
        true,
        Proof::Hook,
        false,
        400,
        "q-0101",
        None,
        Some("interrupted the turn (Esc), then typed"),
    );
    g.turn(
        14,
        "10:46:31",
        None,
        None,
        TurnBy::Queue,
        Some(Source::User),
        "prompt",
        true,
        Some("Use the staging database, not production."),
        Some(8_800),
        false,
        |g| {
            g.ok(14, "10:46:38", "Read", ".env.staging", 60);
            g.ok(14, "10:46:52", "Grep", "\"DATABASE_URL\" in .", 170);
            g.msg_in(
                Some(14),
                "10:47:40",
                "lead",
                "note",
                "INV-16",
                "Staging DB is read-only after 18:00",
            );
            g.ok(14, "10:48:05", "Edit", "src\\db.rs", 220);
            g.tool(
                14,
                "10:48:31",
                "Bash",
                "cargo sqlx prepare --database-url postgres://app:***@staging-db:5432/invoices",
                None,
                0,
                None,
                &[],
            );
            if let Some(e) = g.items.last_mut() {
                e.running = true;
                e.ms = None;
            }
        },
    );
}

fn partial(g: &mut Gen) {
    g.session(
        "13:02:10",
        "start",
        "Session started (agy) · brief confirmed on screen",
    );
    g.delivery(
        "13:02:12",
        Source::App,
        "start brief (code 7KQ2)",
        false,
        Proof::Screen,
        false,
        1_400,
        "q-0002",
        None,
        None,
    );
    g.turn(
        1,
        "13:02:13",
        Some(160_000),
        Some(TurnEnd::Stop),
        TurnBy::Queue,
        Some(Source::App),
        "start brief",
        false,
        None,
        None,
        true,
        |_| {},
    );
    g.msg_in(
        None,
        "13:10:00",
        "lead",
        "request",
        "DOC-3",
        "User guide: the Activity tab",
    );
    g.delivery(
        "13:10:02",
        Source::Agent("lead".into()),
        "1 message",
        false,
        Proof::Screen,
        false,
        1_100,
        "q-0003",
        None,
        None,
    );
    g.turn(
        2,
        "13:10:03",
        Some(552_000),
        Some(TurnEnd::Stop),
        TurnBy::Queue,
        Some(Source::Agent("lead".into())),
        "request DOC-3",
        false,
        None,
        None,
        true,
        |g| {
            g.msg_out(
                Some(2),
                "13:19:01",
                "lead",
                "done",
                "DOC-3",
                "Draft in docs/activity.md",
                None,
            );
        },
    );
    g.guard(
        None,
        "13:21:40",
        "limit",
        "steer",
        "Antigravity 5-hour window at 90 %",
        "new work for this role goes to the next listed model",
    );
    g.turn(
        3,
        "13:22:05",
        None,
        None,
        TurnBy::Typed,
        None,
        "prompt",
        false,
        None,
        None,
        true,
        |_| {},
    );
}

fn orchestrator(g: &mut Gen) {
    g.msg_in(
        None,
        "10:38:20",
        "api-dev",
        "done",
        "INV-14",
        "Rounding fixed: gross total matches",
    );
    g.delivery(
        "10:38:22",
        Source::Agent("api-dev".into()),
        "1 message",
        false,
        Proof::Hook,
        false,
        400,
        "q-0310",
        None,
        None,
    );
    g.turn(
        31,
        "10:38:23",
        Some(98_000),
        Some(TurnEnd::Stop),
        TurnBy::Queue,
        Some(Source::Agent("api-dev".into())),
        "done INV-14",
        false,
        Some("New messages (1): from api-dev · done · INV-14"),
        Some(5_400),
        false,
        |g| {
            g.ok(31, "10:38:30", "Read", ".agentmonitor\\tasks.json", 50);
            g.ok(31, "10:38:51", "Edit", ".agentmonitor\\tasks.json", 90);
            g.ok(
                31,
                "10:39:30",
                "Write",
                ".agentmonitor\\agents\\lead\\outbox\\to-api-dev-inv16.json",
                40,
            );
            g.msg_out(
                Some(31),
                "10:39:58",
                "api-dev",
                "request",
                "INV-16",
                "Pagination on /invoices",
                None,
            );
            g.msg_out(
                Some(31),
                "10:39:59",
                "api-dev",
                "note",
                "INV-16",
                "Reviewer queued after INV-16",
                None,
            );
            g.ok(
                31,
                "10:40:20",
                "Write",
                ".agentmonitor\\requests\\temp-reviewer.json",
                40,
            );
        },
    );
    g.session(
        "10:40:25",
        "temp",
        "Temp temp-7f3a started from this request (shown in the event log too)",
    );
}

/// Hooks silent for a while (the 30 second fallback): a gap, and a turn timed from the screen.
fn fallback(g: &mut Gen) {
    g.turn(
        20,
        "11:01:10",
        Some(64_000),
        Some(TurnEnd::Stop),
        TurnBy::Queue,
        Some(Source::User),
        "prompt",
        false,
        Some("Add the cursor to the response"),
        Some(4_200),
        false,
        |g| {
            g.ok(20, "11:01:14", "Read", "src\\routes\\invoices.rs", 80);
            g.ok(20, "11:01:40", "Edit", "src\\routes\\invoices.rs", 210);
        },
    );
    g.gap("telemetry-lost", "11:02:14", "11:09:40");
    g.turn(
        21,
        "11:03:02",
        Some(291_000),
        Some(TurnEnd::Stop),
        TurnBy::Queue,
        Some(Source::Agent("lead".into())),
        "request INV-16",
        false,
        None,
        None,
        true,
        |g| {
            g.msg_out(
                Some(21),
                "11:07:50",
                "lead",
                "query",
                "INV-16",
                "Max page size 200 or 500?",
                None,
            );
        },
    );
    g.turn(
        22,
        "11:09:41",
        Some(33_000),
        Some(TurnEnd::Stop),
        TurnBy::Typed,
        None,
        "prompt",
        false,
        Some("go on"),
        Some(1_900),
        false,
        |g| {
            g.ok(22, "11:09:45", "Read", "src\\pagination.rs", 70);
        },
    );
}

fn unknown(g: &mut Gen) {
    let seq = g.next();
    g.push(ActivityEntry {
        seq,
        time: "10:50:02".into(),
        turn: None,
        src: Src::App,
        running: false,
        ms: None,
        ok: None,
        detail: Detail::Unknown { raw: format!("{{\"v\":2,\"seq\":{seq},\"kind\":\"review-note\",\"turn\":14,\"src\":\"app\",\"note\":\"…\"}}") },
    });
}

/// What the demo shows for one agent.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seed {
    Full,
    Fallback,
    Orchestrator,
    Partial,
    Empty,
}

struct Agent {
    items: Vec<ActivityEntry>,
    partial: bool,
    /// Index into `items` of the running tool of the live turn, if any.
    live_turn: Option<u32>,
    live_steps: u32,
}

#[derive(Default)]
pub struct DemoActivity {
    agents: HashMap<String, Agent>,
    watched: Vec<String>,
    on: bool,
    ticks: u64,
}

impl DemoActivity {
    pub fn new() -> Self {
        Self {
            on: true,
            ..Default::default()
        }
    }

    fn seed_for(
        &self,
        kind: AgentKind,
        provider: Provider,
        archived: bool,
        nth_claude: usize,
    ) -> Seed {
        if archived {
            Seed::Empty
        } else if kind == AgentKind::Lead {
            Seed::Orchestrator
        } else if provider != Provider::ClaudeCode {
            Seed::Partial
        } else if nth_claude % 2 == 1 {
            Seed::Fallback
        } else {
            Seed::Full
        }
    }

    /// Make the agent's demo timeline on first use.
    fn ensure(&mut self, id: &str, kind: AgentKind, provider: Provider, archived: bool) {
        if self.agents.contains_key(id) {
            return;
        }
        let nth = self.agents.values().filter(|a| !a.partial).count();
        let seed = self.seed_for(kind, provider, archived, nth);
        let mut g = Gen::new(match seed {
            Seed::Full => 4700,
            Seed::Fallback => 7000,
            Seed::Orchestrator => 300,
            _ => 900,
        });
        match seed {
            Seed::Full => {
                full(&mut g);
                unknown(&mut g);
            }
            Seed::Fallback => fallback(&mut g),
            Seed::Orchestrator => orchestrator(&mut g),
            Seed::Partial => partial(&mut g),
            Seed::Empty => {}
        }
        let live_turn = g.items.iter().rev().find_map(|e| match &e.detail {
            Detail::Turn { n, end: None, .. } if seed == Seed::Full => Some(*n),
            _ => None,
        });
        self.agents.insert(
            id.to_string(),
            Agent {
                items: g.items,
                partial: matches!(seed, Seed::Partial),
                live_turn,
                live_steps: 0,
            },
        );
    }

    pub fn load(&mut self, agent: &AgentRef, before: Option<u64>, limit: usize) -> ActivityNote {
        self.ensure(&agent.id, agent.kind, agent.provider, agent.archived);
        let a = &self.agents[&agent.id];
        let older: Vec<&ActivityEntry> = a
            .items
            .iter()
            .filter(|e| before.is_none_or(|b| e.seq < b))
            .collect();
        let take = limit.min(DEMO_PAGE);
        let from = older.len().saturating_sub(take);
        let entries: Vec<ActivityEntry> = older[from..].iter().map(|e| (*e).clone()).collect();
        ActivityNote::Page {
            agent: agent.id.clone(),
            page: ActivityPage {
                entries,
                has_older: from > 0,
                partial: a.partial,
                on: self.on,
            },
        }
    }

    pub fn watch(&mut self, id: &str) {
        if !self.watched.iter().any(|w| w == id) {
            self.watched.push(id.to_string());
        }
    }

    pub fn unwatch(&mut self, id: &str) {
        self.watched.retain(|w| w != id);
    }

    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Search all of the agent's demo history (newest first, at most `limit`).
    pub fn search(&mut self, agent: &AgentRef, q: &ActivityQuery) -> ActivityNote {
        self.ensure(&agent.id, agent.kind, agent.provider, agent.archived);
        let a = &self.agents[&agent.id];
        let mut probe = AgentActivity {
            search: q.text.clone(),
            failed_only: q.failed_only,
            partial: a.partial,
            ..Default::default()
        };
        for c in Chip::ALL {
            if !q.chips.contains(&c) {
                probe.toggle_chip(c);
            }
        }
        let mut hits: Vec<ActivityEntry> = a
            .items
            .iter()
            .rev()
            .filter(|e| probe.matches(e))
            .cloned()
            .collect();
        let more = hits.len() > q.limit;
        hits.truncate(q.limit);
        ActivityNote::Found {
            agent: agent.id.clone(),
            query: q.text.clone(),
            entries: hits,
            more,
        }
    }

    /// One live step every few seconds for a watched agent whose last turn is running: the
    /// running call ends and the next one starts; after a few steps the turn ends.
    pub fn step(&mut self) -> Vec<ActivityNote> {
        self.ticks += 1;
        if self.ticks % LIVE_EVERY != 0 {
            return vec![];
        }
        let mut out = vec![];
        for id in self.watched.clone() {
            let Some(a) = self.agents.get_mut(&id) else {
                continue;
            };
            let Some(n) = a.live_turn else { continue };
            let mut changed: Vec<ActivityEntry> = vec![];
            // Close the running call.
            if let Some(e) = a.items.iter_mut().rev().find(|e| e.running && !e.is_turn()) {
                e.running = false;
                e.ok = Some(true);
                e.ms = Some(7_400);
                changed.push(e.clone());
            }
            a.live_steps += 1;
            let seq = a.items.last().map_or(1, |e| e.seq) + 1;
            if a.live_steps >= 5 {
                // The turn ends.
                if let Some(h) = a
                    .items
                    .iter_mut()
                    .find(|e| matches!(&e.detail, Detail::Turn { n: m, .. } if *m == n))
                {
                    h.running = false;
                    h.ms = Some(412_000);
                    if let Detail::Turn {
                        end,
                        tools,
                        failed,
                        files,
                        ..
                    } = &mut h.detail
                    {
                        *end = Some(TurnEnd::Stop);
                        *tools += a.live_steps - 1;
                        *failed += 0;
                        *files += 0;
                    }
                    changed.push(h.clone());
                }
                a.live_turn = None;
            } else {
                const NEXT: [(&str, &str); 4] = [
                    ("Read", "src\\db.rs"),
                    ("Grep", "\"sqlx::query\" in src"),
                    ("Edit", "src\\routes\\invoices.rs"),
                    ("Bash", "cargo test -p invoice-api"),
                ];
                let (name, input) = NEXT[(a.live_steps as usize - 1) % NEXT.len()];
                let files = match name {
                    "Edit" => vec![FileChange {
                        path: input.into(),
                        op: FileOp::Edit,
                    }],
                    _ => vec![],
                };
                let e = ActivityEntry {
                    seq,
                    time: chrono::Local::now().format("%H:%M:%S").to_string(),
                    turn: Some(n),
                    src: Src::Hook,
                    running: true,
                    ms: None,
                    ok: None,
                    detail: Detail::Tool {
                        tool: name.into(),
                        input: input.into(),
                        files,
                        error: None,
                        interrupt: false,
                        cut: false,
                    },
                };
                a.items.push(e.clone());
                changed.push(e);
            }
            out.push(ActivityNote::New {
                agent: id.clone(),
                entries: changed,
            });
        }
        out
    }
}

/// What the demo needs to know about an agent.
#[derive(Debug, Clone)]
pub struct AgentRef {
    pub id: String,
    pub kind: AgentKind,
    pub provider: Provider,
    pub archived: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aref(id: &str, kind: AgentKind, p: Provider, archived: bool) -> AgentRef {
        AgentRef {
            id: id.into(),
            kind,
            provider: p,
            archived,
        }
    }

    fn page(n: ActivityNote) -> ActivityPage {
        match n {
            ActivityNote::Page { page, .. } => page,
            _ => panic!("not a page"),
        }
    }

    #[test]
    fn the_full_agent_has_turns_failed_calls_a_gap_and_a_running_turn() {
        let mut d = DemoActivity::new();
        let a = aref("api-dev", AgentKind::Agent, Provider::ClaudeCode, false);
        let mut ui = AgentActivity::default();
        let mut p = page(d.load(&a, None, PAGE));
        assert!(p.has_older, "the demo page is small, so Load older shows");
        assert!(!p.partial && p.on);
        // Load every older page, as the button would.
        loop {
            let before = p.entries.first().map(|e| e.seq);
            ui.loading_older = ui.loaded;
            ui.apply_page(p.clone());
            if !p.has_older {
                break;
            }
            p = page(d.load(&a, before, PAGE));
        }
        assert!(
            ui.entries.iter().any(|e| e.running && !e.is_turn()),
            "a running call"
        );
        assert!(ui
            .entries
            .iter()
            .any(|e| e.is_failed() && matches!(e.detail, Detail::Tool { .. })));
        assert!(ui
            .entries
            .iter()
            .any(|e| matches!(e.detail, Detail::Gap { .. })));
        assert!(ui
            .entries
            .iter()
            .any(|e| matches!(e.detail, Detail::Unknown { .. })));
        assert!(
            ui.entries
                .iter()
                .any(|e| e.ok.is_none() && !e.running && matches!(e.detail, Detail::Tool { .. })),
            "a call whose end is not known"
        );
        assert_eq!(ui.turn_count(), 14);
        let seqs: Vec<u64> = ui.entries.iter().map(|e| e.seq).collect();
        let mut s = seqs.clone();
        s.sort();
        s.dedup();
        assert_eq!(seqs, s, "sorted and unique");
    }

    #[test]
    fn a_non_claude_agent_is_partial_and_an_archived_one_is_empty() {
        let mut d = DemoActivity::new();
        let p = page(d.load(
            &aref("docs", AgentKind::Agent, Provider::Antigravity, false),
            None,
            PAGE,
        ));
        assert!(p.partial);
        assert!(p
            .entries
            .iter()
            .all(|e| !matches!(e.detail, Detail::Tool { .. })));
        let e = page(d.load(
            &aref("old", AgentKind::Agent, Provider::ClaudeCode, true),
            None,
            PAGE,
        ));
        assert!(e.entries.is_empty());
    }

    #[test]
    fn search_all_history_reaches_the_oldest_page() {
        let mut d = DemoActivity::new();
        let a = aref("api-dev", AgentKind::Agent, Provider::ClaudeCode, false);
        let q = ActivityQuery {
            text: "Cargo.toml".into(),
            chips: Chip::ALL.to_vec(),
            failed_only: false,
            limit: PAGE,
        };
        match d.search(&a, &q) {
            ActivityNote::Found { entries, more, .. } => {
                assert!(!entries.is_empty());
                assert!(!more);
                assert!(
                    entries[0].seq >= entries[entries.len() - 1].seq,
                    "newest first"
                );
            }
            _ => panic!(),
        }
    }

    #[test]
    fn the_live_turn_adds_a_call_every_step_and_ends_after_five() {
        let mut d = DemoActivity::new();
        let a = aref("api-dev", AgentKind::Agent, Provider::ClaudeCode, false);
        d.load(&a, None, PAGE);
        d.watch("api-dev");
        let mut ui = AgentActivity::default();
        ui.apply_page(page(d.load(&a, None, PAGE)));
        let mut notes = 0;
        for _ in 0..LIVE_EVERY * 6 {
            for n in d.step() {
                if let ActivityNote::New { entries, .. } = n {
                    notes += 1;
                    ui.apply_new(entries);
                }
            }
        }
        assert_eq!(notes, 5);
        let head = ui
            .entries
            .iter()
            .find(|e| matches!(&e.detail, Detail::Turn { n: 14, .. }))
            .unwrap();
        assert!(!head.running, "the live turn ended");
        assert!(
            !ui.entries.iter().any(|e| e.running),
            "no call left running"
        );
        d.unwatch("api-dev");
        assert!(d.step().is_empty());
    }

    #[test]
    fn the_orchestrator_has_its_own_timeline() {
        let mut d = DemoActivity::new();
        let p = page(d.load(
            &aref("lead", AgentKind::Lead, Provider::ClaudeCode, false),
            None,
            PAGE,
        ));
        assert!(p
            .entries
            .iter()
            .any(|e| matches!(&e.detail, Detail::Turn { n: 31, .. })));
    }
}
