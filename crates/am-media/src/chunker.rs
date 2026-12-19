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

// ---- the streaming form (plan-m11 2.3 and 2.13, change C1) ---------------------------------------

/// Timing rules of the streaming cutter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamConfig {
    /// A piece is cut at this length when the speech does not pause (12 s live).
    pub max_secs: f64,
    /// A silence this long ends a piece (0.5 s live).
    pub pause_secs: f64,
    /// A piece shorter than this waits for the next one of the track (2 s: short pieces get the
    /// language wrong more often, `spike-live.md`).
    pub min_piece_secs: f64,
    /// A short piece waits at most this long for more speech, then goes out as it is.
    pub join_gap_secs: f64,
    /// Sound kept before and after the speech so word edges are not cut.
    pub pad_secs: f64,
    /// After a cut at the cap the next piece starts this much before the cut.
    pub overlap_secs: f64,
    /// A cut at the cap falls in the quietest stretch of this last part of the piece (3 s).
    pub cut_window_secs: f64,
    /// Length of the quiet stretch looked for (0.1 s).
    pub quiet_secs: f64,
    /// A speech stretch shorter than this is noise.
    pub min_speech_secs: f64,
}

impl StreamConfig {
    /// The live pass: 12 s and 0.5 s.
    pub fn live() -> Self {
        StreamConfig {
            max_secs: 12.0,
            pause_secs: 0.5,
            min_piece_secs: 2.0,
            join_gap_secs: 3.0,
            pad_secs: 0.25,
            overlap_secs: 0.25,
            cut_window_secs: 3.0,
            quiet_secs: 0.1,
            min_speech_secs: 0.2,
        }
    }
}

/// A finished piece of a running track.
#[derive(Clone, PartialEq)]
pub struct LivePiece {
    /// Sample positions in the whole track.
    pub start: usize,
    pub end: usize,
    pub samples: Vec<f32>,
    /// True when the piece was cut at the length cap in the middle of speech: the next piece starts
    /// `overlap_secs` earlier and the last line is its hint.
    pub capped: bool,
}

impl std::fmt::Debug for LivePiece {
    // the sound itself is never printed
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "LivePiece {{ {:.2}s..{:.2}s, capped: {} }}",
            self.start_secs(),
            self.end_secs(),
            self.capped
        )
    }
}

impl LivePiece {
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

/// Cuts a track while it is still being recorded: sound is pushed in as it comes and finished pieces
/// come out. A piece ends at a pause of `pause_secs`, or at `max_secs`, where it is cut at the quietest
/// 0.1 s of its last 3 s (a cut at exactly the cap lost a word in the spike). A silent stretch is never
/// a piece. The tail that is not yet a piece stays inside; [`StreamChunker::finish`] gives it out.
pub struct StreamChunker {
    cfg: StreamConfig,
    vad: Box<dyn VoiceDetector>,
    buf: Vec<f32>,
    /// Track position of `buf[0]`.
    base: usize,
    /// Track position where the last piece ended (pieces never overlap, except by a cap overlap).
    last_end: usize,
    /// The last piece was cut at the cap: the next one starts `overlap_secs` before the cut.
    last_capped: bool,
    /// Track position where the speech that is not yet a piece starts.
    open_from: Option<usize>,
}

const RATE: f64 = RATE_SPEECH as f64;

impl StreamChunker {
    pub fn new(vad: Box<dyn VoiceDetector>, cfg: StreamConfig) -> Self {
        StreamChunker {
            cfg,
            vad,
            buf: Vec::new(),
            base: 0,
            last_end: 0,
            last_capped: false,
            open_from: None,
        }
    }

    /// Seconds of the track received so far.
    pub fn received_secs(&self) -> f64 {
        (self.base + self.buf.len()) as f64 / RATE
    }

