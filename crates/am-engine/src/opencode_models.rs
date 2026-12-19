//! Live OpenCode model discovery and caching (`opencode models`).
//!
//! Runs `<command> models` with a timeout and API key env vars removed (via
//! `provider_login::run_stdout`), parses the output with `am_core::models::parse_opencode_models`,
//! and caches the result so `ProviderRegistry::infos`, `Engine` skip-permissions seeding, and the
//! UI pickers share the live list while keeping the user's custom models and falling back to
//! `"provider default"` on failure.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const CACHE_TTL: Duration = Duration::from_secs(600);
const MODELS_TIMEOUT: Duration = Duration::from_secs(20);

/// Cached live OpenCode model lists, keyed by the configured launch command.
#[derive(Default)]
pub struct OpenCodeModelCache {
    map: Mutex<HashMap<String, (Instant, Vec<String>)>>,
}

/// True when `provider` (or an alias) is `opencode` or `opencode-go`.
pub fn is_opencode_provider(provider: &str) -> bool {
    matches!(
        crate::provider_screen::canonical(provider).as_str(),
        "opencode" | "opencode-go"
    )
}

fn cache_key(command: &str) -> String {
    let t = command.trim();
    if t.is_empty() {
        "opencode".to_owned()
    } else {
        t.to_owned()
    }
}

impl OpenCodeModelCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cached models still within [`CACHE_TTL`], if any.
    pub fn peek(&self, command: &str, now: Instant) -> Option<Vec<String>> {
        let key = cache_key(command);
        let map = self.map.lock().unwrap();
        let (at, models) = map.get(&key)?;
        (now.duration_since(*at) < CACHE_TTL && !models.is_empty()).then(|| models.clone())
    }

    /// Store a non-empty list; an empty list removes any cached entry.
    pub fn put(&self, command: &str, now: Instant, models: Vec<String>) {
        let key = cache_key(command);
        let mut map = self.map.lock().unwrap();
        if models.is_empty() {
            map.remove(&key);
        } else {
            map.insert(key, (now, models));
        }
    }

    /// Forget cached models for `command`.
    pub fn invalidate(&self, command: &str) {
        self.map.lock().unwrap().remove(&cache_key(command));
    }

    /// Return cached models or run `fetch(command)` and cache the parsed non-empty result.
    /// When `force` is true, bypasses the cache; on failure or empty output, clears the cached
    /// entry for `command` and returns `None` so callers fall back to `"provider default"`.
    pub fn get_or_fetch_with(
        &self,
        command: &str,
        force: bool,
        now: Instant,
        fetch: impl FnOnce(&str) -> Option<String>,
    ) -> Option<Vec<String>> {
        let key = cache_key(command);
        if !force {
            if let Some(cached) = self.peek(&key, now) {
                return Some(cached);
            }
        }
        let parsed = fetch(&key)
            .map(|out| am_core::models::parse_opencode_models(&out))
            .unwrap_or_default();
        if parsed.is_empty() {
            self.invalidate(&key);
            None
        } else {
            self.put(&key, now, parsed.clone());
            Some(parsed)
        }
    }

    /// Effective model list for `provider`: custom models first (unfiltered), else filtered live
    /// OpenCode models from the shared command cache when `provider` is OpenCode / OpenCode Go,
    /// else `am_core::models::builtin_models`.
    pub fn effective_models(
        &self,
        provider: &str,
        command: &str,
        custom: &[String],
        now: Instant,
    ) -> Vec<String> {
        if is_opencode_provider(provider) {
            let live = self.peek(command, now).unwrap_or_default();
            let filtered = am_core::models::filter_opencode_models(provider, &live);
            am_core::models::effective_models_with_live(provider, custom, &filtered)
        } else if crate::provider_screen::canonical(provider) == "codex" {
            let live = am_core::models::read_codex_cached_models();
            am_core::models::effective_models_with_live(provider, custom, &live)
        } else {
            am_core::models::effective_models(provider, custom)
        }
    }
}

