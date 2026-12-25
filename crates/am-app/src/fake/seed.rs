//! Demo seed data (moved out of `fake.rs`, M9-F01).

use super::*;

pub(super) fn ellipsize_plain(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
        o.push('…');
        o
    }
}

pub(super) fn q_item(
    id: &str,
    source: QueueSource,
    who: &str,
    kind: QueueKind,
    acts: &[Act],
    text: &str,
    age_secs: u64,
) -> QueueItem {
    QueueItem {
        id: id.into(),
        bot: None,
        source,
        who: who.into(),
        kind,
        acts: acts.to_vec(),
        text: text.into(),
        copy_text: None,
        age_secs,
        state: QueueState::Queued,
        confirmed_by: None,
        error: None,
        attachments: vec![],
        steer: false,
        prd_id: None,
    }
}

pub(super) fn seed_prompt_history() -> HashMap<String, am_core::prompt_history::PromptHistory> {
    let mk = |items: &[&str]| {
        let mut h = am_core::prompt_history::PromptHistory::default();
        for s in items {
            h.push(s);
        }
        h
    };
    let mut m = HashMap::new();
    m.insert(
        "lead".into(),
        mk(&[
            "Check fleet status and unblock api-dev.",
            "Prioritise INV-15 VAT column migration after INV-14.",
        ]),
    );
    m.insert(
        "api-dev".into(),
        mk(&[
            "Run cargo test -p invoices and check rounding.",
            "Add GET /invoices/{id}/totals returning net, vat, gross.",
        ]),
    );
    m.insert(
        "chat".into(),
        mk(&[
            "Share an update on INV-14 totals endpoint.",
            "Hold PDF export until VAT migration lands.",
        ]),
    );
    m
}

/// Demo queues: api-dev has three waiting, ui-dev is paused by the user, reviewer failed.
pub(super) fn ask(
    card: &str,
    title: &str,
    status: CardStatus,
    agent: &str,
    q: &str,
    asked: &str,
) -> AskItem {
    AskItem {
        card: card.into(),
        card_title: title.into(),
        card_status: status,
        index: 0,
        agent: agent.into(),
        q: q.into(),
        options: vec![],
        recommended: None,
        multi: false,
        asked_at: Some(asked.into()),
        answer: None,
        answered_at: None,
        chosen: vec![],
        delivery: None,
        proof: None,
        chat: false,
        post: None,
    }
}

pub(super) fn seed_board(p: &str) -> BoardData {
    use CardStatus::*;
    let c = |n: u32,
             title: &str,
             status,
             who: Option<&str>,
             prio: u8,
             deps: &[u32],
             prd: Option<&str>| CardView {
        id: format!("{p}-{n}"),
        title: title.into(),
        status,
        assignee: who.map(Into::into),
        priority: Some(prio),
        deps: deps.iter().map(|d| format!("{p}-{d}")).collect(),
        prd: prd.map(Into::into),
    };
    let cards = vec![
        c(
            15,
            "VAT column on invoice lines",
            Todo,
            None,
            2,
            &[12],
            Some("PRD-1"),
        ),
        c(
            16,
            "PDF export: page breaks",
            Todo,
            Some("ui-dev"),
            3,
            &[],
            None,
        ),
        c(
            17,
            "Email invoices to customers",
            Todo,
            None,
            2,
            &[14],
            None,
        ),
        c(
            12,
            "Invoice totals endpoint",
            Doing,
            Some("api-dev"),
            1,
            &[],
            Some("PRD-1"),
        ),
        c(
            13,
            "Review unwrap calls in billing",
            Doing,
            Some("reviewer"),
            2,
            &[],
            None,
        ),
        c(
            18,
            "Currency rounding rule",
            Blocked,
            Some("api-dev"),
            1,
            &[],
            Some("PRD-1"),
        ),
        c(
            19,
            "Which database for the audit log?",
            Blocked,
            Some("lead"),
            2,
            &[],
            Some("PRD-2"),
        ),
        c(
            14,
            "Totals endpoint tests",
            Done,
            Some("qa"),
            2,
            &[12],
            Some("PRD-1"),
        ),
        c(
            11,
            "Seed fixtures for invoice tests",
            Done,
            Some("temp-41bc"),
            3,
            &[],
            None,
        ),
        c(10, "Project skeleton", Done, Some("lead"), 2, &[], None),
    ];
    let mut a1 = ask(
        &format!("{p}-18"),
        "Currency rounding rule",
        Blocked,
        "api-dev",
        "## Rounding rule\n\nInvoice totals can be rounded in two places. Which one does the tax office expect?\n\n- round each **line**, then add\n- add the lines, then round the **total**\n\n> The two differ by up to 0.03 on a 10 line invoice.\n\n```\n10.004 + 10.004 -> 20.01 (per line: 10.00 + 10.00 = 20.00)\n```",
        "09:58",
    );
    a1.options = vec![
        (
            "Round per line".into(),
            Some("Each line is rounded, then summed.".into()),
        ),
        (
            "Round the total".into(),
            Some("Lines are summed, then rounded once.".into()),
        ),
    ];
    a1.recommended = Some(0);
    let a2 = ask(
        &format!("{p}-19"),
        "Which database for the audit log?",
        Blocked,
        "lead",
        "Audit log storage: **SQLite file** (no new service) or **Postgres** (shared with the app)?\n\nI lean to SQLite. Tell me if retention beyond a year matters.",
        "10:20",
    );
    let mut a3 = ask(
        &format!("{p}-12"),
        "Invoice totals endpoint",
        Doing,
        "api-dev",
        "Should the totals endpoint include voided invoices?",
        "09:12",
    );
    a3.answer = Some("No. Skip voided invoices.".into());
    a3.answered_at = Some("09:30".into());
    a3.delivery = Some(AskDelivery::Delivered);
    BoardData {
        cards,
        asks: vec![a1, a2, a3],
        next_ticket: 20,
        error: None,
    }
}

