//! Rules for secret names and values (milestone 8, plan-m8.md section 1.7).

use crate::error::{Error, Result};

pub const MAX_NAME: usize = 64;
/// A shorter value is refused: masking it would damage ordinary log text (risk R11).
pub const MIN_VALUE_LEN: usize = 8;
pub const KEYRING_SERVICE: &str = "AgentMonitor";

/// Environment variables the app strips from provider CLIs (Feature 13). A secret with one of
/// these names is allowed, with a warning: `secret run` gives it to the child command only.
pub const API_KEY_NAMES: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENAI_API_KEY",
    "CURSOR_API_KEY",
    "OPENROUTER_API_KEY",
];

/// `A-Z`, digits and `_`, starting with a letter, 1 to 64 characters.
pub fn validate_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_uppercase());
    if !first_ok
        || name.len() > MAX_NAME
        || !name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(Error::Invalid(format!(
            "a secret name uses A-Z, digits and _, starts with a letter and has at most {MAX_NAME} characters"
        )));
    }
    Ok(())
}

pub fn validate_value(value: &str) -> Result<()> {
    if value.chars().count() < MIN_VALUE_LEN {
        return Err(Error::Invalid(format!(
            "a secret value needs at least {MIN_VALUE_LEN} characters"
        )));
    }
    Ok(())
}

pub fn is_api_key_name(name: &str) -> bool {
    API_KEY_NAMES.contains(&name)
}

/// The warning shown when a name is on the API-key list.
pub fn api_key_warning(name: &str) -> Option<String> {
    is_api_key_name(name).then(|| {
        format!(
            "{name} is an API key name. A provider CLI started with it would bill the API, not your subscription. It is allowed; the agent's own CLI never gets it, because `secret run` sets it for the child command only."
        )
    })
}

/// Credential Manager account of a named secret.
pub fn account(name: &str) -> String {
    format!("secret/{name}")
}

/// Credential Manager account of a webhook secret.
pub fn webhook_account(webhook_id: &str) -> String {
    format!("webhook/{webhook_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for ok in ["A", "GITHUB_TOKEN", "X9_Y", &"A".repeat(64)] {
            assert!(validate_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "1A",
            "_A",
            "a",
            "Github",
            "A-B",
            "A B",
            "Ä",
            &"A".repeat(65),
        ] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn values() {
        assert!(validate_value("1234567").is_err());
        assert!(validate_value("12345678").is_ok());
        assert!(validate_value("").is_err());
    }

    #[test]
    fn api_key_names_warn() {
        assert!(api_key_warning("ANTHROPIC_API_KEY")
            .unwrap()
            .contains("subscription"));
        assert!(api_key_warning("OPENAI_API_KEY").is_some());
        assert!(api_key_warning("GITHUB_TOKEN").is_none());
        assert_eq!(account("X"), "secret/X");
        assert_eq!(webhook_account("wh_1"), "webhook/wh_1");
    }
}
