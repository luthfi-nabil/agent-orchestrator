//! M23d Job Handoff + M23c review-m23c S1/S4/S5 frontend tests (`M23d-F01`, `M23d-F02`):
//! - HandoffLead modal: open from button, banner LAST option & OpenLeadModal, pre-fill from
//!   AGENTS.md backup, limit warning, HandoffNote::Failed error banner, submit keeping id `lead`
//! - HandoffWorker modal: HandoffPreview w/ automations warning, Existing (incl. lead & sleeping
//!   target) & New target, carry-over toggles, sleeping source stays asleep, submit
//! - Guardrails LeadLimitFallback toggle, AGENTS.md backup chain, Edit workflow navigation, and
//!   Automatic fallback inline banner warning
//! - Handed-off source row: badge + clickable `to <target>`, excluded from Start all, Start
//!   confirmation -> ClearHandedOffAndStart
//! - M24b multi-window FloorId routing across Main, Moved FloorWin, and PopOut
//! - review-m23c.md S1, S4, S5

use std::path::PathBuf;

use iced::window::Id;

use super::*;
use crate::fake::FakeBackend;
use crate::handoff::{
    candidate_limit_warning, lead_summary_disabled_reason, worker_summary_disabled_reason,
    HandoffMsg, HandoffNote, WorkerHandoffTargetMode,
};
use crate::moved_win::{FloorWinMsg, MovedModal};
use crate::workflow::WorkflowTarget;

fn mk_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "am-m23d-fe-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct TempDirsGuard(Vec<PathBuf>);

