//! Tester cases for HF-Model-Refresh (AMN-159). Own test binary: the live-list registry is
//! process-wide, so these cases run in one test fn each with distinct providers.
use am_engine::model_refresh::{prime_from, refresh_with, store_path_in, RefreshOutcome};
use std::path::PathBuf;

fn tmp(n: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("am-hfm-tester-{n}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Real read-only list commands (no model turn). Set HFM_LIVE=1 to run.
fn real(cmd: &str, args: &[&str]) -> Result<String, String> {
    let o = std::process::Command::new("cmd")
        .arg("/C")
        .arg(cmd)
        .args(args)
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_API_KEY")
        .output()
        .map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("exit {:?}", o.status.code()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

#[test]
fn live_lists_parse_per_provider() {
    if std::env::var("HFM_LIVE").is_err() {
        return;
    }
    for (prov, cmd, min) in [
        ("codex", "codex", 5usize),
        ("opencode-go", "opencode", 5),
        ("opencode", "opencode", 1),
        ("antigravity", "agy", 15),
        ("gemini", "gemini", 2),
    ] {
        let r = refresh_with(prov, cmd, &[], &|c, a| real(c, a), None, false);
        match r {
            RefreshOutcome::Ok { models, new_count } => {
                println!(
                    "LIVE {prov}: {} models, {new_count} new: {:?}",
                    models.len(),
                    &models[..models.len().min(30)]
                );
                assert!(models.len() >= min, "{prov} got {}", models.len());
                assert!(models
                    .iter()
                    .all(|m| !m.trim().is_empty() && !m.contains('\t') && !m.contains('\n')));
                assert_eq!(new_count, models.len(), "empty previous: all new");
            }
            other => panic!("{prov}: {other:?}"),
        }
    }
}

#[test]
fn hfm8_restart_restores_agy_and_gemini_lists() {
    let dir = tmp("restart");
    let store = store_path_in(&dir);
    refresh_with(
        "antigravity",
        "agy",
        &[],
        &|_, _| Ok("a-1\tA 1\nclaude-sonnet-5-5-low\tS\n".into()),
        Some(&store),
        false,
    );
    refresh_with(
        "gemini",
        "gemini",
        &[],
        &|_, _| Ok("[{\"modelId\":\"auto\"},{\"modelId\":\"g-9\"}]".into()),
        Some(&store),
        false,
    );
    // the file holds the latest list
    refresh_with(
        "gemini",
        "gemini",
        &[],
        &|_, _| Ok("[{\"modelId\":\"auto\"},{\"modelId\":\"g-9\"},{\"modelId\":\"g-10\"}]".into()),
        Some(&store),
        false,
    );
    // Nothing was published to this process (`false`), as after a real restart: only the file
    // holds the lists. A restored list never replaces one the process already knows (M3).
    prime_from(&store);
    assert_eq!(
        am_core::models::effective_models("antigravity", &[]),
        vec!["a-1", "claude-sonnet-5-5-low"]
    );
    assert_eq!(
        am_core::models::effective_models("gemini", &[]),
        vec!["auto", "g-9", "g-10"]
    );
    // A failed refresh after restart keeps the primed list and the file.
    let bad = refresh_with(
        "gemini",
        "gemini",
        &["auto".into()],
        &|_, _| Err("boom".into()),
        Some(&store),
        true,
    );
    assert_eq!(bad, RefreshOutcome::Failed("boom".into()));
    assert_eq!(
        am_core::models::effective_models("gemini", &[]),
        vec!["auto", "g-9", "g-10"]
    );
    // Damaged store at start: the last good list is kept (empty loads are ignored), no panic.
    std::fs::write(&store, "{{{").unwrap();
    prime_from(&store);
    assert_eq!(
        am_core::models::effective_models("gemini", &[]),
        vec!["auto", "g-9", "g-10"]
    );
    // Store is valid JSON with refreshedAt after a good save.
    refresh_with(
        "antigravity",
        "agy",
        &[],
        &|_, _| Ok("x\tX\n".into()),
        Some(&store),
        false,
    );
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
    assert_eq!(v["lists"]["antigravity"]["models"][0], "x");
    assert!(v["lists"]["antigravity"]["refreshedAt"]
        .as_str()
        .unwrap()
        .contains('T'));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn garbage_and_partial_outputs_fail_cleanly() {
    for (p, out) in [
        ("codex", "not json"),
        ("codex", "{\"models\":[]}"),
        ("opencode-go", "ollama/x\n"), // list has no opencode-go models
        ("gemini", "Loaded cached credentials.\n"),
        ("gemini", "[]"),
        ("antigravity", "Fetching available models...\n"),
    ] {
        let r = refresh_with(p, p, &[], &|_, _| Ok(out.into()), None, false);
        assert!(
            matches!(r, RefreshOutcome::Failed(_)),
            "{p} {out:?} -> {r:?}"
        );
    }
}

/// Observation, not a pass/fail: an exit-0 OpenCode that prints a non-model line is accepted.
#[test]
fn observation_opencode_accepts_any_stdout_line() {
    let r = refresh_with(
        "opencode",
        "opencode",
        &[],
        &|_, _| Ok("Error: no auth\n".into()),
        None,
        false,
    );
    println!("OBS opencode junk line -> {r:?}");
}
