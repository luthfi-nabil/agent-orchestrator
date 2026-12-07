# Backend Developer, milestone 10 (AMN-26), 2026-11-17

## M10-B02 formats in am-core: done
- `am-core/src/meeting.rs` (new): `MeetingFile` (meeting.json, all fields serde-default, newer schema never rewritten), enums, `Segment` + `parse_segments`/`segments_to_jsonl`, `slug`/`folder_name`/`unique_folder_name`, `transcript_md`/`transcript_paragraphs` (mute and device-gap lines), `split_parts` (12,000 / 6,000 words), `missing_sections`, `read_proposed_cards` (tolerant), `section_text`, `append_card_created`, size estimates, free-space rules, `list_meetings`, `MeetingView`, `MeetingRow`, `SegmentView`.
- `am-core/src/media.rs` (new): `MediaSettings` (+ load/save, sanitize), `SpeechLanguage`, `VideoResolution`, `VideoQuality`, `SourceRef`, `MODELS` list, paths.
- `layout.rs`: `meetings_dir()`, `meeting_dir(id)`, `meeting(id) -> MeetingLayout`, `MEETING_GIT_EXCLUDES`.
- `attachment.rs`: kind `Audio`, left out of `prompt_block`.
- `eventlog.rs`: 8 kinds + `is_meeting_group()`; one match arm added in `am-engine/src/activity.rs` (NotShown).
- `am-engine/src/api.rs`: `FloorView.meeting: Option<MeetingView>` (re-exports `MeetingView`); `floor.rs` sets `None`.
- Tests: 224 am-core tests (about 25 new), am-engine all green with `--no-fail-fast`. One am-engine test (`memory_extra::clear_summary_timeout...`) failed once in the full run (timing) and passed alone and on re-run.

## M10-B03 sound: not started
`docs/spike-media.md` does not exist yet (and `crates/am-media` holds only a Cargo.lock), so the condition was not met.