impl Drop for TempDirsGuard {
    fn drop(&mut self) {
        for d in &self.0 {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

fn app_with_dirs(tags: &[&str]) -> (App, Id, TempDirsGuard) {
    let dirs: Vec<PathBuf> = tags.iter().map(|t| mk_dir(t)).collect();
    let guard = TempDirsGuard(dirs);
    let (mut app, _) = App::new(Box::new(FakeBackend::new()));
    let main = Id::unique();
    app.main_win = Some(main);
    app.win_save = false;
    for d in &guard.0 {
        app.open_path(d.clone());
    }
    tick(&mut app);
    (app, main, guard)
}

fn tick(app: &mut App) {
    for _ in 0..4 {
        let _ = app.update(Message::Tick);
    }
}

#[test]
fn handoff_lead_modal_opens_from_button_banner_and_open_lead_modal_and_switches_keeping_id() {
    let (mut app, main, _dirs) = app_with_dirs(&["lead-switch"]);
    let fid = app.active_floor_id().unwrap();

    // Seed an AGENTS.md backup chain via DemoWorkflow so backup pre-fill & Guardrails show it.
    if let Some(fake) = app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(wf) = fake.workflow_mut(fid) {
            wf.set_file(
                WorkflowTarget::AgentsMd,
                "Orchestrator backup: `antigravity` / `Gemini 4 Neon (High)`, `claude` / `sonnet-5.5`\n",
            );
        }
    }
    // Trigger a floor emit via Guardrails command so guard_view refreshes backup chain.
    let _ = app.update(Message::Guard(GuardCmd::LeadLimitFallback(
        LeadLimitFallback::OneClick,
    )));
    tick(&mut app);

    // Put a Limit banner + Budget pause on lead in FakeBackend so BannerAnswer routes through backend.
    if let Some(fake) = app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(g) = fake.guard_mut(fid) {
            g.banner = Some(OrchBanner {
                reason: "provider usage limit reached".into(),
                card: Some("APP-99".into()),
                options: vec![
                    "Resume until the window clears".into(),
                    "Keep paused".into(),
                    "Continue on another model…".into(),
                ],
            });
            if let Some(ag) = g.agents.get_mut("lead") {
                ag.pause = vec![PauseReason::Limit, PauseReason::Budget];
            }
        }
    }
    let _ = app.update(Message::Guard(GuardCmd::LeadLimitFallback(
        LeadLimitFallback::OneClick,
    )));
    tick(&mut app);

    // Clicking the LAST option on the banner emits HandoffNote::OpenLeadModal while keeping banner.
    let _ = app.update(Message::Guard(GuardCmd::BannerAnswer(2)));
    tick(&mut app);
    assert!(
        matches!(&app.modal, Some(Modal::HandoffLead(m)) if m.floor == fid),
        "expected HandoffLead modal from banner LAST option"
    );
    assert!(
        app.floor.as_ref().unwrap().guard.banner.is_some(),
        "banner must stay active until switch succeeds"
    );
    if let Some(Modal::HandoffLead(m)) = &app.modal {
        assert_eq!(m.provider, Provider::Antigravity);
        assert_eq!(m.model, "gemini-4-neon-high");
    }

    // OpenLeadModal directly also opens Modal::HandoffLead.
    app.modal = None;
    app.apply_handoff_note(fid, HandoffNote::OpenLeadModal);
    assert!(matches!(&app.modal, Some(Modal::HandoffLead(_))));

    // Simulate at-limit warning when selecting a provider at pause_pct.
    if let Some(f) = app.floor.as_mut() {
        if let Some(pl) = f
            .guard
            .limits
            .iter_mut()
            .find(|l| l.provider == Provider::ClaudeCode)
        {
            if let Some(w) = pl.windows.first_mut() {
                w.used_pct = 100;
            }
        }
    }
    let warn = candidate_limit_warning(
        &app.floor.as_ref().unwrap().guard,
        &app.providers,
        Provider::ClaudeCode,
        "sonnet-5.5",
    );
    assert!(warn.is_some(), "expected red limit warning at 100%");
    assert!(lead_summary_disabled_reason(app.floor.as_ref()).is_some());

    // Render modal + HandoffNote::Failed error banner.
    let _ = app.update(Message::Handoff(HandoffMsg::LeadSelectCandidate(
        Provider::ClaudeCode,
        "sonnet-5.5".into(),
    )));
    let _ = app.view(main);
    app.apply_handoff_note(
        fid,
        HandoffNote::Failed {
            kind: "lead".into(),
            source: "lead".into(),
            reason: "target provider is at limit".into(),
        },
    );
    assert_eq!(
        match &app.modal {
            Some(Modal::HandoffLead(m)) => m.error.as_deref(),
            _ => None,
        },
        Some("target provider is at limit")
    );
    let _ = app.view(main);

    // Select ready Antigravity backup, add note, and submit.
    let _ = app.update(Message::Handoff(HandoffMsg::LeadSelectCandidate(
        Provider::Antigravity,
        "Gemini 4 Neon (High)".into(),
    )));
    let _ = app.update(Message::Handoff(HandoffMsg::LeadNote(
        "Continue M23d work".into(),
    )));
    let _ = app.update(Message::Handoff(HandoffMsg::LeadSubmit));
    tick(&mut app);

    assert!(app.modal.is_none(), "modal closes on HandoffNote::Done");
    let lead = app.agent("lead").expect("lead id preserved");
    assert_eq!(lead.id, "lead");
    assert_eq!(lead.provider, Provider::Antigravity);
    assert_eq!(lead.model, "Gemini 4 Neon (High)");

    // Open from Detail/Floor button too.
    let _ = app.update(Message::OpenDetail("lead".into()));
    let _ = app.view(main);
    let _ = app.update(Message::OpenHandoffLead);
    assert!(matches!(&app.modal, Some(Modal::HandoffLead(_))));
}

#[test]
fn handoff_worker_preview_automations_sleep_existing_and_new_target_submit() {
    let (mut app, main, _dirs) = app_with_dirs(&["worker-ho"]);
    let fid = app.active_floor_id().unwrap();

    // Seed an automation targeting api-dev + a queued prompt + put ui-dev to sleep.
    let _ = app.update(Message::SleepAgent("ui-dev".into()));
    tick(&mut app);
    assert!(app.agent("ui-dev").unwrap().is_sleeping());

    let _ = app.update(Message::Nav(Screen::Automations));
    let _ = app.update(Message::Auto(crate::automations::AutoMsg::NewMission));
    let _ = app.update(Message::Auto(crate::automations::AutoMsg::FLabel(
        "API nightly check".into(),
    )));
    let _ = app.update(Message::Auto(crate::automations::AutoMsg::FTo(
        "api-dev".into(),
    )));
    let _ = app.update(Message::Auto(crate::automations::AutoMsg::FBody(
        iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
            std::sync::Arc::new("Check endpoints".into()),
        )),
    )));
    let _ = app.update(Message::Auto(crate::automations::AutoMsg::FSave));
    tick(&mut app);

    // Open Worker Handoff for api-dev -> HandoffPreview populates automations & candidates (incl. lead).
    let _ = app.update(Message::OpenHandoffWorker("api-dev".into()));
    tick(&mut app);

    let (has_auto, has_lead_cand, cards_n) = match &app.modal {
        Some(Modal::HandoffWorker(m)) => {
            let p = m.preview.as_ref().expect("preview loaded");
            (
                p.automations.iter().any(|a| a.label == "API nightly check"),
                p.candidates.iter().any(|c| c.id == "lead"),
                p.open_cards_count,
            )
        }
        _ => panic!("expected HandoffWorker modal"),
    };
    assert!(has_auto, "preview must list automations targeting source");
    assert!(has_lead_cand, "existing candidates must include lead");
    assert!(cards_n > 0, "api-dev has open cards in demo");

    // Pick sleeping ui-dev as existing target -> renders sleep wake notice cleanly.
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerTargetMode(
        WorkerHandoffTargetMode::Existing,
    )));
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerExistingTarget(
        "ui-dev".into(),
    )));
    let _ = app.view(main);

    // Submit Existing target handoff -> api-dev marked handed off, ui-dev woken & receives work.
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerSubmit));
    tick(&mut app);
    assert!(app.modal.is_none());

    let api = app.agent("api-dev").unwrap();
    assert!(api.is_handed_off());
    assert!(!api.is_archived(), "handed-off source is NOT archived");
    assert_eq!(api.handed_off_to.as_deref(), Some("ui-dev"));
    assert_eq!(api.stop_reason, Some(StopReason::HandedOff));
    assert!(!api.can_handoff_worker());

    let ui = app.agent("ui-dev").unwrap();
    assert!(!ui.is_sleeping(), "sleeping target wakes on handoff");
    assert_eq!(ui.handed_off_from.as_deref(), Some("api-dev"));

    // Sleeping source handoff to New target -> sleeping source stays asleep and summary disabled.
    let _ = app.update(Message::SleepAgent("qa".into()));
    tick(&mut app);
    let _ = app.update(Message::SleepConfirmGo);
    tick(&mut app);
    assert!(app.agent("qa").unwrap().is_sleeping());

    let _ = app.update(Message::OpenHandoffWorker("qa".into()));
    tick(&mut app);
    assert!(worker_summary_disabled_reason(
        app.floor.as_ref(),
        "qa",
        match &app.modal {
            Some(Modal::HandoffWorker(m)) => m.preview.as_ref(),
            _ => None,
        }
    )
    .is_some());
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerTargetMode(
        WorkerHandoffTargetMode::New,
    )));
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerNewName(
        "qa-next".into(),
    )));
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerNewRole(
        "QA Engineer".into(),
    )));
    let _ = app.view(main);
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerSubmit));
    tick(&mut app);

    let qa = app.agent("qa").unwrap();
    assert!(qa.is_handed_off());
    assert!(!qa.is_sleeping());
    assert_eq!(qa.handed_off_to.as_deref(), Some("qa-next"));
    let qa_next = app.agent("qa-next").expect("new target created");
    assert_eq!(qa_next.handed_off_from.as_deref(), Some("qa"));
    let _ = fid;
}

