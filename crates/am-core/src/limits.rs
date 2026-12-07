//! Usage-limits meter data types, parsers, model-to-group table and `limits.json` persistence
//! (plan.md section 3.9, M5-B04 / M5-B05, F8.4a–f).

use crate::error::Result;
use crate::fsutil::{atomic_write_json, read_json};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// After 15 minutes (900 s) with an active agent on that provider, a reading is marked stale (F8.4f).
pub const STALE_SECS: u64 = 900;

pub const DEFAULT_WARN_PCT: u8 = 80;
pub const DEFAULT_PAUSE_PCT: u8 = 90;

/// Machine-wide path `%APPDATA%\AgentMonitor\limits.json`.
pub fn default_path() -> PathBuf {
    if let Some(dir) = crate::appstate::data_dir_override() {
        return dir.join("limits.json");
    }
    if let Some(dir) = std::env::var_os("APPDATA") {
        return PathBuf::from(dir).join("AgentMonitor").join("limits.json");
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        return PathBuf::from(home)
            .join(".agentmonitor")
            .join("limits.json");
    }
    PathBuf::from("limits.json")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LimitStatus {
    #[serde(rename = "ok")]
    Ok,
    #[default]
    #[serde(rename = "no-reading")]
    NoReading,
    #[serde(rename = "n/a", alias = "not-applicable")]
    NotApplicable,
    #[serde(rename = "not-logged-in")]
    NotLoggedIn,
    #[serde(rename = "not-installed")]
    NotInstalled,
    #[serde(rename = "error")]
    Error,
}

impl LimitStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::NoReading => "no-reading",
            Self::NotApplicable => "n/a",
            Self::NotLoggedIn => "not-logged-in",
            Self::NotInstalled => "not-installed",
            Self::Error => "error",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "ok" => Self::Ok,
            "no-reading" => Self::NoReading,
            "not-logged-in" => Self::NotLoggedIn,
            "not-installed" => Self::NotInstalled,
            "error" => Self::Error,
            _ => Self::NotApplicable,
        }
    }
}

/// One quota window of a provider (e.g. 5-hour or weekly, optionally scoped to an Antigravity model group).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindowRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub window: String,
    pub used_pct: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
}

impl LimitWindowRecord {
    /// Human countdown string like `"2 h 10 min"` or `"45 min"` relative to `now`.
    pub fn resets_in_text(&self, now: DateTime<Utc>) -> String {
        let Some(iso) = &self.resets_at else {
            return String::new();
        };
        let Ok(dt) = DateTime::parse_from_rfc3339(iso) else {
            return iso.clone();
        };
        let secs = (dt.with_timezone(&Utc) - now).num_seconds();
        if secs <= 0 {
            return "now".into();
        }
        let mins = (secs + 59) / 60;
        let d = mins / (60 * 24);
        let h = (mins % (60 * 24)) / 60;
        let m = mins % 60;
        if d > 0 {
            format!("{d} d {h} h")
        } else if h > 0 {
            format!("{h} h {m:02} min")
        } else {
            format!("{m} min")
        }
    }

    /// Short wall-clock label for the reset time (e.g. `"18:00"` or `"Nov 21 03:00"`).
    pub fn resets_at_label(&self) -> Option<String> {
        let iso = self.resets_at.as_ref()?;
        let Ok(dt) = DateTime::parse_from_rfc3339(iso) else {
            return Some(iso.clone());
        };
        let local = dt.with_timezone(&chrono::Local);
        if self.window == "5h" {
            Some(local.format("%H:%M").to_string())
        } else {
            Some(local.format("%a %d %b %H:%M").to_string())
        }
    }
}

/// Persisted state for one provider in `limits.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderLimitRecord {
    pub provider: String,
    pub status: LimitStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub warn_pct: u8,
    pub pause_pct: u8,
    pub windows: Vec<LimitWindowRecord>,
    /// If the user clicked "Resume anyway", holds the `resets_at` timestamp (or `"manual"`) until
    /// which the limit pause is suppressed for this provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_override_until: Option<String>,
}

