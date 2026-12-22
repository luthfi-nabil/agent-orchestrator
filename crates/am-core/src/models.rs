//! Models per provider: the list the pickers offer, `agy models` parsing, validation of a chosen
//! model, and the comparison of a model the CLI reports with the one configured
//! (`docs/spike-models.md`).

use crate::limits::agy_group_for_model;
use std::collections::BTreeMap;

/// One model a provider offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOption {
    /// What `--model` takes.
    pub id: String,
    /// What the CLI shows on its screen.
    pub label: String,
    /// The usage-limit group of the model (Antigravity only).
    pub group: Option<String>,
}

/// The models `agy models` printed on this PC on 2026-11-19 (agy 1.5.11): [V]. `id`, `label`.
/// Claude first (it is the fallback of the developer roles), then Argon, then the rest.
pub const AGY_BUILTIN: &[(&str, &str)] = &[
    ("claude-sonnet-5-5-medium", "Claude Sonnet 5.5 (Medium)"),
    ("claude-sonnet-5-5-low", "Claude Sonnet 5.5 (Low)"),
    ("claude-sonnet-5-5-high", "Claude Sonnet 5.5 (High)"),
    ("claude-opus-5-5-medium", "Claude Opus 5.5 (Medium)"),
    ("claude-opus-5-5-low", "Claude Opus 5.5 (Low)"),
    ("claude-opus-5-5-high", "Claude Opus 5.5 (High)"),
    ("gemini-4-argon-medium", "Gemini 4 Argon (Medium)"),
    ("gemini-4-argon-high", "Gemini 4 Argon (High)"),
    ("gemini-4-argon-low", "Gemini 4 Argon (Low)"),
    ("gemini-4-neon-medium", "Gemini 4 Neon (Medium)"),
    ("gemini-4-neon-high", "Gemini 4 Neon (High)"),
    ("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)"),
    ("gemini-4-neon-low", "Gemini 4 Neon (Low)"),
    ("gemini-4-hydrogen-medium", "Gemini 4 Hydrogen (Medium)"),
    ("gemini-4-hydrogen-high", "Gemini 4 Hydrogen (High)"),
    ("gemini-4-hydrogen-xhigh", "Gemini 4 Hydrogen (XHigh)"),
    ("gemini-4-hydrogen-low", "Gemini 4 Hydrogen (Low)"),
    ("gemini-3.8-flash-medium", "Gemini 3.8 Flash (Medium)"),
    ("gemini-3.8-flash-high", "Gemini 3.8 Flash (High)"),
    ("gemini-3.8-flash-low", "Gemini 3.8 Flash (Low)"),
    ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
    ("gemini-pro-orchestrator-g1-pro", "Orchestrator (Argon)"),
    ("gpt-oss-120b-medium", "GPT-OSS 120B (Medium)"),
];

/// Claude Code model names the app offers (full ids and aliases are also accepted).
pub const CLAUDE_BUILTIN: &[&str] = &[
    "opus-5.5",
    "opus-5.6",
    "sonnet-5.6",
    "sonnet-5.5",
    "haiku-5.5",
    "fable-5.2",
];
const CLAUDE_ALIASES: &[&str] = &["opus", "sonnet", "haiku", "fable", "default"];

/// Read the model identifiers from Claude Code's undocumented cache snapshot.
pub fn parse_claude_known_models(json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for key in [
        "additionalModelCostsCache",
        "additionalModelOptionsCache",
        "modelAccessCache",
    ] {
        if let Some(map) = value[key].as_object() {
            ids.extend(map.keys().map(String::as_str));
        }
        if let Some(items) = value[key].as_array() {
            for item in items {
                ids.extend(item.as_str());
                for field in ["id", "modelId", "model", "value"] {
                    ids.extend(item[field].as_str());
                }
            }
        }
    }
    let mut models: Vec<_> = ids
        .into_iter()
        .filter_map(|id| {
            let (family, version) = id.strip_prefix("claude-")?.split_once('-')?;
            let family_order = ["opus", "sonnet", "haiku", "fable"]
                .iter()
                .position(|f| *f == family)?;
            let parts: Vec<_> = version.split('-').collect();
            let major = parts.first()?.parse::<u32>().ok()?;
            let minor = parts.get(1).map_or(Some(0), |p| p.parse::<u32>().ok())?;
            let date = match parts.as_slice() {
                [_] | [_, _] => 0,
                [_, _, date] if date.len() == 8 => date.parse::<u32>().ok()?,
                _ => return None,
            };
            let model = if date != 0 {
                id.to_owned()
            } else if parts.len() == 1 {
                format!("{family}-{major}")
            } else {
                format!("{family}-{major}.{minor}")
            };
            Some((family_order, std::cmp::Reverse((major, minor, date)), model))
        })
        .collect();
    models.sort();
    models.dedup();
    models.into_iter().map(|(_, _, model)| model).collect()
}