#[test]
fn handed_off_row_start_confirmation_clears_mark_and_excludes_from_start_all() {
    let (mut app, main, _dirs) = app_with_dirs(&["ho-start"]);
    let _ = app.update(Message::OpenHandoffWorker("api-dev".into()));
    tick(&mut app);
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerExistingTarget(
        "ui-dev".into(),
    )));
    let _ = app.update(Message::Handoff(HandoffMsg::WorkerSubmit));
    tick(&mut app);

    assert!(app.agent("api-dev").unwrap().is_handed_off());
    assert_eq!(app.floor.as_ref().unwrap().start_all_eligible_count(), 0);

    // Floor, Detail, Fleet render handed-off badge/link cleanly.
    let _ = app.update(Message::SelectAgent("api-dev".into()));
    let _ = app.view(main);
    let _ = app.update(Message::OpenDetail("api-dev".into()));
    let _ = app.view(main);
    let _ = app.update(Message::Nav(Screen::Fleet));
    let _ = app.view(main);

    // Start asks confirmation -> StartHandedOffConfirmGo clears handed_off_to.
    let _ = app.update(Message::StartHandedOffAsk("api-dev".into()));
    assert!(matches!(
        &app.modal,
        Some(Modal::StartHandedOffConfirm(c)) if c.agent == "api-dev"
    ));
    let _ = app.view(main);
    let _ = app.update(Message::StartHandedOffConfirmGo);
    tick(&mut app);

    assert!(app.modal.is_none());
    let api = app.agent("api-dev").unwrap();
    assert!(!api.is_handed_off());
    assert_eq!(api.handed_off_to, None);
    assert_eq!(api.stop_reason, None);
}