    /// Where the speech that has not become a piece yet starts (seconds of the track). Everything
    /// before it is settled.
    pub fn open_from_secs(&self) -> Option<f64> {
        self.open_from.map(|p| p as f64 / RATE)
    }

    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<LivePiece>> {
        self.buf.extend_from_slice(samples);
        self.step(false)
    }

    /// The end of the track: whatever speech is left becomes a piece.
    pub fn finish(&mut self) -> Result<Vec<LivePiece>> {
        self.step(true)
    }

    /// The cut position (seconds in the buffer) for a piece that starts at `from`: the quietest 0.1 s
    /// of the last `cut_window_secs` before `from + max_secs`, never leaving less than `min_piece_secs`.
    fn quiet_cut(&self, from: f64) -> f64 {
        let cap = from + self.cfg.max_secs;
        let lo = (cap - self.cfg.cut_window_secs).max(from + self.cfg.min_piece_secs);
        let win = ((self.cfg.quiet_secs * RATE) as usize).max(1);
        let hop = (win / 2).max(1);
        let mut best: Option<(f32, usize)> = None;
        let mut a = (lo * RATE) as usize;
        let last = ((cap * RATE) as usize).min(self.buf.len());
        while a + win <= last {
            let e = self.buf[a..a + win].iter().map(|s| s * s).sum::<f32>() / win as f32;
            if best.is_none_or(|(b, _)| e <= b) {
                best = Some((e, a));
            }
            a += hop;
        }
        match best {
            Some((_, a)) => (a + win / 2) as f64 / RATE,
            None => cap.min(self.buf.len() as f64 / RATE),
        }
    }

    fn step(&mut self, flush: bool) -> Result<Vec<LivePiece>> {
        let c = self.cfg;
        let len = self.buf.len() as f64 / RATE;
        let ranges = self.vad.speech_ranges(&self.buf)?;
        // 1. speech stretches, joined across pauses shorter than `pause_secs`
        let mut groups: Vec<(f64, f64)> = Vec::new();
        for (s, e) in ranges {
            let (s, e) = (s.max(0.0), e.min(len));
            if e - s < c.min_speech_secs {
                continue;
            }
            match groups.last_mut() {
                Some(g) if s - g.1 < c.pause_secs => g.1 = e,
                _ => groups.push((s, e)),
            }
        }
        // 2. a short piece is joined to the next one when that follows soon
        let short = |g: &(f64, f64)| (g.1 - g.0) + 2.0 * c.pad_secs < c.min_piece_secs;
        let mut cands: Vec<(f64, f64)> = Vec::new();
        for g in groups {
            match cands.last_mut() {
                Some(l) if short(l) && g.0 - l.1 < c.join_gap_secs => l.1 = g.1,
                _ => cands.push(g),
            }
        }
        // 3. which of them are finished
        let mut open: Option<(f64, f64)> = None;
        if let Some(&tail) = cands.last() {
            let quiet = len - tail.1;
            let need = if short(&tail) {
                c.join_gap_secs
            } else {
                c.pause_secs
            };
            if !flush && quiet < need {
                open = cands.pop();
            }
        }
        let mut out = Vec::new();
        for (s, e) in cands {
            self.emit(&mut out, s, e, len);
        }
        // 4. the open tail: only cut at the cap
        let mut keep_from = match open {
            Some((s, _)) => {
                let mut start = (s - c.pad_secs).max(0.0);
                while len - start >= c.max_secs {
                    let cut = self.quiet_cut(start);
                    self.push_piece(&mut out, start, cut, true);
                    start = (cut - c.overlap_secs).max(0.0);
                }
                Some(start)
            }
            None => None,
        };
        // 5. trim what is settled
        let drop_to = if flush {
            self.buf.len()
        } else {
            match keep_from {
                Some(k) => (k * RATE) as usize,
                None => self
                    .buf
                    .len()
                    .saturating_sub((c.pad_secs * RATE).ceil() as usize),
            }
        };
        let drop_to = drop_to.min(self.buf.len());
        self.buf.drain(..drop_to);
        self.base += drop_to;
        if flush {
            keep_from = None;
        }
        self.open_from = keep_from.map(|k| self.base + (k * RATE) as usize - drop_to);
        Ok(out)
    }

