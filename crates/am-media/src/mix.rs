//! The common clock of the two tracks (plan-m10 2.4). Pure and deterministic: time is passed in, so tests
//! need no devices and no waiting.
//!
//! The wall clock is the master. Each lane (16 kHz for the speech file, optionally 48 kHz for the sound of
//! the MP4 pieces) is written up to `now - lag`. A track with too little data gets silence for the missing
//! part (the gap is noted); a track that runs ahead of the clock (device clock drift) has its oldest
//! excess dropped. Both tracks therefore stay within the lag of each other and of the video for hours.

#![allow(clippy::needless_range_loop)]

use crate::resample::{downmix, Resampler};
use crate::{RATE_SPEECH, RATE_VIDEO};
use std::collections::VecDeque;
use std::time::Duration;

/// Who made the sound. `You` is the microphone, `Others` is what the PC plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Track {
    You,
    Others,
}

impl Track {
    pub const BOTH: [Track; 2] = [Track::You, Track::Others];
    pub fn index(self) -> usize {
        match self {
            Track::You => 0,
            Track::Others => 1,
        }
    }
    /// The speaker name used in `transcript.jsonl`.
    pub fn speaker(self) -> &'static str {
        match self {
            Track::You => "you",
            Track::Others => "others",
        }
    }
}

/// Peak and loudness of each track since the last call to [`Mixer::take_levels`] (0.0 to 1.0).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Levels {
    pub you: f32,
    pub others: f32,
}

/// A stretch of one track that was filled with silence because the device gave nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GapMark {
    pub track: Track,
    pub start_secs: f64,
    pub end_secs: f64,
}

/// About half a second of one track at 16 kHz, mono, for the live pass of milestone 11 (`AudioTap`).
#[derive(Debug, Clone, PartialEq)]
pub struct TapPiece {
    pub track: Track,
    /// Seconds since the recording started.
    pub start_secs: f64,
    pub samples: Vec<f32>,
}

/// Alias used in the plan's wording.
pub type AudioTap = std::sync::mpsc::Receiver<TapPiece>;

/// What one call to [`Mixer::advance`] produced.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Advance {
    /// 16 kHz, interleaved `[you, others]`: the frames to append to `audio.wav`.
    pub speech: Vec<f32>,
    /// 48 kHz stereo mix of both tracks (left = right), when the video lane is on.
    pub video: Vec<f32>,
}

#[derive(Debug, Clone, Copy)]
pub struct MixerConfig {
    /// How far behind the clock the output is held, so late callbacks still land in the right place.
    pub lag: Duration,
    /// A silence run shorter than this is not noted as a gap.
    pub gap_min: Duration,
    pub video_lane: bool,
    /// A track silent this long while the other is not gives a hint (30 s in the plan).
    pub silent_hint_after: Duration,
}

impl Default for MixerConfig {
    fn default() -> Self {
        MixerConfig {
            lag: Duration::from_millis(300),
            gap_min: Duration::from_millis(500),
            video_lane: false,
            silent_hint_after: Duration::from_secs(30),
        }
    }
}

struct Lane {
    rate: u32,
    q: [VecDeque<f32>; 2],
    emitted: u64,
    conv: [Option<(u32, Resampler)>; 2],
}

impl Lane {
    fn new(rate: u32) -> Self {
        Lane {
            rate,
            q: [VecDeque::new(), VecDeque::new()],
            emitted: 0,
            conv: [None, None],
        }
    }
}

pub struct Mixer {
    cfg: MixerConfig,
    lanes: Vec<Lane>,
    // source format per track, to rebuild converters when a device changes
    // (device_rate, channels)
    gaps: Vec<GapMark>,
    pad_run: [Option<f64>; 2],
    levels: Levels,
    /// Seconds (clock time) of the last sample above the silence threshold, per track.
    last_sound: [f64; 2],
    started_hint: [bool; 2],
    dropped: [u64; 2],
    tap_buf: [Vec<f32>; 2],
    tap_start: [f64; 2],
    tap: Vec<TapPiece>,
    /// Frames of 16 kHz speech written, for `seconds()`.
    muted: bool,
}