pub(super) fn seed_plan() -> PlanData {
    PlanData {
        text: "# Plan: invoice service\n\n## M1 | Core Billing (PRD-1)\nShip the totals endpoint and the VAT migration this week.\n\n## Order\n1. Totals endpoint (api-dev)\n2. VAT column (ui-dev, after totals)\n3. PDF export\n\n## M2 | Compliance (PRD-2)\nAudit log storage and export pipeline.\n\n## Notes\n- `qa` tests every branch before merge.\n- Questions for the user go on the card (humanQA), never in chat.\n".into(),
        reverts: vec![PlanRevert {
            time: "09:44".into(),
            agent: Some("ui-dev".into()),
            kept_at: Some("board-rejected\\09-44.md".into()),
        }],
    }
}

pub(super) fn seed_queues() -> HashMap<String, QueueView> {
    let mut m = HashMap::new();
    let done = |mut i: QueueItem, how: &str| {
        i.state = QueueState::Delivered;
        i.confirmed_by = Some(how.into());
        i
    };
    let mut cancelled = q_item(
        "h3",
        QueueSource::Agent,
        "reviewer",
        QueueKind::Messages,
        &[Act::Inform],
        "Style nit on totals.rs",
        7000,
    );
    cancelled.state = QueueState::Cancelled;
    let mut remote = q_item(
        "h4",
        QueueSource::User,
        "72",
        QueueKind::Prompt,
        &[],
        "[Telegram user 72] Check the invoice totals.",
        180,
    );
    remote.bot = Some(crate::bridge::BotQueueLabel {
        platform: crate::bridge::Platform::Telegram,
        sender_id: "72".into(),
    });
    let history = vec![
        done(remote, "hook"),
        done(
            q_item(
                "h1",
                QueueSource::Agent,
                "lead",
                QueueKind::Messages,
                &[Act::Request],
                "INV-14 \"Invoice totals endpoint\"",
                3600,
            ),
            "hook",
        ),
        done(
            q_item(
                "h2",
                QueueSource::App,
                "app",
                QueueKind::Brief,
                &[],
                "Start brief (code 3M8D)",
                7200,
            ),
            ".ack",
        ),
        cancelled,
    ];
    m.insert(
        "api-dev".to_string(),
        QueueView {
            items: vec![
                q_item(
                    "q1",
                    QueueSource::Agent,
                    "lead",
                    QueueKind::Messages,
                    &[Act::Request, Act::Note],
                    "2 messages · INV-16 \"Pagination on /invoices\" + note \"Reviewer queued after INV-16\" (the note rides along)",
                    540,
                ),
                q_item(
                    "q2",
                    QueueSource::User,
                    "you",
                    QueueKind::Prompt,
                    &[],
                    "Also add an index on invoices(customer_id) in the same migration, then rerun the tests.",
                    180,
                ),
                q_item(
                    "q3",
                    QueueSource::Automation,
                    "nightly-audit",
                    QueueKind::Prompt,
                    &[],
                    "Run cargo audit and report anything above \"low\" to lead.",
                    60,
                ),
            ],
            now: Some(done(
                q_item(
                    "n1",
                    QueueSource::User,
                    "you",
                    QueueKind::Prompt,
                    &[],
                    "Add GET /invoices/{id}/totals returning net, vat, gross. Round half-even…",
                    840,
                ),
                "hook",
            )),
            now_turn: "14 min".into(),
            history,
            pause: QueuePause::Running,
            steer_hold: None,
        },
    );
    m.insert(
        "ui-dev".to_string(),
        QueueView {
            items: vec![q_item(
                "u1",
                QueueSource::User,
                "you",
                QueueKind::Prompt,
                &[],
                "Use the new totals endpoint on the invoice detail screen.",
                300,
            )],
            pause: QueuePause::ByUser,
            steer_hold: None,
            ..Default::default()
        },
    );
    let mut failed = q_item(
        "r2",
        QueueSource::User,
        "you",
        QueueKind::Prompt,
        &[],
        "Also check the unwrap calls in totals.rs.",
        420,
    );
    failed.state = QueueState::Failed;
    failed.error =
        Some("text still in the input box after Enter and one retry (screen check)".into());
    m.insert(
        "reviewer".to_string(),
        QueueView {
            items: vec![
                q_item(
                    "r1",
                    QueueSource::Agent,
                    "lead",
                    QueueKind::Messages,
                    &[Act::Request],
                    "INV-16 review request",
                    600,
                ),
                failed,
                q_item(
                    "r3",
                    QueueSource::Agent,
                    "api-dev",
                    QueueKind::Messages,
                    &[Act::Inform],
                    "Totals branch rebased",
                    100,
                ),
            ],
            pause: QueuePause::AfterFailure,
            steer_hold: None,
            ..Default::default()
        },
    );
    m
}
// ---- providers (demo data from the M2 mockup, design/providers.html) -------------------------------