    /// A finished stretch of speech `(s, e)` (seconds in the buffer) as one or more pieces.
    fn emit(&mut self, out: &mut Vec<LivePiece>, s: f64, e: f64, len: f64) {
        let c = self.cfg;
        let mut start = (s - c.pad_secs).max(0.0);
        let end = (e + c.pad_secs).min(len);
        while end - start > c.max_secs {
            let cut = self.quiet_cut(start);
            self.push_piece(out, start, cut, true);
            start = (cut - c.overlap_secs).max(0.0);
        }
        self.push_piece(out, start, end, false);
    }

    fn push_piece(&mut self, out: &mut Vec<LivePiece>, start: f64, end: f64, capped: bool) {
        let a = ((start * RATE) as usize).min(self.buf.len());
        let b = ((end * RATE) as usize).min(self.buf.len());
        // pieces never overlap, except for the overlap of a cut at the cap
        let abs_a = if self.last_capped {
            self.base + a
        } else {
            (self.base + a).max(self.last_end)
        };
        let abs_b = self.base + b;
        if abs_b <= abs_a {
            return;
        }
        let samples = self.buf[abs_a - self.base..abs_b - self.base].to_vec();
        self.last_end = abs_b;
        self.last_capped = capped;
        out.push(LivePiece {
            start: abs_a,
            end: abs_b,
            samples,
            capped,
        });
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

    /// A tone of constant loudness (no natural dips).
    fn steady(secs: f64, amp: f32) -> Vec<f32> {
        (0..(secs * R as f64) as usize)
            .map(|n| (n as f32 / R as f32 * 2.0 * std::f32::consts::PI * 180.0).sin() * amp)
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

    // ---- the streaming form ----

    fn live() -> StreamChunker {
        StreamChunker::new(Box::new(EnergyVad::default()), StreamConfig::live())
    }

    /// Feeds a track in pieces of 0.5 s like the tap does; the pieces come out in time order.
    fn stream(track: &[f32], finish: bool) -> (StreamChunker, Vec<LivePiece>) {
        let mut c = live();
        let mut out = Vec::new();
        for b in track.chunks(R / 2) {
            out.extend(c.push(b).unwrap());
        }
        if finish {
            out.extend(c.finish().unwrap());
        }
        (c, out)
    }

    #[test]
    fn ten_minutes_of_silence_give_no_live_piece() {
        let (c, p) = stream(&vec![0.0; R * 600], true);
        assert!(p.is_empty());
        assert!(c.open_from_secs().is_none());
        let (_, p) = stream(&hiss(120.0, 0.001), true);
        assert!(p.is_empty());
    }

    /// A piece ends at a pause of half a second; it comes out as soon as the pause has passed, not at
    /// the end of the track.
    #[test]
    fn a_pause_ends_a_piece_and_it_comes_out_at_once() {
        let mut t = hiss(2.0, 0.0008);
        t.extend(speech(4.0, 0.2));
        t.extend(hiss(1.5, 0.0008));
        t.extend(speech(3.0, 0.2));
        t.extend(hiss(1.5, 0.0008));
        let (_, p) = stream(&t, false);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(
            p[0].start_secs() > 1.5 && p[0].start_secs() < 2.0,
            "{:?}",
            p[0]
        );
        assert!(p[0].end_secs() > 5.9 && p[0].end_secs() < 6.6, "{:?}", p[0]);
        assert!(p[0].end <= p[1].start, "pieces overlap");
        assert!(!p[0].capped && !p[1].capped);
        assert_eq!(p[0].samples.len(), p[0].end - p[0].start);
        // the first one was out before the second sentence ended
        let mut c = live();
        let mut first_at = None;
        for (i, b) in t.chunks(R / 2).enumerate() {
            if !c.push(b).unwrap().is_empty() && first_at.is_none() {
                first_at = Some(i as f64 * 0.5);
            }
        }
        assert!(first_at.unwrap() < 8.0, "{first_at:?}");
    }

    /// A pause shorter than half a second does not end the piece.
    #[test]
    fn a_short_pause_stays_inside_the_piece() {
        let mut t = speech(2.5, 0.2);
        t.extend(hiss(0.3, 0.0008));
        t.extend(speech(2.5, 0.2));
        t.extend(hiss(2.0, 0.0008));
        let (_, p) = stream(&t, true);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].len_secs() > 5.3);
    }

