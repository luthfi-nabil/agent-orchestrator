//! The error codes of the app (milestone 9, plan-m9.md 2.2).
//!
//! A code is `<area>.<what>`, lowercase. The area is the engine module that raises it. One code
//! names one kind of failure; two different failures never share a code. `error` means what the
//! user asked for did not happen; `warn` means the app carried on.

/// How serious a failure is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Error,
    Warn,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warn => "warn",
        }
    }
}

use Severity::{Error as E, Warn as W};

/// (code, severity, what it means). Every code the engine raises is in this table.
pub const CODES: &[(&str, Severity, &str)] = &[
    (
        "approval.save_list",
        E,
        "the list of waiting approvals could not be saved",
    ),
    (
        "approval.card_restored",
        W,
        "the question on a waiting request's card was changed or removed; the app put its own text back",
    ),
    (
        "approval.choose",
        W,
        "a text answer cannot decide a waiting request; choose one of the buttons",
    ),
    (
        "approval.save_setting",
        E,
        "the approval setting could not be saved",
    ),
    (
        "automations.load",
        E,
        "missions or webhooks could not be read; left as they are on disk",
    ),
    (
        "automations.rejected",
        E,
        "a mission or webhook change was refused",
    ),
    ("automations.save", E, "automations.json could not be saved"),
    ("automations.no_mission", E, "no mission with that id"),
    (
        "activity.telemetry_cap",
        W,
        "the raw telemetry file could not be rotated",
    ),
    (
        "activity.write",
        W,
        "an activity log line could not be written",
    ),
    ("board.tasks_file", E, "tasks.json cannot be read"),
    (
        "board.settings_save",
        E,
        "floor settings could not be saved",
    ),
    ("board.card_create", E, "a card could not be created"),
    ("board.card_move", E, "a card could not be moved"),
    ("board.card_edit", E, "a card could not be edited"),
    ("board.key_prefix", E, "the ticket key prefix is not valid"),
    (
        "board.answer_save",
        E,
        "an answer could not be saved on the card",
    ),
    (
        "board.answer_send",
        E,
        "an answer is saved but could not be sent to the agent",
    ),
    (
        "board.answer_resend",
        E,
        "there is no unsent answer to resend",
    ),
    (
        "board.plan_write",
        W,
        "board.md could not be restored or kept",
    ),
    ("budget.usage_save", E, "usage.json could not be saved"),
    ("chat.write", E, "the chat could not be written"),
    (
        "chat.deliver",
        E,
        "a chat post could not be delivered to an agent",
    ),
    ("chat.rebuild", E, "a chat post could not be rebuilt"),
    (
        "chat.marker_save",
        E,
        "the chat read marker could not be saved",
    ),
    (
        "clear.stamp",
        E,
        "handoff.md could not be stamped before a clear",
    ),
    (
        "composer.unknown_agent",
        E,
        "the composer was used for an unknown agent",
    ),
    (
        "composer.copy",
        W,
        "an attachment copy could not be removed",
    ),
    ("engine.panic", E, "the engine thread stopped on a panic"),
    ("engine.slow_tick", W, "an engine tick took too long"),
    ("floor.agent_create", E, "an agent could not be created"),
    ("floor.agent_archive", E, "an agent could not be archived"),
    ("floor.agent_remove", E, "an agent could not be removed"),
    ("floor.agent_restore", E, "an agent could not be restored"),
    ("floor.agent_edit", E, "an agent could not be edited"),
    (
        "floor.unknown_agent",
        E,
        "a command named an agent that does not exist",
    ),
    (
        "floor.settings_save",
        E,
        "floor settings could not be saved",
    ),
    (
        "settings.lead_model",
        E,
        "the default orchestrator provider or model is not valid",
    ),
    (
        "floor.file_write",
        W,
        "a file of the floor could not be written",
    ),
    (
        "floor.file_corrupt",
        E,
        "a floor file did not parse and was kept as .corrupt",
    ),
    ("limits.save", W, "limits.json could not be saved"),
    ("limit.start", W, "an agent was not started: its model reached its usage limit"),
    (
        "memory.archive_read",
        E,
        "an archive file could not be read",
    ),
    (
        "memory.trim",
        E,
        "memory.md or handoff.md could not be trimmed",
    ),
    (
        "provider.terminal",
        E,
        "the sign-in terminal could not be opened",
    ),
    (
        "provider.helper_missing",
        E,
        "am-helper.exe is missing beside the app",
    ),
    ("provider.login", E, "the login check of a provider failed"),
    ("queue.save", E, "an agent's queue could not be saved"),
    (
        "queue.unknown_agent",
        E,
        "a queue command named an unknown agent",
    ),
    ("queue.empty_prompt", E, "a prompt was empty"),
    (
        "queue.op_failed",
        E,
        "a queue edit, cancel or move was refused",
    ),
    (
        "queue.delivery_failed",
        E,
        "an item could not be delivered to the agent",
    ),
    (
        "queue.read",
        W,
        "a queue file could not be read; started empty",
    ),
    (
        "recovery.step",
        W,
        "a recovery step after a crash could not finish",
    ),
    ("router.deliver", E, "a message could not be delivered"),
    (
        "router.file",
        W,
        "an outbox or inbox file could not be moved",
    ),
    ("session.brief_test", E, "the brief test could not start"),
    (
        "session.brief_prepare",
        E,
        "a start brief could not be prepared",
    ),
    ("session.trust", E, "a folder could not be marked trusted"),
    ("session.start", E, "an agent's CLI could not be started"),
    ("session.file", W, "a session file could not be written"),
    ("skills.install", E, "a skill could not be installed"),
    (
        "skills.migrate",
        W,
        "a skill could not be moved out of the old folder",
    ),
    ("skills.remove", E, "a skill could not be removed"),
    (
        "spawner.not_temp",
        E,
        "a stop was requested for an agent that is not a temp",
    ),
    ("spawner.held_missing", E, "a held request was not found"),
    (
        "spawner.cleanup",
        W,
        "a temp's folder or worktree could not be removed",
    ),
    ("webhooks.rejected", E, "a webhook change was refused"),
    ("webhooks.no_webhook", E, "no webhook with that id"),
    (
        "webhooks.rotate_secret",
        E,
        "a webhook secret could not be rotated",
    ),
    ("secrets.store", E, "the secret store could not be reached"),
    (
        "workflow.open",
        E,
        "the workflow file could not be opened",
    ),
    (
        "workflow.save",
        E,
        "the workflow file could not be saved",
    ),
    (
        "workflow.replicate",
        W,
        "the workflow replica file could not be updated",
    ),
    (
        "workflow.dismiss",
        E,
        "the workflow flag state could not be saved",
    ),
    ("prd.index_read", E, "the PRD index could not be read"),
    ("prd.index_save", E, "the PRD index could not be saved"),
    ("prd.open", E, "the PRD file could not be opened"),
    ("prd.save", E, "the PRD file could not be saved"),
    ("prd.delete", E, "the PRD could not be deleted"),
    (
        "stop.exit_timeout",
        W,
        "an agent process did not exit within the stop timeout",
    ),
    (
        "sleep.blocked",
        E,
        "an agent could not be put to sleep or woken",
    ),
    ("sleep.save", E, "the sleep state could not be saved"),
    (
        "sleep.wake_failed",
        E,
        "a sleeping agent could not be woken",
    ),
    (
        "sleep.settings_save",
        E,
        "sleep settings could not be saved",
    ),
    (
        "handoff.invalid_target",
        E,
        "the handoff target or model is not valid",
    ),
    (
        "handoff.target_limited",
        E,
        "the target model has reached its usage limit",
    ),
    (
        "handoff.refused",
        E,
        "the agent cannot be handed off",
    ),
    (
        "handoff.failed",
        E,
        "the handoff could not be completed",
    ),
    (
        "handoff.settings_save",
        E,
        "the handoff fallback setting could not be saved",
    ),
];

/// The severity of a code; `Error` for a code that is not in the table.
pub fn severity(code: &str) -> Severity {
    CODES
        .iter()
        .find(|c| c.0 == code)
        .map(|c| c.1)
        .unwrap_or(Severity::Error)
}

/// Whether `code` is in the table.
pub fn known(code: &str) -> bool {
    CODES.iter().any(|c| c.0 == code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn codes_are_unique_lowercase_and_area_dot_what() {
        let mut seen = HashSet::new();
        for (code, _, what) in CODES {
            assert!(seen.insert(*code), "code used twice: {code}");
            assert!(!what.is_empty());
            let (area, rest) = code.split_once('.').expect(code);
            assert!(!area.is_empty() && !rest.is_empty(), "{code}");
            assert!(
                code.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '.' || c == '_'),
                "{code}"
            );
        }
    }

    #[test]
    fn severity_is_looked_up_and_defaults_to_error() {
        assert_eq!(severity("engine.slow_tick"), Severity::Warn);
        assert_eq!(severity("queue.save"), Severity::Error);
        assert_eq!(severity("nope.nope"), Severity::Error);
    }
}
