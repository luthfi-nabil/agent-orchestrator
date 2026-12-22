use super::*;

fn open_demo() -> (FakeBackend, FloorId) {
    let mut b = FakeBackend::new();
    let id = b.open_floor(std::env::temp_dir()).unwrap();
    (b, id)
}

fn last_floor(events: Vec<EngineEvent>) -> FloorSnapshot {
    events
        .into_iter()
        .rev()
        .find_map(|e| {
            if let EngineEvent::Floor(_, f) = e {
                Some(*f)
            } else {
                None
            }
        })
        .expect("a floor event")
}

/// Run `n` ticks and return the last floor event seen.
fn run(b: &mut FakeBackend, n: u32) -> Option<FloorSnapshot> {
    let mut last = None;
    for _ in 0..n {
        for e in b.poll() {
            if let EngineEvent::Floor(_, f) = e {
                last = Some(*f);
            }
        }
    }
    last
}

fn guard_of(b: &mut FakeBackend) -> GuardData {
    last_floor(b.poll()).guard
}

#[test]
fn demo_guard_has_breaker_budget_and_limit_data() {
    let (mut b, _) = open_demo();
    let g = guard_of(&mut b);
    assert!(g.live);
    assert_eq!(g.agent("api-dev").unwrap().level, BreakerLevel::Steer);
    let rv = g.agent("reviewer").unwrap();
    assert_eq!(rv.level, BreakerLevel::Constrain);
    assert_eq!(strongest(&rv.pause), Some(PauseReason::Constrain));
    assert!(g
        .limits
        .iter()
        .any(|l| l.status == LimitStatus::NotApplicable));
    assert!(g.floor_used.is_some());
}

#[test]
fn reset_breaker_removes_constrain_and_leaves_other_agents() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(id, crate::cmd::guard(GuardCmd::Rule(RuleKey::Loop, 7)));
    let g = guard_of(&mut b);
    assert_eq!(g.rules.loop_n, 7);
    b.send(
        id,
        crate::cmd::guard(GuardCmd::ResetBreaker("reviewer".into())),
    );
    let g = guard_of(&mut b);
    let rv = g.agent("reviewer").unwrap();
    assert_eq!(rv.level, BreakerLevel::None);
    assert!(rv.pause.is_empty());
    assert_eq!(g.agent("api-dev").unwrap().level, BreakerLevel::Steer);
}

#[test]
fn budget_resume_and_floor_raise() {
    let (mut b, id) = open_demo();
    let g = guard_of(&mut b);
    let temp = g
        .agents
        .iter()
        .find(|(_, a)| a.pause.contains(&PauseReason::Budget))
        .map(|(k, _)| k.clone());
    if let Some(t) = temp {
        b.send(id, crate::cmd::guard(GuardCmd::Resume(t.clone())));
        let g = guard_of(&mut b);
        assert!(!g.agent(&t).unwrap().pause.contains(&PauseReason::Budget));
    }
    b.send(id, crate::cmd::guard(GuardCmd::FloorLimit(1_000)));
    b.send(id, crate::cmd::guard(GuardCmd::Period(BudgetPeriod::Daily)));
    let g = guard_of(&mut b);
    assert_eq!(
        (g.floor_limit, g.period),
        (Some(1_000), BudgetPeriod::Daily)
    );
    b.send(
        id,
        crate::cmd::guard(GuardCmd::RaiseFloorAndResume(5_000_000)),
    );
    let g = guard_of(&mut b);
    assert_eq!(g.floor_limit, Some(5_000_000));
    assert!(g
        .agents
        .values()
        .all(|a| !a.pause.contains(&PauseReason::Budget)));
}

#[test]
fn fleet_file_follows_the_plan_schema_with_nulls_for_missing_figures() {
    let (mut b, id) = open_demo();
    b.poll();
    b.read_fleet(id);
    let file = b
        .poll()
        .into_iter()
        .find_map(|e| match e {
            EngineEvent::Fleet { file, .. } => Some(file),
            _ => None,
        })
        .expect("a fleet event");
    let v: serde_json::Value = serde_json::from_str(&file.text.unwrap()).unwrap();
    assert_eq!(v["schema"], 1);
    assert_eq!(v["budgetPeriod"], "rolling5h");
    let agents = v["agents"].as_array().unwrap();
    assert!(!agents.is_empty());
    for k in [
        "state",
        "pauseReasons",
        "breakerLevel",
        "countedTokens",
        "budgetLimit",
        "inboxBacklog",
        "queueLen",
    ] {
        assert!(agents[0].get(k).is_some(), "missing {k}");
    }
}

