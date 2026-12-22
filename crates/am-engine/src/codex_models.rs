//! Live Codex model discovery and caching (`codex debug models` + `~/.codex/models_cache.json`).
//!
//! Runs `<command> debug models` with a timeout and API key env vars removed (via
//! `provider_login::run_stdout`), parses the JSON output with
//! `am_core::models::parse_codex_models_cache`, falls back to
//! `am_core::models::read_codex_cached_models()` when offline or unavailable, and caches non-empty
//! results with a TTL so `ProviderRegistry::infos`, `Engine` skip-permissions seeding, and UI
//! pickers share the live list while keeping user custom models first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

pub const CACHE_TTL: Duration = Duration::from_secs(600);
const MODELS_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileFingerprint {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

#[derive(Clone, Debug)]
struct DiskCache<T> {
    fp: FileFingerprint,
    value: T,
}

/// Cached live Codex model lists, keyed by the configured launch command, plus file-fingerprinted
/// caches for `~/.codex/models_cache.json` and `~/.codex/config.toml` so hot engine ticks never
/// re-read or re-parse unchanged files on disk.
#[derive(Default)]
pub struct CodexModelCache {
    map: Mutex<HashMap<String, (Instant, Vec<String>)>>,
    models_file: Mutex<Option<DiskCache<Vec<String>>>>,
    config_file: Mutex<Option<DiskCache<Option<String>>>>,
}

fn cache_key(command: &str) -> String {
    let t = command.trim();
    if t.is_empty() {
        "codex".to_owned()
    } else {
        t.to_owned()
    }
}

impl CodexModelCache {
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

    pub fn last_good(&self, command: &str) -> Option<Vec<String>> {
        self.map
            .lock()
            .unwrap()
            .get(&cache_key(command))
            .map(|(_, models)| models.clone())
    }

    pub fn restore(&self, command: &str, models: Vec<String>) {
        if !models.is_empty() {
            let stale = Instant::now()
                .checked_sub(CACHE_TTL)
                .unwrap_or_else(Instant::now);
            self.map
                .lock()
                .unwrap()
                .entry(cache_key(command))
                .or_insert((stale, models));
        }
    }

    /// Forget cached models for `command`.
    pub fn invalidate(&self, command: &str) {
        self.map.lock().unwrap().remove(&cache_key(command));
    }

    /// Return cached models or run `fetch(command)` and parse via `parse_codex_models_cache`.
    /// When `force` is true, bypasses the cache. If `fetch` fails or yields empty output, falls
    /// back to the last good list, then `fallback_file()`; returns `None` if neither exists.
    pub fn get_or_fetch_with(
        &self,
        command: &str,
        force: bool,
        now: Instant,
        fetch: impl FnOnce(&str) -> Option<String>,
        fallback_file: impl FnOnce() -> Vec<String>,
    ) -> Option<Vec<String>> {
        let key = cache_key(command);
        if !force {
            if let Some(cached) = self.peek(&key, now) {
                return Some(cached);
            }
        }
        let live = fetch(&key)
            .map(|out| am_core::models::parse_codex_models_cache(&out))
            .unwrap_or_default();
        if !live.is_empty() {
            self.put(&key, now, live.clone());
            return Some(live);
        }
        if let Some(models) = self.last_good(&key) {
            return Some(models);
        }
        let fallback = fallback_file();
        if !fallback.is_empty() {
            self.put(&key, now, fallback.clone());
            return Some(fallback);
        }
        None
    }

    /// Live Codex models from the TTL cache, falling back to `fallback_file()`.
    pub fn live_models(
        &self,
        command: &str,
        now: Instant,
        fallback_file: impl FnOnce() -> Vec<String>,
    ) -> Vec<String> {
        self.peek(command, now)
            .or_else(|| self.last_good(command))
            .unwrap_or_else(fallback_file)
    }

    /// Effective model list for Codex: custom user models first, else live cache, else
    /// `fallback_file()`, else `am_core::models::builtin_models("codex")`.
    pub fn effective_models(
        &self,
        command: &str,
        custom: &[String],
        now: Instant,
        fallback_file: impl FnOnce() -> Vec<String>,
    ) -> Vec<String> {
        let has_custom = custom.iter().any(|m| !m.trim().is_empty());
        if has_custom {
            return am_core::models::effective_models_with_live("codex", custom, &[]);
        }
        let live = self.live_models(command, now, fallback_file);
        am_core::models::effective_models_with_live("codex", custom, &live)
    }

    fn cached_file_value<T: Clone>(
        slot: &Mutex<Option<DiskCache<T>>>,
        path: Option<&Path>,
        empty: impl FnOnce() -> T,
        read_parse: impl FnOnce(&Path) -> T,
    ) -> T {
        let Some(path) = path else {
            *slot.lock().unwrap() = None;
            return empty();
        };
        let Ok(meta) = std::fs::metadata(path) else {
            *slot.lock().unwrap() = None;
            return empty();
        };
        if !meta.is_file() {
            *slot.lock().unwrap() = None;
            return empty();
        }
        let fp = FileFingerprint {
            path: path.to_path_buf(),
            modified: meta.modified().ok(),
            len: meta.len(),
        };
        {
            let guard = slot.lock().unwrap();
            if let Some(cached) = guard.as_ref() {
                if cached.fp == fp {
                    return cached.value.clone();
                }
            }
        }
        // Never hold the cache mutex across disk I/O or JSON/TOML parsing.
        let value = read_parse(path);
        *slot.lock().unwrap() = Some(DiskCache {
            fp,
            value: value.clone(),
        });
        value
    }

    /// Read and parse `models_cache.json`, reusing the previous parse when `(path, modified, len)`
    /// is unchanged.
    pub fn cached_models_file_with(
        &self,
        path: Option<&Path>,
        read_parse: impl FnOnce(&Path) -> Vec<String>,
    ) -> Vec<String> {
        Self::cached_file_value(&self.models_file, path, Vec::new, read_parse)
    }

    /// Read and parse `config.toml` default `model`, reusing the previous parse when
    /// `(path, modified, len)` is unchanged.
    pub fn cached_config_default_with(
        &self,
        path: Option<&Path>,
        read_parse: impl FnOnce(&Path) -> Option<String>,
    ) -> Option<String> {
        Self::cached_file_value(&self.config_file, path, || None, read_parse)
    }

    /// Return cached live models if within [`CACHE_TTL`], else run `fetch(command)` and fall back
    /// to the fingerprinted `cache_path` reader when `fetch` fails or returns empty.
    pub fn get_or_fetch_from_file(
        &self,
        command: &str,
        force: bool,
        now: Instant,
        fetch: impl FnOnce(&str) -> Option<String>,
        cache_path: Option<&Path>,
        read_parse: impl FnOnce(&Path) -> Vec<String>,
    ) -> Option<Vec<String>> {
        self.get_or_fetch_with(command, force, now, fetch, || {
            self.cached_models_file_with(cache_path, read_parse)
        })
    }

    /// Live Codex models from the TTL cache, falling back to the fingerprinted `cache_path`
    /// reader when cold or expired.
    pub fn live_models_from_file(
        &self,
        command: &str,
        now: Instant,
        cache_path: Option<&Path>,
        read_parse: impl FnOnce(&Path) -> Vec<String>,
    ) -> Vec<String> {
        self.live_models(command, now, || {
            self.cached_models_file_with(cache_path, read_parse)
        })
    }
}

fn read_models_file(path: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    am_core::models::parse_codex_models_cache(&raw)
}

fn read_config_default_file(path: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    am_core::models::parse_codex_config_default_model(&raw)
}

fn global_cache() -> &'static CodexModelCache {
    static CACHE: OnceLock<CodexModelCache> = OnceLock::new();
    CACHE.get_or_init(CodexModelCache::new)
}

