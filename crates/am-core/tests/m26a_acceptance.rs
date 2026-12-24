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

/// M27.4 / A4.1: a template saved before M27 (no `subsectionCount` in the index) loads and keeps
/// its section count; the subsection count is recounted on open without failing.
#[test]
fn a4_1_an_old_template_without_a_subsection_count_still_loads() {
    let root = std::env::temp_dir().join(format!("m27-be2-tpl-old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let text = "## Goals\n\n### Metrics\n\n### Users\n\n## Scope\n";
    let mut store = TemplateStore::open(root.clone()).unwrap();
    let entry = store.save(None, None, "Old", text).unwrap();
    assert_eq!((entry.section_count, entry.subsection_count), (4, 2));
    drop(store);
    // rewrite the index the way M26 wrote it: no subsectionCount key
    let index_path = root.join("index.json");
    let mut v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    for e in v["entries"].as_array_mut().unwrap() {
        assert!(e
            .as_object_mut()
            .unwrap()
            .remove("subsectionCount")
            .is_some());
    }
    std::fs::write(&index_path, serde_json::to_vec(&v).unwrap()).unwrap();
    let store = TemplateStore::open(root.clone()).unwrap();
    assert_eq!(store.entries()[0].section_count, 4);
    assert_eq!(store.entries()[0].subsection_count, 2);
    let loaded = store.load(&entry.id).unwrap();
    assert_eq!(loaded.text, text);
    assert_eq!(loaded.entry.revision, entry.revision);
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

/// M27.4 / A4.2: a `###` under a `##` is counted, survives save and reopen, and a template
/// without any keeps a count of 0.
#[test]
fn a4_2_subsections_are_counted_and_survive_save_and_reopen() {
    let root = std::env::temp_dir().join(format!("m27-be2-tpl-sub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut store = TemplateStore::open(root.clone()).unwrap();
    let flat = store
        .save(None, None, "Flat", "## One\n\n## Two\n")
        .unwrap();
    assert_eq!((flat.section_count, flat.subsection_count), (2, 0));
    let first = store
        .save(None, None, "Nested", "## One\n\n### One A\n\ntext\n")
        .unwrap();
    let again = store
        .save(
            Some(&first.id),
            Some(&first.revision),
            "Nested",
            "## One\n\n### One A\n\n### One B\n\n## Two\n\n### Two A\n",
        )
        .unwrap();
    assert_eq!((again.section_count, again.subsection_count), (5, 3));
    drop(store);
    let store = TemplateStore::open(root.clone()).unwrap();
    let e = store.entries().iter().find(|e| e.id == again.id).unwrap();
    assert_eq!((e.section_count, e.subsection_count), (5, 3));
    let text = store.load(&again.id).unwrap().text;
    assert!(text.contains("## One\n\n### One A\n\n### One B\n\n## Two\n\n### Two A"));
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