#[test]
fn read_log_returns_rows_and_live_lines_follow() {
    let (mut b, id) = open_demo();
    b.poll();
    b.read_log(id, false);
    let data = b
        .poll()
        .into_iter()
        .find_map(|e| match e {
            EngineEvent::LogFile { data, .. } => Some(data),
            _ => None,
        })
        .expect("a log file event");
    assert!(data.rows.iter().all(|r| r.file == 0));
    assert!(data.rows.len() >= 10);
    b.read_log(id, true);
    let all = b
        .poll()
        .into_iter()
        .find_map(|e| match e {
            EngineEvent::LogFile { data, .. } => Some(data),
            _ => None,
        })
        .unwrap();
    assert!(all.rows.iter().any(|r| r.file == 1));
    assert_eq!(all.rows[0].file, 1, "older file first");
    let mut live = 0;
    for _ in 0..200 {
        live += b
            .poll()
            .iter()
            .filter(|e| matches!(e, EngineEvent::LogLine { .. }))
            .count();
    }
    assert!(live >= 1);
}

#[test]
fn open_creates_lead_first() {
    let (mut b, _) = open_demo();
    let f = last_floor(b.poll());
    assert_eq!(f.agents[0].id, "lead");
    assert_eq!(f.agents[0].kind, AgentKind::Lead);
}

#[test]
fn archive_then_restore_round_trip() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(id, EngineCommand::ArchiveAgent("ui-dev".into()));
    let f = last_floor(b.poll());
    assert!(f
        .agents
        .iter()
        .find(|a| a.id == "ui-dev")
        .unwrap()
        .is_archived());
    b.send(id, EngineCommand::RestoreAgent("ui-dev".into()));
    let f = last_floor(b.poll());
    assert!(!f
        .agents
        .iter()
        .find(|a| a.id == "ui-dev")
        .unwrap()
        .is_archived());
}

#[test]
fn temps_off_holds_and_on_starts() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(
        id,
        EngineCommand::SetTemps {
            enabled: false,
            max: 3,
        },
    );
    let f = last_floor(b.poll());
    assert_eq!(f.held.len(), 1);
    b.send(
        id,
        EngineCommand::SetTemps {
            enabled: true,
            max: 3,
        },
    );
    let f = last_floor(b.poll());
    assert!(f.held.is_empty());
    assert!(f.agents.iter().any(|a| a.id == "temp-docs"));
}

#[test]
fn typing_echoes_into_the_terminal() {
    let (mut b, id) = open_demo();
    b.poll();
    b.watch_terminal(id, Some("lead".into()));
    b.term_input(id, "lead", b"hi\r".to_vec());
    let snap = b
        .poll()
        .into_iter()
        .rev()
        .find_map(|e| {
            if let EngineEvent::Terminal { snapshot, .. } = e {
                Some(snapshot)
            } else {
                None
            }
        })
        .expect("terminal event");
    let text: String = snap.lines.iter().flatten().map(|c| c.ch).collect();
    assert!(text.contains("(demo) received: hi"));
}

#[test]
fn user_message_lands_in_messages() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(
        id,
        EngineCommand::ChatPost {
            to: vec!["api-dev".into()],
            text: "S

B"
            .into(),
            attachments: vec![],
            in_reply_to: None,
            chosen: vec![],
            prd_id: None,
        },
    );
    let f = last_floor(b.poll());
    let m = f.messages.last().unwrap();
    assert_eq!(m.from, "user");
    assert_eq!(m.subject, "S");
}