/// Fingerprinted read of `~/.codex/models_cache.json` (never re-parses when unchanged).
pub fn read_cached_models_file() -> Vec<String> {
    let path = am_core::models::codex_models_cache_path();
    global_cache().cached_models_file_with(path.as_deref(), read_models_file)
}

/// Fingerprinted read of Codex's top-level `model` in `~/.codex/config.toml`.
pub fn read_default_model() -> Option<String> {
    let path = am_core::models::codex_config_path();
    global_cache().cached_config_default_with(path.as_deref(), read_config_default_file)
}

/// Fetch live models from `<command> debug models` (with timeout and API keys stripped) or return
/// the cached list when fresh and `!force`. Falls back to `~/.codex/models_cache.json` on failure.
pub fn get_or_fetch(command: &str, force: bool) -> Option<Vec<String>> {
    global_cache().get_or_fetch_with(
        command,
        force,
        Instant::now(),
        |cmd| crate::provider_login::run_stdout(cmd, &["debug", "models"], MODELS_TIMEOUT),
        read_cached_models_file,
    )
}

/// Remember a freshly fetched list for `command` (a refresh button result).
pub fn store_live(command: &str, models: Vec<String>) {
    global_cache().put(command, Instant::now(), models);
}

/// Restore a saved catalog without marking it freshly fetched.
pub fn restore(command: &str, models: Vec<String>) {
    global_cache().restore(command, models);
}

