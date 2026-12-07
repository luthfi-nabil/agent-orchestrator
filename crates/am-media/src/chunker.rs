//! Cutting a track at silences into pieces of at most 30 seconds (plan-m10 2.6 "Cutting").
//!
//! A silent piece is never sent to the model: that is the main guard against Whisper inventing text
//! (F18.4g). Whisper picks one language per piece it is given, so cutting at silences is also what lets a
//! meeting change language from one sentence to the next.
//!
//! The voice detector is a trait: the Silero model through whisper.cpp (`whisper_backend::SileroVad`,
//! feature `whisper`) or the in-house [`EnergyVad`] (a loudness rule; used when the voice model is not
//! there and in tests).

use crate::{Result, RATE_SPEECH};

/// Finds where there is speech in a 16 kHz mono buffer. Ranges are in seconds, sorted, not overlapping.
pub trait VoiceDetector: Send {
    fn speech_ranges(&mut self, samples: &[f32]) -> Result<Vec<(f64, f64)>>;
}

/// A piece of a track: sample positions in the whole track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub start: usize,
    pub end: usize,
}

impl Piece {
    pub fn start_secs(&self) -> f64 {
        self.start as f64 / RATE_SPEECH as f64
    }
    pub fn end_secs(&self) -> f64 {
        self.end as f64 / RATE_SPEECH as f64
    }
    pub fn len_secs(&self) -> f64 {
        (self.end - self.start) as f64 / RATE_SPEECH as f64
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ChunkerConfig {
    /// Longest piece of speech, before padding. The model takes 30 s.
    pub max_secs: f64,
    /// Speech stretches closer than this are one piece (while they fit in `max_secs`).
    pub merge_gap_secs: f64,
    /// Sound kept before and after the speech so word edges are not cut.
    pub pad_secs: f64,
    /// A speech stretch shorter than this is noise (a click) and is dropped.
    pub min_speech_secs: f64,
}

impl Default for ChunkerConfig {
    fn default() -> Self {
        ChunkerConfig {
            max_secs: 28.0,
            merge_gap_secs: 1.0,
            pad_secs: 0.25,
            min_speech_secs: 0.2,
        }
    }
}

pub struct Chunker {
    cfg: ChunkerConfig,
    vad: Box<dyn VoiceDetector>,
}

impl Chunker {
    pub fn new(vad: Box<dyn VoiceDetector>) -> Self {
        Chunker {
            cfg: ChunkerConfig::default(),
            vad,
        }
    }

    pub fn with_config(vad: Box<dyn VoiceDetector>, cfg: ChunkerConfig) -> Self {
        Chunker { cfg, vad }
    }

    /// The pieces of one track. Empty when the track holds no speech.
    pub fn cut(&mut self, samples: &[f32]) -> Result<Vec<Piece>> {
        let ranges = self.vad.speech_ranges(samples)?;
        Ok(pieces_from_ranges(&ranges, samples.len(), &self.cfg))
    }
}

/// Turns speech ranges into pieces: drops blips, splits very long speech, merges close stretches while
/// they fit, adds padding without letting neighbours overlap. Pure.
pub fn pieces_from_ranges(
    ranges: &[(f64, f64)],
    total_samples: usize,
    cfg: &ChunkerConfig,
) -> Vec<Piece> {
    let total_secs = total_samples as f64 / RATE_SPEECH as f64;
    // 1. blips out, long speech split into slices of at most max_secs
    let mut parts: Vec<(f64, f64)> = Vec::new();
    for &(s, e) in ranges {
        let (s, e) = (s.max(0.0), e.min(total_secs));
        if e - s < cfg.min_speech_secs {
            continue;
        }
        let mut a = s;
        while e - a > cfg.max_secs {
            parts.push((a, a + cfg.max_secs));
            a += cfg.max_secs;
        }
        parts.push((a, e));
    }
    // 2. merge close stretches while the piece stays within max_secs
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (s, e) in parts {
        match merged.last_mut() {
            Some(last) if s - last.1 < cfg.merge_gap_secs && e - last.0 <= cfg.max_secs => {
                last.1 = e
            }
            _ => merged.push((s, e)),
        }
    }
    // 3. padding: at most half the gap to a neighbour, so pieces never overlap
    let mut out = Vec::with_capacity(merged.len());
    for (i, &(s, e)) in merged.iter().enumerate() {
        let before = if i == 0 {
            s
        } else {
            (s - merged[i - 1].1) / 2.0
        };
        let after = if i + 1 == merged.len() {
            total_secs - e
        } else {
            (merged[i + 1].0 - e) / 2.0
        };
        let start = ((s - cfg.pad_secs.min(before).max(0.0)) * RATE_SPEECH as f64).round() as usize;
        let end = (((e + cfg.pad_secs.min(after).max(0.0)) * RATE_SPEECH as f64).round() as usize)
            .min(total_samples);
        if end > start {
            out.push(Piece { start, end });
        }
    }
    out
}

/// A loudness rule: a frame is speech when it is clearly louder than the quiet of the track. It needs no
/// model file. Digital silence and the hiss of a quiet microphone give no speech at all.
#[derive(Debug, Clone, Copy)]
pub struct EnergyVad {
    pub frame_ms: u32,
    /// Below this level (RMS, 1.0 is full scale) nothing is speech: about -50 dBFS.
    pub floor: f32,
    /// How many times louder than the quiet of the track a frame must be.
    pub ratio: f32,
    /// Speech frames closer than this are one stretch.
    pub hangover_ms: u32,
}

impl Default for EnergyVad {
    fn default() -> Self {
        EnergyVad {
            frame_ms: 30,
            floor: 0.003,
            ratio: 3.0,
            hangover_ms: 300,
        }
    }
}

impl VoiceDetector for EnergyVad {
    fn speech_ranges(&mut self, samples: &[f32]) -> Result<Vec<(f64, f64)>> {
        let frame = (RATE_SPEECH as usize * self.frame_ms as usize / 1000).max(1);
        if samples.len() < frame {
            return Ok(Vec::new());
        }
        let rms: Vec<f32> = samples
            .chunks_exact(frame)
            .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / frame as f32).sqrt())
            .collect();
        // the quiet of the track: the 10th percentile of the frame levels
        let mut sorted = rms.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let quiet = sorted[sorted.len() / 10];
        let loud = sorted[sorted.len() * 9 / 10];
        // a track with no dynamics at all is a steady noise, not speech (speech has pauses between words)
        if loud < quiet * 1.5 && loud < 0.02 {
            return Ok(Vec::new());
        }
        // the quiet of the track times the ratio, but never above a share of the loud parts, so a track of
        // continuous speech (whose quietest tenth is speech too) is still found
        let threshold = self.floor.max((quiet * self.ratio).min(loud * 0.3));
        let hang = (self.hangover_ms / self.frame_ms.max(1)) as usize;
        let frame_secs = frame as f64 / RATE_SPEECH as f64;
        let mut ranges: Vec<(usize, usize)> = Vec::new(); // frame indexes
        for (i, &r) in rms.iter().enumerate() {
            if r <= threshold {
                continue;
            }
            match ranges.last_mut() {
                Some(l) if i - l.1 <= hang => l.1 = i + 1,
                _ => ranges.push((i, i + 1)),
            }
        }
        Ok(ranges
            .into_iter()
            .map(|(a, b)| (a as f64 * frame_secs, b as f64 * frame_secs))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: usize = RATE_SPEECH as usize;

    /// A cheap stand-in for speech: a tone with a slow wobble, amplitude `amp`.
    fn speech(secs: f64, amp: f32) -> Vec<f32> {
        (0..(secs * R as f64) as usize)
            .map(|n| {
                let t = n as f32 / R as f32;
                (t * 2.0 * std::f32::consts::PI * 180.0).sin()
                    * amp
                    * (0.5 + 0.5 * (t * 9.0).sin()).powi(2)
            })
            .collect()
    }

    fn hiss(secs: f64, amp: f32) -> Vec<f32> {
        let mut x = 12345u32;
        (0..(secs * R as f64) as usize)
            .map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                ((x >> 8) as f32 / 8_388_608.0 - 1.0) * amp
            })
            .collect()
    }

