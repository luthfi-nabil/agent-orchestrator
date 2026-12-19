use super::*;

fn wait_floor(
    b: &mut EngineBackend,
    id: FloorId,
    f: impl Fn(&FloorSnapshot) -> bool,
) -> FloorSnapshot {
    let t = Instant::now();
    let mut last = None;
    while t.elapsed() < Duration::from_secs(20) {
        for e in b.poll() {
            if let EngineEvent::Floor(fid, s) = e {
                if fid != id {
                    continue;
                }
                if f(&s) {
                    return *s;
                }
                last = Some(*s);
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    panic!("timed out; last floor: {:?}", last.map(|s| s.agents.len()));
}

fn proj(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("am-app-it-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(p.join(".agentmonitor")).unwrap();
    let shell = if cfg!(windows) { "cmd.exe" } else { "sh -i" };
    let s = serde_json::json!({"leadProvider":"fake","defaultProvider":"fake","providerCommands":{"fake":shell}});
    std::fs::write(p.join(".agentmonitor").join("settings.json"), s.to_string()).unwrap();
    p
}

#[test]
fn wires_floor_terminal_message_and_switch() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    let p = proj("a");
    let id = b.open_floor(p.clone()).unwrap();
    let s = wait_floor(&mut b, id, |s| {
        s.agents
            .iter()
            .any(|a| a.id == "lead" && a.kind == AgentKind::Lead)
    });
    assert_eq!(s.folder_path, p);

    // terminal stream: type a command and see it echoed back
    b.watch_terminal(id, Some("lead".into()));
    b.term_input(id, "lead", b"echo wired-ok\r".to_vec());
    let t = Instant::now();
    let mut seen = false;
    while t.elapsed() < Duration::from_secs(20) && !seen {
        for e in b.poll() {
            if let EngineEvent::Terminal { snapshot, .. } = e {
                let text: String = snapshot.lines.iter().flatten().map(|c| c.ch).collect();
                seen |= text.contains("wired-ok");
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    assert!(seen, "terminal output never reached the UI snapshot");

    // user message shows up in the floor-wide list
    b.send(
        id,
        EngineCommand::ChatPost {
            to: vec![],
            text: "hello-ui

b"
            .into(),
            attachments: vec![],
            in_reply_to: None,
            chosen: vec![],
        },
    );
    let s = wait_floor(&mut b, id, |s| {
        s.messages.iter().any(|m| m.subject == "hello-ui")
    });
    assert_eq!(
        s.messages
            .iter()
            .find(|m| m.subject == "hello-ui")
            .unwrap()
            .from,
        "user"
    );

    // temps switch round trip
    b.send(
        id,
        EngineCommand::SetTemps {
            enabled: false,
            max: 2,
        },
    );
    let s = wait_floor(&mut b, id, |s| !s.temps.allowed);
    assert_eq!(s.temps.cap, 2);

    // create + archive an agent
    b.send(
        id,
        crate::cmd::create_agent(&AgentSpec {
            id: String::new(),
            name: "Ann".into(),
            cwd: p.display().to_string(),
            provider: Provider::Custom,
            model: "m".into(),
            role: "r".into(),
            goal: "g".into(),
            permission: PermissionMode::Ask,
            skip_override: None,
            start_now: true,
        }),
    );
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "ann"));
    b.send(id, EngineCommand::ArchiveAgent("ann".into()));
    wait_floor(&mut b, id, |s| {
        s.agents
            .iter()
            .any(|a| a.id == "ann" && a.state == AgentState::Archived)
    });
    b.close_floor(id);
    assert!(b.opens.is_empty());
    assert!(b
        .recently_closed()
        .iter()
        .any(|c| am_core::appstate::same_folder(&c.to_string_lossy(), &p.to_string_lossy())));
}

#[test]
fn a_queued_prompt_comes_back_from_the_engine() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    let p = proj("queue");
    let id = b.open_floor(p).unwrap();
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "lead"));
    b.send(
        id,
        crate::cmd::queue_add("lead".into(), "queued from the ui".into(), false, &[]),
    );
    let s = wait_floor(&mut b, id, |s| {
        s.queues.get("lead").is_some_and(|q| {
            q.items
                .iter()
                .chain(q.now.iter())
                .chain(q.history.iter())
                .any(|i| i.text.contains("queued from the ui") && i.source == QueueSource::User)
        })
    });
    let q = &s.queues["lead"];
    assert!(q.items.len() <= QUEUE_CAP as usize);
    b.send(id, EngineCommand::QueuePause("lead".into()));
    let s = wait_floor(&mut b, id, |s| {
        s.queues
            .get("lead")
            .is_some_and(|q| q.pause == QueuePause::ByUser)
    });
    assert!(s
        .agents
        .iter()
        .any(|a| a.id == "lead" && a.queue.pause == QueuePause::ByUser));
}

#[test]
fn two_floors_run_side_by_side_and_the_same_folder_is_refused() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    let (p1, p2) = (proj("one"), proj("two"));
    let a = b.open_floor(p1.clone()).unwrap();
    assert!(b.open_floor(p1.clone()).is_err(), "same folder twice");
    let c = b.open_floor(p2.clone()).unwrap();
    assert_ne!(a, c);
    let sa = wait_floor(&mut b, a, |s| s.agents.iter().any(|x| x.id == "lead"));
    let sc = wait_floor(&mut b, c, |s| s.agents.iter().any(|x| x.id == "lead"));
    assert_eq!(sa.folder_path, p1);
    assert_eq!(sc.folder_path, p2);
    // a message on floor a does not appear on floor c
    b.send(
        a,
        EngineCommand::ChatPost {
            to: vec![],
            text: "only-a

b"
            .into(),
            attachments: vec![],
            in_reply_to: None,
            chosen: vec![],
        },
    );
    wait_floor(&mut b, a, |s| {
        s.messages.iter().any(|m| m.subject == "only-a")
    });
    std::thread::sleep(Duration::from_millis(400));
    for e in b.poll() {
        if let EngineEvent::Floor(fid, s) = e {
            if fid == c {
                assert!(!s.messages.iter().any(|m| m.subject == "only-a"));
            }
        }
    }
    b.move_floor(0, 1);
    assert_eq!(b.opens[0].id, c);
    b.close_floor(a);
    assert!(b.open_floor(p1).is_ok(), "a closed folder opens again");
}

