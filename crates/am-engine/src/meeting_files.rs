//! Files of a meeting folder: the id check, the detail page, delete, repair and the transcript files
//! (milestone 10, plan-m10.md 2.3; tasks M10-B06, M10-B07; criteria F18.5b, F18.6b, F18.6c, F18.9c).
//!
//! Plain functions over a meeting folder. No threads, no devices: every one is tested on a temp folder.

use crate::api::{MeetingDetail, DETAIL_PAGE};
use am_core::fsutil;
use am_core::layout::MeetingLayout;
use am_core::meeting::{self, MeetingFile, Segment};
use std::path::{Component, Path, PathBuf};

/// A meeting id is one folder name. Anything that could leave `meetings\` is refused.
pub fn valid_id(id: &str) -> bool {
    let mut c = Path::new(id).components();
    matches!((c.next(), c.next()), (Some(Component::Normal(_)), None)) && !id.contains(['/', '\\'])
}

/// The video pieces of a folder in order: `video-001.mp4`, `video-002.mp4`, ...
pub fn video_pieces(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("video-") && n.ends_with(".mp4"))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Bytes of the sound and the video of a meeting.
pub fn recording_bytes(dir: &Path) -> u64 {
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    size(&dir.join("audio.wav")) + video_pieces(dir).iter().map(|p| size(p)).sum::<u64>()
}

/// One line of the Meetings list, with the recording size, the deleted flag and any proposals from
/// `notes.md` on disk.
pub fn row(dir: &Path, file: &MeetingFile) -> meeting::MeetingRow {
    let layout = MeetingLayout::at(dir);
    let mut r = file.row();
    r.recording_bytes = recording_bytes(dir);
    r.recording_deleted = !layout.audio_wav().exists();
    if r.cards_proposed == 0 {
        if let Ok(notes) = std::fs::read_to_string(layout.notes_md()) {
            let read = meeting::read_proposed_cards(&notes);
            r.cards_proposed = read.cards.len() as u32;
        }
    }
    r
}

/// Reads `transcript.jsonl`; a missing file is no lines.
pub fn read_segments(layout: &MeetingLayout) -> Vec<Segment> {
    std::fs::read_to_string(layout.transcript_jsonl())
        .map(|t| meeting::parse_segments(&t))
        .unwrap_or_default()
}

/// One page of a meeting for the UI.
pub fn detail(dir: &Path, id: &str, from: usize) -> Result<MeetingDetail, String> {
    let layout = MeetingLayout::at(dir);
    let mut file = MeetingFile::read(dir).map_err(|e| e.to_string())?;
    if file.id.is_empty() {
        file.id = id.to_owned();
    }
    let notes_seconds = file.notes.seconds;
    let segs = read_segments(&layout);
    // a meeting made without Realtime has no file: empty list, no topic (F19.8c)
    let sug = am_core::assist::SuggestionsState::load(&dir.join("suggestions.jsonl"));
    let words = segs.iter().map(|s| meeting::word_count(&s.text)).sum();
    let from = from.min(segs.len());
    Ok(MeetingDetail {
        recording_deleted: !layout.audio_wav().exists(),
        recording_bytes: recording_bytes(dir),
        notes_md: std::fs::read_to_string(layout.notes_md()).ok(),
        segments: segs
            .iter()
            .skip(from)
            .take(DETAIL_PAGE)
            .map(Segment::view)
            .collect(),
        from,
        total_lines: segs.len(),
        words,
        dir: dir.to_path_buf(),
        file,
        wait: None,
        progress: None,
        notes_seconds,
        topic: sug.topic.as_ref().map(|t| t.text.clone()),
        suggestions: sug.views(),
    })
}