const SOUND: f32 = 0.002;
const TAP_SAMPLES: usize = RATE_SPEECH as usize / 2;

impl Mixer {
    pub fn new(cfg: MixerConfig) -> Self {
        let mut lanes = vec![Lane::new(RATE_SPEECH)];
        if cfg.video_lane {
            lanes.push(Lane::new(RATE_VIDEO));
        }
        Mixer {
            cfg,
            lanes,
            gaps: Vec::new(),
            pad_run: [None, None],
            levels: Levels::default(),
            last_sound: [0.0, 0.0],
            started_hint: [false, false],
            dropped: [0, 0],
            tap_buf: [Vec::new(), Vec::new()],
            tap_start: [0.0, 0.0],
            tap: Vec::new(),
            muted: false,
        }
    }

    /// While muted the microphone track is silence (the data is thrown away, the clock goes on).
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Interleaved samples from a device in its own rate and channel count.
    pub fn push(&mut self, track: Track, device_rate: u32, channels: u16, interleaved: &[f32]) {
        let t = track.index();
        let mut mono = Vec::with_capacity(interleaved.len() / channels.max(1) as usize);
        downmix(interleaved, channels as usize, &mut mono);
        if track == Track::You && self.muted {
            mono.iter_mut().for_each(|s| *s = 0.0);
        }
        for lane in &mut self.lanes {
            let rebuild = !matches!(&lane.conv[t], Some((r, _)) if *r == device_rate);
            if rebuild {
                lane.conv[t] = Some((device_rate, Resampler::new(device_rate, lane.rate)));
            }
            let (_, conv) = lane.conv[t].as_mut().unwrap();
            let mut out = Vec::with_capacity(mono.len() / 2 + 8);
            conv.process(&mono, &mut out);
            lane.q[t].extend(out);
        }
    }

    /// Writes everything due at clock time `now`. With `last` the lag is dropped (the recording ends).
    pub fn advance(&mut self, now: Duration, last: bool) -> Advance {
        let due = if last {
            now
        } else {
            now.saturating_sub(self.cfg.lag)
        };
        let mut result = Advance::default();
        for li in 0..self.lanes.len() {
            let rate = self.lanes[li].rate;
            let target = (due.as_secs_f64() * rate as f64).floor() as u64;
            let need = target.saturating_sub(self.lanes[li].emitted) as usize;
            if need == 0 {
                continue;
            }
            let start_frame = self.lanes[li].emitted;
            let mut per_track: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
            for t in 0..2 {
                let lane = &mut self.lanes[li];
                let take = need.min(lane.q[t].len());
                per_track[t].extend(lane.q[t].drain(..take));
                let pad = need - take;
                per_track[t].extend(std::iter::repeat_n(0.0, pad));
                // clock drift: more than a second waiting means the device runs fast; drop the oldest
                let keep = (self.cfg.lag.as_secs_f64() * rate as f64) as usize;
                if lane.q[t].len() > rate as usize {
                    let excess = lane.q[t].len() - keep;
                    lane.q[t].drain(..excess);
                    if li == 0 {
                        self.dropped[t] += excess as u64;
                    }
                }
                if li == 0 {
                    self.note_gap(t, start_frame as f64 / rate as f64, pad, need, rate);
                }
            }
            self.lanes[li].emitted += need as u64;
            if li == 0 {
                self.after_speech_lane(&per_track, start_frame, now);
                result.speech.reserve(need * 2);
                for n in 0..need {
                    result.speech.push(per_track[0][n]);
                    result.speech.push(per_track[1][n]);
                }
            } else {
                result.video.reserve(need * 2);
                for n in 0..need {
                    let m = (per_track[0][n] + per_track[1][n]).clamp(-1.0, 1.0);
                    result.video.push(m);
                    result.video.push(m);
                }
            }
        }
        if last {
            for t in 0..2 {
                if let Some(start) = self.pad_run[t].take() {
                    self.close_gap(t, start, self.lanes[0].emitted as f64 / RATE_SPEECH as f64);
                }
            }
        }
        result
    }

