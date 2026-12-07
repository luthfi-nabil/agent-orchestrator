//! Helper mode `agent-monitor hook <event>`: append the CLI's hook or status-line JSON to the
//! agent's telemetry file. Always exits 0 so a bad payload never stops the CLI.

use std::io::{Read, Write};
use std::path::PathBuf;

/// Entry point for the helper. `event` is a hook name (`PreToolUse`, ...) or `statusline`.
/// Reads standard input, writes one line to `$AGENT_DIR/.telemetry/events.jsonl`.
/// Returns the process exit code (always 0).
pub fn run(event: &str) -> i32 {
    let mut raw = String::new();
    // harmless: a hook must never fail the CLI that called it
    let _ = std::io::stdin().read_to_string(&mut raw);
    if let Ok(dir) = std::env::var("AGENT_DIR") {
        // harmless: a hook must never fail the CLI that called it
        let _ = append_event(&PathBuf::from(dir), event, &raw);
    }
    if event == "statusline" {
        // Shown as the status line text.
        print!("agent-monitor");
        // harmless: a hook must never fail the CLI that called it
        let _ = std::io::stdout().flush();
    }
    0
}

/// Build and append a telemetry line. Public for tests.
pub fn append_event(
    agent_dir: &std::path::Path,
    event: &str,
    raw_payload: &str,
) -> std::io::Result<()> {
    let payload: serde_json::Value =
        serde_json::from_str(raw_payload).unwrap_or(serde_json::Value::Null);
    let line = serde_json::json!({
        "ev": event,
        "t": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "payload": payload,
    })
    .to_string();
    let dir = agent_dir.join(".telemetry");
    std::fs::create_dir_all(&dir)?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("events.jsonl"))?;
    // One write call per line keeps concurrent hooks from interleaving.
    f.write_all(format!("{line}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_wrapped_lines_and_tolerates_bad_json() {
        let d = std::env::temp_dir().join(format!("am-hook-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&d);
        append_event(&d, "Stop", r#"{"session_id":"s"}"#).unwrap();
        append_event(&d, "Stop", "not json").unwrap();
        let text = std::fs::read_to_string(d.join(".telemetry").join("events.jsonl")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let v: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(v["ev"], "Stop");
        assert_eq!(v["payload"]["session_id"], "s");
        let v2: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert!(v2["payload"].is_null());
    }
}