pub(super) fn cap(kind: char, note: &str) -> Cap {
    match kind {
        'y' => Cap::Yes(note.into()),
        'n' => Cap::No(note.into()),
        _ => Cap::Unverified(note.into()),
    }
}

pub(super) fn demo_opencode_models() -> Vec<String> {
    [
        "opencode-go/claude-haiku-5-5",
        "opencode-go/gemini-4-argon",
        "opencode/deepseek-v4.1-flash-free",
        "ollama/llama3.2:1b",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

pub(super) fn demo_providers() -> Vec<ProviderInfo> {
    let mk = |p: Provider,
              version: Option<&str>,
              path: Option<&str>,
              login: LoginState,
              login_detail: &str,
              brief: BriefResult,
              adapter: AdapterLevel,
              brief_how: &str,
              caps: Vec<(&str, Cap)>| {
        let mut info = ProviderInfo {
            cfg: ProviderConfig::defaults(p),
            version: version.map(String::from),
            path: path.map(String::from),
            login,
            login_detail: login_detail.into(),
            brief,
            adapter,
            agents: 0,
            models: if matches!(p, Provider::OpenCode | Provider::OpenCodeGo) {
                am_core::models::filter_opencode_models(p.id(), &demo_opencode_models())
            } else {
                p.default_models()
            },
            caps: caps.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            brief_how: brief_how.into(),
            login_running: false,
            brief_running: None,
            checked_at: "10:41".into(),
            cancel_verified: false,
            cancel_enabled: false,
            resume_by_id: p == Provider::ClaudeCode,
            models_refresh: Default::default(),
        };
        info.sync_cancel();
        info
    };
    let unver = |n: &[&'static str]| -> Vec<(&'static str, Cap)> {
        n.iter().map(|k| (*k, cap('u', ""))).collect()
    };
    vec![
        mk(
            Provider::ClaudeCode,
            Some("2.1.322"),
            Some("C:\\Users\\you\\.local\\bin\\claude.exe"),
            LoginState::LoggedIn,
            "exit 0 · \"Logged in (subscription)\"",
            BriefResult::Confirmed("Passed in 4.2 s · proof: hook saw the prompt with code 3M8D".into()),
            AdapterLevel::Verified,
            "typed after start",
            vec![
                ("Brief at launch", cap('n', "")),
                ("Bracketed paste", cap('y', "")),
                ("Hooks (busy / idle)", cap('y', "")),
                ("Tokens and cost", cap('y', "status line · cost is an estimate")),
                ("Context %", cap('y', "")),
                ("Resume session", cap('y', "--resume <id>")),
                ("Permission prompt marker", cap('y', "")),
            ],
        ),
        mk(
            Provider::Antigravity,
            Some("1.5.6"),
            Some("C:\\Users\\you\\AppData\\Local\\Programs\\agy\\agy.exe"),
            LoginState::LoggedIn,
            "exit 0 · model list returned (taken as logged in)",
            BriefResult::Confirmed("Passed in 11.8 s · proof: screen showed the turn start, then .ack held code 7Q4K".into()),
            AdapterLevel::Partly,
            "--prompt-interactive",
            vec![
                ("Brief at launch", cap('y', "")),
                ("Bracketed paste", cap('u', "")),
                ("Hooks (busy / idle)", cap('u', "via --settings")),
                ("Tokens and cost", cap('n', "shows n/a")),
                ("Context %", cap('n', "")),
                ("Resume session", cap('y', "--conversation")),
                ("Permission prompt marker", cap('u', "")),
            ],
        ),
        mk(
            Provider::Gemini,
            Some("0.19.2"),
            Some("C:\\Users\\you\\AppData\\Roaming\\npm\\gemini.cmd"),
            LoginState::NotLoggedIn,
            "Sign-in prompt shown · not logged in",
            BriefResult::NotRun,
            AdapterLevel::Partly,
            "-i",
            {
                let mut v = unver(&["Bracketed paste", "Hooks (busy / idle)", "Tokens and cost"]);
                v.insert(0, ("Brief at launch", cap('y', "")));
                v.push(("Context %", cap('n', "")));
                v.push(("Resume session", cap('u', "")));
                v.push(("Permission prompt marker", cap('u', "")));
                v
            },
        ),
        mk(
            Provider::OpenCode,
            Some("1.0.88"),
            Some("C:\\Users\\you\\AppData\\Roaming\\npm\\opencode.cmd"),
            LoginState::Unverified,
            "exit 0 · output not recognised · login unverified",
            BriefResult::Unconfirmed("Brief unconfirmed: no hook, no turn seen on screen, no .ack after 60 s; retried once, same result".into()),
            AdapterLevel::Partly,
            "--prompt",
            vec![
                ("Brief at launch", cap('u', "")),
                ("Bracketed paste", cap('u', "")),
                ("Hooks (busy / idle)", cap('n', "")),
                ("Tokens and cost", cap('u', "opencode stats")),
                ("Context %", cap('n', "")),
                ("Resume session", cap('u', "")),
                ("Permission prompt marker", cap('u', "")),
            ],
        ),
        mk(
            Provider::OpenCodeGo,
            Some("1.0.88"),
            Some("C:\\Users\\you\\AppData\\Roaming\\npm\\opencode.cmd"),
            LoginState::Unverified,
            "exit 0 · output not recognised · login unverified",
            BriefResult::NotRun,
            AdapterLevel::Partly,
            "--prompt",
            vec![
                ("Brief at launch", cap('u', "")),
                ("Bracketed paste", cap('u', "")),
                ("Hooks (busy / idle)", cap('n', "")),
                ("Tokens and cost", cap('u', "opencode stats")),
                ("Context %", cap('n', "")),
                ("Resume session", cap('u', "")),
                ("Permission prompt marker", cap('u', "")),
            ],
        ),
        mk(
            Provider::Codex,
            None,
            None,
            LoginState::NotInstalled,
            "",
            BriefResult::NotRun,
            AdapterLevel::DocsOnly,
            "positional prompt",
            unver(&[
                "Brief at launch",
                "Bracketed paste",
                "Hooks (busy / idle)",
                "Tokens and cost",
                "Context %",
                "Resume session",
                "Permission prompt marker",
            ]),
        ),
        mk(
            Provider::Cursor,
            None,
            None,
            LoginState::NotInstalled,
            "",
            BriefResult::NotRun,
            AdapterLevel::DocsOnly,
            "positional prompt",
            unver(&[
                "Brief at launch",
                "Bracketed paste",
                "Hooks (busy / idle)",
                "Tokens and cost",
                "Context %",
                "Resume session",
                "Permission prompt marker",
            ]),
        ),
        mk(
            Provider::Custom,
            Some("n/a"),
            Some("n/a"),
            LoginState::NoCheck,
            "No login check for custom commands.",
            BriefResult::NotRun,
            AdapterLevel::Generic,
            "first queue item",
            vec![
                ("Brief at launch", cap('n', "")),
                ("Bracketed paste", cap('n', "")),
                ("Hooks (busy / idle)", cap('n', "idle after 5 s of quiet")),
                ("Tokens and cost", cap('n', "shows n/a")),
                ("Context %", cap('n', "")),
                ("Resume session", cap('n', "")),
                ("Permission prompt marker", cap('n', "")),
            ],
        ),
    ]
}

/// Demo event log: the mockup's events, timed back from now so "Today" and "Last hour" work.
pub(super) fn demo_log() -> Vec<LogRow> {
    use serde_json::json;
    let now = chrono::Utc::now();
    // (minutes ago, kind, agent, text, file)
    let rows: [(i64, &str, &str, &str, u8); 16] = [
        (
            1,
            "message",
            "reviewer",
            "reviewer → lead · query · INV-16 \"Summary of 31 unwrap() sites, may I continue?\"",
            0,
        ),
        (
            6,
            "breaker",
            "reviewer",
            "constrain · loop: Grep \"unwrap\\(\" ×6 in a row after steer",
            0,
        ),
        (
            7,
            "budget",
            "temp-7f3a",
            "token cap crossed: 21.3k of 20.0k",
            0,
        ),
        (
            9,
            "breaker",
            "api-dev",
            "steer · storm: 8 tool errors in 10 min",
            0,
        ),
        (
            15,
            "wake",
            "ui-dev",
            "not woken: queue paused by you (1 waiting)",
            0,
        ),
        (
            16,
            "queue-fail",
            "reviewer",
            "delivery failed: prompt not submitted (no hook, screen unchanged 20 s)",
            0,
        ),
        (
            18,
            "temp-held",
            "lead",
            "spawn request docs-refresh held: temps switched off",
            0,
        ),
        (
            26,
            "message",
            "lead",
            "lead → ui-dev · inform · INV-15 \"VAT column coming, wait for migration\"",
            0,
        ),
        (
            27,
            "temp-start",
            "temp-7f3a",
            "temp started for lead · worktree temp/7f3a · tokenCap 20000",
            0,
        ),
        (
            27,
            "spawn",
            "temp-7f3a",
            "process started · Claude Code sonnet-5.5 · pid 18977",
            0,
        ),
        (
            28,
            "brief",
            "temp-7f3a",
            "brief confirmed by hook in 3.2 s",
            0,
        ),
        (
            29,
            "message",
            "api-dev",
            "api-dev → lead · done · INV-14 \"Invoice totals endpoint, 42/42 tests\"",
            0,
        ),
        (
            60,
            "spawn",
            "qa",
            "process started · Antigravity · pid 18402",
            0,
        ),
        (
            75,
            "clear",
            "lead",
            "cleared · summary saved to handoff.md · context 92% → 4%",
            0,
        ),
        (
            90,
            "app-start",
            "",
            "Agent Monitor 0.5.0 started · 3 tabs restored",
            0,
        ),
        (
            60 * 30,
            "app-start",
            "",
            "Agent Monitor 0.5.0 started (rotated file)",
            1,
        ),
    ];
    let mut v: Vec<LogRow> = rows
        .iter()
        .enumerate()
        .map(|(i, (mins, kind, agent, text, file))| {
            let time = (now - chrono::Duration::minutes(*mins))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let data = json!({ "text": text });
            let raw =
                json!({ "time": time, "kind": kind, "agent": agent, "data": data }).to_string();
            LogRow::new(
                format!("{file}:{i}"),
                *file,
                &time,
                kind,
                Some(agent),
                &data,
                raw,
            )
        })
        .collect();
    v.sort_by(|a, b| a.time.cmp(&b.time));
    v
}