    fn note_gap(&mut self, t: usize, start_secs: f64, pad: usize, need: usize, rate: u32) {
        let end_secs = start_secs + need as f64 / rate as f64;
        if pad > 0 {
            if self.pad_run[t].is_none() {
                // the silence is the tail of this stretch
                self.pad_run[t] = Some(end_secs - pad as f64 / rate as f64);
            }
        } else if let Some(start) = self.pad_run[t].take() {
            self.close_gap(t, start, start_secs);
        }
    }

    fn close_gap(&mut self, t: usize, start: f64, end: f64) {
        if end - start >= self.cfg.gap_min.as_secs_f64() {
            let track = Track::BOTH[t];
            self.gaps.push(GapMark {
                track,
                start_secs: start,
                end_secs: end,
            });
        }
    }

    fn after_speech_lane(&mut self, per_track: &[Vec<f32>; 2], start_frame: u64, now: Duration) {
        let _ = now;
        for t in 0..2 {
            let peak = per_track[t].iter().fold(0.0f32, |a, s| a.max(s.abs()));
            let lv = if t == 0 {
                &mut self.levels.you
            } else {
                &mut self.levels.others
            };
            *lv = lv.max(peak);
            if peak > SOUND {
                let at = (start_frame + per_track[t].len() as u64) as f64 / RATE_SPEECH as f64;
                self.last_sound[t] = at;
                self.started_hint[t] = true;
            }
            // tap pieces of 0.5 s
            if self.tap_buf[t].is_empty() {
                self.tap_start[t] = start_frame as f64 / RATE_SPEECH as f64;
            }
            self.tap_buf[t].extend_from_slice(&per_track[t]);
            while self.tap_buf[t].len() >= TAP_SAMPLES {
                let rest = self.tap_buf[t].split_off(TAP_SAMPLES);
                let piece = std::mem::replace(&mut self.tap_buf[t], rest);
                self.tap.push(TapPiece {
                    track: Track::BOTH[t],
                    start_secs: self.tap_start[t],
                    samples: piece,
                });
                self.tap_start[t] += TAP_SAMPLES as f64 / RATE_SPEECH as f64;
            }
        }
    }

    /// The levels since the last call, then reset (the UI asks four times a second).
    pub fn take_levels(&mut self) -> Levels {
        std::mem::take(&mut self.levels)
    }

    /// Tap pieces made since the last call.
    pub fn take_tap(&mut self) -> Vec<TapPiece> {
        std::mem::take(&mut self.tap)
    }

    /// Seconds of 16 kHz speech written so far (the clock position of the file).
    pub fn seconds(&self) -> f64 {
        self.lanes[0].emitted as f64 / RATE_SPEECH as f64
    }

    pub fn gaps(&self) -> &[GapMark] {
        &self.gaps
    }

    /// Samples dropped from a track because its device ran ahead of the clock.
    pub fn dropped(&self, track: Track) -> u64 {
        self.dropped[track.index()]
    }