/// Read one snapshot without modifying Claude Code's configuration.
pub fn read_claude_known_models(path: &std::path::Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read Claude Code cache: {e}"))
}

/// Canonical provider key: `agy` and `antigravity` are one provider;
/// `opencode-go` / `opencode_go` / `opencode go` fold to `opencode-go`.
fn canon(provider: &str) -> String {
    let k = provider.trim().to_ascii_lowercase();
    match k.as_str() {
        "agy" => "antigravity".into(),
        "claude-code" => "claude".into(),
        "cursor-agent" => "cursor".into(),
        "gemini-cli" => "gemini".into(),
        "opencode-go" | "opencode_go" | "opencode go" => "opencode-go".into(),
        _ => k,
    }
}

/// The models of Antigravity with their id, label and limit group.
pub fn agy_options() -> Vec<ModelOption> {
    AGY_BUILTIN
        .iter()
        .map(|(id, label)| ModelOption {
            id: (*id).into(),
            label: (*label).into(),
            group: agy_group_for_model(id, &BTreeMap::new()),
        })
        .collect()
}

/// Parse the output of `agy models`: one `<id>\t<label>` row per model; other lines (the
/// "Fetching available models..." notice) are skipped.
pub fn parse_agy_models(out: &str) -> Vec<ModelOption> {
    out.lines()
        .filter_map(|l| {
            let (id, label) = l.split_once('\t')?;
            let (id, label) = (id.trim(), label.trim());
            if !valid_plain_model_id(id) || label.is_empty() || label.chars().any(char::is_control)
            {
                return None;
            }
            Some(ModelOption {
                id: id.to_owned(),
                label: label.to_owned(),
                group: agy_group_for_model(id, &BTreeMap::new()),
            })
        })
        .collect()
}

/// An id with no provider part (`gemini-4-argon-medium`, `auto`): letters, digits, `.`, `_`, `-`,
/// starting with a letter or digit. A diagnostic such as `Warning:` is not one.
fn valid_plain_model_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// True for an OpenCode model identifier `<provider>/<model>`: a provider of letters, digits,
/// `.`, `_`, `-` and a model path of non-empty segments (letters, digits, `.`, `_`, `-`, `:`, `+`,
/// `@`), no spaces or control characters. Banner and diagnostic lines are not identifiers.
pub fn valid_opencode_model_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 200 {
        return false;
    }
    let Some((provider, model)) = id.split_once('/') else {
        return false;
    };
    valid_plain_model_id(provider)
        && model.split('/').all(|seg| {
            !seg.is_empty()
                && seg.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '+' | '@')
                })
        })
}

/// Parse the output of `opencode models`: one `<provider>/<model>` id per line (for example
/// `opencode-go/claude-haiku-5-5`, `ollama/llama3.2:1b`). Blank lines and lines that are not a
/// valid identifier (banners, warnings, paths, URLs) are skipped, lines are trimmed, and
/// duplicates are removed while preserving order.
pub fn parse_opencode_models(out: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for line in out.lines() {
        let trimmed = line.trim();
        if !valid_opencode_model_id(trimmed) {
            continue;
        }
        if seen.insert(trimmed) {
            models.push(trimmed.to_owned());
        }
    }
    models
}

/// Filter a live `opencode models` list for `opencode` vs `opencode-go`.
/// - `opencode-go`: keeps entries starting with `opencode-go/` (case-insensitive).
/// - `opencode`: keeps entries NOT starting with `opencode-go/`.
/// - Other providers: returns `models` unchanged.
pub fn filter_opencode_models(provider: &str, models: &[String]) -> Vec<String> {
    match canon(provider).as_str() {
        "opencode-go" => models
            .iter()
            .filter(|m| m.trim().to_ascii_lowercase().starts_with("opencode-go/"))
            .cloned()
            .collect(),
        "opencode" => models
            .iter()
            .filter(|m| !m.trim().to_ascii_lowercase().starts_with("opencode-go/"))
            .cloned()
            .collect(),
        _ => models.to_vec(),
    }
}