#[test]
fn cell_mapping_handles_inverse() {
    let c = am_term::Cell {
        text: "x".into(),
        inverse: true,
        ..Default::default()
    };
    let m = term_cell(&c);
    assert_eq!(m.ch, 'x');
    assert_eq!(m.bg, TermColor::Indexed(7));
    assert_eq!(m.fg, TermColor::Indexed(0));
    let plain = term_cell(&am_term::Cell {
        text: String::new(),
        ..Default::default()
    });
    assert_eq!(plain.ch, ' ');
}

/// M3-T01: the real engine's board, plan and asks reach the UI snapshot, and the UI commands
/// reach the engine (no demo backend).
#[test]
fn m3_board_plan_and_asks_map_to_the_snapshot_and_commands_round_trip() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    let p = proj("m3board");
    let id = b.open_floor(p.clone()).unwrap();
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "lead"));
    let floor = p.join(".agentmonitor");

    // A fake agent writes tasks.json: statuses, priorities (out of range too), a question.
    std::fs::write(
        floor.join("tasks.json"),
        serde_json::json!({"tasks":[
            {"title":"first","status":"In Progress","assignee":"lead","priority":7,"deps":["X-1"]},
            {"title":"second","status":"blocked","priority":"high","humanQA":[
                {"q":"## Ship?

yes or no","askedAt":"2026-11-14T10:00:00Z",
                 "options":[{"label":"yes","detail":"now"},{"label":"no"}],"recommended":0}]},
            {"title":"third","status":"done","humanQA":[{"q":"old","askedAt":"2026-01-01T00:00:00Z"}]}
        ]})
        .to_string(),
    )
    .unwrap();
    let s = wait_floor(&mut b, id, |s| {
        s.board.cards.len() == 3 && s.board.cards.iter().all(|c| !c.id.is_empty())
    });
    let c0 = &s.board.cards[0];
    assert_eq!(c0.status, CardStatus::Doing);
    assert_eq!(c0.priority, Some(3), "priority is clamped to 1..=3");
    assert_eq!(c0.deps, vec!["X-1".to_string()]);
    assert_eq!(
        s.board.cards[1].priority, None,
        "a non-number priority is n/a"
    );
    assert_eq!(s.board.cards[1].status, CardStatus::Blocked);
    assert_eq!(
        s.board.open_asks(),
        1,
        "the ask on the done card is not open"
    );
    let ask = s.board.asks.iter().find(|a| a.is_open()).unwrap();
    assert_eq!(ask.options.len(), 2);
    assert_eq!(ask.options[0], ("yes".to_string(), Some("now".to_string())));
    assert_eq!(ask.recommended, Some(0));
    assert_eq!(ask.agent, "lead");
    assert_eq!(ask.headline(), "Ship?");

    // UI commands: create, move, edit, prefix.
    b.send(
        id,
        crate::cmd::board_create(
            "from ui".into(),
            CardStatus::Todo,
            Some("lead".into()),
            Some(2),
            vec![],
        ),
    );
    let s = wait_floor(&mut b, id, |s| s.board.cards.len() == 4);
    let new = s.board.cards[3].clone();
    assert_eq!(new.status, CardStatus::Todo);
    assert_eq!(new.priority, Some(2));
    assert!(s.board.next_ticket > 4);
    b.send(id, crate::cmd::board_move(new.id.clone(), CardStatus::Done));
    let s = wait_floor(&mut b, id, |s| {
        s.board
            .card(&new.id)
            .is_some_and(|c| c.status == CardStatus::Done)
    });
    assert_eq!(
        s.board.card(&new.id).unwrap().assignee.as_deref(),
        Some("lead")
    );
    b.send(
        id,
        crate::cmd::board_edit(
            new.id.clone(),
            Some("renamed".into()),
            Some(None),
            Some(None),
            None,
        ),
    );
    wait_floor(&mut b, id, |s| {
        s.board
            .card(&new.id)
            .is_some_and(|c| c.title == "renamed" && c.priority.is_none())
    });
    b.send(id, EngineCommand::SetKeyPrefix("zed".into()));
    let s = wait_floor(&mut b, id, |s| s.ticket_prefix == "ZED");
    assert_eq!(s.ticket_prefix, "ZED");

    // Answer: saved on the card, delivery state mapped, the open count drops.
    let q = s.board.asks.iter().find(|a| a.is_open()).unwrap().clone();
    b.send(
        id,
        EngineCommand::AnswerAsk {
            card: q.card.clone(),
            index: q.index,
            text: String::new(),
            chosen: vec![1],
        },
    );
    let s = wait_floor(&mut b, id, |s| s.board.open_asks() == 0);
    let a = s.board.asks.iter().find(|a| a.card == q.card).unwrap();
    assert_eq!(a.answer.as_deref(), Some("no"));
    assert_eq!(a.chosen, vec![1]);
    assert!(a.delivery.is_some(), "delivery state is mapped");

    // board.md reaches the plan panel; a broken tasks.json keeps the board and sets the error.
    std::fs::write(
        floor.join("board.md"),
        "# Plan

ship
",
    )
    .unwrap();
    let s = wait_floor(&mut b, id, |s| s.plan.text.contains("ship"));
    assert!(s.plan.reverts.is_empty());
    std::fs::write(floor.join("tasks.json"), "{ not json").unwrap();
    let s = wait_floor(&mut b, id, |s| s.board.error.is_some());
    assert_eq!(s.board.cards.len(), 4, "last good board stays on screen");
}

