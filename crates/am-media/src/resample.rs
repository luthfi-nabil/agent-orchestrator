//! Streaming sample-rate conversion (windowed sinc), mono f32. 48 kHz (or any rate) to 16 kHz for the
//! speech tracks and to 48 kHz for the sound of the MP4 pieces. Pure; no state outside the struct.

use std::f64::consts::PI;

/// Zero crossings kept on each side of the kernel (at the lower of the two rates).
const CROSSINGS: f64 = 12.0;

pub struct Resampler {
    identity: bool,
    step: f64,
    cutoff: f64,
    half: usize,
    /// Input history; index `pos` is where the next output sample sits.
    buf: Vec<f32>,
    pos: f64,
}

impl Resampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let in_rate = in_rate.max(1);
        let out_rate = out_rate.max(1);
        let cutoff = (out_rate as f64 / in_rate as f64).min(1.0);
        let half = (CROSSINGS / cutoff).ceil() as usize;
        Resampler {
            identity: in_rate == out_rate,
            step: in_rate as f64 / out_rate as f64,
            cutoff,
            half,
            buf: vec![0.0; half],
            pos: half as f64,
        }
    }

    fn kernel(&self, t: f64) -> f64 {
        let h = self.half as f64;
        if t.abs() >= h {
            return 0.0;
        }
        let x = PI * self.cutoff * t;
        let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
        let w = 0.42 + 0.5 * (PI * t / h).cos() + 0.08 * (2.0 * PI * t / h).cos(); // Blackman
        self.cutoff * sinc * w
    }

    /// Converts `input` and appends the result to `out`. Keeps the tail for the next call.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.identity {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        let n = self.buf.len();
        let half = self.half as isize;
        loop {
            let c = self.pos.floor() as isize;
            if (c + half) as usize >= n {
                break;
            }
            let mut acc = 0.0f64;
            for k in (c - half + 1).max(0)..=(c + half) {
                acc += self.buf[k as usize] as f64 * self.kernel(self.pos - k as f64);
            }
            out.push(acc as f32);
            self.pos += self.step;
        }
        let keep_from = ((self.pos.floor() as isize) - half).max(0) as usize;
        if keep_from > 0 {
            self.buf.drain(..keep_from);
            self.pos -= keep_from as f64;
        }
    }
}

/// Average of the channels of an interleaved buffer.
pub fn downmix(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    let ch = channels.max(1);
    if ch == 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    for frame in interleaved.chunks_exact(ch) {
        out.push(frame.iter().sum::<f32>() / ch as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, hz: f64, secs: f64) -> Vec<f32> {
        (0..(rate as f64 * secs) as usize)
            .map(|n| (2.0 * PI * hz * n as f64 / rate as f64).sin() as f32 * 0.8)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    #[test]
    fn length_follows_the_ratio_and_tone_is_kept() {
        let mut r = Resampler::new(48_000, 16_000);
        let mut out = Vec::new();
        // fed in odd-sized pieces, like device callbacks
        let input = sine(48_000, 1000.0, 2.0);
        for c in input.chunks(441) {
            r.process(c, &mut out);
        }
        let want = 32_000i64;
        assert!((out.len() as i64 - want).abs() < 40, "len {}", out.len());
        let mid = &out[4000..28000];
        assert!(
            (rms(mid) - 0.8 / 2f64.sqrt()).abs() < 0.02,
            "rms {}",
            rms(mid)
        );
        let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!(
            (crossings as i64 - 1500).abs() <= 3,
            "crossings {crossings}"
        );
    }

    #[test]
    fn tone_above_the_new_nyquist_is_removed() {
        let mut r = Resampler::new(48_000, 16_000);
        let mut out = Vec::new();
        r.process(&sine(48_000, 10_000.0, 1.0), &mut out);
        assert!(rms(&out[2000..14000]) < 0.02);
    }

    #[test]
    fn same_rate_is_a_copy_and_44k_to_48k_keeps_level() {
        let mut r = Resampler::new(16_000, 16_000);
        let mut out = Vec::new();
        r.process(&[0.1, 0.2, 0.3], &mut out);
        assert_eq!(out, vec![0.1, 0.2, 0.3]);
        let mut r = Resampler::new(44_100, 48_000);
        let mut out = Vec::new();
        r.process(&sine(44_100, 440.0, 1.0), &mut out);
        assert!((out.len() as i64 - 48_000).abs() < 60);
        assert!((rms(&out[3000..40000]) - 0.8 / 2f64.sqrt()).abs() < 0.02);
    }

    #[test]
    fn downmix_averages() {
        let mut o = Vec::new();
        downmix(&[1.0, 0.0, 0.5, 0.5], 2, &mut o);
        assert_eq!(o, vec![0.5, 0.5]);
    }
}
