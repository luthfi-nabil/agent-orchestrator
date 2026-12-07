//! `model` part: eventlog (moved out of `model.rs`, M9-F01).

// ---- event log (milestone 5, Feature 11) ----------------------------------------------------------

/// One line of `log.jsonl` as the event log screen shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct LogRow {
    /// `"<file>:<line>"` for a line read from disk, `"live:<n>"` for one that arrived live.
    pub id: String,
    /// RFC 3339 time as written.
    pub time: String,
    /// Kebab-case kind, for example `breaker` or `temp-start`.
    pub kind: String,
    pub agent: Option<String>,
    /// One line of plain text for the list.
    pub text: String,
    /// The raw JSON line, shown in the side pane and copied by "Copy JSON".
    pub raw: String,
    /// 0 = `log.jsonl`, 1..=3 = `log.1.jsonl`..`log.3.jsonl`.
    pub file: u8,
}

impl LogRow {
    pub fn new(
        id: String,
        file: u8,
        time: &str,
        kind: &str,
        agent: Option<&str>,
        data: &serde_json::Value,
        raw: String,
    ) -> Self {
        Self {
            id,
            time: time.to_string(),
            kind: kind.to_string(),
            agent: agent.filter(|a| !a.is_empty()).map(str::to_owned),
            text: log_summary(kind, data),
            raw,
            file,
        }
    }

    /// Parse one `log.jsonl` line; `None` when it is not a log record.
    pub fn parse(id: String, file: u8, line: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        let time = v.get("time")?.as_str()?;
        let kind = v.get("kind")?.as_str()?;
        let agent = v.get("agent").and_then(|a| a.as_str());
        let data = v.get("data").cloned().unwrap_or(serde_json::Value::Null);
        Some(Self::new(
            id,
            file,
            time,
            kind,
            agent,
            &data,
            line.trim().to_string(),
        ))
    }

    /// Local clock text `HH:MM:SS` of the event time (falls back to the raw text).
    pub fn clock(&self) -> String {
        match chrono::DateTime::parse_from_rfc3339(&self.time) {
            Ok(t) => t
                .with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string(),
            Err(_) => self.time.clone(),
        }
    }

    /// Age of the event in seconds, `None` when the time does not parse.
    pub fn age_secs(&self, now: chrono::DateTime<chrono::Utc>) -> Option<i64> {
        chrono::DateTime::parse_from_rfc3339(&self.time)
            .ok()
            .map(|t| (now - t.with_timezone(&chrono::Utc)).num_seconds())
    }
}

/// One-line summary of a log record's `data`: the field named `text`, `summary`, `subject` or
/// `detail` first, then the other plain fields as `key value`, at most five, 160 characters.
pub fn log_summary(kind: &str, data: &serde_json::Value) -> String {
    use serde_json::Value;
    let Value::Object(map) = data else {
        return match data {
            Value::Null => kind.replace('-', " "),
            other => other.to_string(),
        };
    };
    let plain = |v: &Value| -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    };
    let mut parts: Vec<String> = Vec::new();
    for lead in ["text", "summary", "subject", "detail"] {
        if let Some(s) = map.get(lead).and_then(plain) {
            parts.push(s);
        }
    }
    for (k, v) in map {
        if ["text", "summary", "subject", "detail"].contains(&k.as_str()) {
            continue;
        }
        if let Some(s) = plain(v) {
            parts.push(format!("{k} {s}"));
        }
        if parts.len() >= 5 {
            break;
        }
    }
    if parts.is_empty() {
        return kind.replace('-', " ");
    }
    ellipsize_chars(&parts.join(" · "), 160)
}

fn ellipsize_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
        o.push('…');
        o
    }
}

/// What the event log screen shows after a read.
#[derive(Debug, Clone, Default)]
pub struct LogFileData {
    /// Oldest first (older files before the current one).
    pub rows: Vec<LogRow>,
    /// Size of `log.jsonl` in bytes.
    pub bytes: u64,
    /// Rotated files that exist (`log.1.jsonl` ...).
    pub older: u8,
    /// Older files were included in `rows`.
    pub all: bool,
}

/// Read `log.jsonl` (and with `all` the rotated `log.1.jsonl` to `log.3.jsonl`) next to `log`.
pub fn read_log_files(log: &std::path::Path, all: bool) -> LogFileData {
    let dir = log
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default();
    let stem = log
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "log".into());
    let ext = log
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "jsonl".into());
    let older_path = |n: u8| dir.join(format!("{stem}.{n}.{ext}"));
    let older = (1..=3u8).filter(|n| older_path(*n).is_file()).count() as u8;
    let mut out = LogFileData {
        older,
        all,
        ..Default::default()
    };
    let mut files: Vec<(u8, std::path::PathBuf)> = vec![];
    if all {
        for n in (1..=3u8).rev() {
            files.push((n, older_path(n)));
        }
    }
    files.push((0, log.to_path_buf()));
    for (n, p) in files {
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        if n == 0 {
            out.bytes = text.len() as u64;
        }
        for (i, line) in text.lines().enumerate() {
            if let Some(r) = LogRow::parse(format!("{n}:{i}"), n, line) {
                out.rows.push(r);
            }
        }
    }
    out
}

#[cfg(test)]
mod log_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summary_leads_with_text_then_fields() {
        let s = log_summary(
            "breaker",
            &json!({"level": "steer", "rule": "loop", "count": 5}),
        );
        assert!(s.contains("level steer") && s.contains("count 5"));
        let s = log_summary("message", &json!({"subject": "hello", "to": "lead"}));
        assert!(s.starts_with("hello"));
        assert_eq!(
            log_summary("app-start", &serde_json::Value::Null),
            "app start"
        );
        let long = "a".repeat(400);
        assert!(log_summary("x", &json!({ "text": long })).chars().count() <= 160);
    }

    #[test]
    fn parse_reads_a_log_line_and_rejects_garbage() {
        let line =
            r#"{"time":"2026-11-15T08:00:00.000Z","kind":"spawn","agent":"qa","data":{"pid":7}}"#;
        let r = LogRow::parse("0:0".into(), 0, line).unwrap();
        assert_eq!((r.kind.as_str(), r.agent.as_deref()), ("spawn", Some("qa")));
        assert_eq!(r.raw, line);
        assert!(LogRow::parse("0:1".into(), 0, "not json").is_none());
        assert!(LogRow::parse("0:2".into(), 0, r#"{"kind":"x"}"#).is_none());
    }

    #[test]
    fn read_files_current_and_older() {
        let d = std::env::temp_dir().join(format!("am-logrows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let l = |t: &str| format!(r#"{{"time":"{t}","kind":"app-start","data":{{}}}}"#);
        std::fs::write(
            d.join("log.jsonl"),
            format!(
                "{}\n{}\n",
                l("2026-11-15T10:00:00Z"),
                l("2026-11-15T11:00:00Z")
            ),
        )
        .unwrap();
        std::fs::write(
            d.join("log.1.jsonl"),
            format!("{}\n", l("2026-11-14T09:00:00Z")),
        )
        .unwrap();
        let cur = read_log_files(&d.join("log.jsonl"), false);
        assert_eq!((cur.rows.len(), cur.older, cur.all), (2, 1, false));
        let all = read_log_files(&d.join("log.jsonl"), true);
        assert_eq!(all.rows.len(), 3);
        assert!(
            all.rows[0].time.starts_with("2026-11-14"),
            "older file first"
        );
        assert_eq!(all.rows[0].file, 1);
        let none = read_log_files(&d.join("missing.jsonl"), true);
        assert!(none.rows.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
