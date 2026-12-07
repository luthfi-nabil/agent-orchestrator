//! M10-T01 (AMN-26): criterion-level checks of the meeting formats that need no hardware.
//! Each test names its criterion. Pure functions and files in a temp folder only.

use am_core::attachment::{kind_of_file, prompt_block, Attachment, AttachmentKind};
use am_core::media::MediaSettings;
use am_core::meeting::*;
use std::path::PathBuf;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("am-m10t01-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn seg(seq: u32, t0: f64, t1: f64, sp: Speaker, text: &str) -> Segment {
    Segment {
        seq,
        t0,
        t1,
        speaker: sp,
        text: text.into(),
        ..Segment::default()
    }
}

/// F18.1c, F18.6b: the readable transcript says "You" and "Others", in time order across speakers.
#[test]
fn f18_1c_6b_transcript_labels_and_time_order() {
    let m = MeetingFile {
        title: "Weekly sync".into(),
        ..MeetingFile::default()
    };
    let segs = vec![
        seg(0, 61.0, 64.0, Speaker::You, "hello from me"),
        seg(1, 5.0, 8.0, Speaker::Others, "hello from them"),
    ];
    let md = transcript_md(&m, &segs);
    assert!(md.contains("You: hello from me"), "{md}");
    assert!(md.contains("Others: hello from them"), "{md}");
    assert!(
        md.find("hello from them").unwrap() < md.find("hello from me").unwrap(),
        "segments are written in time order, not in input order"
    );
    assert_eq!(Speaker::You.label(), "You");
    assert_eq!(Speaker::Others.label(), "Others");
}

/// F18.6c: above 12,000 words the transcript is also split in parts of at most 6,000 words;
/// at or below the limit there are no parts.
#[test]
fn f18_6c_parts_above_12000_words_each_at_most_6000() {
    let para = |n: usize| vec!["word"; n].join(" ");
    let at = vec![para(100); 120]; // 12,000 words exactly
    assert!(split_parts(&at, PARTS_ABOVE_WORDS, PART_WORDS).is_empty());
    let above = vec![para(100); 125]; // 12,500 words
    let parts = split_parts(&above, PARTS_ABOVE_WORDS, PART_WORDS);
    assert!(parts.len() >= 3, "12,500 words need at least 3 parts");
    let total: usize = parts.iter().map(|p| word_count(p)).sum();
    assert_eq!(total, 12_500, "no word is lost");
    assert!(parts.iter().all(|p| word_count(p) <= PART_WORDS));
}

/// F18.6d: the section check names exactly the missing sections.
#[test]
fn f18_6d_section_check_names_the_missing_ones() {
    let all = "# T\n## Summary\nx\n## Decisions\nNone\n## Action items\nNone\n## Proposed cards\nNone\n## Links to cards and work\nNone\n## Open questions\nNone\n";
    assert!(missing_sections(all).is_empty());
    let no_decisions = all.replace("## Decisions\nNone\n", "");
    assert_eq!(missing_sections(&no_decisions), vec!["Decisions"]);
    assert_eq!(missing_sections("").len(), NOTES_SECTIONS.len());
}

/// F18.7c: proposals come from the fenced block; broken input gives a hint and no panic; priority
/// is cleaned; an item without a title is skipped.
#[test]
fn f18_7c_proposed_cards_reader_survives_broken_input() {
    let good = "## Proposed cards\n```proposed-cards\n[{\"title\":\"A\",\"detail\":\"d\",\"priority\":\"HIGH?\",\"at\":\"00:01:00\"},{\"detail\":\"no title\"}]\n```\n";
    let r = read_proposed_cards(good);
    assert_eq!(r.cards.len(), 1);
    assert_eq!(r.cards[0].title, "A");
    assert!(
        ["low", "medium", "high"].contains(&r.cards[0].priority.as_str()),
        "priority cleaned, got {}",
        r.cards[0].priority
    );
    assert!(r.hint.is_some(), "the skipped item is counted in the hint");
    for bad in [
        "",
        "## Proposed cards\nNone\n",
        "```proposed-cards\nnot json\n```",
        "```proposed-cards\n{\"title\":\"object not list\"}\n```",
        "```proposed-cards\n[1, null, \"x\"]\n```",
    ] {
        let r = read_proposed_cards(bad);
        assert!(r.cards.is_empty(), "{bad:?}");
        assert!(r.hint.is_some(), "{bad:?}");
    }
}

/// F18.7c: a created card is added once under "Cards created" (the helper itself is repeatable,
/// the engine guards the second click; here: the line is appended under the heading).
#[test]
fn f18_7c_cards_created_line_is_appended_under_its_heading() {
    let n = append_card_created("# T\n## Summary\nx\n", "AMN-31", "Do the thing");
    assert!(n.contains(CARDS_CREATED_HEADING));
    assert!(n.contains("- AMN-31: Do the thing"));
    let n2 = append_card_created(&n, "AMN-32", "Other");
    assert_eq!(
        n2.matches(CARDS_CREATED_HEADING).count(),
        1,
        "one heading only"
    );
    assert!(n2.contains("- AMN-32: Other"));
}