/// Last successful catalog, including expired entries.
pub fn last_good(command: &str) -> Option<Vec<String>> {
    global_cache().last_good(command)
}

/// Forced refresh (HFM-2): runs `<command> debug models` now, bypassing the TTL cache. On success
/// the cache holds the new list; on failure the previous list is kept and the reason returned.
pub fn refresh_forced(command: &str) -> Result<Vec<String>, String> {
    let out =
        crate::provider_login::run_stdout_result(command, &["debug", "models"], MODELS_TIMEOUT)?;
    let models = am_core::models::parse_codex_models_cache(&out);
    if models.is_empty() {
        return Err("the command printed no models".into());
    }
    store_live(command, models.clone());
    Ok(models)
}

/// Alias matching the naming in `HF-Codex-Models`.
pub fn get_or_fetch_codex(command: &str, force: bool) -> Option<Vec<String>> {
    get_or_fetch(command, force)
}

/// Drop cached models for `command` (for example when the CLI is not installed).
pub fn invalidate(command: &str) {
    global_cache().invalidate(command);
}

/// Alias matching the naming in `HF-Codex-Models`.
pub fn invalidate_codex(command: &str) {
    invalidate(command);
}

/// Cached models for `command`, if fresh.
pub fn cached(command: &str) -> Option<Vec<String>> {
    global_cache().peek(command, Instant::now())
}

/// Live Codex models from cache first, then fingerprinted `~/.codex/models_cache.json`.
pub fn live_models(command: &str) -> Vec<String> {
    global_cache().live_models(command, Instant::now(), read_cached_models_file)
}