/// BUG-M3 minors: a card can be created in a chosen column and its deps can be edited.
#[test]
fn m3_create_in_a_column_and_edit_deps() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    let p = proj("m3deps");
    let id = b.open_floor(p).unwrap();
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "lead"));
    for t in ["one", "two"] {
        b.send(
            id,
            crate::cmd::board_create(
                t.into(),
                if t == "two" {
                    CardStatus::Doing
                } else {
                    CardStatus::Todo
                },
                None,
                None,
                vec![],
            ),
        );
    }
    let s = wait_floor(&mut b, id, |s| s.board.cards.len() == 2);
    assert_eq!(s.board.cards[1].status, CardStatus::Doing);
    let (one, two) = (s.board.cards[0].id.clone(), s.board.cards[1].id.clone());
    b.send(
        id,
        crate::cmd::board_edit(two.clone(), None, None, None, Some(vec![one.clone()])),
    );
    wait_floor(&mut b, id, |s| {
        s.board
            .card(&two)
            .is_some_and(|c| c.deps == vec![one.clone()])
    });
}

/// M4-F01: the real engine's memory and skills events reach the UI and the commands go back.
#[test]
fn m4_memory_and_skills_round_trip_through_the_engine() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    let p = proj("m4mem");
    let id = b.open_floor(p.clone()).unwrap();
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "lead"));
    let agent_dir = p.join(".agentmonitor").join("agents").join("lead");
    std::fs::create_dir_all(&agent_dir).unwrap();
    std::fs::write(
        agent_dir.join("memory.md"),
        "# Memory

## Rules (never moved)
- keep

## Notes
fact one
",
    )
    .unwrap();

    let wait = |b: &mut EngineBackend, f: &dyn Fn(&EngineEvent) -> bool| -> EngineEvent {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            for e in b.poll() {
                if f(&e) {
                    return e;
                }
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        panic!("timed out waiting for an event");
    };

    b.send(id, EngineCommand::ReadMemory("lead".into()));
    let EngineEvent::Memory { agent, data, .. } =
        wait(&mut b, &|e| matches!(e, EngineEvent::Memory { .. }))
    else {
        unreachable!()
    };
    assert_eq!(agent, "lead");
    assert!(data.memory.contains("fact one"));
    assert!(data.rules.contains("keep"));
    assert!(data.cap_bytes >= MEMORY_CAP_MIN);

    // install, list, remove
    let src = std::env::temp_dir().join(format!("am-m4-src-{}", std::process::id()));
    let skill = src.join("demo-skill");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---
name: demo-skill
description: does a demo
---
body
",
    )
    .unwrap();
    b.send(
        id,
        EngineCommand::InstallSkill {
            agent: "lead".into(),
            source: skill.clone(),
            replace: false,
        },
    );
    let EngineEvent::Skills { data, .. } = wait(
        &mut b,
        &|e| matches!(e, EngineEvent::Skills { data, .. } if data.skills.iter().any(|s| s.name == "demo-skill")),
    ) else {
        unreachable!()
    };
    let k = data.skills.iter().find(|s| s.name == "demo-skill").unwrap();
    assert_eq!(k.description, "does a demo");
    b.send(
        id,
        EngineCommand::RemoveSkill {
            agent: "lead".into(),
            name: "demo-skill".into(),
        },
    );
    wait(
        &mut b,
        &|e| matches!(e, EngineEvent::Skills { data, .. } if !data.skills.iter().any(|s| s.name == "demo-skill")),
    );
    let _ = std::fs::remove_dir_all(&src);
}