impl Default for ProviderLimitRecord {
    fn default() -> Self {
        Self {
            provider: String::new(),
            status: LimitStatus::NoReading,
            plan: None,
            source: None,
            checked_at: None,
            error: None,
            warn_pct: DEFAULT_WARN_PCT,
            pause_pct: DEFAULT_PAUSE_PCT,
            windows: Vec::new(),
            resume_override_until: None,
        }
    }
}

impl ProviderLimitRecord {
    pub fn for_provider(provider: &str) -> Self {
        let status = if supports_usage_limits(provider) {
            LimitStatus::NoReading
        } else {
            LimitStatus::NotApplicable
        };
        Self {
            provider: provider.to_owned(),
            status,
            ..Default::default()
        }
    }

    /// Seconds since `checked_at`, if valid.
    pub fn read_ago_secs(&self, now: DateTime<Utc>) -> Option<u64> {
        let iso = self.checked_at.as_ref()?;
        let dt = DateTime::parse_from_rfc3339(iso).ok()?.with_timezone(&Utc);
        Some((now - dt).num_seconds().max(0) as u64)
    }

    /// True when the reading is older than 15 minutes (`STALE_SECS`, F8.4f).
    pub fn is_stale(&self, now: DateTime<Utc>) -> bool {
        self.read_ago_secs(now).is_some_and(|s| s > STALE_SECS)
    }

    /// Fullest window for an optional model group (`None` checks all windows).
    /// Returns `None` when `status != LimitStatus::Ok` (never 0%, F8.4c).
    pub fn fullest(&self, group: Option<&str>) -> Option<&LimitWindowRecord> {
        if self.status != LimitStatus::Ok {
            return None;
        }
        let filtered = self
            .windows
            .iter()
            .filter(|w| group.is_none_or(|g| w.group.as_deref() == Some(g)))
            .max_by_key(|w| w.used_pct);
        if filtered.is_some() {
            filtered
        } else {
            self.windows.iter().max_by_key(|w| w.used_pct)
        }
    }
}

/// Machine-wide `limits.json` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LimitsFile {
    pub schema: u32,
    pub providers: BTreeMap<String, ProviderLimitRecord>,
    /// Optional user overrides mapping model name -> Antigravity group name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agy_model_groups: BTreeMap<String, String>,
}

impl Default for LimitsFile {
    fn default() -> Self {
        let mut providers = BTreeMap::new();
        for p in [
            "claude",
            "antigravity",
            "gemini",
            "codex",
            "cursor",
            "opencode",
            "opencode-go",
            "custom",
        ] {
            providers.insert(p.to_owned(), ProviderLimitRecord::for_provider(p));
        }
        Self {
            schema: 1,
            providers,
            agy_model_groups: BTreeMap::new(),
        }
    }
}

impl LimitsFile {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut f: Self = read_json(path)?;
        f.ensure_defaults();
        Ok(f)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        atomic_write_json(path, self)
    }

    pub fn ensure_defaults(&mut self) {
        for p in [
            "claude",
            "antigravity",
            "gemini",
            "codex",
            "cursor",
            "opencode",
            "opencode-go",
            "custom",
        ] {
            let entry = self
                .providers
                .entry(p.to_owned())
                .or_insert_with(|| ProviderLimitRecord::for_provider(p));
            if entry.provider.is_empty() {
                entry.provider = p.to_owned();
            }
            if entry.warn_pct == 0 {
                entry.warn_pct = DEFAULT_WARN_PCT;
            }
            if entry.pause_pct == 0 {
                entry.pause_pct = DEFAULT_PAUSE_PCT;
            }
        }
    }

    pub fn get_or_default(&mut self, provider: &str) -> &mut ProviderLimitRecord {
        self.providers
            .entry(provider.to_owned())
            .or_insert_with(|| ProviderLimitRecord::for_provider(provider))
    }
}

/// Whether a provider has a subscription usage-limits meter (`claude`, `antigravity`, `opencode-go`).
pub fn supports_usage_limits(provider: &str) -> bool {
    matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "claude"
            | "claude-code"
            | "antigravity"
            | "agy"
            | "opencode-go"
            | "opencode_go"
            | "opencode go"
    )
}