fn global_cache() -> &'static OpenCodeModelCache {
    static CACHE: OnceLock<OpenCodeModelCache> = OnceLock::new();
    CACHE.get_or_init(OpenCodeModelCache::new)
}

/// Fetch live models from `<command> models` (with timeout and API keys stripped) or return the
/// cached list when fresh and `!force`.
pub fn get_or_fetch(command: &str, force: bool) -> Option<Vec<String>> {
    global_cache().get_or_fetch_with(command, force, Instant::now(), |cmd| {
        crate::provider_login::run_stdout(cmd, &["models"], MODELS_TIMEOUT)
    })
}

/// Drop cached models for `command` (for example when the CLI is not installed).
pub fn invalidate(command: &str) {
    global_cache().invalidate(command);
}

/// Cached models for `command`, if fresh.
pub fn cached(command: &str) -> Option<Vec<String>> {
    global_cache().peek(command, Instant::now())
}

/// Effective model list for `provider`, using cached live OpenCode models when available and
/// falling back to `am_core::models::builtin_models` (`"provider default"`). Custom models win.
pub fn effective_models(provider: &str, command: &str, custom: &[String]) -> Vec<String> {
    global_cache().effective_models(provider, command, custom, Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn cache_holds_until_ttl_and_force_refreshes() {
        let c = OpenCodeModelCache::new();
        let t0 = Instant::now();
        let runs = AtomicUsize::new(0);

        let first = c
            .get_or_fetch_with("opencode", false, t0, |_| {
                runs.fetch_add(1, Ordering::SeqCst);
                Some("opencode-go/claude-haiku-5-5\nollama/llama3.2:1b\n".into())
            })
            .unwrap();
        assert_eq!(
            first,
            vec!["opencode-go/claude-haiku-5-5", "ollama/llama3.2:1b"]
        );
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // Within TTL: cached value returned without running fetch.
        let hit = c
            .get_or_fetch_with("opencode", false, t0 + Duration::from_secs(599), |_| {
                runs.fetch_add(1, Ordering::SeqCst);
                Some("should-not-run".into())
            })
            .unwrap();
        assert_eq!(hit, first);
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // Past TTL: re-fetches.
        let expired = c
            .get_or_fetch_with("opencode", false, t0 + Duration::from_secs(601), |_| {
                runs.fetch_add(1, Ordering::SeqCst);
                Some("opencode/beam-free\n".into())
            })
            .unwrap();
        assert_eq!(expired, vec!["opencode/beam-free"]);
        assert_eq!(runs.load(Ordering::SeqCst), 2);

        // Force: re-fetches inside TTL.
        let forced = c
            .get_or_fetch_with("opencode", true, t0 + Duration::from_secs(602), |_| {
                runs.fetch_add(1, Ordering::SeqCst);
                Some("ollama/qwen3.5:2b\n".into())
            })
            .unwrap();
        assert_eq!(forced, vec!["ollama/qwen3.5:2b"]);
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn failure_or_empty_output_falls_back_and_invalidates_stale_entry() {
        let c = OpenCodeModelCache::new();
        let t0 = Instant::now();
        c.put("opencode", t0, vec!["opencode/beam-free".into()]);
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], t0),
            vec!["opencode/beam-free"]
        );

        // Failure on refresh clears cache and falls back to provider default.
        assert!(c
            .get_or_fetch_with("opencode", true, t0, |_| None)
            .is_none());
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], t0),
            vec!["provider default"]
        );

        // Empty output also clears cache and falls back to provider default.
        c.put("opencode", t0, vec!["opencode/beam-free".into()]);
        assert!(c
            .get_or_fetch_with("opencode", true, t0, |_| Some(" \n\n ".into()))
            .is_none());
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], t0),
            vec!["provider default"]
        );
    }

    #[test]
    fn custom_models_always_override_live_opencode_models() {
        let c = OpenCodeModelCache::new();
        let t0 = Instant::now();
        c.put(
            "opencode",
            t0,
            vec![
                "opencode-go/claude-haiku-5-5".into(),
                "opencode/claude-sonnet-5-5".into(),
                "ollama/llama3.2:1b".into(),
            ],
        );
        let custom = vec!["my-org/custom-model".into()];
        assert_eq!(
            c.effective_models("opencode", "opencode", &custom, t0),
            vec!["my-org/custom-model"]
        );
        assert_eq!(
            c.effective_models("opencode-go", "opencode", &custom, t0),
            vec!["my-org/custom-model"]
        );
        // Empty custom list uses cached live models, filtered per provider.
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], t0),
            vec!["opencode/claude-sonnet-5-5", "ollama/llama3.2:1b"]
        );
        assert_eq!(
            c.effective_models("opencode-go", "opencode", &[], t0),
            vec!["opencode-go/claude-haiku-5-5"]
        );
    }

    #[test]
    fn shared_cache_serves_split_opencode_and_opencode_go_lists() {
        assert!(is_opencode_provider("opencode"));
        assert!(is_opencode_provider("opencode-go"));
        assert!(is_opencode_provider("opencode_go"));
        assert!(is_opencode_provider("opencode go"));
        assert!(!is_opencode_provider("claude"));

        let c = OpenCodeModelCache::new();
        let t0 = Instant::now();
        let runs = AtomicUsize::new(0);
        c.get_or_fetch_with("", false, t0, |_| {
            runs.fetch_add(1, Ordering::SeqCst);
            Some(
                "opencode-go/claude-haiku-5-5\nopencode/deepseek-v4.1-flash-free\nollama/llama3.2:1b\n"
                    .into(),
            )
        });
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // Both providers read from the shared "opencode" command cache without re-fetching.
        assert_eq!(
            c.effective_models("opencode", "", &[], t0),
            vec!["opencode/deepseek-v4.1-flash-free", "ollama/llama3.2:1b"]
        );
        assert_eq!(
            c.effective_models("opencode-go", "opencode", &[], t0),
            vec!["opencode-go/claude-haiku-5-5"]
        );

        // If filtered list is empty for one provider, it falls back to "provider default".
        let c2 = OpenCodeModelCache::new();
        c2.put("opencode", t0, vec!["ollama/llama3.2:1b".into()]);
        assert_eq!(
            c2.effective_models("opencode-go", "opencode", &[], t0),
            vec!["provider default"]
        );
    }

    #[test]
    fn run_stdout_captures_full_output_and_strips_api_keys() {
        let key = "OPENAI_API_KEY";
        let prev = std::env::var_os(key);
        std::env::set_var(key, "sk-should-be-stripped");
        let (cmd, args): (&str, Vec<&str>) = if cfg!(windows) {
            ("cmd /C", vec!["echo m1 & echo m2 & echo %OPENAI_API_KEY%"])
        } else {
            ("sh -c", vec!["echo m1; echo m2; echo \"$OPENAI_API_KEY\""])
        };
        let out = crate::provider_login::run_stdout(cmd, &args, Duration::from_secs(10)).unwrap();
        match prev {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
        assert!(out.contains("m1") && out.contains("m2"), "{out:?}");
        assert!(!out.contains("sk-should-be-stripped"), "{out:?}");
    }

    #[test]
    fn run_stdout_returns_none_on_timeout_and_nonzero_exit() {
        let (cmd, args): (&str, Vec<&str>) = if cfg!(windows) {
            ("cmd /C", vec!["exit 2"])
        } else {
            ("sh -c", vec!["exit 2"])
        };
        assert!(crate::provider_login::run_stdout(cmd, &args, Duration::from_secs(10)).is_none());

        let (hcmd, hargs): (&str, Vec<&str>) = if cfg!(windows) {
            ("cmd /C", vec!["ping -n 30 127.0.0.1"])
        } else {
            ("sh -c", vec!["sleep 30"])
        };
        assert!(
            crate::provider_login::run_stdout(hcmd, &hargs, Duration::from_millis(300)).is_none()
        );
    }
}