    fn cut(track: &[f32]) -> Vec<Piece> {
        Chunker::new(Box::new(EnergyVad::default()))
            .cut(track)
            .unwrap()
    }

    /// F18.4g: ten minutes of silence on a track give no piece, so no segment.
    #[test]
    fn ten_minutes_of_silence_give_no_piece() {
        assert!(cut(&vec![0.0; R * 600]).is_empty());
        // also the hiss of a quiet microphone
        assert!(cut(&hiss(600.0, 0.001)).is_empty());
    }

    #[test]
    fn speech_between_silences_is_cut_out_with_padding() {
        let mut t = hiss(3.0, 0.0008);
        t.extend(speech(4.0, 0.2));
        t.extend(hiss(5.0, 0.0008));
        let p = cut(&t);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(
            p[0].start_secs() > 2.5 && p[0].start_secs() < 3.0,
            "{:?}",
            p[0]
        );
        assert!(p[0].end_secs() > 7.0 && p[0].end_secs() < 7.6, "{:?}", p[0]);
    }

    #[test]
    fn a_long_pause_makes_two_pieces_a_short_pause_one() {
        let mut t = speech(2.0, 0.2);
        t.extend(hiss(0.5, 0.0008));
        t.extend(speech(2.0, 0.2));
        t.extend(hiss(4.0, 0.0008));
        t.extend(speech(2.0, 0.2));
        let p = cut(&t);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].len_secs() > 4.4 && p[0].len_secs() < 5.4);
        assert!(p[0].end <= p[1].start, "pieces overlap");
    }

    #[test]
    fn continuous_speech_is_cut_into_pieces_of_at_most_thirty_seconds() {
        let t = speech(95.0, 0.2);
        let p = cut(&t);
        assert!(p.len() >= 4, "{p:?}");
        assert!(p.iter().all(|x| x.len_secs() <= 30.0), "{p:?}");
        // nothing is lost: the pieces cover the speech from start to end
        assert!(p[0].start_secs() < 0.2);
        assert!(p.last().unwrap().end_secs() > 94.5);
        for w in p.windows(2) {
            assert!(w[0].end <= w[1].start);
            assert!((w[1].start - w[0].end) as f64 / (R as f64) < 0.6);
        }
    }

    #[test]
    fn a_click_is_not_speech() {
        let mut t = hiss(2.0, 0.0008);
        t.extend(vec![0.5; 160]); // 10 ms click
        t.extend(hiss(2.0, 0.0008));
        assert!(cut(&t).is_empty());
    }

    #[test]
    fn pieces_from_ranges_handles_the_edges() {
        let cfg = ChunkerConfig::default();
        // padding stops at the start and the end of the track
        let p = pieces_from_ranges(&[(0.0, 1.0), (9.0, 10.0)], 10 * R, &cfg);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].start, 0);
        assert_eq!(p[1].end, 10 * R);
        // ranges past the end are cut
        let p = pieces_from_ranges(&[(8.0, 15.0)], 10 * R, &cfg);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].end, 10 * R);
        // no ranges, no pieces
        assert!(pieces_from_ranges(&[], 10 * R, &cfg).is_empty());
        // a very long range is split
        let p = pieces_from_ranges(&[(0.0, 70.0)], 70 * R, &cfg);
        assert!(p.len() >= 3 && p.iter().all(|x| x.len_secs() <= 30.0));
    }
}