/// Map an Antigravity model name to its quota group (plan.md 3.9, F8.4b).
/// Returns `None` when the model is empty or unknown so the caller uses the fullest window across
/// all groups.
pub fn agy_group_for_model(model: &str, custom_map: &BTreeMap<String, String>) -> Option<String> {
    let m = model.trim();
    if m.is_empty() {
        return None;
    }
    let lower = m.to_ascii_lowercase();
    for (k, v) in custom_map {
        if k.eq_ignore_ascii_case(m) || lower.starts_with(&k.to_ascii_lowercase()) {
            return Some(v.clone());
        }
    }
    // `gemini-pro-orchestrator-g1-pro` is "Orchestrator (Argon)" on the CLI's screen.
    if lower.contains("argon") || lower.contains("g1-pro") {
        Some("Gemini 4 Argon".into())
    } else if lower.starts_with("claude")
        || lower.starts_with("gpt")
        || lower.starts_with("sonnet")
        || lower.starts_with("opus")
        || lower.starts_with("haiku")
        || lower.starts_with("fable")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
    {
        Some("Claude and GPT models".into())
    } else if lower.starts_with("gemini") || lower.starts_with("orchestrator") {
        Some("Gemini Models".into())
    } else {
        None
    }
}

/// Parsed output from `claude -p "/usage" --output-format json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUsage {
    pub plan: Option<String>,
    pub windows: Vec<LimitWindowRecord>,
}

/// Parse `claude -p "/usage" --output-format json` output (F8.4a, F8.4e).
/// Rejects any response where `num_turns != 0` or `local_command != "usage"`.
pub fn parse_claude_usage_json(
    raw: &str,
    now: DateTime<Utc>,
) -> std::result::Result<ParsedUsage, String> {
    let v: Value = serde_json::from_str(raw.trim()).map_err(|e| format!("invalid JSON: {e}"))?;
    let turns = v
        .get("num_turns")
        .and_then(Value::as_u64)
        .ok_or_else(|| "missing num_turns in claude /usage output".to_owned())?;
    if turns != 0 {
        return Err(format!(
            "rejected claude /usage: num_turns is {turns}, expected 0"
        ));
    }
    if let Some(cmd) = v.get("local_command").and_then(Value::as_str) {
        if cmd != "usage" {
            return Err(format!("rejected claude /usage: local_command is `{cmd}`"));
        }
    }
    let result = v
        .get("result")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing result string in claude /usage output".to_owned())?;

    let mut plan: Option<String> = None;
    let mut windows = Vec::new();

    for line in result.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if plan.is_none() {
            if let Some(rest) = trimmed.strip_prefix("You are currently using your ") {
                let p = rest.trim_end_matches('.').trim();
                if !p.is_empty() {
                    plan = Some(p.to_owned());
                }
                continue;
            }
        }
        let Some((label, rhs)) = trimmed.split_once(':') else {
            continue;
        };
        let Some(pct_pos) = rhs.find("% used") else {
            continue;
        };
        let num_str = rhs[..pct_pos].trim();
        let Ok(pct) = num_str.parse::<f64>() else {
            continue;
        };
        let used_pct = pct.round().clamp(0.0, 100.0) as u8;
        let after_pct = &rhs[pct_pos + "% used".len()..];
        let resets_at = after_pct
            .find("resets")
            .map(|idx| after_pct[idx + "resets".len()..].trim())
            .filter(|s| !s.is_empty())
            .map(|s| {
                parse_human_reset_time(s, now)
                    .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                    .unwrap_or_else(|| s.to_owned())
            });

        let label_lower = label.trim().to_ascii_lowercase();
        let window = if label_lower == "current session" {
            "5h".to_owned()
        } else if label_lower == "current week (all models)" || label_lower == "current week" {
            "weekly".to_owned()
        } else if let Some(inner) = label_lower
            .strip_prefix("current week (")
            .and_then(|s| s.strip_suffix(')'))
        {
            format!("weekly-{}", inner.trim().replace(' ', "-"))
        } else {
            continue;
        };
        windows.push(LimitWindowRecord {
            group: None,
            window,
            used_pct,
            resets_at,
        });
    }

    if windows.is_empty() {
        return Err("no usage windows found in claude /usage output".into());
    }
    Ok(ParsedUsage { plan, windows })
}