    /// A piece shorter than 2 s waits for the next one of the track (it is joined), unless nothing
    /// follows for 3 s.
    #[test]
    fn a_short_piece_is_joined_to_the_next_or_goes_out_after_three_seconds() {
        let mut waiting = speech(0.8, 0.2);
        waiting.extend(hiss(1.5, 0.0008));
        let (_, p) = stream(&waiting, false);
        assert!(p.is_empty(), "still waiting for more: {p:?}");
        // more speech follows within 3 s: one piece with both
        let mut joined = waiting.clone();
        joined.extend(speech(1.0, 0.2));
        joined.extend(hiss(1.0, 0.0008));
        let (_, p) = stream(&joined, false);
        assert_eq!(p.len(), 1, "joined: {p:?}");
        assert!(p[0].len_secs() > 3.0);
        // a lone short piece goes out after 3 s of quiet
        let mut lone = speech(0.8, 0.2);
        lone.extend(hiss(3.5, 0.0008));
        let (_, p) = stream(&lone, false);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].len_secs() < 2.0);
        // and the end of the track gives out what waits
        let (_, p) = stream(&waiting, true);
        assert_eq!(p.len(), 1);
    }

    /// Spike 2.1: speech with no pause is cut at the quietest 0.1 s of the last 3 s before 12 s, and
    /// the next piece starts 0.25 s before the cut.
    #[test]
    fn running_speech_is_cut_at_the_quietest_spot_before_the_cap_with_overlap() {
        // a loud tone; a quiet dip (but still speech for the detector) at 10.0 s, inside the last 3 s
        let mut t = steady(30.0, 0.3);
        for s in t[(10.0 * R as f64) as usize..(10.1 * R as f64) as usize].iter_mut() {
            *s *= 0.02;
        }
        let (_, p) = stream(&t, true);
        assert!(p.len() >= 3, "{p:?}");
        assert!(p[0].capped);
        assert!(p[0].len_secs() <= 12.0 + 1e-6, "{:?}", p[0]);
        assert!(
            (p[0].end_secs() - 10.05).abs() < 0.1,
            "cut at the quiet spot: {:?}",
            p[0]
        );
        // overlap: the second piece starts 0.25 s before the end of the first
        assert!(
            ((p[0].end_secs() - p[1].start_secs()) - 0.25).abs() < 0.06,
            "{:?} {:?}",
            p[0],
            p[1]
        );
        assert!(p.iter().all(|x| x.len_secs() <= 12.0 + 1e-6));
        // nothing is lost: every sample of the speech is in some piece
        assert!(p.last().unwrap().end_secs() > 29.5);
    }

    #[test]
    fn the_open_tail_is_reported_and_finish_gives_it_out() {
        let mut c = live();
        let t = speech(3.0, 0.2);
        let mut got = Vec::new();
        for b in t.chunks(R / 2) {
            got.extend(c.push(b).unwrap());
        }
        assert!(got.is_empty());
        assert!(c.open_from_secs().is_some_and(|s| s < 0.3));
        let p = c.finish().unwrap();
        assert_eq!(p.len(), 1);
        assert!(c.open_from_secs().is_none());
        assert!((c.received_secs() - 3.0).abs() < 1e-6);
    }
}