/// F18.5a, F18.5b: folder names and round trip of `meeting.json`.
#[test]
fn f18_5_folder_name_and_meeting_json_round_trip() {
    let t = chrono::NaiveDate::from_ymd_opt(2026, 11, 15)
        .unwrap()
        .and_hms_opt(14, 30, 0)
        .unwrap();
    assert_eq!(
        folder_name(t, "Weekly sync"),
        "2026-11-15_14-30_weekly-sync"
    );
    assert_eq!(folder_name(t, ""), "2026-11-15_14-30_meeting");
    let long = "x".repeat(90);
    assert!(slug(&long).chars().count() <= SLUG_MAX);
    let dir = tmp("names");
    std::fs::create_dir_all(dir.join("2026-11-15_14-30_weekly-sync")).unwrap();
    assert_eq!(
        unique_folder_name(&dir, "2026-11-15_14-30_weekly-sync"),
        "2026-11-15_14-30_weekly-sync-2"
    );
    let m = MeetingFile {
        id: "2026-11-15_14-30_weekly-sync".into(),
        title: "Weekly sync".into(),
        seconds: 3611,
        mode: MeetingMode::Audio,
        ..MeetingFile::default()
    };
    let d = dir.join(&m.id);
    m.write(&d).unwrap();
    let back = MeetingFile::read(&d).unwrap();
    assert_eq!(back.title, "Weekly sync");
    assert_eq!(back.seconds, 3611);
    assert_eq!(back.mode, MeetingMode::Audio);
    let (list, bad) = list_meetings(&dir);
    assert_eq!(list.len(), 1, "listed after a restart (a fresh read)");
    assert!(bad.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// F18.10a: a `meeting.json` with missing fields loads with defaults; a newer schema is read but
/// never rewritten; a broken file is an error, not a panic; an empty folder lists as empty.
#[test]
fn f18_10a_old_and_foreign_files_load_or_are_left_alone() {
    let m = MeetingFile::parse("{\"title\":\"old\"}").unwrap();
    assert_eq!(m.title, "old");
    assert_eq!(m.schema, SCHEMA);
    assert!(MeetingFile::parse("{\"title\":\"x\",\"somethingNew\":1}").is_ok());
    assert!(MeetingFile::parse("not json").is_err());
    let newer = MeetingFile::parse(&format!("{{\"schema\":{}}}", SCHEMA + 1)).unwrap();
    assert!(newer.is_newer());
    let dir = tmp("newer");
    assert!(newer.write(&dir).is_err(), "a newer file is not changed");
    assert!(!dir.join("meeting.json").exists());
    let (list, bad) = list_meetings(&dir.join("does-not-exist"));
    assert!(list.is_empty() && bad.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    // settings: media.json defaults for a missing or empty file
    let s = MediaSettings::load(&std::env::temp_dir().join("am-m10t01-no-such-media.json"));
    assert_eq!(s, MediaSettings::default());
}

/// F18.9d, F18.9e: the disk numbers of the plan.
#[test]
fn f18_9d_9e_free_space_rules() {
    let per_hour = AUDIO_BYTES_PER_HOUR;
    assert_eq!(per_hour, 230_400_000, "230 MB per hour of audio");
    assert_eq!(
        check_free_space(REFUSE_BELOW_BYTES - 1, per_hour),
        SpaceCheck::Refuse
    );
    assert!(matches!(
        check_free_space(REFUSE_BELOW_BYTES, per_hour * 10),
        SpaceCheck::Warn { .. }
    ));
    assert_eq!(check_free_space(per_hour * 3, per_hour), SpaceCheck::Ok);
    // stop under 300 MB, or at the longest time (4 hours default is a setting)
    assert!(must_stop(STOP_BELOW_BYTES - 1, 10, 14_400).is_some());
    assert!(must_stop(STOP_BELOW_BYTES, 14_400, 14_400).is_some());
    assert!(must_stop(STOP_BELOW_BYTES, 14_399, 14_400).is_none());
    // video is bigger than audio, 1080p bigger than 720p
    let a = estimate_bytes_per_hour(MeetingMode::Audio, None, Default::default());
    let v720 = estimate_bytes_per_hour(MeetingMode::Video, Some(720), Default::default());
    let v1080 = estimate_bytes_per_hour(MeetingMode::Video, Some(1080), Default::default());
    assert!(a < v720 && v720 < v1080);
}

/// F16.8e: a voice draft is kind `audio` and is not told to the agent; other attachments still are.
#[test]
fn f16_8e_audio_attachment_is_kept_but_not_listed_in_the_prompt() {
    assert_eq!(
        kind_of_file(&PathBuf::from("x/voice-20261115-1.wav")),
        AttachmentKind::Audio
    );
    assert_eq!(
        kind_of_file(&PathBuf::from("x/other.wav")),
        AttachmentKind::File
    );
    let a = |kind, name: &str| Attachment {
        kind,
        name: name.into(),
        path: format!(r"C:\f\{name}"),
        size: Some(10),
        source: None,
    };
    assert_eq!(prompt_block(&[a(AttachmentKind::Audio, "voice-1.wav")]), "");
    let block = prompt_block(&[
        a(AttachmentKind::Audio, "voice-1.wav"),
        a(AttachmentKind::File, "notes.txt"),
    ]);
    assert!(block.contains("notes.txt"));
    assert!(!block.contains("voice-1.wav"), "{block}");
}