#[test]
fn two_floors_stay_apart_and_the_same_folder_is_refused() {
    let mut b = FakeBackend::new();
    let dir = std::env::temp_dir();
    let a = b.open_floor(dir.clone()).unwrap();
    assert!(b.open_floor(dir.clone()).is_err(), "same folder twice");
    let other = dir.join("am-fake-second");
    std::fs::create_dir_all(&other).unwrap();
    let c = b.open_floor(other.clone()).unwrap();
    b.poll();
    b.send(
        a,
        crate::cmd::queue_add("ui-dev".into(), "only on floor a".into(), false, &[]),
    );
    let mut floors = std::collections::HashMap::new();
    for e in b.poll() {
        if let EngineEvent::Floor(id, f) = e {
            floors.insert(id, *f);
        }
    }
    assert!(floors[&a].queues["ui-dev"]
        .items
        .iter()
        .any(|i| i.text == "only on floor a"));
    assert!(!floors.contains_key(&c), "floor c did not change");
    b.close_floor(a);
    assert!(
        b.open_floor(dir).is_ok(),
        "closed folder can be opened again"
    );
    let _ = std::fs::remove_dir_all(other);
}

#[test]
fn queue_edit_cancel_move_pause() {
    let (mut b, id) = open_demo();
    b.poll();
    // api-dev starts with q1 (agent), q2 (user), q3 (automation).
    b.send(
        id,
        crate::cmd::queue_edit("api-dev".into(), "q2".into(), "edited".into(), None),
    );
    b.send(
        id,
        crate::cmd::queue_edit(
            "api-dev".into(),
            "q1".into(),
            "agent messages are not editable".into(),
            None,
        ),
    );
    b.send(
        id,
        crate::cmd::queue_move("api-dev".into(), "q3".into(), MoveTo::Top),
    );
    let f = last_floor(b.poll());
    let q = &f.queues["api-dev"];
    assert_eq!(q.items[0].id, "q3");
    assert_eq!(
        q.items.iter().find(|i| i.id == "q2").unwrap().text,
        "edited"
    );
    assert_ne!(
        q.items.iter().find(|i| i.id == "q1").unwrap().text,
        "agent messages are not editable"
    );
    b.send(
        id,
        EngineCommand::QueueCancel {
            agent: "api-dev".into(),
            item: "q1".into(),
        },
    );
    b.send(id, EngineCommand::QueuePause("api-dev".into()));
    let f = last_floor(b.poll());
    let q = &f.queues["api-dev"];
    assert_eq!(q.items.len(), 2);
    assert_eq!(q.history[0].id, "q1");
    assert_eq!(q.history[0].state, QueueState::Cancelled);
    assert_eq!(q.pause, QueuePause::ByUser);
    assert_eq!(
        f.agents
            .iter()
            .find(|a| a.id == "api-dev")
            .unwrap()
            .queue
            .waiting,
        2
    );
}

#[test]
fn idle_agent_takes_one_item_per_turn() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(
        id,
        crate::cmd::queue_add("qa".into(), "x".into(), false, &[]),
    );
    // qa has a brief problem: nothing is typed into it.
    let f = run(&mut b, 45).unwrap();
    assert_eq!(f.queues["qa"].items.len(), 1);
    // lead is idle? it is active in the demo; use ui-dev after resuming its queue.
    b.send(id, EngineCommand::QueueResume("ui-dev".into()));
    b.send(
        id,
        crate::cmd::queue_add("ui-dev".into(), "second".into(), false, &[]),
    );
    let f = run(&mut b, 45).unwrap();
    let q = &f.queues["ui-dev"];
    assert_eq!(
        q.now.as_ref().unwrap().id,
        "u1",
        "first item delivered first"
    );
    assert_eq!(q.items.len(), 1, "one item per turn");
    assert_eq!(
        f.agents.iter().find(|a| a.id == "ui-dev").unwrap().state,
        AgentState::Active
    );
}

#[test]
fn a_failed_delivery_pauses_the_queue_and_retry_resumes() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(id, EngineCommand::QueueResume("ui-dev".into()));
    b.send(
        id,
        crate::cmd::queue_add("ui-dev".into(), "this will fail".into(), true, &[]),
    );
    let f = run(&mut b, 45).unwrap();
    let q = &f.queues["ui-dev"];
    assert_eq!(q.pause, QueuePause::AfterFailure);
    let failed = q.failed().expect("failed item");
    assert!(failed.error.is_some());
    let fid = failed.id.clone();
    b.send(
        id,
        EngineCommand::QueueRetry {
            agent: "ui-dev".into(),
            item: fid,
        },
    );
    let f = last_floor(b.poll());
    assert_eq!(f.queues["ui-dev"].pause, QueuePause::Running);
}