/// Effective model list for Codex: custom models first, else live cache, else
/// fingerprinted `~/.codex/models_cache.json`, else `am_core::models::builtin_models("codex")`.
pub fn effective_models(command: &str, custom: &[String]) -> Vec<String> {
    global_cache().effective_models(command, custom, Instant::now(), read_cached_models_file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SAMPLE_JSON_1: &str = r#"{
        "models": [
            { "slug": "gpt-hidden", "visibility": "hide", "priority": 0 },
            { "slug": "gpt-6-luna", "visibility": "list", "priority": 2 },
            { "slug": "gpt-6.3-astra", "visibility": "list", "priority": 1 }
        ]
    }"#;

    const SAMPLE_JSON_2: &str = r#"{
        "models": [
            { "slug": "gpt-6.4-nova", "visibility": "list", "priority": 1 }
        ]
    }"#;

    #[test]
    fn cache_holds_until_ttl_and_force_refreshes() {
        let c = CodexModelCache::new();
        let t0 = Instant::now();
        let runs = AtomicUsize::new(0);

        let first = c
            .get_or_fetch_with(
                "codex",
                false,
                t0,
                |_| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Some(SAMPLE_JSON_1.into())
                },
                Vec::new,
            )
            .unwrap();
        assert_eq!(first, vec!["gpt-6.3-astra", "gpt-6-luna"]);
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // Within TTL: returns cached list without re-running fetch.
        let hit = c
            .get_or_fetch_with(
                "codex",
                false,
                t0 + Duration::from_secs(599),
                |_| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Some(SAMPLE_JSON_2.into())
                },
                Vec::new,
            )
            .unwrap();
        assert_eq!(hit, first);
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // Past TTL: re-fetches.
        let expired = c
            .get_or_fetch_with(
                "codex",
                false,
                t0 + Duration::from_secs(601),
                |_| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Some(SAMPLE_JSON_2.into())
                },
                Vec::new,
            )
            .unwrap();
        assert_eq!(expired, vec!["gpt-6.4-nova"]);
        assert_eq!(runs.load(Ordering::SeqCst), 2);

        // Force: bypasses cache inside TTL.
        let forced = c
            .get_or_fetch_with(
                "codex",
                true,
                t0 + Duration::from_secs(602),
                |_| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Some(SAMPLE_JSON_1.into())
                },
                Vec::new,
            )
            .unwrap();
        assert_eq!(forced, vec!["gpt-6.3-astra", "gpt-6-luna"]);
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn failure_falls_back_to_cache_file_and_keeps_last_good() {
        let c = CodexModelCache::new();
        let t0 = Instant::now();

        // Live fetch fails, fallback file has cached models -> returns fallback and caches it.
        let fb = c
            .get_or_fetch_with("codex", false, t0, |_| None, || vec!["gpt-6-luna".into()])
            .unwrap();
        assert_eq!(fb, vec!["gpt-6-luna"]);

        // Force refresh with both live failure and empty fallback keeps the last good list.
        assert!(c
            .get_or_fetch_with(
                "codex",
                true,
                t0 + Duration::from_secs(5),
                |_| None,
                Vec::new
            )
            .is_some());
        assert!(c.peek("codex", t0 + Duration::from_secs(5)).is_some());
        assert_eq!(
            c.effective_models("codex", &[], t0 + Duration::from_secs(5), Vec::new),
            vec!["gpt-6-luna"]
        );
    }

    #[test]
    fn invalidate_and_effective_models_precedence() {
        let c = CodexModelCache::new();
        let t0 = Instant::now();
        c.put("", t0, vec!["gpt-6.3-astra".into(), "gpt-6-luna".into()]);

        // Live cache wins over fallback file.
        assert_eq!(
            c.effective_models("codex", &[], t0, || vec!["gpt-stale-file".into()]),
            vec!["gpt-6.3-astra", "gpt-6-luna"]
        );

        // User's custom models always win first.
        let custom = vec![" my-codex-model ".into(), "".into()];
        assert_eq!(
            c.effective_models("codex", &custom, t0, || vec!["gpt-stale-file".into()]),
            vec!["my-codex-model"]
        );

        // Invalidate clears cache so fallback file is used next.
        c.invalidate("codex");
        assert!(c.peek("codex", t0).is_none());
        assert_eq!(
            c.effective_models("codex", &[], t0, || vec!["gpt-from-file".into()]),
            vec!["gpt-from-file"]
        );
    }

    #[test]
    fn cold_and_expired_cache_reuses_fingerprinted_files_without_reparsing() {
        let dir = std::env::temp_dir().join(format!(
            "am-codex-fp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cache_path = dir.join("models_cache.json");
        let cfg_path = dir.join("config.toml");
        std::fs::write(&cache_path, SAMPLE_JSON_1).unwrap();
        std::fs::write(&cfg_path, "model = \"gpt-6-luna\"\n").unwrap();

        let c = CodexModelCache::new();
        let t0 = Instant::now();
        let models_reads = AtomicUsize::new(0);
        let cfg_reads = AtomicUsize::new(0);

        let read_models = |p: &Path| {
            models_reads.fetch_add(1, Ordering::SeqCst);
            read_models_file(p)
        };
        let read_cfg = |p: &Path| {
            cfg_reads.fetch_add(1, Ordering::SeqCst);
            read_config_default_file(p)
        };

        // Cold cache: first call parses models_cache.json once; repeated calls reuse fingerprint.
        assert_eq!(
            c.live_models_from_file("codex", t0, Some(&cache_path), read_models),
            vec!["gpt-6.3-astra", "gpt-6-luna"]
        );
        assert_eq!(
            c.live_models_from_file("codex", t0, Some(&cache_path), read_models),
            vec!["gpt-6.3-astra", "gpt-6-luna"]
        );
        assert_eq!(models_reads.load(Ordering::SeqCst), 1);

        // config.toml is also fingerprinted across repeated calls.
        assert_eq!(
            c.cached_config_default_with(Some(&cfg_path), read_cfg),
            Some("gpt-6-luna".into())
        );
        assert_eq!(
            c.cached_config_default_with(Some(&cfg_path), read_cfg),
            Some("gpt-6-luna".into())
        );
        assert_eq!(cfg_reads.load(Ordering::SeqCst), 1);

        // CLI cache holds live result for CACHE_TTL; once expired, get_or_fetch_from_file(..., false)
        // still invokes the CLI fetch instead of short-circuiting on the disk fingerprint.
        let fetch_runs = AtomicUsize::new(0);
        let from_cli = c
            .get_or_fetch_from_file(
                "codex",
                false,
                t0,
                |_| {
                    fetch_runs.fetch_add(1, Ordering::SeqCst);
                    Some(SAMPLE_JSON_1.into())
                },
                Some(&cache_path),
                read_models,
            )
            .unwrap();
        assert_eq!(from_cli, vec!["gpt-6.3-astra", "gpt-6-luna"]);
        assert_eq!(fetch_runs.load(Ordering::SeqCst), 1);

        // After TTL expires, get_or_fetch_from_file runs CLI fetch again; if CLI fails, it reuses
        // the fingerprinted models_cache.json without re-reading the unchanged file.
        let expired_t = t0 + CACHE_TTL + Duration::from_secs(1);
        let fallback_after_expiry = c
            .get_or_fetch_from_file(
                "codex",
                false,
                expired_t,
                |_| {
                    fetch_runs.fetch_add(1, Ordering::SeqCst);
                    None
                },
                Some(&cache_path),
                read_models,
            )
            .unwrap();
        assert_eq!(fetch_runs.load(Ordering::SeqCst), 2);
        assert_eq!(fallback_after_expiry, vec!["gpt-6.3-astra", "gpt-6-luna"]);
        assert_eq!(models_reads.load(Ordering::SeqCst), 1);

        // Repeated expired live_models_from_file calls also do not re-read unchanged disk file.
        let expired_later = expired_t + CACHE_TTL + Duration::from_secs(5);
        assert_eq!(
            c.live_models_from_file("codex", expired_later, Some(&cache_path), read_models),
            vec!["gpt-6.3-astra", "gpt-6-luna"]
        );
        assert_eq!(models_reads.load(Ordering::SeqCst), 1);

        // Modifying models_cache.json or config.toml invalidates the matching fingerprint once.
        std::fs::write(&cache_path, SAMPLE_JSON_2).unwrap();
        std::fs::write(&cfg_path, "model = \"gpt-6.4-nova\"\n").unwrap();
        assert_eq!(
            c.live_models_from_file("codex", expired_later, Some(&cache_path), read_models),
            vec!["gpt-6.3-astra", "gpt-6-luna"]
        );
        assert_eq!(
            c.live_models_from_file("codex", expired_later, Some(&cache_path), read_models),
            vec!["gpt-6.3-astra", "gpt-6-luna"]
        );
        assert_eq!(models_reads.load(Ordering::SeqCst), 1);

        assert_eq!(
            c.cached_config_default_with(Some(&cfg_path), read_cfg),
            Some("gpt-6.4-nova".into())
        );
        assert_eq!(
            c.cached_config_default_with(Some(&cfg_path), read_cfg),
            Some("gpt-6.4-nova".into())
        );
        assert_eq!(cfg_reads.load(Ordering::SeqCst), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
