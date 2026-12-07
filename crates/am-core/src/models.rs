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
pub const CLAUDE_BUILTIN: &[&str] = &["opus-5.5", "sonnet-5.5", "haiku-5.5", "fable-5.2"];
const CLAUDE_ALIASES: &[&str] = &["opus", "sonnet", "haiku", "fable", "default"];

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
            if id.is_empty() || id.contains(char::is_whitespace) || label.is_empty() {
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

/// Parse the output of `opencode models`: one model id per line (for example
/// `opencode-go/claude-haiku-5-5`, `ollama/llama3.2:1b`). Blank lines are skipped, lines are
/// trimmed, and duplicates are removed while preserving order.
pub fn parse_opencode_models(out: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for line in out.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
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

/// Path to Codex's `models_cache.json` (`$CODEX_HOME/models_cache.json`, or `~/.codex/models_cache.json`).
pub fn codex_models_cache_path() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()) {
        return Some(std::path::PathBuf::from(dir).join("models_cache.json"));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        std::path::PathBuf::from(home)
            .join(".codex")
            .join("models_cache.json"),
    )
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

/// The list the pickers show: the user's own list when it has entries, else the built-in one.
pub fn effective_models(provider: &str, custom: &[String]) -> Vec<String> {
    effective_models_with_live(provider, custom, &[])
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
        assert_eq!(
            effective_models_with_live("opencode", &[], &live),
            live
        );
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
}