#[test]
fn provider_checks_run_then_settle() {
    let mut b = FakeBackend::new();
    b.provider_cmd(ProviderCmd::TestLogin(Provider::Gemini));
    assert!(
        b.providers()
            .iter()
            .find(|p| p.cfg.provider == Provider::Gemini)
            .unwrap()
            .login_running
    );
    for _ in 0..20 {
        b.poll();
    }
    assert!(
        !b.providers()
            .iter()
            .find(|p| p.cfg.provider == Provider::Gemini)
            .unwrap()
            .login_running
    );
    b.provider_cmd(ProviderCmd::Save(ProviderConfig {
        command: "my-gemini".into(),
        ..ProviderConfig::defaults(Provider::Gemini)
    }));
    assert_eq!(
        b.providers()
            .iter()
            .find(|p| p.cfg.provider == Provider::Gemini)
            .unwrap()
            .cfg
            .command,
        "my-gemini"
    );
}

#[test]
fn fake_backend_opencode_models_keep_custom_and_fallback_when_command_empty() {
    let mut b = FakeBackend::new();
    let oc = b
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::OpenCode)
        .unwrap();
    assert!(oc
        .models
        .contains(&"opencode/deepseek-v4.1-flash-free".to_owned()));
    assert!(oc.models.contains(&"ollama/llama3.2:1b".to_owned()));
    assert!(!oc
        .models
        .contains(&"opencode-go/claude-haiku-5-5".to_owned()));

    let og = b
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::OpenCodeGo)
        .unwrap();
    assert!(og
        .models
        .contains(&"opencode-go/claude-haiku-5-5".to_owned()));
    assert!(og.models.contains(&"opencode-go/gemini-4-argon".to_owned()));
    assert!(!og.models.contains(&"ollama/llama3.2:1b".to_owned()));

    // Custom models override the demo live list unfiltered.
    for prov in [Provider::OpenCode, Provider::OpenCodeGo] {
        b.provider_cmd(ProviderCmd::Save(ProviderConfig {
            models: vec!["my/custom-oc".into()],
            ..ProviderConfig::defaults(prov)
        }));
        let found = b
            .providers()
            .into_iter()
            .find(|p| p.cfg.provider == prov)
            .unwrap();
        assert_eq!(found.models, vec!["my/custom-oc"]);
    }

    // Reset restores the filtered demo live list; empty command falls back to provider default.
    b.provider_cmd(ProviderCmd::Reset(Provider::OpenCode));
    let oc = b
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::OpenCode)
        .unwrap();
    assert!(oc.models.contains(&"ollama/llama3.2:1b".to_owned()));
    assert!(!oc
        .models
        .contains(&"opencode-go/claude-haiku-5-5".to_owned()));

    b.provider_cmd(ProviderCmd::Reset(Provider::OpenCodeGo));
    let og = b
        .providers()
        .into_iter()
        .find(|p| p.cfg.provider == Provider::OpenCodeGo)
        .unwrap();
    assert!(og
        .models
        .contains(&"opencode-go/claude-haiku-5-5".to_owned()));
    assert!(!og.models.contains(&"ollama/llama3.2:1b".to_owned()));

    for prov in [Provider::OpenCode, Provider::OpenCodeGo] {
        b.provider_cmd(ProviderCmd::Save(ProviderConfig {
            command: String::new(),
            ..ProviderConfig::defaults(prov)
        }));
        let found = b
            .providers()
            .into_iter()
            .find(|p| p.cfg.provider == prov)
            .unwrap();
        assert_eq!(found.models, vec!["provider default"]);
    }
}