/// Writes `transcript.jsonl` in one step, then `transcript.md` and, above 12,000 words, the parts
/// (F18.6b, F18.6c). Parts left from an earlier, longer transcript are removed first.
pub fn write_transcript(
    dir: &Path,
    file: &MeetingFile,
    segments: &[Segment],
) -> Result<(), String> {
    let layout = MeetingLayout::at(dir);
    fsutil::atomic_write(
        &layout.transcript_jsonl(),
        meeting::segments_to_jsonl(segments).as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    for n in 1..=99 {
        let p = layout.transcript_part(n);
        if !p.exists() {
            break;
        }
        std::fs::remove_file(&p).map_err(|e| format!("cannot remove {}: {e}", p.display()))?;
    }
    fsutil::atomic_write(
        &layout.transcript_md(),
        meeting::transcript_md(file, segments).as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    for (i, part) in meeting::transcript_parts(file, segments).iter().enumerate() {
        fsutil::atomic_write(&layout.transcript_part(i as u32 + 1), part.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Removes the sound, the video and half files (`*.part`); transcript, notes and `meeting.json` stay.
pub fn delete_recording(dir: &Path) -> Result<u64, String> {
    let mut freed = 0u64;
    let rd = std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let is_recording = name == "audio.wav"
            || (name.starts_with("video-") && name.ends_with(".mp4"))
            || name.ends_with(".part");
        if is_recording && p.is_file() {
            freed += e.metadata().map(|m| m.len()).unwrap_or(0);
            std::fs::remove_file(&p).map_err(|e| format!("cannot delete {}: {e}", p.display()))?;
        }
    }
    Ok(freed)
}

/// What a repair of a cut-off recording found.
#[derive(Debug, Clone, PartialEq)]
pub struct Repair {
    pub seconds: f64,
    /// Video pieces that are whole.
    pub pieces: u32,
    /// The last piece was not finished and cannot be played; it was renamed to `<name>.part`.
    pub unfinished: Option<PathBuf>,
}

/// True when the MP4 has a `moov` box among its top-level boxes: it was finished and can be played.
/// An MP4 that was cut off has `ftyp` and a `mdat` that runs past the end of the file.
pub(crate) fn mp4_is_finished(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(len) = f.metadata().map(|m| m.len()) else {
        return false;
    };
    let mut pos = 0u64;
    while pos + 8 <= len {
        let mut h = [0u8; 8];
        if f.seek(SeekFrom::Start(pos)).is_err() || f.read_exact(&mut h).is_err() {
            return false;
        }
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        if &h[4..8] == b"moov" {
            return size >= 8 && pos + size <= len;
        }
        if size == 1 {
            let mut b = [0u8; 8];
            if f.read_exact(&mut b).is_err() {
                return false;
            }
            size = u64::from_be_bytes(b);
        } else if size == 0 {
            return false;
        }
        if size < 8 {
            return false;
        }
        pos += size;
    }
    false
}

/// Repairs an `interrupted` recording (F18.9c): the two length fields of `audio.wav` are made right
/// from the file length. An MP4 that was not closed cannot be played, so the last video piece is
/// given up (renamed to `.part`, which git ignores); the pieces before it were finished at their
/// switch.
pub fn repair(dir: &Path) -> Result<Repair, String> {
    let layout = MeetingLayout::at(dir);
    let wav = layout.audio_wav();
    if !wav.exists() {
        return Err("audio.wav is not there, nothing can be repaired".into());
    }
    let r = am_media::wav::repair(&wav).map_err(|e| e.to_string())?;
    let mut pieces = video_pieces(dir);
    // a last piece that was already finished (a crash in Finishing, or a window that closed early)
    // has its `moov` box and plays: it is kept (M10-R7)
    if pieces.last().is_some_and(|p| mp4_is_finished(p)) {
        return Ok(Repair {
            seconds: r.seconds,
            pieces: pieces.len() as u32,
            unfinished: None,
        });
    }
    let unfinished = pieces.pop().and_then(|last| {
        let mut to = last.clone().into_os_string();
        to.push(".part");
        let to = PathBuf::from(to);
        std::fs::rename(&last, &to).ok().map(|_| to)
    });
    Ok(Repair {
        seconds: r.seconds,
        pieces: pieces.len() as u32,
        unfinished,
    })
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use am_core::meeting::{Pass, Speaker};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-mfiles-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn seg(seq: u32, t0: f64, sp: Speaker, text: &str) -> Segment {
        Segment {
            seq,
            t0,
            t1: t0 + 2.0,
            speaker: sp,
            lang: "en".into(),
            text: text.into(),
            pass: Pass::Final,
        }
    }

    /// F19.8c: a past meeting made without Realtime has no `suggestions.jsonl`: an empty list and no
    /// topic. With the file, the page carries every suggestion with its mark and the last topic.
    #[test]
    fn a_meeting_page_carries_the_suggestions_when_there_are_some() {
        use am_core::assist::{self, Line, MarkLine, MarkState, SuggestionLine, TopicLine};
        let d = tmp("sug");
        let f = MeetingFile {
            id: "m".into(),
            title: "Sync".into(),
            ..Default::default()
        };
        f.write(&d).unwrap();
        let page = detail(&d, "m", 0).unwrap();
        assert!(page.suggestions.is_empty() && page.topic.is_none());
        let p = d.join("suggestions.jsonl");
        let sug = |seq: u32, text: &str| {
            Line::Suggestion(SuggestionLine {
                seq,
                text: text.into(),
                quote: "we still check".into(),
                t: 12.5,
                ..Default::default()
            })
        };
        assist::append(&p, &sug(1, "AMN-1 is done")).unwrap();
        assist::append(&p, &sug(2, "AMN-2 is blocked")).unwrap();
        assist::append(
            &p,
            &Line::Topic(TopicLine {
                text: "release".into(),
                ..Default::default()
            }),
        )
        .unwrap();
        assist::append(
            &p,
            &Line::Mark(MarkLine {
                seq: 2,
                state: MarkState::Pinned,
                time: String::new(),
            }),
        )
        .unwrap();
        let page = detail(&d, "m", 0).unwrap();
        assert_eq!(page.topic.as_deref(), Some("release"));
        assert_eq!(page.suggestions.len(), 2);
        assert_eq!(page.suggestions[0].state, MarkState::New);
        assert_eq!(page.suggestions[1].state, MarkState::Pinned);
        assert_eq!(page.suggestions[1].quote, "we still check");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_id_is_one_plain_folder_name() {
        assert!(valid_id("2026-11-18_10-00_weekly-sync"));
        assert!(valid_id("a-2"));
        for bad in ["", "..", ".", "a/b", "a\\b", "../x", "C:\\x", "/etc"] {
            assert!(!valid_id(bad), "{bad:?}");
        }
    }

    /// F18.6b and F18.6c: the readable transcript lists every line in time order with its speaker; a
    /// long one is also written as parts; a shorter one later removes the old parts.
    #[test]
    fn the_transcript_files_are_written_and_parts_follow_the_length() {
        let d = tmp("tr");
        let mut f = MeetingFile::default();
        f.title = "Sync".into();
        let segs = vec![
            seg(0, 1.0, Speaker::You, "hello team"),
            seg(1, 5.0, Speaker::Others, "hi there"),
        ];
        write_transcript(&d, &f, &segs).unwrap();
        let md = std::fs::read_to_string(d.join("transcript.md")).unwrap();
        let (you, others) = (md.find("You:").unwrap(), md.find("Others:").unwrap());
        assert!(you < others && md.contains("hello team") && md.contains("[00:00:01]"));
        assert!(!d.join("transcript-part-01.md").exists());
        assert_eq!(
            meeting::parse_segments(&std::fs::read_to_string(d.join("transcript.jsonl")).unwrap()),
            segs
        );
        // 13,000 words: parts of at most 6,000 words
        let long: Vec<Segment> = (0..130u32)
            .map(|i| {
                seg(
                    i,
                    i as f64 * 40.0,
                    if i % 2 == 0 {
                        Speaker::You
                    } else {
                        Speaker::Others
                    },
                    &"word ".repeat(100),
                )
            })
            .collect();
        write_transcript(&d, &f, &long).unwrap();
        assert!(
            d.join("transcript-part-01.md").exists() && d.join("transcript-part-03.md").exists()
        );
        let p1 = std::fs::read_to_string(d.join("transcript-part-01.md")).unwrap();
        assert!(meeting::word_count(&p1) <= 6_000 + 60);
        // a short transcript again: the parts of the long one are gone
        write_transcript(&d, &f, &segs).unwrap();
        assert!(!d.join("transcript-part-01.md").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn detail_pages_the_transcript_and_reads_the_notes() {
        let d = tmp("detail");
        let mut f = MeetingFile::default();
        f.id = "m".into();
        f.write(&d).unwrap();
        let segs: Vec<Segment> = (0..250)
            .map(|i| seg(i, i as f64, Speaker::You, "one two"))
            .collect();
        write_transcript(&d, &f, &segs).unwrap();
        std::fs::write(d.join("notes.md"), "# Notes").unwrap();
        let a = detail(&d, "m", 0).unwrap();
        assert_eq!(
            (a.segments.len(), a.total_lines, a.words),
            (DETAIL_PAGE, 250, 500)
        );
        assert_eq!(a.notes_md.as_deref(), Some("# Notes"));
        assert!(a.recording_deleted, "no audio.wav in this folder");
        let b = detail(&d, "m", 200).unwrap();
        assert_eq!((b.segments.len(), b.from), (50, 200));
        assert_eq!(b.segments[0].seq, 200);
        assert_eq!(detail(&d, "m", 9999).unwrap().segments.len(), 0);
        assert!(detail(&d.join("nope"), "x", 0).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn deleting_the_recording_keeps_the_text_files() {
        let d = tmp("del");
        for n in [
            "audio.wav",
            "video-001.mp4",
            "video-002.mp4.part",
            "transcript.md",
            "notes.md",
            "meeting.json",
        ] {
            std::fs::write(d.join(n), vec![0u8; 100]).unwrap();
        }
        assert_eq!(recording_bytes(&d), 200);
        assert_eq!(delete_recording(&d).unwrap(), 300);
        let mut left: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, vec!["meeting.json", "notes.md", "transcript.md"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// F18.9c: a WAV whose header was never finished plays after the repair; the unfinished video
    /// piece is given up and the finished one is kept.
    #[test]
    fn a_cut_off_recording_is_repaired() {
        let d = tmp("repair");
        let p = d.join("audio.wav");
        let mut w = am_media::wav::WavAppender::create(&p, 2, 16_000).unwrap();
        w.write_f32(&vec![0.1f32; 2 * 16_000 * 5]).unwrap();
        w.flush().unwrap();
        std::mem::forget(w); // the writer dies without `finish`: the header holds the flushed state
        std::fs::write(d.join("video-001.mp4"), b"whole").unwrap();
        std::fs::write(d.join("video-002.mp4"), b"cut").unwrap();
        let r = repair(&d).unwrap();
        assert!((r.seconds - 5.0).abs() < 0.1, "{}", r.seconds);
        assert_eq!(r.pieces, 1);
        assert!(d.join("video-001.mp4").exists());
        assert!(!d.join("video-002.mp4").exists());
        assert!(d.join("video-002.mp4.part").exists());
        assert!(repair(&d.join("empty")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// M10-R7: a last piece that was finished (has a `moov` box) is not given up.
    #[test]
    fn a_finished_last_piece_is_kept_by_the_repair() {
        let d = tmp("repair-fin");
        let p = d.join("audio.wav");
        let mut w = am_media::wav::WavAppender::create(&p, 2, 16_000).unwrap();
        w.write_f32(&vec![0.1f32; 2 * 16_000 * 2]).unwrap();
        w.flush().unwrap();
        std::mem::forget(w);
        let boxed = |t: &[u8; 4], n: usize| {
            let mut v = ((n + 8) as u32).to_be_bytes().to_vec();
            v.extend_from_slice(t);
            v.extend(std::iter::repeat_n(0u8, n));
            v
        };
        let mut fin = boxed(b"ftyp", 8);
        fin.extend(boxed(b"mdat", 50));
        fin.extend(boxed(b"moov", 20));
        std::fs::write(d.join("video-001.mp4"), &fin).unwrap();
        // a cut-off piece: its mdat claims more than the file holds
        let mut cut = boxed(b"ftyp", 8);
        cut.extend_from_slice(&1000u32.to_be_bytes());
        cut.extend_from_slice(b"mdat");
        std::fs::write(d.join("video-002.mp4"), &cut).unwrap();
        assert!(mp4_is_finished(&d.join("video-001.mp4")));
        assert!(!mp4_is_finished(&d.join("video-002.mp4")));
        std::fs::remove_file(d.join("video-002.mp4")).unwrap();
        let r = repair(&d).unwrap();
        assert_eq!(r.pieces, 1);
        assert!(r.unfinished.is_none());
        assert!(d.join("video-001.mp4").exists());
        assert!(!d.join("video-001.mp4.part").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn list_row_includes_notes_wanted_size_deleted_and_card_counts() {
        let d = tmp("row");
        let mut f = MeetingFile::default();
        f.id = "2026-11-18_10-00_sync".into();
        f.notes.wanted = true;
        f.notes.state = am_core::meeting::NotesState::Done;
        f.notes.seconds = 42;
        f.proposals = vec![
            am_core::meeting::Proposal {
                index: 0,
                title: "A".into(),
                card: Some("AMN-1".into()),
            },
            am_core::meeting::Proposal {
                index: 1,
                title: "B".into(),
                card: None,
            },
        ];
        f.write(&d).unwrap();
        std::fs::write(d.join("audio.wav"), vec![0u8; 4096]).unwrap();
        std::fs::write(d.join("video-001.mp4"), vec![0u8; 8192]).unwrap();
        let r = row(&d, &f);
        assert!(r.notes_wanted);
        assert_eq!((r.cards_created, r.cards_proposed), (1, 2));
        assert_eq!(r.recording_bytes, 4096 + 8192);
        assert!(!r.recording_deleted);
        let det = detail(&d, "2026-11-18_10-00_sync", 0).unwrap();
        assert_eq!(det.notes_seconds, 42);
        delete_recording(&d).unwrap();
        let r2 = row(&d, &f);
        assert_eq!(r2.recording_bytes, 0);
        assert!(r2.recording_deleted);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// M10-R7 (retest): a `moov` box that is cut short, a file with no boxes, a 64-bit box size and a
    /// repair with several finished pieces.
    #[test]
    fn mp4_is_finished_edge_cases() {
        let d = tmp("mp4-edge");
        let w = |n: &str, b: &[u8]| {
            std::fs::write(d.join(n), b).unwrap();
            mp4_is_finished(&d.join(n))
        };
        let boxed = |t: &[u8; 4], n: usize| {
            let mut v = ((n + 8) as u32).to_be_bytes().to_vec();
            v.extend_from_slice(t);
            v.extend(std::iter::repeat_n(0u8, n));
            v
        };
        assert!(!w("empty.mp4", b""), "no boxes");
        assert!(!w("short.mp4", b"abc"), "shorter than a header");
        // moov claims 100 bytes but the file ends after 28: cut off
        let mut cut_moov = boxed(b"ftyp", 8);
        cut_moov.extend_from_slice(&100u32.to_be_bytes());
        cut_moov.extend_from_slice(b"moov");
        cut_moov.extend(std::iter::repeat_n(0u8, 20));
        assert!(!w("cutmoov.mp4", &cut_moov));
        // a 64-bit mdat (size field 1) in front of a whole moov
        let mut big = boxed(b"ftyp", 8);
        big.extend_from_slice(&1u32.to_be_bytes());
        big.extend_from_slice(b"mdat");
        big.extend_from_slice(&(16u64 + 10).to_be_bytes());
        big.extend(std::iter::repeat_n(0u8, 10));
        big.extend(boxed(b"moov", 20));
        assert!(w("big.mp4", &big));
        // a box of size 0 ("to the end of the file") with no moov before it is not finished
        let mut zero = boxed(b"ftyp", 8);
        zero.extend_from_slice(&0u32.to_be_bytes());
        zero.extend_from_slice(b"mdat");
        zero.extend(std::iter::repeat_n(0u8, 30));
        assert!(!w("zero.mp4", &zero));
        // a box smaller than its own header cannot be walked: not finished, and no endless loop
        let mut tiny = boxed(b"ftyp", 8);
        tiny.extend_from_slice(&4u32.to_be_bytes());
        tiny.extend_from_slice(b"free");
        assert!(!w("tiny.mp4", &tiny));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// M10-R7 (retest): two finished pieces both stay; an unfinished last one is still given up.
    #[test]
    fn repair_keeps_finished_pieces_and_still_gives_up_an_unfinished_last_one() {
        let d = tmp("repair-two");
        let p = d.join("audio.wav");
        let mut w = am_media::wav::WavAppender::create(&p, 2, 16_000).unwrap();
        w.write_f32(&vec![0.1f32; 2 * 16_000]).unwrap();
        w.flush().unwrap();
        std::mem::forget(w);
        let boxed = |t: &[u8; 4], n: usize| {
            let mut v = ((n + 8) as u32).to_be_bytes().to_vec();
            v.extend_from_slice(t);
            v.extend(std::iter::repeat_n(0u8, n));
            v
        };
        let mut fin = boxed(b"ftyp", 8);
        fin.extend(boxed(b"moov", 20));
        std::fs::write(d.join("video-001.mp4"), &fin).unwrap();
        std::fs::write(d.join("video-002.mp4"), &fin).unwrap();
        let r = repair(&d).unwrap();
        assert_eq!(r.pieces, 2);
        assert!(r.unfinished.is_none());
        // now the last piece is cut off: it goes to .part, the first one stays
        std::fs::write(d.join("video-003.mp4"), boxed(b"ftyp", 8)).unwrap();
        let r = repair(&d).unwrap();
        assert!(r.unfinished.is_some());
        assert!(d.join("video-003.mp4.part").exists());
        assert!(d.join("video-001.mp4").exists() && d.join("video-002.mp4").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