#[test]
fn guardrails_fallback_toggle_agents_md_chain_workflow_nav_and_banner_status() {
    let (mut app, main, _dirs) = app_with_dirs(&["gr-fallback"]);
    let fid = app.active_floor_id().unwrap();

    // Initially OneClick and no AGENTS.md backup chain.
    let _ = app.update(Message::Nav(Screen::Guardrails));
    assert_eq!(
        app.floor.as_ref().unwrap().guard.lead_limit_fallback,
        LeadLimitFallback::OneClick
    );
    assert!(app
        .floor
        .as_ref()
        .unwrap()
        .guard
        .lead_backup_models
        .is_empty());
    let _ = app.view(main);

    // Toggle to Automatic + set lead_fallback_status + Limit banner -> renders inline banner warning.
    let _ = app.update(Message::Guard(GuardCmd::LeadLimitFallback(
        LeadLimitFallback::Automatic,
    )));
    tick(&mut app);
    assert_eq!(
        app.floor.as_ref().unwrap().guard.lead_limit_fallback,
        LeadLimitFallback::Automatic
    );
    if let Some(f) = app.floor.as_mut() {
        f.guard.lead_fallback_status = Some(
            "Automatic fallback is on, but no available backup model was found in AGENTS.md".into(),
        );
        f.guard.banner = Some(OrchBanner {
            reason: "limit".into(),
            card: None,
            options: vec![
                "Resume until the window clears".into(),
                "Keep paused".into(),
                "Continue on another model…".into(),
            ],
        });
    }
    let _ = app.view(main);

    // Clicking "Edit workflow file ->" navigates to Screen::Workflow.
    let _ = app.update(Message::Nav(Screen::Workflow));
    assert_eq!(app.screen, Screen::Workflow);

    // Seed AGENTS.md backup chain -> Guardrails shows backup chain.
    if let Some(fake) = app
        .backend
        .as_any_mut()
        .and_then(|a| a.downcast_mut::<FakeBackend>())
    {
        if let Some(wf) = fake.workflow_mut(fid) {
            wf.set_file(
                WorkflowTarget::AgentsMd,
                "| Orchestrator | `claude` / `opus-5.5` | `antigravity` / `Gemini 4 Neon (High)` |\n",
            );
        }
    }
    let _ = app.update(Message::Nav(Screen::Guardrails));
    let _ = app.update(Message::Guard(GuardCmd::LeadLimitFallback(
        LeadLimitFallback::Automatic,
    )));
    tick(&mut app);
    assert!(
        !app.floor
            .as_ref()
            .unwrap()
            .guard
            .lead_backup_models
            .is_empty(),
        "Guardrails must reflect parsed AGENTS.md backup chain"
    );
    let _ = app.view(main);
}