/// Parse Claude Code's status-line `rate_limits` object (F8.4a):
/// `{"five_hour":{"resets_at":1794740400,"used_percentage":91},"seven_day":{"resets_at":1795204800,"used_percentage":65}}`.
pub fn parse_claude_statusline_limits(rate_limits: &Value) -> Vec<LimitWindowRecord> {
    let mut out = Vec::new();
    for (key, window_name) in [("five_hour", "5h"), ("seven_day", "weekly")] {
        let Some(obj) = rate_limits.get(key) else {
            continue;
        };
        let Some(pct) = obj
            .get("used_percentage")
            .and_then(Value::as_f64)
            .or_else(|| {
                obj.get("used_percentage")
                    .and_then(Value::as_u64)
                    .map(|u| u as f64)
            })
        else {
            continue;
        };
        let used_pct = pct.round().clamp(0.0, 100.0) as u8;
        let resets_at = obj.get("resets_at").and_then(|v| {
            if let Some(secs) = v.as_i64() {
                DateTime::from_timestamp(secs, 0)
                    .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            } else {
                v.as_str().map(str::to_owned)
            }
        });
        out.push(LimitWindowRecord {
            group: None,
            window: window_name.to_owned(),
            used_pct,
            resets_at,
        });
    }
    out
}

/// Outcome of parsing `opencode api experimental.usage.limits` JSON (M14.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenCodeLimitsResult {
    Ok(ParsedUsage),
    /// `data` is `null`: not signed in to OpenCode Console.
    NotLoggedIn,
    /// Signed in to OpenCode Console, but `data.go` is missing/null (no OpenCode Go allowance).
    NoGoPlan,
}

/// Parse `opencode api experimental.usage.limits` JSON for `opencode-go` (M14.3, F8.4 / F13).
pub fn parse_opencode_go_usage_json(
    raw: &str,
) -> std::result::Result<OpenCodeLimitsResult, String> {
    let v: Value = serde_json::from_str(raw.trim()).map_err(|e| format!("invalid JSON: {e}"))?;
    let data = v
        .get("data")
        .ok_or_else(|| "missing data in opencode experimental.usage.limits output".to_owned())?;
    if data.is_null() {
        return Ok(OpenCodeLimitsResult::NotLoggedIn);
    }
    let Some(go) = data.get("go").filter(|g| !g.is_null()) else {
        return Ok(OpenCodeLimitsResult::NoGoPlan);
    };
    let ws_name = data
        .get("workspace")
        .and_then(|w| w.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let plan = Some(match ws_name {
        Some(name) => format!("OpenCode Go ({name})"),
        None => "OpenCode Go".to_owned(),
    });

    let mut windows = Vec::new();
    for (field, win_name) in [
        ("rolling", "5h"),
        ("weekly", "weekly"),
        ("monthly", "monthly"),
    ] {
        let Some(meter) = go.get(field).filter(|m| !m.is_null()) else {
            continue;
        };
        let Some(pct) = meter
            .get("percent")
            .and_then(Value::as_f64)
            .or_else(|| {
                meter
                    .get("percent")
                    .and_then(Value::as_u64)
                    .map(|u| u as f64)
            })
        else {
            continue;
        };
        let limited = meter
            .get("limited")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let used_pct = if limited && pct < 100.0 {
            100
        } else {
            pct.round().clamp(0.0, 100.0) as u8
        };
        let resets_at = meter
            .get("resetsAt")
            .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f.round() as i64)))
            .and_then(DateTime::from_timestamp_millis)
            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        windows.push(LimitWindowRecord {
            group: None,
            window: win_name.to_owned(),
            used_pct,
            resets_at,
        });
    }
    if windows.is_empty() {
        return Err("no usage windows found in data.go".to_owned());
    }
    Ok(OpenCodeLimitsResult::Ok(ParsedUsage { plan, windows }))
}