#[test]
fn board_create_gets_the_next_key_and_move_keeps_the_assignee() {
    let (mut b, id) = open_demo();
    let before = last_floor(b.poll());
    let next = before.board.next_ticket;
    b.send(
        id,
        crate::cmd::board_create(
            "New thing".into(),
            CardStatus::Todo,
            Some("qa".into()),
            Some(1),
            vec![],
        ),
    );
    let f = run(&mut b, 2).expect("floor");
    let key = format!("{}-{next}", f.ticket_prefix);
    let c = f.board.card(&key).expect("new card");
    assert_eq!(c.status, CardStatus::Todo);
    b.send(id, crate::cmd::board_move(key.clone(), CardStatus::Done));
    let f = run(&mut b, 2).expect("floor");
    let c = f.board.card(&key).unwrap();
    assert_eq!(c.status, CardStatus::Done);
    assert_eq!(c.assignee.as_deref(), Some("qa"));
    assert_eq!(f.board.next_ticket, next + 1);
}

#[test]
fn answering_an_ask_saves_it_and_lowers_the_open_count() {
    let (mut b, id) = open_demo();
    let f = last_floor(b.poll());
    let open = f.board.open_asks();
    assert!(open >= 2);
    let a = f.board.asks.iter().find(|a| a.is_open()).unwrap().clone();
    b.send(
        id,
        EngineCommand::AnswerAsk {
            card: a.card.clone(),
            index: a.index,
            text: "Round per line.".into(),
            chosen: vec![],
        },
    );
    let f = run(&mut b, 2).expect("floor");
    assert_eq!(f.board.open_asks(), open - 1);
    let got = f
        .board
        .asks
        .iter()
        .find(|x| x.card == a.card && x.index == a.index)
        .unwrap();
    assert_eq!(got.answer.as_deref(), Some("Round per line."));
    assert_eq!(got.delivery, Some(AskDelivery::Queued));
}

#[test]
fn closing_a_tab_takes_its_demo_recording_down() {
    let (mut b, id) = open_demo();
    b.media_cmd(
        id,
        crate::media::MediaCmd::MeetingStart {
            title: "Standup".into(),
            mode: crate::media::RecMode::Video,
            source: None,
            notes: false,
            assist: Default::default(),
            assistant: Default::default(),
        },
    );
    b.poll();
    b.close_floor(id);
    let evs = b.poll();
    assert!(evs.iter().any(|e| matches!(
        e,
        EngineEvent::Media(crate::media::MediaEvent::Recording(None))
    )));
}

#[test]
fn nonblocking_failed_queue_delivers_subsequent_items_and_preserves_user_pause() {
    let (mut b, id) = open_demo();
    assert!(!b.queue_continue_on_failure());
    b.set_queue_continue_on_failure(true);
    assert!(b.queue_continue_on_failure());

    // Clear the seeded item so ui-dev processes our two test items right after resuming.
    b.send(
        id,
        EngineCommand::QueueCancel {
            agent: "ui-dev".into(),
            item: "u1".into(),
        },
    );
    // Add a failing item ("fail me") and a following normal item ("succeed after") to an idle agent.
    b.send(
        id,
        crate::cmd::queue_add("ui-dev".into(), "fail me".into(), false, &[]),
    );
    b.send(
        id,
        crate::cmd::queue_add("ui-dev".into(), "succeed after".into(), false, &[]),
    );
    // Resume ui-dev's seeded user pause, then step until both items are processed.
    b.send(id, EngineCommand::QueueResume("ui-dev".into()));
    let f = run(&mut b, 40).expect("floor");
    let q = &f.queues["ui-dev"];
    // Non-blocking mode: queue did NOT pause after failure, "fail me" stays Failed,
    // and "succeed after" delivered into `now` or `history`!
    assert_eq!(q.pause, QueuePause::Running);
    assert!(q
        .items
        .iter()
        .any(|i| i.text == "fail me" && i.state == QueueState::Failed));
    assert!(q
        .now
        .iter()
        .chain(q.history.iter())
        .any(|i| i.text == "succeed after"));
    assert_eq!(q.summary().failed, 1);

    // Pausing and resuming manually does NOT silently retry the failed item.
    b.send(id, EngineCommand::QueuePause("ui-dev".into()));
    b.send(id, EngineCommand::QueueResume("ui-dev".into()));
    let f = run(&mut b, 2).expect("floor");
    assert!(f.queues["ui-dev"]
        .items
        .iter()
        .any(|i| i.text == "fail me" && i.state == QueueState::Failed));
}