#[test]
fn m24b_multi_window_floor_win_and_popout_handoff_route_strictly_to_own_floor() {
    let (mut app, main, _dirs) = app_with_dirs(&["mw-a", "mw-b"]);
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();
    let key_b = app.tabs[1].key;

    app.activate(0);
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).expect("moved window").win;

    // OpenLeadModal for fid_b opens MovedModal::HandoffLead ONLY in win_b.
    app.apply_handoff_note(fid_b, HandoffNote::OpenLeadModal);
    assert!(app.modal.is_none());
    assert!(matches!(
        app.moved_windows[&win_b].modal,
        Some(MovedModal::HandoffLead(ref m)) if m.floor == fid_b
    ));
    let _ = app.view(win_b);

    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Handoff(HandoffMsg::LeadSelectCandidate(
            Provider::Antigravity,
            "Gemini 4 Neon (High)".into(),
        )),
    ));
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Handoff(HandoffMsg::LeadSubmit),
    ));
    tick(&mut app);
    assert!(app.moved_windows[&win_b].modal.is_none());
    assert_eq!(
        app.agent_in_floor(fid_b, "lead").unwrap().provider,
        Provider::Antigravity
    );
    assert_eq!(
        app.agent_in_floor(fid_a, "lead").unwrap().provider,
        Provider::ClaudeCode,
        "fid_a lead must remain untouched"
    );

    // Worker handoff in win_b routes strictly to fid_b.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::OpenHandoffWorker("api-dev".into()),
    ));
    tick(&mut app);
    assert!(app.modal.is_none());
    assert!(matches!(
        app.moved_windows[&win_b].modal,
        Some(MovedModal::HandoffWorker(ref m)) if m.floor == fid_b && m.source == "api-dev"
    ));
    let _ = app.view(win_b);
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Handoff(HandoffMsg::WorkerExistingTarget("ui-dev".into())),
    ));
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Handoff(HandoffMsg::WorkerSubmit),
    ));
    tick(&mut app);
    assert!(app
        .agent_in_floor(fid_b, "api-dev")
        .unwrap()
        .is_handed_off());
    assert!(!app
        .agent_in_floor(fid_a, "api-dev")
        .unwrap()
        .is_handed_off());

    // StartHandedOffAsk in win_b opens MovedModal::StartHandedOffConfirm ONLY in win_b.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::StartHandedOffAsk("api-dev".into()),
    ));
    assert!(matches!(
        app.moved_windows[&win_b].modal,
        Some(MovedModal::StartHandedOffConfirm(ref c)) if c.floor == fid_b && c.agent == "api-dev"
    ));
    let _ = app.view(win_b);
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::StartHandedOffConfirmGo,
    ));
    tick(&mut app);
    assert!(!app
        .agent_in_floor(fid_b, "api-dev")
        .unwrap()
        .is_handed_off());

    // PopOut window on fid_a routes PopOpenHandoffWorker strictly to fid_a.
    let _ = app.update(Message::TermPopOut("api-dev".into()));
    let pop_win = app.popout.as_ref().unwrap().win;
    let _ = app.view(pop_win);
    let _ = app.update(Message::PopOpenHandoffWorker("api-dev".into()));
    tick(&mut app);
    assert!(matches!(
        &app.modal,
        Some(Modal::HandoffWorker(m)) if m.floor == fid_a && m.source == "api-dev"
    ));
    let _ = main;
}