/// Parse `agy -p "/usage" --output-format json` output (F8.4b, F8.4e).
/// Rejects any response where `num_turns != 0` or `command.name != "usage"`.
pub fn parse_agy_usage_json(raw: &str) -> std::result::Result<ParsedUsage, String> {
    let v: Value = serde_json::from_str(raw.trim()).map_err(|e| format!("invalid JSON: {e}"))?;
    let turns = v
        .get("num_turns")
        .and_then(Value::as_u64)
        .ok_or_else(|| "missing num_turns in agy /usage output".to_owned())?;
    if turns != 0 {
        return Err(format!(
            "rejected agy /usage: num_turns is {turns}, expected 0"
        ));
    }
    let cmd_name = v
        .get("command")
        .and_then(|c| c.get("name"))
        .and_then(Value::as_str)
        .ok_or_else(|| "missing command.name in agy /usage output".to_owned())?;
    if cmd_name != "usage" {
        return Err(format!("rejected agy /usage: command.name is `{cmd_name}`"));
    }
    let groups = v
        .get("command")
        .and_then(|c| c.get("data"))
        .and_then(|d| d.get("groups"))
        .and_then(Value::as_array)
        .ok_or_else(|| "missing command.data.groups in agy /usage output".to_owned())?;

    let mut windows = Vec::new();
    for g in groups {
        let Some(gname) = g.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(buckets) = g.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for b in buckets {
            let Some(win) = b.get("window").and_then(Value::as_str) else {
                continue;
            };
            let Some(rem) = b.get("remaining_fraction").and_then(Value::as_f64) else {
                continue;
            };
            let used_pct = ((1.0 - rem) * 100.0).round().clamp(0.0, 100.0) as u8;
            let resets_at = b
                .get("reset_time")
                .and_then(Value::as_str)
                .map(str::to_owned);
            windows.push(LimitWindowRecord {
                group: Some(gname.to_owned()),
                window: win.to_owned(),
                used_pct,
                resets_at,
            });
        }
    }
    if windows.is_empty() {
        return Err("no usage buckets found in agy /usage output".into());
    }
    Ok(ParsedUsage {
        plan: None,
        windows,
    })
}

/// Parse human reset strings from Claude `/usage` such as `"Nov 15, 6pm (Asia/Jakarta)"` or
/// `"Nov 21, 3:30am (UTC)"` into UTC.
pub fn parse_human_reset_time(raw: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    let (time_part, tz_part) = if let Some((before, tz)) = s.rsplit_once('(') {
        (before.trim(), Some(tz.trim_end_matches(')').trim()))
    } else {
        (s, None)
    };
    let offset_secs = tz_part
        .and_then(tz_offset_secs)
        .unwrap_or_else(|| chrono::Local::now().offset().local_minus_utc());
    let offset = FixedOffset::east_opt(offset_secs)?;

    // Expect either "<Mon> <day>, <time>" or "<time>"
    let (date, clock_str) = if let Some((md, t)) = time_part.split_once(',') {
        let mut parts = md.split_whitespace();
        let mon_str = parts.next()?;
        let day_str = parts.next()?;
        let month = parse_month(mon_str)?;
        let day: u32 = day_str.parse().ok()?;
        let mut year = now.year();
        let candidate = NaiveDate::from_ymd_opt(year, month, day)?;
        if (now.date_naive() - candidate).num_days() > 60 {
            year += 1;
        }
        (NaiveDate::from_ymd_opt(year, month, day)?, t.trim())
    } else {
        let local_now = now.with_timezone(&offset);
        (local_now.date_naive(), time_part.trim())
    };

    let time = parse_clock(clock_str)?;
    let naive = NaiveDateTime::new(date, time);
    let local_dt = offset.from_local_datetime(&naive).single()?;
    Some(local_dt.with_timezone(&Utc))
}

fn parse_month(s: &str) -> Option<u32> {
    match &s.to_ascii_lowercase()[..s.len().min(3)] {
        "jan" => Some(1),
        "feb" => Some(2),
        "mar" => Some(3),
        "apr" => Some(4),
        "may" => Some(5),
        "jun" => Some(6),
        "jul" => Some(7),
        "aug" => Some(8),
        "sep" => Some(9),
        "oct" => Some(10),
        "nov" => Some(11),
        "dec" => Some(12),
        _ => None,
    }
}