/// Parse Codex's `~/.codex/models_cache.json`, returning visible (`visibility != "hide"`) model
/// slugs sorted by ascending `priority` (stable on ties, deduplicated).
pub fn parse_codex_models_cache(json: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(arr) = val.get("models").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut rows: Vec<(i64, usize, String)> = arr
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| {
            let slug = item.get("slug")?.as_str()?.trim();
            if slug.is_empty() {
                return None;
            }
            let vis = item
                .get("visibility")
                .and_then(|v| v.as_str())
                .unwrap_or("list");
            if vis.eq_ignore_ascii_case("hide") {
                return None;
            }
            let priority = item
                .get("priority")
                .and_then(|v| v.as_i64())
                .unwrap_or(i64::MAX);
            Some((priority, idx, slug.to_owned()))
        })
        .collect();
    rows.sort_by_key(|(prio, idx, _)| (*prio, *idx));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (_, _, slug) in rows {
        if seen.insert(slug.clone()) {
            out.push(slug);
        }
    }
    out
}

/// Codex home directory (`$CODEX_HOME`, or `~/.codex`).
fn codex_home_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()) {
        return Some(std::path::PathBuf::from(dir));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(std::path::PathBuf::from(home).join(".codex"))
}

/// Path to Codex's `models_cache.json` (`$CODEX_HOME/models_cache.json`, or `~/.codex/models_cache.json`).
pub fn codex_models_cache_path() -> Option<std::path::PathBuf> {
    codex_home_dir().map(|d| d.join("models_cache.json"))
}

/// Read visible Codex models from `~/.codex/models_cache.json`, if present and valid.
pub fn read_codex_cached_models() -> Vec<String> {
    let Some(path) = codex_models_cache_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_codex_models_cache(&raw)
}

/// Path to Codex's `config.toml` (`$CODEX_HOME/config.toml`, or `~/.codex/config.toml`).
pub fn codex_config_path() -> Option<std::path::PathBuf> {
    codex_home_dir().map(|d| d.join("config.toml"))
}

fn parse_toml_quoted_value(v: &str) -> Option<String> {
    let v = v.trim_start();
    if let Some(rest) = v.strip_prefix('"') {
        let mut out = String::new();
        let mut escaped = false;
        for (idx, ch) in rest.char_indices() {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                let tail = rest[idx + 1..].trim();
                if tail.is_empty() || tail.starts_with('#') {
                    let trimmed = out.trim();
                    return (!trimmed.is_empty()).then(|| trimmed.to_owned());
                }
                return None;
            } else {
                out.push(ch);
            }
        }
        return None;
    }
    if let Some(rest) = v.strip_prefix('\'') {
        let (val, tail) = rest.split_once('\'')?;
        let tail = tail.trim();
        if tail.is_empty() || tail.starts_with('#') {
            let trimmed = val.trim();
            return (!trimmed.is_empty()).then(|| trimmed.to_owned());
        }
    }
    None
}

/// Parse Codex's top-level `model = "..."` or `model = '...'` from `~/.codex/config.toml`
/// before the first `[section]` header, ignoring `#` comments and inline trailing `#` comments.
pub fn parse_codex_config_default_model(toml: &str) -> Option<String> {
    for raw_line in toml.strip_prefix('\u{feff}').unwrap_or(toml).lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            break;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "model" {
            if let Some(model) = parse_toml_quoted_value(val) {
                return Some(model);
            }
        }
    }
    None
}

/// Read the top-level `model` from Codex's `config.toml`, if present and valid.
pub fn read_codex_default_model() -> Option<String> {
    let path = codex_config_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    parse_codex_config_default_model(&raw)
}

/// Resolve Codex's default model from live/cached models and `~/.codex/config.toml`:
/// - When `config_default` is non-empty and either `live` is empty or `live` contains it
///   (case-insensitively), prefer `config_default` (using the casing in `live` when present).
/// - Otherwise fall back to `live.first()`, else `"gpt-5.1-codex"`.
pub fn resolve_codex_default_model(live: &[String], config_default: Option<&str>) -> String {
    let clean_live: Vec<&str> = live
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(cfg) = config_default.map(str::trim).filter(|s| !s.is_empty()) {
        if clean_live.is_empty() {
            return cfg.to_owned();
        }
        if let Some(matched) = clean_live.iter().find(|m| m.eq_ignore_ascii_case(cfg)) {
            return (*matched).to_owned();
        }
    }
    clean_live
        .first()
        .map(|s| (*s).to_owned())
        .unwrap_or_else(|| "gpt-5.1-codex".to_owned())
}