#[test]
fn provider_defaults_and_not_found_are_reported() {
    let r = check_provider(
        &ProviderConfig {
            command: "definitely-not-a-real-cli-xyz".into(),
            ..ProviderConfig::defaults(Provider::Codex)
        },
        true,
    );
    assert_eq!(r.login, LoginState::NotInstalled);
    let c = check_provider(&ProviderConfig::defaults(Provider::Custom), true);
    assert_eq!(c.login, LoginState::NoCheck);
    assert_eq!(Provider::ALL.len(), 8);
    assert_eq!(Provider::from_id("claude"), Provider::ClaudeCode);
    assert_eq!(Provider::from_id("agy"), Provider::Antigravity);
    assert_eq!(Provider::from_id("opencode"), Provider::OpenCode);
    assert_eq!(Provider::from_id("opencode-go"), Provider::OpenCodeGo);
    assert_eq!(Provider::from_id("opencode_go"), Provider::OpenCodeGo);
    assert_eq!(Provider::from_id("opencode go"), Provider::OpenCodeGo);
    assert_eq!(Provider::from_id("something-else"), Provider::Custom);

    for p in [Provider::OpenCode, Provider::OpenCodeGo] {
        let d = ProviderConfig::defaults(p);
        assert_eq!(d.command, "opencode");
        assert_eq!(d.skip_flag, "");
        assert_eq!(d.model_args, "mini --model $models");
        assert_eq!(
            d.skip_env
                .get("OPENCODE_CONFIG_CONTENT")
                .map(String::as_str),
            Some(r#"{"permission":"allow"}"#)
        );
        assert!(d.cli_env.is_empty());
    }
    for p in [
        Provider::ClaudeCode,
        Provider::Antigravity,
        Provider::Gemini,
        Provider::Codex,
        Provider::Cursor,
        Provider::Custom,
    ] {
        let d = ProviderConfig::defaults(p);
        assert_eq!(d.model_args, "");
        assert!(d.cli_env.is_empty());
        assert!(d.skip_env.is_empty());
    }

    // OpenCode / OpenCode Go check failure (missing CLI) falls back to provider default.
    let oc_missing = check_provider(
        &ProviderConfig {
            command: "definitely-not-a-real-opencode-xyz".into(),
            ..ProviderConfig::defaults(Provider::OpenCodeGo)
        },
        true,
    );
    assert_eq!(oc_missing.login, LoginState::NotInstalled);
    assert!(oc_missing.live_models.is_none());
}

#[test]
fn apply_check_updates_opencode_models_and_keeps_custom_or_fallback() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    // Clear any background check result that arrived before we test apply_check directly.
    let _ = b.poll();

    let live = vec![
        "opencode-go/claude-haiku-5-5".into(),
        "opencode/deepseek-v4.1-flash-free".into(),
        "ollama/llama3.2:1b".into(),
    ];
    b.apply_check(CheckResult {
        provider: Provider::OpenCode,
        version: Some("2.1.3".into()),
        path: Some("opencode".into()),
        login: LoginState::LoggedIn,
        detail: "ok".into(),
        login_ran: true,
        live_models: Some(live.clone()),
    });
    let oc = b
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::OpenCode)
        .unwrap();
    assert_eq!(
        oc.models,
        vec![
            "opencode/deepseek-v4.1-flash-free".to_owned(),
            "ollama/llama3.2:1b".to_owned(),
        ]
    );
    assert!(b
        .skip_settings()
        .get(Provider::OpenCode, "ollama/llama3.2:1b"));

    b.apply_check(CheckResult {
        provider: Provider::OpenCodeGo,
        version: Some("2.1.3".into()),
        path: Some("opencode".into()),
        login: LoginState::LoggedIn,
        detail: "ok".into(),
        login_ran: true,
        live_models: Some(live),
    });
    let og = b
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::OpenCodeGo)
        .unwrap();
    assert_eq!(og.models, vec!["opencode-go/claude-haiku-5-5".to_owned()]);
    assert!(b
        .skip_settings()
        .get(Provider::OpenCodeGo, "opencode-go/claude-haiku-5-5"));

    // A failed check falls back to 'provider default' for both.
    for prov in [Provider::OpenCode, Provider::OpenCodeGo] {
        b.apply_check(CheckResult {
            provider: prov,
            version: None,
            path: None,
            login: LoginState::NotInstalled,
            detail: "missing".into(),
            login_ran: true,
            live_models: None,
        });
        let found = b
            .providers()
            .into_iter()
            .find(|p| p.cfg.provider == prov)
            .unwrap();
        assert_eq!(found.models, vec!["provider default".to_owned()]);
    }

    // User's custom models are preserved unfiltered even when live models arrive.
    for prov in [Provider::OpenCode, Provider::OpenCodeGo] {
        if let Some(p) = b.providers.iter_mut().find(|p| p.cfg.provider == prov) {
            p.cfg.models = vec!["my/custom-model".into()];
        }
        b.apply_check(CheckResult {
            provider: prov,
            version: Some("2.1.3".into()),
            path: Some("opencode".into()),
            login: LoginState::LoggedIn,
            detail: "ok".into(),
            login_ran: true,
            live_models: Some(vec![
                "opencode-go/claude-haiku-5-5".into(),
                "ollama/llama3.2:1b".into(),
            ]),
        });
        let found = b
            .providers()
            .into_iter()
            .find(|p| p.cfg.provider == prov)
            .unwrap();
        assert_eq!(found.models, vec!["my/custom-model".to_owned()]);
    }
}

