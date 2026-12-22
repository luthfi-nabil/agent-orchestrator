//! "Refresh models" (HF-Model-Refresh, AMN-155): force a provider's CLI to list its models now.
//!
//! - Codex (`codex debug models`) and OpenCode / OpenCode Go (`opencode models`) bypass their TTL
//!   caches (HFM-2).
//! - Antigravity (`agy models`, tab separated `id<TAB>label`) and Gemini CLI (`gemini models -o
//!   json`) have live lists too (HFM-3). Their last good list lives in `am_core::models` so the
//!   pickers, the model validation and the skip-permissions seeding see it.
//! - Claude Code reads a snapshot of its own model cache in ~/.claude.json.
//! - Cursor has no list command: [`RefreshOutcome::BuiltIn`].
//! - A failure keeps the previous list and says why (HFM-4).
//! - The last good lists are saved in `<data dir>/model-lists.json` and loaded at the next start
//!   (HFM-8). Codex also keeps `~/.codex/models_cache.json` by itself.
//!
//! CLI list commands run without a model turn, with a timeout, a hidden console and
//! the API key variables removed (`provider_login::run_stdout_result`). Callers run it off the UI
//! thread.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LIST_TIMEOUT: Duration = Duration::from_secs(20);

/// Result of one refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// The CLI printed a list: the models of this provider and how many were not in the old list.
    Ok {
        models: Vec<String>,
        new_count: usize,
    },
    /// The command failed; the previous list is kept. The reason is one line.
    Failed(String),
    /// The CLI has no model list command: the built-in list stays.
    BuiltIn,
}

/// True when `provider` has a supported model list source.
pub fn supports_refresh(provider: &str) -> bool {
    matches!(
        crate::provider_screen::canonical(provider).as_str(),
        "codex" | "opencode" | "opencode-go" | "antigravity" | "gemini" | "claude"
    )
}

/// Read the provider's current model list. `previous` is the list the screen shows (for the "M new"
/// count). Saves the new list to `model-lists.json` and updates the live caches.
pub fn refresh(provider: &str, command: &str, previous: &[String]) -> RefreshOutcome {
    let path = am_core::appstate::data_dir().join(STORE_FILE);
    refresh_with(
        provider,
        command,
        previous,
        &|cmd, args| {
            if crate::provider_screen::canonical(provider) == "claude" {
                let home = std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .ok_or("Claude Code cache home directory unavailable")?;
                am_core::models::read_claude_known_models(&PathBuf::from(home).join(".claude.json"))
            } else {
                crate::provider_login::run_stdout_result(cmd, args, LIST_TIMEOUT)
            }
        },
        Some(&path),
        true,
    )
}

type Fetch<'a> = &'a dyn Fn(&str, &[&str]) -> Result<String, String>;

