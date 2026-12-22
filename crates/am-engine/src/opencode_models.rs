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

    /// Forget cached models for `command` (an explicit forget; a failed check never does this).
    pub fn invalidate(&self, command: &str) {
        self.map.lock().unwrap().remove(&cache_key(command));
    }

    /// The last good list for `command`, however old (M3): the TTL only decides when to fetch
    /// again, never whether the list is still the best one known.
    pub fn last_good(&self, command: &str) -> Option<Vec<String>> {
        let map = self.map.lock().unwrap();
        map.get(&cache_key(command))
            .map(|(_, models)| models.clone())
            .filter(|m| !m.is_empty())
    }

    /// Put back the list saved by an earlier run (M3). It is already expired, so the next check
    /// fetches again, but it is the list shown until then and after a failed check. A list that
    /// is already known in this process is not replaced.
    pub fn restore(&self, command: &str, models: Vec<String>) {
        if models.is_empty() {
            return;
        }
        let stale = Instant::now()
            .checked_sub(CACHE_TTL + Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        self.map
            .lock()
            .unwrap()
            .entry(cache_key(command))
            .or_insert((stale, models));
    }

    /// Return cached models or run `fetch(command)` and cache the parsed non-empty result.
    /// When `force` is true, bypasses the cache. A failure or empty output keeps the last good
    /// list and returns it (`None` only when there never was one), so callers keep showing it.
    pub fn get_or_fetch_with(
        &self,
        command: &str,
        force: bool,
        now: Instant,
        fetch: impl FnOnce(&str) -> Option<String>,
    ) -> Option<Vec<String>> {
        self.get_or_fetch_tagged(command, force, now, fetch)
            .map(|(models, _)| models)
    }

    /// [`Self::get_or_fetch_with`] that also says whether the list came from a successful run of
    /// the command just now (`true`; worth saving for the next start) or from the cache.
    pub fn get_or_fetch_tagged(
        &self,
        command: &str,
        force: bool,
        now: Instant,
        fetch: impl FnOnce(&str) -> Option<String>,
    ) -> Option<(Vec<String>, bool)> {
        let key = cache_key(command);
        if !force {
            if let Some(cached) = self.peek(&key, now) {
                return Some((cached, false));
            }
        }
        let mut parsed = fetch(&key)
            .map(|out| am_core::models::parse_opencode_models(&out))
            .unwrap_or_default();
        if parsed.is_empty() {
            self.last_good(&key).map(|m| (m, false))
        } else {
            for provider in ["opencode", "opencode-go"] {
                if am_core::models::filter_opencode_models(provider, &parsed).is_empty() {
                    if let Some(prior) = self.last_good(&key) {
                        parsed.extend(am_core::models::filter_opencode_models(provider, &prior));
                    }
                }
            }
            self.put(&key, now, parsed.clone());
            Some((parsed, true))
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
            let _ = now;
            let live = self.last_good(command).unwrap_or_default();
            let filtered = am_core::models::filter_opencode_models(provider, &live);
            am_core::models::effective_models_with_live(provider, custom, &filtered)
        } else if crate::provider_screen::canonical(provider) == "codex" {
            crate::codex_models::effective_models(command, custom)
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
/// cached list when fresh and `!force`. A failed run returns the last good list.
pub fn get_or_fetch(command: &str, force: bool) -> Option<Vec<String>> {
    get_or_fetch_tagged(command, force).map(|(models, _)| models)
}

/// [`get_or_fetch`] plus `true` when the list was just read from the command (M3: save it).
pub fn get_or_fetch_tagged(command: &str, force: bool) -> Option<(Vec<String>, bool)> {
    global_cache().get_or_fetch_tagged(command, force, Instant::now(), |cmd| {
        crate::provider_login::run_stdout(cmd, &["models"], MODELS_TIMEOUT)
    })
}

/// Remember a freshly fetched (unfiltered) list for `command`.
pub fn store_live(command: &str, models: Vec<String>) {
    global_cache().put(command, Instant::now(), models);
}

/// Put back the list a previous run saved for `command` (M3); see [`OpenCodeModelCache::restore`].
pub fn restore(command: &str, models: Vec<String>) {
    global_cache().restore(command, models);
}

/// The last good list for `command`, whatever its age.
pub fn last_good(command: &str) -> Option<Vec<String>> {
    global_cache().last_good(command)
}

/// Forced refresh (HFM-2): runs `<command> models` now, bypassing the TTL cache. On success the
/// cache holds the new unfiltered list; on failure the previous list is kept and the reason
/// returned.
pub fn refresh_forced(command: &str) -> Result<Vec<String>, String> {
    let out = crate::provider_login::run_stdout_result(command, &["models"], MODELS_TIMEOUT)?;
    let models = am_core::models::parse_opencode_models(&out);
    if models.is_empty() {
        return Err("the command printed no models".into());
    }
    store_live(command, models.clone());
    Ok(models)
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
        // M2: the new list has no Go entries, so the last good Go entries are kept beside it.
        assert_eq!(
            expired,
            vec!["opencode/beam-free", "opencode-go/claude-haiku-5-5"]
        );
        assert_eq!(runs.load(Ordering::SeqCst), 2);

        // Force: re-fetches inside TTL.
        let forced = c
            .get_or_fetch_with("opencode", true, t0 + Duration::from_secs(602), |_| {
                runs.fetch_add(1, Ordering::SeqCst);
                Some("ollama/qwen3.5:2b\n".into())
            })
            .unwrap();
        assert_eq!(
            forced,
            vec!["ollama/qwen3.5:2b", "opencode-go/claude-haiku-5-5"]
        );
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn failure_or_empty_output_keeps_the_last_good_list() {
        let c = OpenCodeModelCache::new();
        let t0 = Instant::now();
        // No list was ever known: a failure gives nothing and the row shows the built-in note.
        assert!(c
            .get_or_fetch_with("opencode", true, t0, |_| None)
            .is_none());
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], t0),
            vec!["provider default"]
        );

        c.put("opencode", t0, vec!["opencode/beam-free".into()]);
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], t0),
            vec!["opencode/beam-free"]
        );

        // M3: a failed check keeps the last good list, also after the TTL ran out.
        let late = t0 + CACHE_TTL + Duration::from_secs(30);
        assert_eq!(
            c.get_or_fetch_tagged("opencode", true, late, |_| None),
            Some((vec!["opencode/beam-free".to_owned()], false))
        );
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], late),
            vec!["opencode/beam-free"]
        );

        // A banner-only (or empty) output is a failure too: nothing valid was printed.
        for out in [" \n\n ", "Update available: v9\nLoading...\n"] {
            assert_eq!(
                c.get_or_fetch_tagged("opencode", true, late, |_| Some(out.into())),
                Some((vec!["opencode/beam-free".to_owned()], false)),
                "{out:?}"
            );
        }

        // Only an explicit forget drops it.
        c.invalidate("opencode");
        assert_eq!(
            c.effective_models("opencode", "opencode", &[], late),
            vec!["provider default"]
        );
    }

    #[test]
    fn restore_is_expired_but_shown_and_never_replaces_a_known_list() {
        let c = OpenCodeModelCache::new();
        let t0 = Instant::now();
        c.restore("oc-restore", vec!["ollama/saved".into()]);
        // Expired: the next check fetches; shown meanwhile.
        assert!(c.peek("oc-restore", t0).is_none());
        assert_eq!(c.last_good("oc-restore").unwrap(), vec!["ollama/saved"]);
        assert_eq!(
            c.effective_models("opencode", "oc-restore", &[], t0),
            vec!["ollama/saved"]
        );
        let (m, live) = c
            .get_or_fetch_tagged("oc-restore", false, t0, |_| Some("ollama/fresh\n".into()))
            .unwrap();
        assert_eq!((m, live), (vec!["ollama/fresh".to_owned()], true));
        // A saved list never overwrites a list fetched in this process.
        c.restore("oc-restore", vec!["ollama/older".into()]);
        assert_eq!(c.last_good("oc-restore").unwrap(), vec!["ollama/fresh"]);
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
