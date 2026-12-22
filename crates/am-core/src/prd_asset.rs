//! PRD-owned reference image contracts (M26a.3).
use serde::{Deserialize, Serialize};
pub const MAX_ASSET_BYTES: u64 = 25_000_000;
pub const MAX_PRD_ASSET_BYTES: u64 = 100_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdAsset {
    pub key: String,
    pub alt: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdAssetInventory {
    pub id: String,
    pub revision: String,
    pub prd_revision: String,
    pub assets: Vec<PrdAsset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrdAssetSize {
    Thumbnail,
    Full,
}
/// Rewrite managed Markdown image and link destinations, including reference definitions.
/// Parser offsets leave literal code and unrelated prose alone.
pub fn rewrite_destinations(text: &str, from: &str, to: &str) -> String {
    use pulldown_cmark::{Event, Parser, Tag};
    let prefix = format!("assets/{from}/");
    let replacement = format!("assets/{to}/");
    let parser = Parser::new(text);
    let mut ranges = Vec::new();
    let mut collect_destination = |range: std::ops::Range<usize>| {
        if let Some(offset) = destination_offset(&text[range.clone()], &prefix) {
            let start = range.start + offset;
            ranges.push(start..start + prefix.len());
        }
    };
    for (_, def) in parser.reference_definitions().iter() {
        if def.dest.starts_with(&prefix) {
            collect_destination(def.span.clone());
        }
    }
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::Image { dest_url, id, .. })
            | Event::Start(Tag::Link { dest_url, id, .. })
                if id.is_empty() && dest_url.starts_with(&prefix) =>
            {
                collect_destination(range);
            }
            _ => {}
        }
    }
    ranges.sort_by_key(|r| r.start);
    let mut cursor = 0;
    let mut out = String::new();
    for range in ranges {
        if range.start < cursor {
            continue;
        }
        out.push_str(&text[cursor..range.start]);
        out.push_str(&replacement);
        cursor = range.end;
    }
    out.push_str(&text[cursor..]);
    out
}
/// Byte offset of the destination inside a link, image or reference-definition span, when it
/// starts with `prefix`. Alt text, link text and titles are never considered.
fn destination_offset(raw: &str, prefix: &str) -> Option<usize> {
    let bytes = raw.as_bytes();
    if bytes.first() == Some(&b'<') {
        // Autolink: `<assets/PRD-1/x.png>`.
        return raw[1..].starts_with(prefix).then_some(1);
    }
    let mut i = usize::from(bytes.first() == Some(&b'!'));
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    // Skip the bracketed text (alt text, link text or label), honouring escapes and nesting.
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    i += 1;
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    match bytes.get(i) {
        Some(b'(') | Some(b':') => i += 1,
        _ => return None,
    }
    while matches!(bytes.get(i), Some(b' ' | b'\t' | b'\r' | b'\n')) {
        i += 1;
    }
    if bytes.get(i) == Some(&b'<') {
        i += 1;
    }
    raw.get(i..)?.starts_with(prefix).then_some(i)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_rewrites_destinations_and_preserves_code_and_crlf() {
        let source = "## Image\r\n![one](assets/PRD-1/a.png)\r\n![two][img]\r\n\r\n[img]: assets/PRD-1/b.png\r\n\r\n`![literal](assets/PRD-1/a.png)`\r\n";
        let expected = "## Image\r\n![one](assets/PRD-2/a.png)\r\n![two][img]\r\n\r\n[img]: assets/PRD-2/b.png\r\n\r\n`![literal](assets/PRD-1/a.png)`\r\n";
        assert_eq!(rewrite_destinations(source, "PRD-1", "PRD-2"), expected);
        assert_eq!(crate::prd::render(&crate::prd::parse(source)), source);
    }
    #[test]
    fn only_destination_is_rewritten() {
        let r = |s: &str| rewrite_destinations(s, "PRD-1", "PRD-2");
        assert_eq!(
            r("![see assets/PRD-1/x.png](assets/PRD-1/a.png)"),
            "![see assets/PRD-1/x.png](assets/PRD-2/a.png)"
        );
        assert_eq!(
            r("![a](assets/PRD-1/a.png) and [b](assets/PRD-1/b.png 'assets/PRD-1/t')"),
            "![a](assets/PRD-2/a.png) and [b](assets/PRD-2/b.png 'assets/PRD-1/t')"
        );
        assert_eq!(
            r("![a](<assets/PRD-1/a b.png> (assets/PRD-1/t))"),
            "![a](<assets/PRD-2/a b.png> (assets/PRD-1/t))"
        );
        assert_eq!(
            r("[img]: <assets/PRD-1/b.png> \"assets/PRD-1/t\"\n\n![x][img]"),
            "[img]: <assets/PRD-2/b.png> \"assets/PRD-1/t\"\n\n![x][img]"
        );
        assert_eq!(
            r("![\\]](assets/PRD-1/a.png)"),
            "![\\]](assets/PRD-2/a.png)"
        );
    }

    #[test]
    fn nested_image_and_link_rewrite_both_destinations_and_preserve_titles() {
        let source = "[![alt](assets/PRD-1/thumb.png \"assets/PRD-1/inner\")](assets/PRD-1/full.png 'assets/PRD-1/outer')";
        let expected = "[![alt](assets/PRD-23/thumb.png \"assets/PRD-1/inner\")](assets/PRD-23/full.png 'assets/PRD-1/outer')";
        assert_eq!(rewrite_destinations(source, "PRD-1", "PRD-23"), expected);
    }
}
