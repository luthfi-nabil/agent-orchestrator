//! Demo data for one meeting's page (`AM_DEMO=1`; M10-F04). Sample lines and notes come from
//! `design/mock-meetings.js`. A step that runs (transcribing, writing notes) moves on by itself so
//! the progress, the states and the "Create card" flow can be tried.

use std::collections::HashMap;

use crate::media::*;

fn seg(t: u32, who: Speaker, lang: &str, text: &str) -> TrLine {
    TrLine::Seg(SegLine {
        t,
        speaker: who,
        lang: lang.into(),
        text: text.into(),
    })
}

fn sample_lines() -> Vec<TrLine> {
    use Speaker::*;
    vec![
        seg(4, Others, "id", "Oke, kita mulai ya. Agenda hari ini: status export invoice ke PDF, terus bug pembulatan pajak."),
        seg(15, You, "id", "Siap. Untuk export PDF, API-nya sudah selesai kemarin, tinggal bagian UI."),
        seg(27, Others, "en", "Great. Is INV-13 merged, or is it still in review?"),
        seg(33, You, "en", "Still in review. The reviewer agent flagged one rounding case, I will check it today."),
        seg(62, Others, "id", "Soal pembulatan, klien minta dibulatkan per baris, bukan per total invoice."),
        seg(75, You, "id", "Berarti kita ubah di tax module, per line item. Itu perlu test case baru juga."),
        seg(88, You, "id", "Saya minta agent api-dev kerjakan, deadline-nya hari Rabu."),
        seg(101, Others, "en", "Wednesday works. One more thing: the PDF export timed out twice on the staging server last night."),
        TrLine::Muted { from: 730, to: 842 },
        seg(848, You, "en", "Sorry, I was on mute. The timeout is the renderer, not our code. A retry would cover it."),
        seg(861, Others, "id", "Setuju, tambahkan retry. Tapi maksimal tiga kali ya, jangan sampai looping."),
        seg(1120, Others, "en", "Do we support invoices with two currencies yet? The vendor asked about it."),
        seg(1131, You, "en", "Not yet. Nobody has decided who owns that, so it is an open question."),
        seg(1885, Others, "id", "Oke, itu saja dari saya. Terima kasih semuanya."),
    ]
}