fn parse_clock(s: &str) -> Option<NaiveTime> {
    let lower = s.trim().to_ascii_lowercase();
    let (num_part, is_pm, has_ampm) = if let Some(n) = lower.strip_suffix("am") {
        (n.trim(), false, true)
    } else if let Some(n) = lower.strip_suffix("pm") {
        (n.trim(), true, true)
    } else {
        (lower.as_str(), false, false)
    };
    let (mut h, m): (u32, u32) = if let Some((hs, ms)) = num_part.split_once(':') {
        (hs.trim().parse().ok()?, ms.trim().parse().ok()?)
    } else {
        (num_part.parse().ok()?, 0)
    };
    if has_ampm {
        if h == 12 {
            h = if is_pm { 12 } else { 0 };
        } else if is_pm {
            h += 12;
        }
    }
    NaiveTime::from_hms_opt(h, m, 0)
}

fn tz_offset_secs(tz: &str) -> Option<i32> {
    let h = |hours: i32| Some(hours * 3600);
    match tz {
        "UTC" | "GMT" | "Etc/UTC" => h(0),
        "Asia/Jakarta" | "Asia/Bangkok" | "Asia/Ho_Chi_Minh" => h(7),
        "Asia/Singapore" | "Asia/Shanghai" | "Asia/Hong_Kong" | "Asia/Taipei" | "Asia/Manila" => {
            h(8)
        }
        "Asia/Tokyo" | "Asia/Seoul" => h(9),
        "Asia/Kolkata" | "Asia/Calcutta" => Some(5 * 3600 + 1800),
        "Europe/London" => h(0),
        "Europe/Berlin" | "Europe/Paris" | "Europe/Amsterdam" => h(1),
        "America/New_York" => h(-5),
        "America/Chicago" => h(-6),
        "America/Denver" => h(-7),
        "America/Los_Angeles" | "America/Vancouver" => h(-8),
        "Australia/Sydney" => h(10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_FIXTURE: &str = r#"{"num_turns":0,"local_command":"usage","result":"You are currently using your subscription.\n\nCurrent session: 99% used · resets Nov 15, 6pm (Asia/Jakarta)\nCurrent week (all models): 67% used · resets Nov 21, 3am (Asia/Jakarta)\nCurrent week (Fable): 53% used · resets Nov 21, 3am (Asia/Jakarta)"}"#;

    const AGY_FIXTURE: &str = r#"{"status":"SUCCESS","num_turns":0,"command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","description":"Models within this group: Gemini 4 Hydrogen, Gemini 3.8 Flash","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.9920793771743774,"reset_time":"2026-11-22T06:27:39Z"},{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0.9896113276481628,"reset_time":"2026-11-15T11:27:39Z"}]},{"name":"Gemini 4 Argon","description":"Models within this group: Gemini 4 Argon, Gemini 4 Argon Thinking","buckets":[{"id":"argon-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.8732702968846477,"reset_time":"2026-11-22T00:07:32Z"},{"id":"argon-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1,"reset_time":"2026-11-15T11:27:39Z"}]},{"name":"Claude and GPT models","description":"Models within this group: Claude Fable 4.7, Claude Lyric 4.7, GPT-OSS 120B","buckets":[{"id":"claude-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":1,"reset_time":"2026-11-22T11:27:39Z"},{"id":"claude-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1,"reset_time":"2026-11-15T11:27:39Z"}]}]}}}"#;

    #[test]
    fn claude_usage_fixture_parses_windows_and_plan() {
        let now = DateTime::parse_from_rfc3339("2026-11-15T06:57:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let parsed = parse_claude_usage_json(CLAUDE_FIXTURE, now).unwrap();
        assert_eq!(parsed.plan.as_deref(), Some("subscription"));
        assert_eq!(parsed.windows.len(), 3);
        assert_eq!(parsed.windows[0].window, "5h");
        assert_eq!(parsed.windows[0].used_pct, 99);
        assert_eq!(
            parsed.windows[0].resets_at.as_deref(),
            Some("2026-11-15T11:00:00Z")
        );
        assert_eq!(parsed.windows[1].window, "weekly");
        assert_eq!(parsed.windows[1].used_pct, 67);
        assert_eq!(
            parsed.windows[1].resets_at.as_deref(),
            Some("2026-11-20T20:00:00Z")
        );
        assert_eq!(parsed.windows[2].window, "weekly-fable");
        assert_eq!(parsed.windows[2].used_pct, 53);
    }

    #[test]
    fn claude_usage_rejects_nonzero_turns_and_bad_command() {
        let now = Utc::now();
        let bad_turns =
            r#"{"num_turns":1,"local_command":"usage","result":"Current session: 10% used"}"#;
        assert!(parse_claude_usage_json(bad_turns, now).is_err());
        let bad_cmd =
            r#"{"num_turns":0,"local_command":"help","result":"Current session: 10% used"}"#;
        assert!(parse_claude_usage_json(bad_cmd, now).is_err());
    }

    #[test]
    fn claude_statusline_rate_limits_parse() {
        let v: Value = serde_json::json!({
            "five_hour": { "resets_at": 1794740400, "used_percentage": 91 },
            "seven_day": { "resets_at": 1795204800, "used_percentage": 65 }
        });
        let wins = parse_claude_statusline_limits(&v);
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].window, "5h");
        assert_eq!(wins[0].used_pct, 91);
        assert_eq!(wins[0].resets_at.as_deref(), Some("2026-11-15T11:00:00Z"));
        assert_eq!(wins[1].window, "weekly");
        assert_eq!(wins[1].used_pct, 65);
        assert_eq!(wins[1].resets_at.as_deref(), Some("2026-11-20T20:00:00Z"));
    }

    #[test]
    fn agy_usage_fixture_parses_three_groups_and_six_buckets() {
        let parsed = parse_agy_usage_json(AGY_FIXTURE).unwrap();
        assert_eq!(parsed.windows.len(), 6);
        let gemini_5h = parsed
            .windows
            .iter()
            .find(|w| w.group.as_deref() == Some("Gemini Models") && w.window == "5h")
            .unwrap();
        assert_eq!(gemini_5h.used_pct, 1);
        assert_eq!(gemini_5h.resets_at.as_deref(), Some("2026-11-15T11:27:39Z"));
        let argon_wk = parsed
            .windows
            .iter()
            .find(|w| w.group.as_deref() == Some("Gemini 4 Argon") && w.window == "weekly")
            .unwrap();
        assert_eq!(argon_wk.used_pct, 13);
        let claude_5h = parsed
            .windows
            .iter()
            .find(|w| w.group.as_deref() == Some("Claude and GPT models") && w.window == "5h")
            .unwrap();
        assert_eq!(claude_5h.used_pct, 0);
    }

    #[test]
    fn agy_model_groups_of_the_real_model_list() {
        // Groups printed by `agy -p "/usage"` on 2026-11-19: Gemini Models (Neon, Hydrogen,
        // Orchestrator (Neon), 3.8 Flash), Claude and GPT models, Gemini 4 Argon.
        let c = BTreeMap::new();
        let g = |m: &str| agy_group_for_model(m, &c);
        assert_eq!(g("gemini-4-neon-xhigh").as_deref(), Some("Gemini Models"));
        assert_eq!(g("gemini-3.8-flash-low").as_deref(), Some("Gemini Models"));
        assert_eq!(
            g("gemini-pro-orchestrator-neon").as_deref(),
            Some("Gemini Models")
        );
        assert_eq!(
            g("gemini-pro-orchestrator-g1-pro").as_deref(),
            Some("Gemini 4 Argon")
        );
        assert_eq!(g("Orchestrator (Argon)").as_deref(), Some("Gemini 4 Argon"));
        assert_eq!(g("Orchestrator (Neon)").as_deref(), Some("Gemini Models"));
        assert_eq!(
            g("claude-sonnet-5-5-high").as_deref(),
            Some("Claude and GPT models")
        );
        assert_eq!(
            g("gpt-oss-120b-medium").as_deref(),
            Some("Claude and GPT models")
        );
    }

    #[test]
    fn agy_usage_rejects_nonzero_turns() {
        let bad =
            r#"{"status":"SUCCESS","num_turns":2,"command":{"name":"usage","data":{"groups":[]}}}"#;
        assert!(parse_agy_usage_json(bad).is_err());
    }

    #[test]
    fn agy_model_group_lookup_and_fallback() {
        let custom = BTreeMap::new();
        assert_eq!(
            agy_group_for_model("gemini-4-argon", &custom).as_deref(),
            Some("Gemini 4 Argon")
        );
        assert_eq!(
            agy_group_for_model("gemini-4-hydrogen", &custom).as_deref(),
            Some("Gemini Models")
        );
        assert_eq!(
            agy_group_for_model("claude-fable-4.7", &custom).as_deref(),
            Some("Claude and GPT models")
        );
        assert_eq!(agy_group_for_model("unknown-model", &custom), None);
    }

    #[test]
    fn missing_readings_never_report_zero_pct() {
        let mut rec = ProviderLimitRecord::for_provider("claude");
        assert_eq!(rec.status, LimitStatus::NoReading);
        assert_eq!(rec.fullest(None), None);
        rec.status = LimitStatus::Error;
        rec.windows.push(LimitWindowRecord {
            group: None,
            window: "5h".into(),
            used_pct: 0,
            resets_at: None,
        });
        assert_eq!(rec.fullest(None), None);
    }

    #[test]
    fn limits_file_initializes_opencode_go_and_keeps_opencode_not_applicable() {
        let def = LimitsFile::default();
        assert_eq!(
            def.providers.get("opencode-go").map(|r| r.status),
            Some(LimitStatus::NoReading)
        );
        assert_eq!(
            def.providers.get("opencode").map(|r| r.status),
            Some(LimitStatus::NotApplicable)
        );
        let mut legacy = LimitsFile {
            schema: 1,
            providers: BTreeMap::new(),
            agy_model_groups: BTreeMap::new(),
        };
        legacy.ensure_defaults();
        assert_eq!(
            legacy.providers.get("opencode-go").map(|r| r.status),
            Some(LimitStatus::NoReading)
        );
        assert_eq!(
            legacy.providers.get("opencode").map(|r| r.status),
            Some(LimitStatus::NotApplicable)
        );
    }

    const OPENCODE_GO_FIXTURE: &str = r#"{"location":{"directory":"C:\\Users\\Luthfi"},"data":{"workspace":{"id":"org_1","name":"Personal","usageURL":"https://opencode.ai/console/org_1/activity/overview"},"go":{"rolling":{"percent":13,"limited":false,"resetsAt":1795159327000},"weekly":{"percent":6,"limited":false,"resetsAt":1795392000000},"monthly":{"percent":3,"limited":false,"resetsAt":1797699337000}},"budgets":[]}}"#;

    #[test]
    fn opencode_go_usage_fixture_parses_three_windows_and_plan() {
        let res = parse_opencode_go_usage_json(OPENCODE_GO_FIXTURE).unwrap();
        let OpenCodeLimitsResult::Ok(parsed) = res else {
            panic!("expected Ok, got {res:?}");
        };
        assert_eq!(parsed.plan.as_deref(), Some("OpenCode Go (Personal)"));
        assert_eq!(parsed.windows.len(), 3);
        assert_eq!(parsed.windows[0].window, "5h");
        assert_eq!(parsed.windows[0].used_pct, 13);
        assert_eq!(
            parsed.windows[0].resets_at.as_deref(),
            Some("2026-11-20T07:22:07Z")
        );
        assert_eq!(parsed.windows[1].window, "weekly");
        assert_eq!(parsed.windows[1].used_pct, 6);
        assert_eq!(
            parsed.windows[1].resets_at.as_deref(),
            Some("2026-11-23T00:00:00Z")
        );
        assert_eq!(parsed.windows[2].window, "monthly");
        assert_eq!(parsed.windows[2].used_pct, 3);
        assert_eq!(
            parsed.windows[2].resets_at.as_deref(),
            Some("2026-12-19T16:55:37Z")
        );
    }

    #[test]
    fn opencode_go_usage_handles_logged_out_no_go_and_invalid_json() {
        let logged_out = r#"{"location":{"directory":"D:\\x"},"data":null}"#;
        assert_eq!(
            parse_opencode_go_usage_json(logged_out).unwrap(),
            OpenCodeLimitsResult::NotLoggedIn
        );
        let no_go = r#"{"location":{"directory":"D:\\x"},"data":{"workspace":{"id":"org_1","usageURL":"u"},"budgets":[]}}"#;
        assert_eq!(
            parse_opencode_go_usage_json(no_go).unwrap(),
            OpenCodeLimitsResult::NoGoPlan
        );
        assert!(parse_opencode_go_usage_json("not json").is_err());
        assert!(parse_opencode_go_usage_json("{}").is_err());
    }
}