#[test]
fn prompt_history_loads_and_records_in_fake_backend() {
    let (mut b, id) = open_demo();
    b.send(id, EngineCommand::PromptHistoryLoad("lead".into()));
    let evs = b.poll();
    assert!(evs.iter().any(|e| matches!(
        e,
        EngineEvent::PromptHistory { target, entries, .. } if target == "lead" && !entries.is_empty()
    )));

    b.send(
        id,
        crate::cmd::queue_add("lead".into(), "new prompt for lead".into(), false, &[]),
    );
    let evs = b.poll();
    assert!(evs.iter().any(|e| matches!(
        e,
        EngineEvent::PromptHistory { target, entries, .. }
            if target == "lead" && entries.last().map(String::as_str) == Some("new prompt for lead")
    )));
}

#[test]
fn remove_agent_only_archived_non_lead() {
    let (mut b, id) = open_demo();
    b.poll();
    // Active agent and lead are refused.
    b.send(id, EngineCommand::RemoveAgent("ui-dev".into()));
    b.send(id, EngineCommand::RemoveAgent("lead".into()));
    b.send(id, EngineCommand::RemoveAgent("nobody".into()));
    let evs = b.poll();
    assert!(!evs
        .iter()
        .any(|e| matches!(e, EngineEvent::LogLine { row, .. } if row.kind == "remove")));
    b.send(id, EngineCommand::ArchiveAgent("ui-dev".into()));
    b.poll();
    b.send(id, EngineCommand::RemoveAgent("ui-dev".into()));
    let evs = b.poll();
    assert!(evs
        .iter()
        .any(|e| matches!(e, EngineEvent::LogLine { row, .. } if row.kind == "remove")));
    let f = last_floor(evs);
    assert!(f.agents.iter().all(|a| a.id != "ui-dev"));
    assert!(f.agents.iter().any(|a| a.id == "lead"));
}

fn flag_missing(b: &mut FakeBackend, id: FloorId, agent: &str) {
    let sim = b.sim(id).unwrap();
    let a = sim
        .floor
        .as_mut()
        .unwrap()
        .agents
        .iter_mut()
        .find(|a| a.info.id == agent)
        .unwrap();
    a.info.session_missing = true;
}

#[test]
fn start_fresh_clears_session_missing_and_runs_the_agent() {
    let (mut b, id) = open_demo();
    b.poll();
    flag_missing(&mut b, id, "ui-dev");
    b.send(id, EngineCommand::StartFreshAgent("ui-dev".into()));
    let f = last_floor(b.poll());
    let a = f.agents.iter().find(|a| a.id == "ui-dev").unwrap();
    assert!(!a.session_missing);
    assert!(!a.is_archived());
}

#[test]
fn start_fresh_ignores_archived_and_unknown_agents() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(id, EngineCommand::ArchiveAgent("ui-dev".into()));
    b.poll();
    flag_missing(&mut b, id, "ui-dev");
    b.send(id, EngineCommand::StartFreshAgent("ui-dev".into()));
    b.send(id, EngineCommand::StartFreshAgent("nobody".into()));
    let f = run(&mut b, 3);
    if let Some(f) = f {
        let a = f.agents.iter().find(|a| a.id == "ui-dev").unwrap();
        assert!(a.is_archived());
        assert!(a.session_missing, "archived agent is left untouched");
    }
}

#[test]
fn session_missing_defaults_to_false() {
    let (mut b, id) = open_demo();
    b.poll();
    b.send(id, EngineCommand::RestartAgent("ui-dev".into()));
    let f = last_floor(b.poll());
    assert!(f.agents.iter().all(|a| !a.session_missing));
}

