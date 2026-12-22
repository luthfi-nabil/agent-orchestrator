//! Unified persisted and runtime model for why a non-archived agent is not running
//! (M23b-B01, `docs/plan-m23b-d.md` section 2.3, M23b.2b).

use crate::registry::AgentRecord;
use serde::{Deserialize, Serialize};

/// Unified reason why an unarchived agent is currently stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StopReason {
    Sleeping,
    HandedOff,
    BreakerStop,
    LimitRefused,
    NotLoggedIn,
    StartFailed,
    BackgroundDeferred,
    Exited,
}

impl StopReason {
    /// True when the agent was intentionally kept stopped (not a crash or startup failure).
    pub fn is_intentional(self) -> bool {
        matches!(
            self,
            Self::Sleeping
                | Self::HandedOff
                | Self::BreakerStop
                | Self::LimitRefused
                | Self::BackgroundDeferred
        )
    }

    /// True when the agent failed to start (used so tab failure badges ignore intentional stops).
    pub fn is_failure(self) -> bool {
        matches!(self, Self::NotLoggedIn | Self::StartFailed)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sleeping => "sleeping",
            Self::HandedOff => "handed-off",
            Self::BreakerStop => "breaker-stop",
            Self::LimitRefused => "limit-refused",
            Self::NotLoggedIn => "not-logged-in",
            Self::StartFailed => "start-failed",
            Self::BackgroundDeferred => "background-deferred",
            Self::Exited => "exited",
        }
    }
}

/// Single shared predicate governing whether `start_all`, `activate`, `start_floor`, and limit
/// retries may auto-start `rec`.
pub fn should_auto_start(rec: &AgentRecord, has_breaker_stop: bool) -> bool {
    !rec.archived && !rec.sleeping && rec.handed_off_to.is_none() && !has_breaker_stop
}

/// Deterministic stop-reason derivation for `AgentView` and `fleet.json`.
/// Returns `None` when `rec.archived` or `running`.
pub fn derive_stop_reason(
    rec: &AgentRecord,
    running: bool,
    sessions_booted: bool,
    has_breaker_stop: bool,
    limit_refused: bool,
    not_logged_in: bool,
    has_start_error: bool,
) -> Option<StopReason> {
    if rec.archived || running {
        return None;
    }
    if rec.handed_off_to.is_some() {
        Some(StopReason::HandedOff)
    } else if rec.sleeping {
        Some(StopReason::Sleeping)
    } else if has_breaker_stop {
        Some(StopReason::BreakerStop)
    } else if limit_refused {
        Some(StopReason::LimitRefused)
    } else if not_logged_in {
        Some(StopReason::NotLoggedIn)
    } else if has_start_error {
        Some(StopReason::StartFailed)
    } else if !sessions_booted {
        Some(StopReason::BackgroundDeferred)
    } else {
        Some(StopReason::Exited)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn rec() -> AgentRecord {
        AgentRecord {
            id: "dev".into(),
            name: "Dev".into(),
            cwd: PathBuf::from("."),
            provider: "claude".into(),
            model: "sonnet".into(),
            role: "dev".into(),
            goal: "work".into(),
            created_at: "2026-12-20T00:00:00Z".into(),
            ..Default::default()
        }
    }

    #[test]
    fn stop_reason_serde_uses_kebab_case_and_classifies_predicates() {
        let cases = [
            (StopReason::Sleeping, "sleeping", true, false),
            (StopReason::HandedOff, "handed-off", true, false),
            (StopReason::BreakerStop, "breaker-stop", true, false),
            (StopReason::LimitRefused, "limit-refused", true, false),
            (StopReason::NotLoggedIn, "not-logged-in", false, true),
            (StopReason::StartFailed, "start-failed", false, true),
            (
                StopReason::BackgroundDeferred,
                "background-deferred",
                true,
                false,
            ),
            (StopReason::Exited, "exited", false, false),
        ];
        for (reason, wire, intentional, failure) in cases {
            assert_eq!(reason.as_str(), wire);
            assert_eq!(reason.is_intentional(), intentional, "{wire}");
            assert_eq!(reason.is_failure(), failure, "{wire}");
            let json = serde_json::to_string(&reason).unwrap();
            assert_eq!(json, format!("\"{wire}\""));
            let back: StopReason = serde_json::from_str(&json).unwrap();
            assert_eq!(back, reason);
        }
    }

    #[test]
    fn should_auto_start_skips_archived_sleeping_handed_off_and_breaker_stop() {
        let base = rec();
        assert!(should_auto_start(&base, false));
        assert!(!should_auto_start(&base, true));

        let mut archived = rec();
        archived.archived = true;
        assert!(!should_auto_start(&archived, false));

        let mut sleeping = rec();
        sleeping.sleeping = true;
        assert!(!should_auto_start(&sleeping, false));

        let mut handed_off = rec();
        handed_off.handed_off_to = Some("dev-2".into());
        assert!(!should_auto_start(&handed_off, false));
    }

    #[test]
    fn derive_stop_reason_returns_none_when_archived_or_running_and_honors_priority() {
        let mut r = rec();
        r.archived = true;
        r.sleeping = true;
        assert_eq!(
            derive_stop_reason(&r, false, false, true, true, true, true),
            None
        );

        let mut r = rec();
        r.sleeping = true;
        assert_eq!(
            derive_stop_reason(&r, true, true, true, true, true, true),
            None
        );

        let mut r = rec();
        r.handed_off_to = Some("b".into());
        r.sleeping = true;
        assert_eq!(
            derive_stop_reason(&r, false, false, true, true, true, true),
            Some(StopReason::HandedOff)
        );

        r.handed_off_to = None;
        assert_eq!(
            derive_stop_reason(&r, false, false, true, true, true, true),
            Some(StopReason::Sleeping)
        );

        r.sleeping = false;
        assert_eq!(
            derive_stop_reason(&r, false, false, true, true, true, true),
            Some(StopReason::BreakerStop)
        );
        assert_eq!(
            derive_stop_reason(&r, false, false, false, true, true, true),
            Some(StopReason::LimitRefused)
        );
        assert_eq!(
            derive_stop_reason(&r, false, false, false, false, true, true),
            Some(StopReason::NotLoggedIn)
        );
        assert_eq!(
            derive_stop_reason(&r, false, false, false, false, false, true),
            Some(StopReason::StartFailed)
        );
        assert_eq!(
            derive_stop_reason(&r, false, false, false, false, false, false),
            Some(StopReason::BackgroundDeferred)
        );
        assert_eq!(
            derive_stop_reason(&r, false, true, false, false, false, false),
            Some(StopReason::Exited)
        );
    }
}