/// [`refresh`] with the command runner and the store path given (tests use fixtures).
/// `publish_live` also sets the process-wide live list of Antigravity / Gemini / Claude Code (tests pass false:
/// that list is shared by every test of the process).
pub fn refresh_with(
    provider: &str,
    command: &str,
    previous: &[String],
    fetch: Fetch<'_>,
    store: Option<&Path>,
    publish_live: bool,
) -> RefreshOutcome {
    let canon = crate::provider_screen::canonical(provider);
    static OPENCODE_REFRESH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _opencode_guard = matches!(canon.as_str(), "opencode" | "opencode-go").then(|| {
        OPENCODE_REFRESH_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    });
    let cmd = if command.trim().is_empty() {
        match canon.as_str() {
            "antigravity" => "agy",
            "opencode-go" => "opencode",
            other => other,
        }
        .to_owned()
    } else {
        command.trim().to_owned()
    };
    let (models, raw_for_store) = match canon.as_str() {
        "claude" => match fetch(&cmd, &[]) {
            Ok(out) => {
                let m = am_core::models::parse_claude_known_models(&out);
                if m.is_empty() {
                    return fail("Claude Code cache is empty or invalid");
                }
                if publish_live {
                    am_core::models::set_live_models("claude", m.clone());
                }
                (m.clone(), m)
            }
            Err(e) => return fail(&e),
        },
        "codex" => match fetch(&cmd, &["debug", "models"]) {
            Ok(out) => {
                let m = am_core::models::parse_codex_models_cache(&out);
                if m.is_empty() {
                    return fail("the command printed no models");
                }
                crate::codex_models::store_live(&cmd, m.clone());
                (m.clone(), m)
            }
            Err(e) => return fail(&e),
        },
        "opencode" | "opencode-go" => match fetch(&cmd, &["models"]) {
            Ok(out) => {
                // M2: only validated `provider/model` ids count; nothing is published or saved
                // until the requested provider's subset is known to be non-empty.
                let all = am_core::models::parse_opencode_models(&out);
                if all.is_empty() {
                    return fail("the command printed no models");
                }
                let mine = am_core::models::filter_opencode_models(&canon, &all);
                if mine.is_empty() {
                    return fail(&format!("the list has no {canon} models"));
                }
                // Both OpenCode providers share one list. A partial answer (only one side)
                // keeps the sibling's last good entries instead of wiping them.
                let sibling = if canon == "opencode-go" {
                    "opencode"
                } else {
                    "opencode-go"
                };
                let whole = if am_core::models::filter_opencode_models(sibling, &all).is_empty() {
                    let prior = crate::opencode_models::last_good(&cmd)
                        .or_else(|| store.map(|p| saved_list_for(p, "opencode", &cmd)))
                        .unwrap_or_default();
                    let mut merged = all.clone();
                    for m in am_core::models::filter_opencode_models(sibling, &prior) {
                        if !merged.contains(&m) {
                            merged.push(m);
                        }
                    }
                    merged
                } else {
                    all
                };
                crate::opencode_models::store_live(&cmd, whole.clone());
                (mine, whole)
            }
            Err(e) => return fail(&e),
        },
        "antigravity" => match fetch(&cmd, &["models"]) {
            Ok(out) => {
                let m: Vec<String> = am_core::models::parse_agy_models(&out)
                    .into_iter()
                    .map(|o| o.id)
                    .collect();
                if m.is_empty() {
                    return fail("the command printed no models");
                }
                if publish_live {
                    am_core::models::set_live_models("antigravity", m.clone());
                }
                (m.clone(), m)
            }
            Err(e) => return fail(&e),
        },
        "gemini" => match fetch(&cmd, &["models", "-o", "json"]) {
            Ok(out) => {
                let m = am_core::models::parse_gemini_models_json(&out);
                if m.is_empty() {
                    return fail("the command printed no models");
                }
                if publish_live {
                    am_core::models::set_live_models("gemini", m.clone());
                }
                (m.clone(), m)
            }
            Err(e) => return fail(&e),
        },
        _ => return RefreshOutcome::BuiltIn,
    };
    if let Some(p) = store {
        save_list(p, &store_key(&canon, &cmd), &raw_for_store);
    }
    let new_count = am_core::models::count_new_models(previous, &models);
    RefreshOutcome::Ok { models, new_count }
}

fn fail(reason: &str) -> RefreshOutcome {
    RefreshOutcome::Failed(reason.trim().to_owned())
}

// ---- the saved lists (HFM-8) -----------------------------------------------------------------