    /// The track that has been silent for the configured time while the other made sound in that time.
    /// A track that never made any sound counts from the start, the other must have.
    pub fn silent_hint(&self) -> Option<Track> {
        let now = self.seconds();
        let limit = self.cfg.silent_hint_after.as_secs_f64();
        for t in 0..2 {
            let o = 1 - t;
            let silent_for = now - self.last_sound[t];
            let other_recent = self.started_hint[o] && now - self.last_sound[o] < limit;
            if silent_for >= limit && other_recent {
                return Some(Track::BOTH[t]);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    fn tone(rate: u32, secs_: f64, amp: f32) -> Vec<f32> {
        (0..(rate as f64 * secs_) as usize)
            .map(|n| (n as f32 * 0.3).sin() * amp)
            .collect()
    }

    #[test]
    fn output_length_follows_the_clock_not_the_devices() {
        let mut m = Mixer::new(MixerConfig::default());
        // nothing arrives for 5 s: the file still gets 4.7 s (clock minus the 0.3 s lag) of silence
        let a = m.advance(secs(5.0), false);
        assert_eq!(a.speech.len(), 2 * 75_200);
        assert!(a.speech.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn silence_fills_a_missing_track_and_is_noted_as_a_gap() {
        let mut m = Mixer::new(MixerConfig::default());
        // mic delivers all the time, loopback delivers 1 s then stops for 3 s then comes back
        let mut now = 0.0;
        let step = 0.1;
        let mut out: Vec<f32> = Vec::new();
        while now < 8.0 {
            now += step;
            m.push(Track::You, 48_000, 1, &tone(48_000, step, 0.5));
            if !(1.0..4.0).contains(&now) {
                m.push(
                    Track::Others,
                    48_000,
                    2,
                    &tone(48_000, step, 0.5)
                        .iter()
                        .flat_map(|s| [*s, *s])
                        .collect::<Vec<_>>(),
                );
            }
            out.extend(m.advance(secs(now), false).speech);
        }
        out.extend(m.advance(secs(now), true).speech);
        // full length: the clock's time in frames, 2 channels
        assert!(((out.len() / 2) as f64 / 16_000.0 - now).abs() < 1e-3);
        // right channel is silent in the middle of the gap, left channel is not
        let frame = |s: f64| (s * 16_000.0) as usize * 2;
        let mid = frame(2.5)..frame(3.5);
        assert!(out[mid.clone()].chunks(2).all(|f| f[1].abs() < 1e-6));
        assert!(out[mid].chunks(2).any(|f| f[0].abs() > 0.1));
        // sound is there again at the end
        assert!(out[frame(6.0)..frame(7.0)]
            .chunks(2)
            .any(|f| f[1].abs() > 0.1));
        let gaps: Vec<_> = m
            .gaps()
            .iter()
            .filter(|g| g.track == Track::Others)
            .collect();
        assert_eq!(gaps.len(), 1, "{:?}", m.gaps());
        assert!(
            gaps[0].start_secs > 0.9 && gaps[0].start_secs < 1.8,
            "{:?}",
            gaps[0]
        );
        assert!(
            gaps[0].end_secs > 3.5 && gaps[0].end_secs < 4.5,
            "{:?}",
            gaps[0]
        );
        assert!(m.gaps().iter().all(|g| g.track == Track::Others));
    }

    #[test]
    fn a_fast_device_clock_does_not_pull_the_tracks_apart() {
        let mut m = Mixer::new(MixerConfig::default());
        // the mic device runs 3 % fast: 60 s of clock gets 61.8 s of samples
        let mut now = 0.0;
        let mut total = 0usize;
        while now < 60.0 {
            now += 0.1;
            m.push(Track::You, 16_000, 1, &tone(16_000, 0.103, 0.3));
            m.push(Track::Others, 16_000, 1, &tone(16_000, 0.1, 0.3));
            total += m.advance(secs(now), false).speech.len();
        }
        total += m.advance(secs(now), true).speech.len();
        assert_eq!(total, 2 * 16_000 * 60);
        assert!(m.dropped(Track::You) > 0);
        assert_eq!(m.dropped(Track::Others), 0);
    }

    #[test]
    fn video_lane_is_a_48k_stereo_mix_of_the_same_length() {
        let mut m = Mixer::new(MixerConfig {
            video_lane: true,
            ..Default::default()
        });
        let mut v = 0usize;
        let mut s = 0usize;
        let mut now = 0.0;
        while now < 3.0 {
            now += 0.1;
            m.push(Track::You, 48_000, 1, &tone(48_000, 0.1, 0.4));
            m.push(Track::Others, 48_000, 1, &tone(48_000, 0.1, 0.4));
            let a = m.advance(secs(now), false);
            v += a.video.len();
            s += a.speech.len();
        }
        let a = m.advance(secs(now), true);
        v += a.video.len();
        s += a.speech.len();
        assert_eq!(v, 2 * 48_000 * 3);
        assert_eq!(s, 2 * 16_000 * 3);
    }

    #[test]
    fn mute_writes_silence_on_the_microphone_track_only() {
        let mut m = Mixer::new(MixerConfig::default());
        m.set_muted(true);
        m.push(Track::You, 16_000, 1, &tone(16_000, 1.0, 0.5));
        m.push(Track::Others, 16_000, 1, &tone(16_000, 1.0, 0.5));
        let a = m.advance(secs(1.0), true);
        assert!(a.speech.chunks(2).all(|f| f[0] == 0.0));
        assert!(a.speech.chunks(2).any(|f| f[1].abs() > 0.1));
    }

    #[test]
    fn levels_and_tap_pieces() {
        let mut m = Mixer::new(MixerConfig::default());
        m.push(Track::You, 16_000, 1, &tone(16_000, 2.0, 0.5));
        m.push(Track::Others, 16_000, 1, &tone(16_000, 2.0, 0.1));
        m.advance(secs(2.3), false);
        let l = m.take_levels();
        assert!(l.you > 0.45 && l.you <= 0.5, "{l:?}");
        assert!(l.others > 0.05 && l.others <= 0.11, "{l:?}");
        assert_eq!(m.take_levels(), Levels::default());
        let tap = m.take_tap();
        // 2 s of audio gives four 0.5 s pieces per track
        assert_eq!(tap.iter().filter(|p| p.track == Track::You).count(), 4);
        let you: Vec<_> = tap.iter().filter(|p| p.track == Track::You).collect();
        assert!(you.iter().all(|p| p.samples.len() == 8000));
        assert!((you[1].start_secs - 0.5).abs() < 1e-9);
    }

    #[test]
    fn silent_hint_after_thirty_seconds_of_one_track() {
        let mut m = Mixer::new(MixerConfig::default());
        let mut now = 0.0;
        let mut hint = None;
        while now < 40.0 {
            now += 0.5;
            // the PC plays all the time, the microphone gives digital silence
            m.push(Track::You, 16_000, 1, &vec![0.0; 8000]);
            m.push(Track::Others, 16_000, 1, &tone(16_000, 0.5, 0.3));
            m.advance(secs(now), false);
            if hint.is_none() {
                hint = m.silent_hint().map(|t| (t, now));
            }
        }
        let (t, at) = hint.expect("hint");
        assert_eq!(t, Track::You);
        assert!((30.0..32.0).contains(&at), "{at}");
    }

    #[test]
    fn no_hint_when_both_tracks_are_silent() {
        let mut m = Mixer::new(MixerConfig::default());
        let mut now = 0.0;
        while now < 60.0 {
            now += 0.5;
            m.push(Track::You, 16_000, 1, &vec![0.0; 8000]);
            m.push(Track::Others, 16_000, 1, &vec![0.0; 8000]);
            m.advance(secs(now), false);
            assert_eq!(m.silent_hint(), None);
        }
    }

    #[test]
    fn a_device_that_changes_rate_is_converted_again() {
        let mut m = Mixer::new(MixerConfig::default());
        m.push(Track::You, 48_000, 2, &vec![0.1; 2 * 4800]);
        m.push(Track::You, 44_100, 1, &vec![0.1; 4410]);
        let a = m.advance(secs(1.0), true);
        assert_eq!(a.speech.len(), 2 * 16_000);
    }
}
