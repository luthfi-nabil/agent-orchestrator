//! Pure sleep configuration, background-work state, and fail-closed safety guards
//! (M23c-B01, `docs/plan-m23b-d.md` section 3.2, M23c.1a, M23c.2a-b).

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Default orchestrator auto-sleep idle window in minutes (`0` = Off).
pub const DEFAULT_AUTO_SLEEP_MINUTES: u32 = 30;

/// Per-floor sleep configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepConfig {
    /// Minutes of inactivity before `lead` auto-sleeps (`0` = Off).
    pub auto_sleep_minutes: u32,
}

impl Default for SleepConfig {
    fn default() -> Self {
        Self {
            auto_sleep_minutes: DEFAULT_AUTO_SLEEP_MINUTES,
        }
    }
}

/// Whether an agent's CLI session currently has active background tasks or session crons
/// reported by the Claude `Stop` hook (`docs/spike-resume.md` section 2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BgWorkState {
    /// Both `background_tasks` and `session_crons` were present as empty arrays `[]`.
    None,
    /// Either `background_tasks` or `session_crons` was non-empty.
    Active,
    /// Missing/malformed fields or mid-turn unknown state (fail-closed for auto-sleep).
    #[default]
    Unknown,
}

/// All 10 safety guard blockers in `docs/plan-m23b-d.md` section 3.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SleepBlocker {
    /// Guard 1: temps and meeting assistants never sleep.
    TempOrAssist,
    /// Guard 2: archived, handed-off, already sleeping, stopping, tearing down, or not running.
    UnavailableState,
    /// Guard 3: agent is active or in a turn / clear / cancel / paste.
    ActiveTurn,
    /// Guard 4: queued/delivering work or WakePending inbox messages waiting.
    PendingWork,
    /// Guard 5: waiting on an active non-tearing-down temp.
    WaitingOnTemp,
    /// Guard 6: serving a meeting (assistant or active floor recording/notes).
    ServingMeeting,
    /// Guard 7: active background tasks or session crons reported by Stop hook.
    BackgroundWork,
    /// Guard 8: permission, question, startup, or modal dialog open on screen.
    DialogWaiting,
    /// Guard 9: agent queue is paused (blocks auto-sleep; manual sleep allowed).
    Paused,
    /// Guard 10: fail-closed when safety state or screen/hook readiness is unknown (auto-sleep).
    UnknownSafety,
}

impl SleepBlocker {
    /// Human-readable reason explaining why sleeping was refused or skipped.
    pub fn reason(self) -> &'static str {
        match self {
            Self::TempOrAssist => "temps and meeting assistants cannot sleep",
            Self::UnavailableState => {
                "agent is not running or is archived, handed off, stopping, or already sleeping"
            }
            Self::ActiveTurn => "agent is currently active in a turn",
            Self::PendingWork => "agent has queued or incoming messages waiting",
            Self::WaitingOnTemp => "agent is waiting on a running temp",
            Self::ServingMeeting => "agent is serving an active meeting",
            Self::BackgroundWork => "agent has active background tasks or session crons",
            Self::DialogWaiting => "a permission, question, or startup dialog is open",
            Self::Paused => "paused agents do not auto-sleep",
            Self::UnknownSafety => "safety state is unknown; refusing to auto-sleep",
        }
    }
}

/// Pure snapshot of all signals checked by [`evaluate_sleep_safety`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepSafetyInput {
    pub by_auto: bool,
    pub is_temp: bool,
    pub is_assist: bool,
    pub archived: bool,
    pub handed_off: bool,
    pub sleeping: bool,
    pub stopping: bool,
    pub tearing_down: bool,
    pub not_running: bool,
    pub active_turn: bool,
    pub has_pending_work: bool,
    pub waiting_on_temp: bool,
    pub serving_meeting: bool,
    pub bg_work: BgWorkState,
    pub uses_hooks: bool,
    pub dialog_waiting: bool,
    pub paused: bool,
    pub ready: bool,
    pub screen_readable: bool,
    pub screen_ready: bool,
}

/// Evaluate all 10 fail-closed sleep safety guards from `docs/plan-m23b-d.md` section 3.2.
pub fn evaluate_sleep_safety(input: &SleepSafetyInput) -> Result<(), SleepBlocker> {
    if input.is_temp || input.is_assist {
        return Err(SleepBlocker::TempOrAssist);
    }
    if input.archived
        || input.handed_off
        || input.sleeping
        || input.stopping
        || input.tearing_down
        || input.not_running
    {
        return Err(SleepBlocker::UnavailableState);
    }
    if input.active_turn {
        return Err(SleepBlocker::ActiveTurn);
    }
    if input.has_pending_work {
        return Err(SleepBlocker::PendingWork);
    }
    if input.waiting_on_temp {
        return Err(SleepBlocker::WaitingOnTemp);
    }
    if input.serving_meeting {
        return Err(SleepBlocker::ServingMeeting);
    }
    if input.bg_work == BgWorkState::Active {
        return Err(SleepBlocker::BackgroundWork);
    }
    if input.dialog_waiting {
        return Err(SleepBlocker::DialogWaiting);
    }
    if input.by_auto && input.paused {
        return Err(SleepBlocker::Paused);
    }
    if input.by_auto {
        if !input.ready || !input.screen_readable {
            return Err(SleepBlocker::UnknownSafety);
        }
        if input.uses_hooks && input.bg_work == BgWorkState::Unknown {
            return Err(SleepBlocker::UnknownSafety);
        }
        if !input.uses_hooks && !input.screen_ready {
            return Err(SleepBlocker::UnknownSafety);
        }
    }
    Ok(())
}