/// Parse `gemini models -o json`: a JSON array of objects with a `modelId` (or `id`). Lines before
/// the array (`Loaded cached credentials.`) are skipped. Duplicates are removed, order kept.
pub fn parse_gemini_models_json(out: &str) -> Vec<String> {
    let Some(start) = out.find('[') else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&out[start..]) else {
        return Vec::new();
    };
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for item in arr {
        let id = item
            .get("modelId")
            .or_else(|| item.get("id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let plain = id.strip_prefix("models/").unwrap_or(id);
        if valid_plain_model_id(plain) && seen.insert(id.to_owned()) {
            models.push(id.to_owned());
        }
    }
    models
}

/// How many of `next` are not in `previous` (case-insensitive): the "M new" of a refresh note.
pub fn count_new_models(previous: &[String], next: &[String]) -> usize {
    next.iter()
        .filter(|n| !previous.iter().any(|p| p.eq_ignore_ascii_case(n)))
        .count()
}

/// Last live model lists of Antigravity, Gemini and Claude Code,
/// kept without an expiry so the pickers and the model validation keep the last good list.
#[derive(Default)]
pub struct LiveModels {
    map: std::sync::Mutex<BTreeMap<String, Vec<String>>>,
}

impl LiveModels {
    pub fn get(&self, provider: &str) -> Vec<String> {
        self.map
            .lock()
            .unwrap()
            .get(&canon(provider))
            .cloned()
            .unwrap_or_default()
    }

    /// Store a list; an empty list is ignored so a failed refresh never wipes the last good one.
    pub fn set(&self, provider: &str, models: Vec<String>) {
        if models.is_empty() {
            return;
        }
        self.map.lock().unwrap().insert(canon(provider), models);
    }
}

fn live_registry() -> &'static LiveModels {
    static REG: std::sync::OnceLock<LiveModels> = std::sync::OnceLock::new();
    REG.get_or_init(LiveModels::default)
}

/// Remember the live list of Antigravity, Gemini or Claude Code.
pub fn set_live_models(provider: &str, models: Vec<String>) {
    if matches!(
        canon(provider).as_str(),
        "antigravity" | "gemini" | "claude"
    ) {
        live_registry().set(provider, models);
    }
}

/// The remembered live list of `provider` (empty when none).
pub fn live_models(provider: &str) -> Vec<String> {
    live_registry().get(provider)
}

/// The built-in model names of a provider, the default first.
pub fn builtin_models(provider: &str) -> Vec<String> {
    let v: Vec<&str> = match canon(provider).as_str() {
        "claude" => CLAUDE_BUILTIN.to_vec(),
        "antigravity" => AGY_BUILTIN.iter().map(|(id, _)| *id).collect(),
        "gemini" => vec!["gemini-3-pro", "gemini-3-flash"],
        "opencode" | "opencode-go" => vec!["provider default"],
        "codex" => vec!["gpt-5.1-codex"],
        "cursor" => vec!["auto"],
        _ => vec!["(set in the command)"],
    };
    v.into_iter().map(str::to_owned).collect()
}

/// The list the pickers show: the user's own list when it has entries, else the live list when
/// available, else the built-in one.
pub fn effective_models_with_live(
    provider: &str,
    custom: &[String],
    live: &[String],
) -> Vec<String> {
    let c: Vec<String> = custom
        .iter()
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty())
        .collect();
    if !c.is_empty() {
        return c;
    }
    let l: Vec<String> = live
        .iter()
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty())
        .collect();
    if !l.is_empty() {
        return l;
    }
    builtin_models(provider)
}

/// The list the pickers show: the user's own list when it has entries, else the last live list
/// (Antigravity, Gemini, Claude Code), else the built-in one.
pub fn effective_models(provider: &str, custom: &[String]) -> Vec<String> {
    effective_models_with_live(provider, custom, &live_models(provider))
}