#[test]
fn provider_m15_fields_round_trip_and_defaults_stay_empty_in_app_json() {
    // Default ProviderConfigs produce no ProviderSetting entries (strict invariant).
    for p in Provider::ALL {
        let cfg = ProviderConfig::defaults(p);
        assert!(
            super::providers::setting_of(&cfg, false).is_none(),
            "{:?} default should serialize to None",
            p
        );
    }

    let tmp = std::env::temp_dir().join(format!(
        "am-m15-appjson-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    let app_json = tmp.join("app.json");

    {
        let (engine, rx) =
            Engine::start_with_state(EngineConfig::default(), app_json.clone()).unwrap();
        let mut b = EngineBackend::with_engine(engine, rx);
        let mut og = ProviderConfig::defaults(Provider::OpenCodeGo);
        og.model_args = "mini -m $models".into();
        og.cli_env.insert("FOO".into(), "bar=baz".into());
        og.skip_env.insert(
            "OPENCODE_CONFIG_CONTENT".into(),
            r#"{"permission":"allow","share":"manual"}"#.into(),
        );
        b.provider_cmd(ProviderCmd::Save(og));
    }

    let raw = std::fs::read_to_string(&app_json).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let provs = doc["providers"].as_object().expect("providers map");
    assert!(provs.contains_key("opencode-go"), "{raw}");
    assert!(!provs.contains_key("claude"), "{raw}");
    assert!(!provs.contains_key("antigravity"), "{raw}");
    let og_json = provs["opencode-go"].as_object().unwrap();
    assert_eq!(
        og_json.get("modelArgs").and_then(|v| v.as_str()),
        Some("mini -m $models")
    );
    assert!(og_json.contains_key("cliEnv"), "{raw}");
    assert!(og_json.contains_key("skipEnv"), "{raw}");

    let (engine2, rx2) = Engine::start_with_state(EngineConfig::default(), app_json).unwrap();
    let b2 = EngineBackend::with_engine(engine2, rx2);
    let og2 = b2
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::OpenCodeGo)
        .unwrap()
        .cfg;
    assert_eq!(og2.model_args, "mini -m $models");
    assert_eq!(og2.cli_env.get("FOO").map(String::as_str), Some("bar=baz"));
    assert_eq!(
        og2.skip_env
            .get("OPENCODE_CONFIG_CONTENT")
            .map(String::as_str),
        Some(r#"{"permission":"allow","share":"manual"}"#)
    );
    let claude = b2
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::ClaudeCode)
        .unwrap()
        .cfg;
    assert_eq!(claude, ProviderConfig::defaults(Provider::ClaudeCode));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn skip_permissions_round_trip_through_the_engine() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    // first start: every listed model is seeded as skip (F21.2b)
    let s = b.skip_settings();
    assert!(s.get(Provider::ClaudeCode, "sonnet-5.5"));
    assert!(!s.saved_models(Provider::ClaudeCode).is_empty());
    b.set_skip_permission(Provider::ClaudeCode, "sonnet-5.5", false);
    assert!(!b.skip_settings().get(Provider::ClaudeCode, "sonnet-5.5"));
    // the other models keep their value
    assert!(b.skip_settings().get(Provider::ClaudeCode, "opus-5.5"));

    // an agent with a pinned override, then back to "Use provider setting" (F21.3b)
    let p = proj("skip");
    let id = b.open_floor(p).unwrap();
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "lead"));
    let mut spec = AgentSpec {
        id: String::new(),
        name: "pin".into(),
        cwd: std::env::temp_dir().display().to_string(),
        provider: Provider::ClaudeCode,
        model: "sonnet-5.5".into(),
        role: "r".into(),
        goal: "g".into(),
        permission: PermissionMode::Ask,
        skip_override: Some(false),
        start_now: false,
    };
    b.send(id, crate::cmd::create_agent(&spec));
    let s = wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "pin"));
    let a = s.agents.iter().find(|a| a.id == "pin").unwrap();
    assert_eq!(a.skip_override, Some(false));
    assert!(!a.skip_effective);
    spec.id = "pin".into();
    spec.skip_override = None;
    b.send(id, crate::cmd::update_agent(&spec));
    let s = wait_floor(&mut b, id, |s| {
        s.agents
            .iter()
            .any(|a| a.id == "pin" && a.skip_override.is_none())
    });
    // sonnet-5.5 is off in the settings, so the agent now follows that
    assert!(
        !s.agents
            .iter()
            .find(|a| a.id == "pin")
            .unwrap()
            .skip_effective
    );
}

