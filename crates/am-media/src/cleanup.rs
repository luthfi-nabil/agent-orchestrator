//! Clean-up rules for Whisper output (plan-m10 2.6 "Clean-up"). Each rule counts what it drops, so
//! `meeting.json` can say how many lines were dropped instead of hiding them.
//!
//! * a segment the model itself marks as "no speech" (high no-speech probability, or a marker such as
//!   `[BLANK_AUDIO]`);
//! * the same sentence repeated three or more times in a row (a Whisper loop): the first stays;
//! * a `you` segment that is an echo of an `others` segment (no headphones): overlapping in time and
//!   sharing at least 80 % of its words.
//!
//! A piece with no speech found by the voice detector never reaches the model (see `chunker`).

use crate::speech::Segment;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanStats {
    pub no_speech: u32,
    pub repeats: u32,
    pub echo: u32,
}

impl CleanStats {
    pub fn total(&self) -> u32 {
        self.no_speech + self.repeats + self.echo
    }
    pub fn add(&mut self, o: CleanStats) {
        self.no_speech += o.no_speech;
        self.repeats += o.repeats;
        self.echo += o.echo;
    }
}

/// Words, lower case, without punctuation.
pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// The words of a text as one lower case line: two sentences that differ only in case or
/// punctuation are equal.
pub fn normalized(text: &str) -> String {
    words(text).join(" ")
}

/// Markers Whisper writes for sound without speech.
fn is_marker(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return true;
    }
    let bracketed = (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('(') && t.ends_with(')'))
        || (t.starts_with('*') && t.ends_with('*'));
    bracketed && !t.contains(' ')
        || t.contains("blank_audio")
        || t == "[music]"
        || t == "(music)"
        || t == "[silence]"
        || t == "[noise]"
}

/// Drops segments with no speech. `threshold` is the no-speech probability above which a segment goes
/// (0.6 by default in the worker).
pub fn drop_no_speech(segs: Vec<Segment>, threshold: f32) -> (Vec<Segment>, CleanStats) {
    let mut stats = CleanStats::default();
    let kept = segs
        .into_iter()
        .filter(|s| {
            let drop = is_marker(&s.text)
                || normalized(&s.text).is_empty()
                || s.no_speech_prob > threshold;
            if drop {
                stats.no_speech += 1;
            }
            !drop
        })
        .collect();
    (kept, stats)
}

/// Collapses a run of three or more equal sentences (ignoring case and punctuation) to its first.
pub fn drop_repeats(segs: Vec<Segment>, min_run: usize) -> (Vec<Segment>, CleanStats) {
    let mut stats = CleanStats::default();
    let mut out: Vec<Segment> = Vec::with_capacity(segs.len());
    let mut i = 0;
    while i < segs.len() {
        let key = normalized(&segs[i].text);
        let mut j = i + 1;
        while j < segs.len() && normalized(&segs[j].text) == key && !key.is_empty() {
            j += 1;
        }
        let run = j - i;
        if run >= min_run.max(2) {
            stats.repeats += (run - 1) as u32;
            out.push(segs[i].clone());
        } else {
            out.extend_from_slice(&segs[i..j]);
        }
        i = j;
    }
    (out, stats)
}

/// Share of the words of `a` that also occur in `b` (0.0 to 1.0).
pub fn word_overlap(a: &str, b: &str) -> f64 {
    let wa = words(a);
    if wa.is_empty() {
        return 0.0;
    }
    let mut pool = words(b);
    let mut hit = 0usize;
    for w in &wa {
        if let Some(pos) = pool.iter().position(|x| x == w) {
            pool.swap_remove(pos);
            hit += 1;
        }
    }
    hit as f64 / wa.len() as f64
}

/// Drops `you` segments that echo an `others` segment: they overlap in time and share at least `share`
/// (0.8) of their words. Returns the kept `you` segments.
pub fn drop_echo(you: Vec<Segment>, others: &[Segment], share: f64) -> (Vec<Segment>, CleanStats) {
    let mut stats = CleanStats::default();
    let kept = you
        .into_iter()
        .filter(|y| {
            let echo = others.iter().any(|o| {
                o.start < y.end && y.start < o.end && word_overlap(&y.text, &o.text) >= share
            });
            if echo {
                stats.echo += 1;
            }
            !echo
        })
        .collect();
    (kept, stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64, text: &str, nsp: f32) -> Segment {
        Segment {
            start,
            end,
            text: text.into(),
            lang: None,
            no_speech_prob: nsp,
        }
    }

    #[test]
    fn no_speech_segments_and_markers_go() {
        let segs = vec![
            seg(0.0, 1.0, " Hello there", 0.1),
            seg(1.0, 2.0, "[BLANK_AUDIO]", 0.2),
            seg(2.0, 3.0, "(music)", 0.0),
            seg(3.0, 4.0, "Thank you.", 0.9),
            seg(4.0, 5.0, " ", 0.0),
            seg(5.0, 6.0, "[Dia berkata ya]", 0.1), // brackets with words in them are speech
        ];
        let (kept, st) = drop_no_speech(segs, 0.6);
        assert_eq!(
            kept.iter().map(|s| s.text.trim()).collect::<Vec<_>>(),
            vec!["Hello there", "[Dia berkata ya]"]
        );
        assert_eq!(st.no_speech, 4);
    }

    #[test]
    fn a_loop_of_three_or_more_keeps_the_first() {
        let mk = |t: &str, i: usize| seg(i as f64, i as f64 + 1.0, t, 0.0);
        let segs = vec![
            mk("Okay.", 0),
            mk("Terima kasih.", 1),
            mk("terima kasih", 2),
            mk("Terima kasih!", 3),
            mk("Terima kasih.", 4),
            mk("Next topic", 5),
            mk("Yes.", 6),
            mk("Yes.", 7), // only twice: kept
            mk("Done", 8),
        ];
        let (kept, st) = drop_repeats(segs, 3);
        let texts: Vec<_> = kept.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                "Okay.",
                "Terima kasih.",
                "Next topic",
                "Yes.",
                "Yes.",
                "Done"
            ]
        );
        assert_eq!(st.repeats, 3);
    }

    #[test]
    fn echo_is_dropped_only_when_it_overlaps_and_shares_the_words() {
        let others = vec![seg(10.0, 14.0, "We should ship the release on Friday", 0.0)];
        let you = vec![
            seg(10.3, 14.2, "we should ship the release on friday", 0.0), // echo
            seg(10.3, 14.2, "No I think Monday is better", 0.0),          // overlaps, other words
            seg(30.0, 33.0, "We should ship the release on Friday", 0.0), // same words, other time
            seg(11.0, 13.0, "ship the release on Friday okay then", 0.0), // 5 of 7 words: kept
        ];
        let (kept, st) = drop_echo(you, &others, 0.8);
        assert_eq!(kept.len(), 3);
        assert_eq!(st.echo, 1);
        assert!(kept
            .iter()
            .all(|s| s.text != "we should ship the release on friday"));
    }

    #[test]
    fn overlap_counts_each_word_once() {
        assert!((word_overlap("a b a", "a b") - 2.0 / 3.0).abs() < 1e-9);
        assert_eq!(word_overlap("", "a"), 0.0);
        assert_eq!(word_overlap("Hello, World!", "world hello"), 1.0);
    }

    #[test]
    fn stats_add_up() {
        let mut a = CleanStats {
            no_speech: 1,
            repeats: 2,
            echo: 3,
        };
        a.add(CleanStats {
            no_speech: 1,
            repeats: 0,
            echo: 1,
        });
        assert_eq!(a.total(), 8);
    }
}