/// Lower case letters and digits only: `Claude Sonnet 5.5 (Medium)` and
/// `claude-sonnet-5-5-medium` both become `claudesonnet55medium`.
fn norm(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Check a model the user chose for a provider. Returns the model as it is stored (an Antigravity
/// label or id becomes the id). Claude Code takes any `claude-*` id or alias; Antigravity only
/// models of its list; other providers any non-empty name (their lists are not known).
pub fn validate_model(provider: &str, model: &str, custom: &[String]) -> Result<String, String> {
    let m = model.trim();
    let p = canon(provider);
    if m.is_empty() {
        return if p == "custom" {
            Ok(String::new())
        } else {
            Err("the model is empty".into())
        };
    }
    let list = effective_models(&p, custom);
    let n = norm(m);
    match p.as_str() {
        "claude" => {
            let low = m.to_ascii_lowercase();
            if low.starts_with("claude-")
                || CLAUDE_ALIASES.contains(&low.as_str())
                || CLAUDE_BUILTIN.contains(&low.as_str())
                || list.iter().any(|x| x.eq_ignore_ascii_case(m))
            {
                Ok(m.to_owned())
            } else {
                Err(format!(
                    "{m} is not a Claude Code model; use one of {} or a claude-… id",
                    list.join(", ")
                ))
            }
        }
        "antigravity" => {
            if let Some(x) = list.iter().find(|x| x.eq_ignore_ascii_case(m)) {
                return Ok(x.clone());
            }
            // A label from the screen, for example `Gemini 4 Argon (Medium)`.
            let by_label = AGY_BUILTIN
                .iter()
                .find(|(id, label)| norm(label) == n && list.iter().any(|x| x == id))
                .map(|(id, _)| (*id).to_owned());
            by_label
                .or_else(|| list.iter().find(|x| norm(x) == n).cloned())
                .ok_or_else(|| {
                    format!(
                        "{m} is not an Antigravity model; use one of {}",
                        list.join(", ")
                    )
                })
        }
        _ => Ok(m.to_owned()),
    }
}

/// True when `detected` (what the CLI reports) is the model that was `configured`. A configured
/// value that names no real model (`provider default`, `auto`, empty) is never a mismatch.
pub fn same_model(configured: &str, detected: &str) -> bool {
    let c = norm(configured);
    let d = norm(detected);
    if c.len() < 3 || d.is_empty() {
        return true;
    }
    if matches!(
        configured.trim().to_ascii_lowercase().as_str(),
        "provider default" | "auto" | "default" | "(set in the command)"
    ) {
        return true;
    }
    // `sonnet` is the model `claude-sonnet-5-5`; `Claude Sonnet 4.6 (Thinking)` is not Argon.
    c == d || d.contains(&c) || c.contains(&d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGY_OUT: &str = "Fetching available models...\ngemini-4-argon-medium\tGemini 4 Argon (Medium)\nclaude-opus-5-5-high\tClaude Opus 5.5 (High)\ngemini-pro-orchestrator-g1-pro\tOrchestrator (Argon)\nnot a model line\n";

    #[test]
    fn agy_models_output_is_parsed_with_groups() {
        let v = parse_agy_models(AGY_OUT);
        assert_eq!(v.len(), 3, "{v:?}");
        assert_eq!(v[0].id, "gemini-4-argon-medium");
        assert_eq!(v[0].label, "Gemini 4 Argon (Medium)");
        assert_eq!(v[0].group.as_deref(), Some("Gemini 4 Argon"));
        assert_eq!(v[1].group.as_deref(), Some("Claude and GPT models"));
        assert_eq!(v[2].group.as_deref(), Some("Gemini 4 Argon"), "{:?}", v[2]);
    }

    #[test]
    fn the_builtin_list_has_only_real_models_and_no_old_ones() {
        let ids: Vec<&str> = AGY_BUILTIN.iter().map(|(i, _)| *i).collect();
        assert_eq!(ids.len(), 23);
        assert!(ids.contains(&"gemini-4-argon-low"));
        assert!(ids.contains(&"claude-sonnet-5-5-high"));
        assert!(!ids.iter().any(|i| i.contains("4-6") || i.contains("4.6")));
        assert!(!ids.contains(&"gemini-3-pro") && !ids.contains(&"gpt-5.1"));
        // The built-in list agrees with the parsed output of the CLI for the rows both have.
        for o in parse_agy_models(AGY_OUT) {
            assert!(AGY_BUILTIN.iter().any(|(i, l)| *i == o.id && *l == o.label));
        }
        assert_eq!(builtin_models("agy")[0], "claude-sonnet-5-5-medium");
        // Every built-in model maps to a limits group.
        assert!(agy_options().iter().all(|o| o.group.is_some()));
    }

    #[test]
    fn a_custom_list_replaces_the_builtin_one() {
        assert_eq!(effective_models("claude", &[]), builtin_models("claude"));
        let c = vec![" gemini-5-x ".to_owned(), "".to_owned()];
        assert_eq!(effective_models("agy", &c), vec!["gemini-5-x".to_owned()]);
    }

    #[test]
    fn validation_per_provider() {
        assert_eq!(validate_model("claude", "sonnet", &[]).unwrap(), "sonnet");
        assert_eq!(
            validate_model("claude", "claude-haiku-5-5", &[]).unwrap(),
            "claude-haiku-5-5"
        );
        assert!(validate_model("claude", "gemini-4-argon-low", &[]).is_err());
        assert!(validate_model("claude", " ", &[]).is_err());
        // Antigravity: an id, a label from the screen, and a model of the user's list.
        assert_eq!(
            validate_model("agy", "Gemini 4 Argon (Low)", &[]).unwrap(),
            "gemini-4-argon-low"
        );
        assert_eq!(
            validate_model("antigravity", "CLAUDE-OPUS-5-5-HIGH", &[]).unwrap(),
            "claude-opus-5-5-high"
        );
        assert!(validate_model("antigravity", "Claude Sonnet 4.6 (Thinking)", &[]).is_err());
        let custom = vec!["gemini-5-new".to_owned()];
        assert_eq!(
            validate_model("antigravity", "gemini-5-new", &custom).unwrap(),
            "gemini-5-new"
        );
        assert!(validate_model("antigravity", "gemini-4-argon-low", &custom).is_err());
        // Unknown lists: anything non-empty; custom may be empty.
        assert!(validate_model("codex", "gpt-x", &[]).is_ok());
        assert!(validate_model("custom", "", &[]).is_ok());
    }

    #[test]
    fn configured_and_detected_models_are_compared_by_name() {
        assert!(same_model("sonnet", "claude-sonnet-5-5"));
        assert!(same_model("sonnet-5.5", "claude-sonnet-5-5"));
        assert!(same_model("sonnet-5.5", "Sonnet 5.5"));
        assert!(same_model(
            "gemini-4-argon-medium",
            "Gemini 4 Argon (Medium)"
        ));
        assert!(same_model(
            "claude-sonnet-5-5-medium",
            "Claude Sonnet 5.5 (Medium)"
        ));
        assert!(!same_model(
            "Claude Sonnet 4.6 (Thinking)",
            "Gemini 4 Argon (Medium)"
        ));
        assert!(!same_model(
            "gemini-4-argon-medium",
            "Gemini 4 Argon (High)"
        ));
        assert!(!same_model("opus-5.5", "claude-haiku-5-5"));
        // Nothing to compare: not a mismatch.
        assert!(same_model("", "anything"));
        assert!(same_model("provider default", "DeepSeek V4.1 Flash Free"));
        assert!(same_model("auto", "composer-1"));
    }

    #[test]
    fn opencode_models_output_skips_blanks_trims_and_dedupes() {
        let out = "\n  opencode-go/claude-haiku-5-5  \r\n\n  \t \nollama/llama3.2:1b\nopencode-go/claude-haiku-5-5\nollama/llama3.2:1b \nopencode/deepseek-v4.1-flash-free\n\n";
        assert_eq!(
            parse_opencode_models(out),
            vec![
                "opencode-go/claude-haiku-5-5",
                "ollama/llama3.2:1b",
                "opencode/deepseek-v4.1-flash-free",
            ]
        );
        assert!(parse_opencode_models("  \n\t\r\n").is_empty());
    }

    #[test]
    fn opencode_models_output_ignores_banners_and_diagnostics() {
        // M2: an exit-0 banner is not a model; only provider/model identifiers count.
        for banner in [
            "Error: no auth",
            "Loading models...",
            "Update available: v1.2.3",
            "https://opencode.ai/docs",
            "C:/Users/me/.opencode/log",
            "warn/ something went wrong",
            "/leading-slash",
            "trailing/",
            "a//b",
            "\u{1b}[33mwarn/x\u{1b}[0m",
        ] {
            assert!(
                parse_opencode_models(banner).is_empty(),
                "{banner:?} must not become a model"
            );
        }
        let mixed = "Update available: v9\nopencode-go/glm-5\n\u{1b}[2mnote\u{1b}[0m\nopenrouter/anthropic/claude-3.5-sonnet:beta\namazon-bedrock/us.anthropic.claude-v2:0\nError: x/y z\n";
        assert_eq!(
            parse_opencode_models(mixed),
            vec![
                "opencode-go/glm-5",
                "openrouter/anthropic/claude-3.5-sonnet:beta",
                "amazon-bedrock/us.anthropic.claude-v2:0",
            ]
        );
    }

    #[test]
    fn agy_and_gemini_ids_are_validated() {
        let out = "Warning:\tsomething odd\nok-model\tOK Model\nbad id\tBad\n";
        let v = parse_agy_models(out);
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].id, "ok-model");
        let g = parse_gemini_models_json(
            r#"[{"modelId":"auto"},{"modelId":"Error: x"},{"id":"gemini-2.5-pro"}]"#,
        );
        assert_eq!(g, vec!["auto", "gemini-2.5-pro"]);
    }

    #[test]
    fn effective_models_with_live_prefers_custom_then_live_then_builtin() {
        let live = vec![
            "opencode-go/claude-haiku-5-5".to_owned(),
            "ollama/llama3.2:1b".to_owned(),
        ];
        let custom = vec![" my/custom ".to_owned(), "".to_owned()];
        assert_eq!(
            effective_models_with_live("opencode", &custom, &live),
            vec!["my/custom".to_owned()]
        );
        assert_eq!(effective_models_with_live("opencode", &[], &live), live);
        assert_eq!(
            effective_models_with_live("opencode", &[], &[]),
            vec!["provider default".to_owned()]
        );
    }

    #[test]
    fn opencode_go_canonical_builtin_and_filter_split() {
        for alias in ["opencode-go", "opencode_go", "opencode go", " OpenCode-Go "] {
            assert_eq!(builtin_models(alias), vec!["provider default".to_owned()]);
        }

        let live = vec![
            "opencode-go/claude-haiku-5-5".to_owned(),
            "opencode/claude-sonnet-5-5".to_owned(),
            "OpenCode-Go/gemini-4-argon".to_owned(),
            "ollama/llama3.2:1b".to_owned(),
        ];

        assert_eq!(
            filter_opencode_models("opencode-go", &live),
            vec![
                "opencode-go/claude-haiku-5-5".to_owned(),
                "OpenCode-Go/gemini-4-argon".to_owned(),
            ]
        );
        assert_eq!(
            filter_opencode_models("opencode_go", &live),
            vec![
                "opencode-go/claude-haiku-5-5".to_owned(),
                "OpenCode-Go/gemini-4-argon".to_owned(),
            ]
        );
        assert_eq!(
            filter_opencode_models("opencode", &live),
            vec![
                "opencode/claude-sonnet-5-5".to_owned(),
                "ollama/llama3.2:1b".to_owned(),
            ]
        );
        // Other providers pass through unchanged.
        assert_eq!(filter_opencode_models("claude", &live), live);
    }

    #[test]
    fn parse_codex_models_cache_filters_hidden_and_sorts_by_priority() {
        let raw = r#"{
            "models": [
                { "slug": "gpt-reserve", "visibility": "hide", "priority": 1 },
                { "slug": "gpt-5.6-luna", "visibility": "list", "priority": 4 },
                { "slug": "gpt-6-luna", "visibility": "list", "priority": 2 },
                { "slug": "gpt-5.6-terra", "visibility": "list", "priority": 3 },
                { "slug": "gpt-6-luna", "visibility": "list", "priority": 9 },
                { "slug": "codex-auto-review", "visibility": "hide", "priority": 5 }
            ]
        }"#;
        assert_eq!(
            parse_codex_models_cache(raw),
            vec![
                "gpt-6-luna".to_owned(),
                "gpt-5.6-terra".to_owned(),
                "gpt-5.6-luna".to_owned(),
            ]
        );
        assert!(parse_codex_models_cache("not json").is_empty());
        assert!(parse_codex_models_cache("{}").is_empty());
    }

    #[test]
    fn parse_codex_config_default_model_handles_quotes_comments_and_sections() {
        assert_eq!(
            parse_codex_config_default_model(
                "\u{feff}# top comment\nmodel = \"gpt-6-luna\" # inline\n"
            ),
            Some("gpt-6-luna".to_owned())
        );
        assert_eq!(
            parse_codex_config_default_model(
                "model_reasoning_effort = \"high\"\nmodel = 'gpt-6.3-astra' # trailing\n"
            ),
            Some("gpt-6.3-astra".to_owned())
        );
        assert_eq!(
            parse_codex_config_default_model("model = \"gpt-6-luna#tag\" # comment\n"),
            Some("gpt-6-luna#tag".to_owned())
        );
        // Handles CRLF line endings and `[[array_table]]` headers cleanly.
        assert_eq!(
            parse_codex_config_default_model(
                "\u{feff}# top comment\r\nmodel = \"gpt-6-luna\" # inline\r\n"
            ),
            Some("gpt-6-luna".to_owned())
        );
        assert_eq!(
            parse_codex_config_default_model(
                "model_reasoning_effort = \"high\"\r\nmodel = 'gpt-6.3-astra'\r\n"
            ),
            Some("gpt-6.3-astra".to_owned())
        );
        assert_eq!(
            parse_codex_config_default_model(
                "[[model_providers]]\r\nmodel = \"gpt-5.1-codex\"\r\n"
            ),
            None
        );
        assert_eq!(
            parse_codex_config_default_model(
                "model = \"gpt-6.3-astra\"\r\n[[mcp_servers]]\r\nmodel = \"other\"\r\n"
            ),
            Some("gpt-6.3-astra".to_owned())
        );
        // Ignores `model =` inside `[section]` tables.
        assert_eq!(
            parse_codex_config_default_model(
                "[projects.\"D:\\\\Repo\"]\nmodel = \"gpt-5.1-codex\"\n"
            ),
            None
        );
        assert_eq!(
            parse_codex_config_default_model(
                "# model = \"commented-out\"\n[profiles.fast]\nmodel = \"gpt-6-luna\"\n"
            ),
            None
        );
        // Empty or invalid trailing text is rejected.
        assert_eq!(parse_codex_config_default_model("model = \"\"\n"), None);
        assert_eq!(parse_codex_config_default_model("model = \"   \"\n"), None);
        assert_eq!(
            parse_codex_config_default_model("model = \"gpt-6-luna\" bogus\n"),
            None
        );
    }

    #[test]
    fn resolve_codex_default_model_prefers_valid_config_else_live_else_builtin() {
        let live = vec!["gpt-6.3-astra".to_owned(), "gpt-6-luna".to_owned()];

        // Config default present in live (case-insensitive) -> uses live casing.
        assert_eq!(
            resolve_codex_default_model(&live, Some("  GPT-6-LUNA ")),
            "gpt-6-luna"
        );
        // Missing or blank config default -> picks top live model.
        assert_eq!(resolve_codex_default_model(&live, None), "gpt-6.3-astra");
        assert_eq!(
            resolve_codex_default_model(&live, Some("   ")),
            "gpt-6.3-astra"
        );
        // Retired/obsolete config default not in non-empty live -> falls back to top live model.
        assert_eq!(
            resolve_codex_default_model(&live, Some("gpt-4-retired")),
            "gpt-6.3-astra"
        );
        // Empty live list: keeps non-empty config default, else built-in fallback.
        assert_eq!(
            resolve_codex_default_model(&[], Some(" gpt-6-luna ")),
            "gpt-6-luna"
        );
        assert_eq!(resolve_codex_default_model(&[], None), "gpt-5.1-codex");
    }

    #[test]
    fn gemini_models_json_skips_banner_and_dedupes() {
        let out = "Loaded cached credentials.\n[\n {\"modelId\":\"auto\",\"name\":\"Auto\"},\n {\"id\":\"gemini-2.5-pro\"},\n {\"modelId\":\"auto\"},\n {\"name\":\"x\"}\n]";
        assert_eq!(
            parse_gemini_models_json(out),
            vec!["auto", "gemini-2.5-pro"]
        );
        assert!(parse_gemini_models_json("no json here").is_empty());
        assert!(parse_gemini_models_json("[ broken").is_empty());
    }

    #[test]
    fn live_models_keep_last_good_list_and_count_new() {
        let l = LiveModels::default();
        assert!(l.get("agy").is_empty());
        l.set("agy", vec!["a".into(), "b".into()]);
        l.set("antigravity", vec![]);
        assert_eq!(l.get("antigravity"), vec!["a", "b"]);
        let prev = vec!["A".to_owned(), "b".to_owned()];
        let next = vec!["a".to_owned(), "c".to_owned(), "d".to_owned()];
        assert_eq!(count_new_models(&prev, &next), 2);
    }
}