/// M13-3: listing recent folders must not migrate (rewrite) an old registry.
#[test]
fn recent_entry_leaves_an_old_registry_unchanged() {
    let dir = std::env::temp_dir().join(format!("am-recent-{}", std::process::id()));
    let floor = dir.join(".agentmonitor");
    std::fs::create_dir_all(&floor).unwrap();
    let old = r#"{"agents":[{"id":"lead","name":"lead","cwd":".","provider":"fake","model":"m","role":"","goal":"","permissionMode":"bypass","createdAt":"2026-01-01T00:00:00Z"}]}"#;
    let reg = am_core::FloorLayout::new(&dir).registry();
    std::fs::write(&reg, old).unwrap();
    let r = map::recent_entry(&dir);
    assert_eq!(r.summary, "1 agent");
    assert_eq!(std::fs::read_to_string(&reg).unwrap(), old);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Scrolling the terminal needs history in the snapshot the UI gets from a real PTY: lines that
/// scrolled off the top must come through, and the canvas must have something to scroll.
#[test]
fn a_real_terminal_snapshot_carries_scrollback_the_ui_can_scroll() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    let p = proj("scroll");
    let id = b.open_floor(p).unwrap();
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "lead"));
    b.watch_terminal(id, Some("lead".into()));
    b.term_resize(id, "lead", 100, 20);
    let cmd = if cfg!(windows) {
        "for /L %i in (1,1,150) do @echo scrollrow%i\r"
    } else {
        "i=1; while [ $i -le 150 ]; do echo scrollrow$i; i=$((i+1)); done\r"
    };
    b.term_input(id, "lead", cmd.as_bytes().to_vec());
    let t = Instant::now();
    let mut last: Option<crate::term::TermSnapshot> = None;
    while t.elapsed() < Duration::from_secs(25) {
        for e in b.poll() {
            if let EngineEvent::Terminal { snapshot, .. } = e {
                last = Some(*snapshot);
            }
        }
        let done = last.as_ref().is_some_and(|s| {
            let text: String = s.lines.iter().flatten().map(|c| c.ch).collect();
            text.contains("scrollrow150")
        });
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    let s = last.expect("a terminal snapshot");
    assert!(
        s.scrollback_len() > 100,
        "only {} scrollback lines reached the UI ({} lines, {} screen rows)",
        s.scrollback_len(),
        s.lines.len(),
        s.screen_rows
    );
    let text: String = s.lines.iter().flatten().map(|c| c.ch).collect();
    assert!(
        text.contains("scrollrow1 ")
            || text.contains("scrollrow1\n")
            || text.contains("scrollrow2")
    );
    // The canvas has a thumb and room to scroll back.
    let rows_fit = s.screen_rows as usize;
    assert!(crate::term::thumb(s.lines.len(), rows_fit, 0, 300.0).is_some());
}