/// File name inside the app data dir.
pub const STORE_FILE: &str = "model-lists.json";

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Store {
    #[serde(default)]
    lists: BTreeMap<String, Entry>,
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
struct Entry {
    #[serde(default)]
    models: Vec<String>,
    #[serde(default, rename = "refreshedAt")]
    refreshed_at: String,
}

fn load_store(path: &Path) -> Store {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Key of a saved list. Codex and OpenCode lists depend on the configured command, so a custom
/// command gets its own entry named by a hash of the command text (never the text itself: a
/// command line can carry a token). The default command keeps the plain provider key.
fn store_key(canon: &str, command: &str) -> String {
    let base = if canon == "opencode-go" {
        "opencode"
    } else {
        canon
    };
    if !matches!(base, "codex" | "opencode") {
        return base.to_owned();
    }
    let t = command.trim();
    if t.is_empty() || t == base {
        return base.to_owned();
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in t.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{base}@{h:016x}")
}

// The initializer is already `const`; clippy 1.89 still reports it for this macro form, so the
// allow sits on a module (an attribute on the macro call itself is ignored).
#[allow(clippy::missing_const_for_thread_local)]
mod save_error {
    thread_local! {
        static LAST: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }
    pub fn set(v: Option<String>) {
        LAST.with(|g| *g.borrow_mut() = v);
    }
    pub fn take() -> Option<String> {
        LAST.with(|g| g.borrow_mut().take())
    }
}

/// The reason the last save of `model-lists.json` failed, if it did; reading clears it. The
/// refresh itself worked, but the list will not survive a restart.
pub fn take_save_error() -> Option<String> {
    save_error::take()
}

fn save_list(path: &Path, key: &str, models: &[String]) {
    static STORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store(path);
    store.lists.insert(
        key.to_owned(),
        Entry {
            models: models.to_vec(),
            refreshed_at: chrono::Utc::now().to_rfc3339(),
        },
    );
    let result = am_core::fsutil::atomic_write_json(path, &store);
    save_error::set(
        result
            .err()
            .map(|e| format!("could not save the model list ({e})")),
    );
}

/// The saved list of `provider` for its default command (`opencode-go` reads the shared
/// `opencode` list), if any.
pub fn saved_list(path: &Path, provider: &str) -> Vec<String> {
    saved_list_for(path, provider, "")
}

/// The saved list of `provider` for the configured launch `command`.
pub fn saved_list_for(path: &Path, provider: &str, command: &str) -> Vec<String> {
    let canon = crate::provider_screen::canonical(provider);
    load_store(path)
        .lists
        .get(&store_key(&canon, command))
        .map(|e| e.models.clone())
        .unwrap_or_default()
}

/// Load the saved lists into the live caches at start (HFM-8). Antigravity, Gemini and Claude Code lists come
/// back for good; Codex and OpenCode lists are primed for the default commands.
pub fn prime_from_store() {
    prime_from(&am_core::appstate::data_dir().join(STORE_FILE));
}

/// Like [`prime_from_store`], for the commands the user configured (M3).
pub fn prime_from_store_for(commands: &[(&str, &str)]) {
    prime_for_commands(&am_core::appstate::data_dir().join(STORE_FILE), commands);
}

/// [`prime_from_store`] for a given file.
pub fn prime_from(path: &Path) {
    prime_for_commands(path, &[]);
}

/// Restore the saved lists; `commands` are `(provider, launch command)` pairs of Codex and
/// OpenCode. The default commands are always restored. A restored list never replaces one already
/// known in this process.
pub fn prime_for_commands(path: &Path, commands: &[(&str, &str)]) {
    for key in ["antigravity", "gemini", "claude"] {
        let saved = saved_list(path, key);
        if !saved.is_empty() && am_core::models::live_models(key).is_empty() {
            am_core::models::set_live_models(key, saved);
        }
    }
    let mut pairs: Vec<(&str, &str)> = vec![("codex", "codex"), ("opencode", "opencode")];
    pairs.extend_from_slice(commands);
    for (provider, command) in pairs {
        let canon = crate::provider_screen::canonical(provider);
        let saved = saved_list_for(path, &canon, command);
        if saved.is_empty() {
            continue;
        }
        let cmd = if command.trim().is_empty() {
            if canon == "codex" {
                "codex"
            } else {
                "opencode"
            }
        } else {
            command.trim()
        };
        match canon.as_str() {
            "codex" => crate::codex_models::restore(cmd, saved),
            "opencode" | "opencode-go" => crate::opencode_models::restore(cmd, saved),
            _ => {}
        }
    }
}

/// Store location under `dir` (tests).
pub fn store_path_in(dir: &Path) -> PathBuf {
    dir.join(STORE_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-hfm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const AGY_OUT: &str = "Fetching available models...\n\
        gemini-4-neon-high\tGemini Neon (High)\n\
        claude-opus-5-5-low\tClaude Opus 5.5 (Low)\n";

    #[test]
    fn supports_only_providers_with_a_list_command() {
        for p in [
            "codex",
            "opencode",
            "opencode-go",
            "agy",
            "antigravity",
            "gemini",
            "claude",
        ] {
            assert!(supports_refresh(p), "{p}");
        }
        for p in ["cursor", "custom"] {
            assert!(!supports_refresh(p), "{p}");
        }
        let r = refresh_with(
            "cursor",
            "cursor",
            &[],
            &|_, _| panic!("no call"),
            None,
            false,
        );
        assert_eq!(r, RefreshOutcome::BuiltIn);
    }

    #[test]
    fn claude_cache_refresh_is_read_only_and_persisted() {
        let dir = tmp("claude");
        let cache = dir.join(".claude.json");
        let store = store_path_in(&dir);
        let fixture =
            r#"{"additionalModelCostsCache":{"claude-opus-5-6":{},"claude-sonnet-5-6":{}}}"#;
        std::fs::write(&cache, fixture).unwrap();
        let fetch = |_: &str, _: &[&str]| am_core::models::read_claude_known_models(&cache);
        let outcome = refresh_with("claude", "claude", &[], &fetch, Some(&store), false);
        assert_eq!(
            outcome,
            RefreshOutcome::Ok {
                models: vec!["opus-5.6".into(), "sonnet-5.6".into()],
                new_count: 2,
            }
        );
        assert_eq!(std::fs::read_to_string(&cache).unwrap(), fixture);
        assert_eq!(saved_list(&store, "claude"), vec!["opus-5.6", "sonnet-5.6"]);
        std::fs::remove_file(&cache).unwrap();
        assert!(matches!(
            refresh_with("claude", "claude", &[], &fetch, Some(&store), false),
            RefreshOutcome::Failed(_)
        ));
        assert_eq!(saved_list(&store, "claude"), vec!["opus-5.6", "sonnet-5.6"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hfm3_antigravity_parses_agy_models_and_counts_new() {
        let calls = RefCell::new(Vec::<String>::new());
        let prev = vec!["gemini-4-neon-high".to_owned()];
        let r = refresh_with(
            "antigravity",
            "agy",
            &prev,
            &|c, a| {
                calls.borrow_mut().push(format!("{c} {}", a.join(" ")));
                Ok(AGY_OUT.to_owned())
            },
            None,
            false,
        );
        assert_eq!(
            r,
            RefreshOutcome::Ok {
                models: vec!["gemini-4-neon-high".into(), "claude-opus-5-5-low".into()],
                new_count: 1
            }
        );
        assert_eq!(calls.borrow().as_slice(), ["agy models"]);
        // Quota groups come from the model id, as for the built-in list.
        let opts = am_core::models::parse_agy_models(AGY_OUT);
        assert!(opts.iter().all(|o| o.group.is_some()));
    }

    #[test]
    fn hfm4_failure_keeps_previous_list_and_reports_reason() {
        let dir = tmp("fail");
        let store = store_path_in(&dir);
        // A good refresh first, then a failing one.
        let ok = refresh_with(
            "gemini",
            "gemini",
            &[],
            &|_, a| {
                assert_eq!(a, ["models", "-o", "json"]);
                Ok("Loaded cached credentials.\n[{\"modelId\":\"auto\"},{\"modelId\":\"gemini-2.5-pro\"}]".into())
            },
            Some(&store),
            false,
        );
        assert!(matches!(ok, RefreshOutcome::Ok { new_count: 2, .. }));
        let bad = refresh_with(
            "gemini",
            "gemini",
            &["auto".into()],
            &|_, _| Err("timed out after 20s".into()),
            Some(&store),
            false,
        );
        assert_eq!(bad, RefreshOutcome::Failed("timed out after 20s".into()));
        assert_eq!(saved_list(&store, "gemini"), vec!["auto", "gemini-2.5-pro"]);
        // Empty output is a failure too.
        let empty = refresh_with(
            "antigravity",
            "agy",
            &[],
            &|_, _| Ok("  \n".into()),
            None,
            false,
        );
        assert!(matches!(empty, RefreshOutcome::Failed(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hfm2_codex_and_opencode_force_run_the_command_every_time() {
        let n = RefCell::new(0);
        let fetch = |_: &str, a: &[&str]| {
            *n.borrow_mut() += 1;
            Ok(if a[0] == "debug" {
                "{\"models\":[{\"slug\":\"gpt-hfm-test\",\"priority\":1}]}".to_owned()
            } else {
                "opencode-go/hfm-go\nopencode/hfm-free\n".to_owned()
            })
        };
        for _ in 0..2 {
            let r = refresh_with("codex", "codex-hfm", &[], &fetch, None, false);
            assert_eq!(
                r,
                RefreshOutcome::Ok {
                    models: vec!["gpt-hfm-test".into()],
                    new_count: 1
                }
            );
        }
        assert_eq!(*n.borrow(), 2, "the second call must not hit the TTL cache");
        assert_eq!(
            crate::codex_models::cached("codex-hfm").unwrap(),
            vec!["gpt-hfm-test"]
        );
        let go = refresh_with("opencode-go", "opencode-hfm", &[], &fetch, None, false);
        assert_eq!(
            go,
            RefreshOutcome::Ok {
                models: vec!["opencode-go/hfm-go".into()],
                new_count: 1
            }
        );
        let oc = refresh_with("opencode", "opencode-hfm", &[], &fetch, None, false);
        assert_eq!(
            oc,
            RefreshOutcome::Ok {
                models: vec!["opencode/hfm-free".into()],
                new_count: 1
            }
        );
        assert_eq!(*n.borrow(), 4);
    }

    #[test]
    fn hfm8_saved_lists_survive_a_restart() {
        let dir = tmp("restart");
        let store = store_path_in(&dir);
        refresh_with(
            "antigravity",
            "agy",
            &[],
            &|_, _| Ok(AGY_OUT.into()),
            Some(&store),
            false,
        );
        refresh_with(
            "opencode-go",
            "opencode",
            &[],
            &|_, _| Ok("opencode-go/a\nollama/b\n".into()),
            Some(&store),
            false,
        );
        assert_eq!(
            saved_list(&store, "agy"),
            vec!["gemini-4-neon-high", "claude-opus-5-5-low"]
        );
        // The shared OpenCode list is kept whole.
        assert_eq!(
            saved_list(&store, "opencode"),
            vec!["opencode-go/a", "ollama/b"]
        );
        assert_eq!(
            saved_list(&store, "opencode-go"),
            vec!["opencode-go/a", "ollama/b"]
        );
        // A damaged file reads as empty and never panics.
        std::fs::write(&store, "{ not json").unwrap();
        assert!(saved_list(&store, "antigravity").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn partial_opencode_refresh_preserves_sibling_and_failed_refresh_preserves_disk() {
        let dir = tmp("partial-oc");
        let store = store_path_in(&dir);
        let cmd = "custom-oc-fixture";
        crate::opencode_models::restore(cmd, vec!["ollama/old".into(), "opencode-go/old".into()]);
        let run = |p, output: &'static str| {
            refresh_with(p, cmd, &[], &|_, _| Ok(output.into()), Some(&store), false)
        };
        assert!(matches!(
            run("opencode", "Loading models...\nollama/new"),
            RefreshOutcome::Ok { .. }
        ));
        let expected = vec!["ollama/new", "opencode-go/old"];
        assert_eq!(saved_list_for(&store, "opencode", cmd), expected);
        assert!(matches!(
            run("opencode-go", "ollama/wrong"),
            RefreshOutcome::Failed(_)
        ));
        assert!(matches!(
            run("opencode", "Loading models..."),
            RefreshOutcome::Failed(_)
        ));
        assert_eq!(saved_list_for(&store, "opencode-go", cmd), expected);
        assert_eq!(crate::opencode_models::last_good(cmd).unwrap(), expected);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn custom_catalogs_restore_without_cli_cache() {
        let dir = tmp("custom-restore");
        let store = store_path_in(&dir);
        save_list(
            &store,
            &store_key("codex", "custom-codex-fixture"),
            &["gpt-saved".into()],
        );
        save_list(
            &store,
            &store_key("opencode", "custom-opencode-fixture"),
            &["ollama/saved".into()],
        );
        prime_for_commands(
            &store,
            &[
                ("codex", "custom-codex-fixture"),
                ("opencode", "custom-opencode-fixture"),
            ],
        );
        assert_eq!(
            crate::codex_models::last_good("custom-codex-fixture").unwrap(),
            vec!["gpt-saved"]
        );
        assert_eq!(
            crate::opencode_models::last_good("custom-opencode-fixture").unwrap(),
            vec!["ollama/saved"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