pub fn sample_proposals(made: usize) -> Vec<Proposal> {
    let p = |i: usize, title: &str, detail: &str, who: &str, prio: Prio, at: &str| Proposal {
        index: i,
        title: title.into(),
        detail: detail.into(),
        assignee: who.into(),
        priority: prio,
        at: at.into(),
        card: (i < made).then(|| format!("INV-{}", 21 + i)),
    };
    vec![
        p(0, "Round tax per line item, not per invoice total", "The client wants each line rounded, then summed. Change the tax module and add test cases for the new rule.", "api-dev", Prio::High, "00:01:02"),
        p(1, "Retry the PDF export when the renderer times out", "Two timeouts on staging last night. Retry at most three times, then show the error.", "api-dev", Prio::Medium, "00:14:21"),
        p(2, "Decide who owns invoices with two currencies", "The vendor asked. No owner yet; write down what is needed before any build work.", "", Prio::Low, "00:18:40"),
    ]
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

const NOTES_MD: &str = "# Weekly sync\n\n2026-11-16 10:00 · 1 h 00 min · speakers: You, Others\n\n## Summary\n\n- PDF export of invoices: the API part is finished, the screen part is left.\n- The client wants tax rounded per line, not per invoice total.\n- The PDF export timed out twice on staging; a retry (three times at most) was agreed.\n\n## Decisions\n\n- Tax is rounded per line item, then summed.\n- The PDF export retries at most three times when the renderer times out.\n\n## Action items\n\n- **You:** Check the rounding case the reviewer agent flagged on INV-13 (today)\n- **api-dev (agent):** Change the tax module to per-line rounding (Wednesday 18 Nov)\n\n## Open questions\n\n- Who owns invoices with two currencies?\n";

/// What the demo keeps per meeting besides its list row.
pub struct Extra {
    pub proposals: Vec<Proposal>,
    pub total_lines: u32,
    pub shown: usize,
    /// Seconds into the running step.
    pub step_s: u32,
}

#[derive(Default)]
pub struct Details {
    extra: HashMap<String, Extra>,
}

impl Details {
    pub fn extra(&mut self, r: &MeetingRow) -> &mut Extra {
        self.extra.entry(r.id.clone()).or_insert_with(|| {
            let done_notes = r.state == MeetingState::Done && r.notes == NotesMark::Done;
            let made = r.cards.map_or(0, |c| c.0 as usize);
            Extra {
                proposals: if done_notes && r.cards != Some((0, 0)) {
                    sample_proposals(made)
                } else {
                    Vec::new()
                },
                total_lines: if r.id == "weekly" { 1482 } else { 14 },
                shown: 14,
                step_s: 0,
            }
        })
    }

    pub fn remove(&mut self, id: &str) {
        self.extra.remove(id);
    }

    /// Build the page data of one meeting from its row.
    pub fn detail(
        &mut self,
        r: &MeetingRow,
        folder: &std::path::Path,
        model: &str,
        wait: Option<Wait>,
    ) -> MeetingDetail {
        let e = self.extra(r);
        let transcript = matches!(r.state, MeetingState::Done | MeetingState::WritingNotes)
            || r.state == MeetingState::Failed(FailedStep::Notes);
        let mut lines = if transcript {
            sample_lines()
        } else {
            Vec::new()
        };
        // Pages past the first are the same lines moved on in time.
        let mut t = 1900;
        while transcript && lines.len() < e.shown {
            t += 17;
            lines.push(seg(
                t,
                if lines.len() % 2 == 0 {
                    Speaker::You
                } else {
                    Speaker::Others
                },
                "id",
                "Lanjut ya, ini bagian berikutnya dari pembicaraan.",
            ));
        }
        let notes_ok = r.state == MeetingState::Done && r.notes == NotesMark::Done;
        let progress = (r.state == MeetingState::Transcribing).then(|| StepProgress {
            pct: (e.step_s * 8).min(99) as u8,
            left: format!(
                "about {} min left (estimate) · {model} on NVIDIA RTX 4060",
                6u32.saturating_sub(e.step_s / 8)
            ),
        });
        let reason = match r.state {
            MeetingState::Failed(FailedStep::Record) => Some("the disk had less than 300 MB left at 00:47:12. The files were closed properly and can be played.".to_owned()),
            MeetingState::Failed(FailedStep::Transcribe) => Some("the graphics card ran out of memory at 62 %. Nothing of the recording is lost.".to_owned()),
            MeetingState::Failed(FailedStep::Notes) => Some("the notes agent did not report done within 20 minutes and was stopped.".to_owned()),
            _ => None,
        };
        // "Standup" is the demo's past Realtime meeting; the others ran After finished.
        let (realtime, topic, suggestions) = if r.id == "standup" {
            let (topic, sugs) = crate::fake_assist::past_demo();
            (true, Some(topic), sugs)
        } else {
            (false, None, Vec::new())
        };
        MeetingDetail {
            row: r.clone(),
            source: if r.mode == RecMode::Video {
                "Window: Meet · Weekly sync (chrome.exe)".into()
            } else {
                String::new()
            },
            model: model.into(),
            language: "Auto: Indonesian or English".into(),
            gpu: true,
            took_s: transcript.then_some(312),
            dir: folder.join(crate::meeting::folder_line(r).trim_end_matches('\\')),
            files: 11,
            video_pieces: if r.mode == RecMode::Video { 7 } else { 0 },
            reason,
            kept: "audio.wav (47 min), 4 video pieces".into(),
            cut_at: "16:29".into(),
            wait,
            progress,
            words: 9420,
            notes_secs: 72 + e.step_s,
            summary: if notes_ok {
                strings(&["PDF export of invoices: the API part is finished, the screen part is left. INV-13 is still in review because of one rounding case.", "The client wants tax rounded per line, not per invoice total. This changes the tax module and needs new tests.", "The PDF export timed out twice on staging. The cause is the renderer; a retry (three times at most) was agreed.", "Invoices with two currencies are not supported and nobody owns the topic yet."])
            } else {
                Vec::new()
            },
            decisions: if notes_ok {
                strings(&[
                    "Tax is rounded per line item, then summed.",
                    "The PDF export retries at most three times when the renderer times out.",
                ])
            } else {
                Vec::new()
            },
            actions: if notes_ok {
                strings(&["**You:** Check the rounding case the reviewer agent flagged on INV-13 · today", "**api-dev (agent):** Change the tax module to per-line rounding · Wednesday 18 Nov", "**Others:** Send the staging logs of the two timeouts · no date said"])
            } else {
                Vec::new()
            },
            proposals: e.proposals.clone(),
            proposal_hint: None,
            notes_md: if notes_ok {
                NOTES_MD.to_owned()
            } else {
                String::new()
            },
            lines,
            total_lines: if transcript { e.total_lines } else { 0 },
            dropped: 14,
            realtime,
            topic,
            suggestions,
        }
    }

    /// The next page of lines.
    pub fn more(&mut self, r: &MeetingRow, from: usize) {
        let e = self.extra(r);
        e.shown = (from + PAGE_LINES).min(e.total_lines as usize);
    }
}
