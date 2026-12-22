//! M26a adversarial acceptance regression cases on disposable floors.
use am_core::prd_asset::rewrite_destinations;
use am_core::prd_template::{preview, TemplateStore};

#[test]
fn templates_refuse_corrupt_index_and_preserve_literal_examples() {
    let root = std::env::temp_dir().join(format!("amn148-template-{}", std::process::id()));
    let mut store = TemplateStore::open(root.clone()).unwrap();
    let source = "# PRD-1: Old\r\n- **Owner:** Alice\r\n\r\n## Body\r\n![image][ref]\r\n\r\n[ref]: assets/PRD-1/x.png\r\n\r\n`![example](assets/PRD-1/x.png)`\r\n";
    let stripped = preview(source);
    assert_eq!(stripped.removed_images, 1);
    assert!(!stripped.text.contains("Alice"));
    assert!(!stripped.text.contains("[ref]:"));
    assert!(stripped.text.contains("`![example](assets/PRD-1/x.png)`"));
    let entry = store.save(None, None, "Reference", source).unwrap();
    drop(store);
    let mut reopened = TemplateStore::open(root.clone()).unwrap();
    assert_eq!(reopened.load(&entry.id).unwrap().text, stripped.text);
    assert!(reopened.load("../index").is_err());
    let renamed = reopened
        .save(
            Some(&entry.id),
            Some(&entry.revision),
            "Updated",
            &stripped.text,
        )
        .unwrap();
    assert!(reopened
        .save(Some(&entry.id), Some(&entry.revision), "Stale", "body")
        .is_err());
    assert_eq!(reopened.load(&entry.id).unwrap().entry, renamed);
    drop(reopened);
    let corrupt = b"{ not json";
    std::fs::write(root.join("index.json"), corrupt).unwrap();
    assert!(TemplateStore::open(root.clone()).is_err());
    assert_eq!(std::fs::read(root.join("index.json")).unwrap(), corrupt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn duplicate_only_rewrites_image_destination_even_when_title_contains_same_prefix() {
    let source = "![alt](assets/PRD-1/a.png \"literal assets/PRD-1/example\")\r\n";
    let expected = "![alt](assets/PRD-2/a.png \"literal assets/PRD-1/example\")\r\n";
    assert_eq!(rewrite_destinations(source, "PRD-1", "PRD-2"), expected);
    let source = "[![alt](assets/PRD-1/thumb.png \"literal assets/PRD-1/inner\")](assets/PRD-1/full.png 'literal assets/PRD-1/outer')\r\n";
    let expected = "[![alt](assets/PRD-2/thumb.png \"literal assets/PRD-1/inner\")](assets/PRD-2/full.png 'literal assets/PRD-1/outer')\r\n";
    assert_eq!(rewrite_destinations(source, "PRD-1", "PRD-2"), expected);
}

#[test]
fn image_markdown_roundtrips_unicode_crlf_description_and_list() {
    use am_core::workflow::{parse, render};
    let markdown = "# Images\r\n\r\n## Description\r\nLihat ![gambar \\[detail\\]](assets/PRD-1/a.png) café.\r\n\r\n## List\r\n- ![日本語](assets/PRD-1/b.gif)\r\n- Keep prose\r\n";
    assert_eq!(render(&parse(markdown)), markdown);
}
