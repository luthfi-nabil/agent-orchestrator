//! Pure `KEY=VALUE` environment variable line parser and formatter (milestone 15, M15-B02).
//!
//! Shared between `am-engine` and `am-app` so provider `cliEnv` and `skipEnv` editors validate and
//! round-trip values verbatim (including raw JSON like `OPENCODE_CONFIG_CONTENT={"permission":"allow"}`).

use std::collections::BTreeMap;

fn is_valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Parse `KEY=VALUE` lines into a deterministic map.
///
/// - Blank/whitespace-only lines and `#` comments are ignored.
/// - Splits each line on the first `=` only; keeps `VALUE` verbatim without stripping quotes.
/// - Duplicate keys keep the last value.
pub fn parse_env_lines(text: &str) -> std::result::Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (idx, raw) in text.split('\n').enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((raw_key, value)) = line.split_once('=') else {
            return Err(format!("line {line_no}: expected KEY=VALUE"));
        };
        let key = raw_key.trim();
        if !is_valid_env_key(key) {
            return Err(format!("line {line_no}: invalid variable name `{key}`"));
        }
        out.insert(key.to_owned(), value.to_owned());
    }
    Ok(out)
}

/// Format a map of environment variables as sorted `KEY=VALUE` lines joined by `\n`.
pub fn format_env_lines(map: &BTreeMap<String, String>) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_verbatim_json_comments_blanks_and_duplicates() {
        let input = "\r\n  # comment\r\n\nOPENCODE_CONFIG_CONTENT={\"permission\":\"allow\"}\r\nFOO =a=b=c\nQUOTED='{\"a\":1}'\nFOO=second\nEMPTY=\n";
        let map = parse_env_lines(input).unwrap();
        assert_eq!(
            map.get("OPENCODE_CONFIG_CONTENT").map(String::as_str),
            Some(r#"{"permission":"allow"}"#)
        );
        assert_eq!(map.get("FOO").map(String::as_str), Some("second"));
        assert_eq!(map.get("QUOTED").map(String::as_str), Some("'{\"a\":1}'"));
        assert_eq!(map.get("EMPTY").map(String::as_str), Some(""));
        assert_eq!(map.len(), 4);
    }

    #[test]
    fn formats_sorted_lines_and_round_trips() {
        let mut map = BTreeMap::new();
        map.insert("Z_KEY".into(), "1".into());
        map.insert(
            "OPENCODE_CONFIG_CONTENT".into(),
            r#"{"permission":"allow"}"#.into(),
        );
        map.insert("A_KEY".into(), "x=y".into());
        let text = format_env_lines(&map);
        assert_eq!(
            text,
            "A_KEY=x=y\nOPENCODE_CONFIG_CONTENT={\"permission\":\"allow\"}\nZ_KEY=1"
        );
        assert_eq!(parse_env_lines(&text).unwrap(), map);
        assert_eq!(format_env_lines(&BTreeMap::new()), "");
        assert!(parse_env_lines("   \n# only comment\n").unwrap().is_empty());
    }

    #[test]
    fn rejects_missing_equals_and_invalid_variable_names() {
        let missing = parse_env_lines("FOO=1\nNOT_AN_ENV_LINE\n").unwrap_err();
        assert!(missing.contains("line 2"), "{missing}");
        assert!(missing.contains("expected KEY=VALUE"), "{missing}");

        for bad in ["=val", "1BAD=val", "BAD-KEY=val", "BAD KEY=val", "   =val"] {
            let err = parse_env_lines(bad).unwrap_err();
            assert!(err.contains("line 1"), "{bad} -> {err}");
            assert!(err.contains("invalid variable name"), "{bad} -> {err}");
        }
    }
}