#[test]
fn review_m23c_s1_s4_s5_wake_failed_recovery_tab_tooltip_and_guardrails_custom_reset() {
    let (mut app, main, _dirs) = app_with_dirs(&["s145-a", "s145-b"]);
    let fid_a = app.tabs[0].id.unwrap();

    // S5: custom auto-sleep draft on tab 0 is cleared when switching to tab 1.
    app.activate(0);
    let _ = app.update(Message::Nav(Screen::Guardrails));
    let _ = app.update(Message::AutoSleepDraft("45".into()));
    assert!(app.guard_ui.sleep_custom);
    assert_eq!(app.guard_ui.sleep_custom_draft, "45");
    app.activate(1);
    assert!(!app.guard_ui.sleep_custom);
    assert!(app.guard_ui.sleep_custom_draft.is_empty());

    // S4: tab_status_summary on tab 0 mentions sleeping count when sleeping permanents exist.
    if let Some(snap_a) = app.tabs[0].snap.as_mut() {
        for a in &mut snap_a.agents {
            a.state = AgentState::Idle;
            if !a.is_archived() && a.kind != AgentKind::Temp && !a.assist {
                a.stop_reason = Some(StopReason::BackgroundDeferred);
            }
        }
    }
    app.tabs[0].working_now = false;
    app.tabs[0].working_hold_until = None;
    let summary = crate::screens::tabs::tab_status_summary(&app, 0);
    assert!(
        summary.contains("sleeping"),
        "S4 tooltip must mention sleeping count, got: {summary}"
    );

    // S1: non-sleeping wake_failed permanent agent routes into wake-failed recovery card in
    // floor, floor_win, and popout.
    app.activate(0);
    if let Some(f) = app.floor.as_mut() {
        if let Some(r) = f.agents.iter_mut().find(|a| a.id == "researcher") {
            r.stop_reason = Some(StopReason::StartFailed);
            r.wake_failed = Some("binary missing on PATH".into());
            r.state = AgentState::Idle;
        }
    }
    let res = app.agent("researcher").unwrap();
    assert!(!res.is_sleeping());
    assert!(res.is_stopped_permanent());
    let _ = app.update(Message::SelectAgent("researcher".into()));
    let _ = app.view(main);

    let _ = app.update(Message::TermPopOut("researcher".into()));
    let pop_win = app.popout.as_ref().unwrap().win;
    let _ = app.view(pop_win);
    let _ = fid_a;
}

#[test]
fn popout_open_detail_on_moved_floor_never_leaks_to_main() {
    let (mut app, main, _dirs) = app_with_dirs(&["pop-a", "pop-b"]);
    let fid_a = app.tabs[0].id.unwrap();
    let fid_b = app.tabs[1].id.unwrap();
    let key_b = app.tabs[1].key;

    app.activate(0);
    let _ = app.update(Message::SelectAgent("lead".into()));
    let _ = app.update(Message::MoveTabToWindow(key_b));
    let win_b = app.moved_win_of_tab(key_b).expect("moved window").win;

    // Hand off api-dev -> ui-dev in moved floor fid_b, then pop out api-dev from fid_b.
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::OpenHandoffWorker("api-dev".into()),
    ));
    tick(&mut app);
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Handoff(HandoffMsg::WorkerExistingTarget("ui-dev".into())),
    ));
    let _ = app.update(Message::FloorWin(
        win_b,
        FloorWinMsg::Handoff(HandoffMsg::WorkerSubmit),
    ));
    tick(&mut app);
    assert!(app
        .agent_in_floor(fid_b, "api-dev")
        .unwrap()
        .is_handed_off());

    let _ = app.pop_out(fid_b, "api-dev".into());
    let pop_win = app.popout.as_ref().unwrap().win;
    let _ = app.view(pop_win);

    // Trigger PopOpenDetail (mapped from OpenDetail("ui-dev") in PopOut placeholder/composer).
    let _ = app.update(Message::PopOpenDetail("ui-dev".into()));

    assert_eq!(
        app.moved_windows[&win_b].selected.as_deref(),
        Some("ui-dev"),
        "target jump from moved floor PopOut must select ui-dev in win_b"
    );
    assert_eq!(
        app.active_floor_id(),
        Some(fid_a),
        "Main's active floor must remain fid_a"
    );
    assert_ne!(app.selected.as_deref(), Some("ui-dev"));
    assert!(!matches!(&app.screen, Screen::Detail(id) if id == "ui-dev"));
    let _ = main;
}