#[test]
fn ignore_limit_round_trips_through_the_engine() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    assert!(!b
        .ignore_limit_settings()
        .get(Provider::ClaudeCode, "sonnet-5.5"));
    b.set_ignore_limit(Provider::ClaudeCode, "sonnet-5.5", true);
    assert!(b
        .ignore_limit_settings()
        .get(Provider::ClaudeCode, "sonnet-5.5"));
    assert!(!b
        .ignore_limit_settings()
        .get(Provider::ClaudeCode, "opus-5.5"));
    b.set_ignore_limit(Provider::ClaudeCode, "sonnet-5.5", false);
    assert!(!b
        .ignore_limit_settings()
        .get(Provider::ClaudeCode, "sonnet-5.5"));
}

#[test]
fn queue_continue_on_failure_and_prompt_history_round_trip_through_engine() {
    let mut b = EngineBackend::with_config(EngineConfig::default());
    assert!(!b.queue_continue_on_failure());
    b.set_queue_continue_on_failure(true);
    assert!(b.queue_continue_on_failure());
    b.set_queue_continue_on_failure(false);
    assert!(!b.queue_continue_on_failure());

    let p = proj("hist");
    let id = b.open_floor(p.clone()).unwrap();
    wait_floor(&mut b, id, |s| s.agents.iter().any(|a| a.id == "lead"));

    let full_prompt = format!("full-engine-prompt {}", "z".repeat(130));
    b.send(
        id,
        crate::cmd::queue_add("lead".into(), full_prompt.clone(), false, &[]),
    );
    let s = wait_floor(&mut b, id, |s| {
        s.queues.get("lead").is_some_and(|q| {
            q.items
                .iter()
                .chain(q.now.iter())
                .chain(q.history.iter())
                .any(|i| i.text == full_prompt)
        })
    });
    let item = s.queues["lead"]
        .items
        .iter()
        .chain(s.queues["lead"].now.iter())
        .chain(s.queues["lead"].history.iter())
        .find(|i| i.text == full_prompt)
        .unwrap();
    assert_eq!(item.copy_text(), full_prompt);

    b.send(id, EngineCommand::PromptHistoryLoad("lead".into()));
    let t = Instant::now();
    let mut seen = false;
    while t.elapsed() < Duration::from_secs(10) && !seen {
        for e in b.poll() {
            if let EngineEvent::PromptHistory {
                target, entries, ..
            } = e
            {
                if target == "lead" && entries.iter().any(|x| x == &full_prompt) {
                    seen = true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(seen, "PromptHistory event should return persisted prompt");
    b.close_floor(id);
    let _ = std::fs::remove_dir_all(&p);
}

/// M11-F06 gap (reported by the Frontend Developer): `agent_info` shows the duty mark only for an
/// agent whose `record.duty` is the meeting assistant's. Takes a real `AgentView` from a floor and
/// sets the duty on a copy. Added by the Tester (M11-T01).
#[test]
fn agent_info_carries_the_meeting_assistant_duty() {
    let (engine, mut rx) = Engine::start(EngineConfig::default());
    let p = proj("duty");
    let id = engine.open_folder(&p).unwrap();
    let t = Instant::now();
    let mut lead: Option<am_engine::AgentView> = None;
    while t.elapsed() < Duration::from_secs(20) && lead.is_none() {
        while let Ok(e) = rx.try_recv() {
            if e.floor != id {
                continue;
            }
            if let am_engine::EngineEvent::Floor(v) = e.event {
                lead = v.agents.into_iter().find(|a| a.record.id == "lead");
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    let mut v = lead.expect("the lead's view");
    assert!(
        !map::agent_info(&v).assist,
        "an ordinary agent has no duty mark"
    );
    v.record.duty = am_core::assist::DUTY_ASSIST.to_string();
    assert!(map::agent_info(&v).assist, "the assistant is marked");
    v.record.duty = "something-else".into();
    assert!(!map::agent_info(&v).assist, "another duty is not the mark");
}