#[test]
fn cancel_turn_and_resend_cancelled_round_trip_in_fake_backend() {
    let (mut b, id) = open_demo();
    b.poll();

    // Active Claude agent can be cancelled -> AfterCancel pause, TurnCancelled event.
    b.sim(id)
        .unwrap()
        .floor
        .as_mut()
        .unwrap()
        .agents
        .iter_mut()
        .find(|a| a.info.id == "api-dev")
        .unwrap()
        .info
        .state = AgentState::Active;
    b.send(id, EngineCommand::CancelTurn("api-dev".into()));
    let evs = b.poll();
    let f = last_floor(evs.clone());
    assert_eq!(f.queues["api-dev"].pause, QueuePause::AfterCancel);
    let item = evs
        .iter()
        .find_map(|e| match e {
            EngineEvent::Composer {
                agent,
                note:
                    ComposerNote::TurnCancelled {
                        item: Some(id),
                        can_resend: true,
                        ..
                    },
                ..
            } if agent == "api-dev" => Some(id.clone()),
            _ => None,
        })
        .expect("TurnCancelled with item id");

    // ResendCancelled on user prompt returns PromptRestored and lifts AfterCancel.
    b.send(
        id,
        EngineCommand::ResendCancelled {
            agent: "api-dev".into(),
            item,
        },
    );
    let evs2 = b.poll();
    assert!(evs2.iter().any(|e| matches!(
        e,
        EngineEvent::Composer {
            agent,
            note: ComposerNote::PromptRestored { .. },
            ..
        } if agent == "api-dev"
    )));
    let f2 = last_floor(evs2);
    assert_eq!(f2.queues["api-dev"].pause, QueuePause::Running);

    // User QueueSteer also lifts QueuePause::AfterCancel.
    b.sim(id)
        .unwrap()
        .floor
        .as_mut()
        .unwrap()
        .agents
        .iter_mut()
        .find(|a| a.info.id == "api-dev")
        .unwrap()
        .info
        .state = AgentState::Active;
    b.send(id, EngineCommand::CancelTurn("api-dev".into()));
    b.poll();
    b.send(
        id,
        EngineCommand::QueueSteer {
            agent: "api-dev".into(),
            text: "steer lifts cancel".into(),
        },
    );
    let f3 = last_floor(b.poll());
    assert_eq!(f3.queues["api-dev"].pause, QueuePause::Running);

    // Untested provider (Gemini) refuses CancelTurn even while active.
    {
        let qa = b
            .sim(id)
            .unwrap()
            .floor
            .as_mut()
            .unwrap()
            .agents
            .iter_mut()
            .find(|a| a.info.id == "qa")
            .unwrap();
        qa.info.provider = Provider::Gemini;
        qa.info.state = AgentState::Active;
    }
    b.send(id, EngineCommand::CancelTurn("qa".into()));
    let evs4 = b.poll();
    assert!(evs4.iter().any(|e| matches!(
        e,
        EngineEvent::Composer {
            agent,
            note: ComposerNote::CancelRefused { .. },
            ..
        } if agent == "qa"
    )));
}

#[test]
fn hfm1_hfm7_refresh_models_buttons_run_then_settle_in_the_demo() {
    let mut b = FakeBackend::new();
    let get = |b: &FakeBackend, prov: Provider| {
        b.providers()
            .into_iter()
            .find(|p| p.cfg.provider == prov)
            .unwrap()
    };
    // HFM-1: one provider runs ("Refreshing…", disabled) and settles with a result line.
    b.provider_cmd(ProviderCmd::RefreshModels(Provider::Antigravity));
    assert!(get(&b, Provider::Antigravity).models_refresh.running);
    assert!(!get(&b, Provider::Codex).models_refresh.running);
    for _ in 0..20 {
        b.poll();
    }
    let agy = get(&b, Provider::Antigravity);
    assert!(!agy.models_refresh.running);
    assert!(
        agy.models_refresh.note.contains("models") && agy.models_refresh.note.contains("refreshed"),
        "{:?}",
        agy.models_refresh
    );
    // A provider with no list command never runs.
    b.provider_cmd(ProviderCmd::RefreshModels(Provider::Cursor));
    assert!(!get(&b, Provider::Cursor).models_refresh.running);
    assert!(!get(&b, Provider::Cursor).can_refresh_models());
    b.provider_cmd(ProviderCmd::RefreshModels(Provider::ClaudeCode));
    assert!(get(&b, Provider::ClaudeCode).models_refresh.running);
    // HFM-7: refresh all runs every provider that has a list command, and only those.
    b.provider_cmd(ProviderCmd::RefreshAllModels);
    for p in b.providers() {
        assert_eq!(
            p.models_refresh.running,
            p.can_refresh_models(),
            "{:?}",
            p.cfg.provider
        );
    }
    for _ in 0..20 {
        b.poll();
    }
    assert!(b.providers().iter().all(|p| !p.models_refresh.running));
}