#[cfg(test)]
mod claude_cache_tests {
    use super::*;

    #[test]
    fn known_models_from_cache() {
        let fixture = r#"{"additionalModelCostsCache":{"claude-fable-5":{},"claude-fable-5-1":{},"claude-fable-5-2":{},"claude-haiku-4-5-20251001":{},"claude-haiku-5-5":{},"claude-opus-4-5-20251101":{},"claude-opus-4-6":{},"claude-opus-4-7":{},"claude-opus-4-8":{},"claude-opus-5":{},"claude-opus-5-5":{},"claude-opus-5-6":{},"claude-sonnet-4-6":{},"claude-sonnet-5":{},"claude-sonnet-5-5":{},"claude-sonnet-5-6":{},"unrelated":{}},"additionalModelOptionsCache":[{"value":"claude-opus-5-6"}],"modelAccessCache":{"claude-sonnet-5-6":true},"other":{"claude-opus-99-99":{}}}"#;
        let models = parse_claude_known_models(fixture);
        assert_eq!(models.len(), 16);
        assert_eq!(&models[..3], ["opus-5.6", "opus-5.5", "opus-5"]);
        assert!(models.contains(&"sonnet-5.6".into()));
        assert!(models.contains(&"claude-haiku-4-5-20251001".into()));
        assert!(parse_claude_known_models("{").is_empty());
        assert!(parse_claude_known_models("{}").is_empty());
    }
}