/// Whether an idle duration has reached `auto_sleep_minutes` using `minute_len` (60s in prod).
pub fn is_idle_due(elapsed: Duration, auto_sleep_minutes: u32, minute_len: Duration) -> bool {
    auto_sleep_minutes > 0 && elapsed >= minute_len.saturating_mul(auto_sleep_minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn safe_auto() -> SleepSafetyInput {
        SleepSafetyInput {
            by_auto: true,
            is_temp: false,
            is_assist: false,
            archived: false,
            handed_off: false,
            sleeping: false,
            stopping: false,
            tearing_down: false,
            not_running: false,
            active_turn: false,
            has_pending_work: false,
            waiting_on_temp: false,
            serving_meeting: false,
            bg_work: BgWorkState::None,
            uses_hooks: true,
            dialog_waiting: false,
            paused: false,
            ready: true,
            screen_readable: true,
            screen_ready: true,
        }
    }

    #[test]
    fn all_ten_safety_guards_block_appropriately() {
        assert_eq!(evaluate_sleep_safety(&safe_auto()), Ok(()));

        // Guard 1: temp or assist
        let mut s = safe_auto();
        s.is_temp = true;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::TempOrAssist));
        s.is_temp = false;
        s.is_assist = true;
        s.by_auto = false;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::TempOrAssist));

        // Guard 2: unavailable state
        for mutate in [
            |x: &mut SleepSafetyInput| x.archived = true,
            |x: &mut SleepSafetyInput| x.handed_off = true,
            |x: &mut SleepSafetyInput| x.sleeping = true,
            |x: &mut SleepSafetyInput| x.stopping = true,
            |x: &mut SleepSafetyInput| x.tearing_down = true,
            |x: &mut SleepSafetyInput| x.not_running = true,
        ] {
            let mut x = safe_auto();
            mutate(&mut x);
            assert_eq!(
                evaluate_sleep_safety(&x),
                Err(SleepBlocker::UnavailableState)
            );
        }

        // Guard 3: active turn
        let mut s = safe_auto();
        s.active_turn = true;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::ActiveTurn));

        // Guard 4: pending work
        let mut s = safe_auto();
        s.has_pending_work = true;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::PendingWork));

        // Guard 5: waiting on temp
        let mut s = safe_auto();
        s.waiting_on_temp = true;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::WaitingOnTemp));

        // Guard 6: serving meeting
        let mut s = safe_auto();
        s.serving_meeting = true;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::ServingMeeting));

        // Guard 7: active background work blocks both auto and manual
        let mut s = safe_auto();
        s.bg_work = BgWorkState::Active;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::BackgroundWork));
        s.by_auto = false;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::BackgroundWork));

        // Guard 8: dialog waiting
        let mut s = safe_auto();
        s.dialog_waiting = true;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::DialogWaiting));

        // Guard 9: paused blocks auto-sleep, allows manual sleep
        let mut s = safe_auto();
        s.paused = true;
        assert_eq!(evaluate_sleep_safety(&s), Err(SleepBlocker::Paused));
        s.by_auto = false;
        assert_eq!(evaluate_sleep_safety(&s), Ok(()));

        // Guard 10: fail-closed on unknown safety state for auto, allowed for manual
        for mutate in [
            |x: &mut SleepSafetyInput| x.ready = false,
            |x: &mut SleepSafetyInput| x.screen_readable = false,
            |x: &mut SleepSafetyInput| x.bg_work = BgWorkState::Unknown,
            |x: &mut SleepSafetyInput| {
                x.uses_hooks = false;
                x.screen_ready = false;
            },
        ] {
            let mut x = safe_auto();
            mutate(&mut x);
            assert_eq!(evaluate_sleep_safety(&x), Err(SleepBlocker::UnknownSafety));
            x.by_auto = false;
            assert_eq!(evaluate_sleep_safety(&x), Ok(()));
        }
    }

    #[test]
    fn idle_due_handles_zero_off_and_duration() {
        let min = Duration::from_secs(60);
        assert!(!is_idle_due(Duration::from_secs(3600), 0, min));
        assert!(!is_idle_due(Duration::from_secs(29 * 60), 30, min));
        assert!(is_idle_due(Duration::from_secs(30 * 60), 30, min));
    }
}
