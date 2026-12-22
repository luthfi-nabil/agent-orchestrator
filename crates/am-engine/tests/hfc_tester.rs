use am_core::models::{parse_claude_known_models, read_claude_known_models};
use am_engine::{
    model_refresh::{refresh_with, RefreshOutcome},
    provider::claude_model_arg,
};

#[test]
fn independent_cache_sources_and_numeric_order() {
    let fixture = r#"{
      "additionalModelOptionsCache": ["claude-opus-5-9", {"id":"claude-opus-5-10"}, {"modelId":"claude-sonnet-5-6"}, {"model":"claude-fable-5"}, {"value":"claude-haiku-4-5-20251001"}],
      "modelAccessCache": {"claude-opus-5-10":true,"claude-opus-4-5-20251101":true},
      "unrelated": {"claude-opus-99-99":true}
    }"#;
    assert_eq!(
        parse_claude_known_models(fixture),
        [
            "opus-5.10",
            "opus-5.9",
            "claude-opus-4-5-20251101",
            "sonnet-5.6",
            "claude-haiku-4-5-20251001",
            "fable-5"
        ]
    );
    for fixture in [
        "null",
        "[]",
        r#"{"additionalModelCostsCache":false}"#,
        r#"{"additionalModelCostsCache":{"claude-opus-invalid":{}}}"#,
    ] {
        assert!(parse_claude_known_models(fixture).is_empty());
        assert!(matches!(
            refresh_with(
                "claude",
                "claude",
                &[],
                &|_, _| Ok(fixture.into()),
                None,
                false
            ),
            RefreshOutcome::Failed(_)
        ));
    }
}

#[test]
#[ignore = "explicit read-only local Claude cache verification"]
fn live_cache_read_only_and_cli_arguments() {
    let path =
        std::path::PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join(".claude.json");
    let before = std::fs::read(&path).unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let result = refresh_with(
        "claude",
        "claude",
        &[],
        &|_, _| read_claude_known_models(&path),
        None,
        false,
    );
    assert!(
        before == std::fs::read(&path).unwrap(),
        "cache bytes changed"
    );
    assert_eq!(
        modified,
        std::fs::metadata(&path).unwrap().modified().unwrap()
    );
    let RefreshOutcome::Ok { models, new_count } = result else {
        panic!("{result:?}")
    };
    assert_eq!(new_count, models.len());
    assert!(models.contains(&"opus-5.6".into()));
    assert!(models.contains(&"sonnet-5.6".into()));
    let snapshot: serde_json::Value = serde_json::from_slice(&before).unwrap();
    let ids = snapshot["additionalModelCostsCache"].as_object().unwrap();
    for model in models {
        let arg = claude_model_arg(&model);
        assert!(ids.contains_key(&arg), "{model} -> {arg}");
        let help = std::process::Command::new("claude")
            .args(["--model", &arg, "--help"])
            .output()
            .unwrap();
        assert!(help.status.success(), "{arg}");
        println!("{model} -> {arg}: cache ID and CLI help accepted");
    }
    assert!(
        before == std::fs::read(&path).unwrap(),
        "cache bytes changed"
    );
    assert_eq!(
        modified,
        std::fs::metadata(&path).unwrap().modified().unwrap()
    );
    println!("Cache bytes and modification time unchanged");
}
