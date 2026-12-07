//! WAV file that can be appended to and repaired. 16-bit PCM. The header sizes are rewritten at every
//! [`WavAppender::flush`], so a file cut off by a crash is readable up to the last flush, and
//! [`repair`] fixes the header of a file that was cut off between flushes (plan-m10 2.4, F18.9c).

use crate::{MediaError, Result};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const HEADER: u64 = 44;

fn header(channels: u16, rate: u32, data_bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let block = channels as u32 * 2;
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36u32.saturating_add(data_bytes)).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * block).to_le_bytes());
    h[32..34].copy_from_slice(&(block as u16).to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

pub struct WavAppender {
    path: PathBuf,
    out: BufWriter<File>,
    channels: u16,
    rate: u32,
    data_bytes: u64,
}

impl WavAppender {
    pub fn create(path: &Path, channels: u16, rate: u32) -> Result<Self> {
        let mut file = File::create(path)?;
        file.write_all(&header(channels, rate, 0))?;
        Ok(WavAppender {
            path: path.to_path_buf(),
            out: BufWriter::with_capacity(1 << 16, file),
            channels,
            rate,
            data_bytes: 0,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Frames written so far (one frame is one sample per channel).
    pub fn frames(&self) -> u64 {
        self.data_bytes / (self.channels as u64 * 2)
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate as f64
    }

    /// Interleaved samples in -1.0..1.0.
    pub fn write_f32(&mut self, samples: &[f32]) -> Result<()> {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            bytes.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
        self.out.write_all(&bytes)?;
        self.data_bytes += bytes.len() as u64;
        Ok(())
    }

    /// Pushes buffered data to the file and rewrites the header sizes.
    pub fn flush(&mut self) -> Result<()> {
        self.out.flush()?;
        let f = self.out.get_mut();
        let data = self.data_bytes.min(u32::MAX as u64) as u32;
        f.seek(SeekFrom::Start(4))?;
        f.write_all(&36u32.saturating_add(data).to_le_bytes())?;
        f.seek(SeekFrom::Start(40))?;
        f.write_all(&data.to_le_bytes())?;
        f.seek(SeekFrom::End(0))?;
        f.flush()?;
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.flush()
    }
}

/// What [`repair`] found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Repaired {
    pub frames: u64,
    pub seconds: f64,
    /// Bytes at the end that did not make a whole frame and were cut.
    pub cut_bytes: u64,
}

/// Fixes the header of a file whose writer died: sizes come from the file length, a half frame at the
/// end is cut. A file that is already right is left as it is.
pub fn repair(path: &Path) -> Result<Repaired> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let len = f.metadata()?.len();
    if len < HEADER {
        return Err(MediaError::Format(
            "file is shorter than a WAV header".into(),
        ));
    }
    let mut h = [0u8; 44];
    f.read_exact(&mut h)?;
    if &h[0..4] != b"RIFF" || &h[8..12] != b"WAVE" || &h[12..16] != b"fmt " || &h[36..40] != b"data"
    {
        return Err(MediaError::Format(
            "not a WAV file written by this app".into(),
        ));
    }
    let block = u16::from_le_bytes([h[32], h[33]]).max(1) as u64;
    let rate = u32::from_le_bytes([h[24], h[25], h[26], h[27]]).max(1);
    let avail = len - HEADER;
    let whole = avail / block * block;
    let cut = avail - whole;
    if cut > 0 {
        f.set_len(HEADER + whole)?;
    }
    let data = whole.min(u32::MAX as u64) as u32;
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&36u32.saturating_add(data).to_le_bytes())?;
    f.seek(SeekFrom::Start(40))?;
    f.write_all(&data.to_le_bytes())?;
    f.flush()?;
    let frames = whole / block;
    Ok(Repaired {
        frames,
        seconds: frames as f64 / rate as f64,
        cut_bytes: cut,
    })
}

/// Reads a whole WAV file (any channel count, 8/16/24/32-bit or float) as interleaved f32, with its
/// channel count and sample rate.
pub fn read_all(path: &Path) -> Result<(Vec<f32>, u16, u32)> {
    let mut r = hound::WavReader::open(path).map_err(|e| MediaError::Format(e.to_string()))?;
    let spec = r.spec();
    let data: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, _) => r.samples::<f32>().filter_map(|s| s.ok()).collect(),
        (hound::SampleFormat::Int, 16) => r
            .samples::<i16>()
            .filter_map(|s| s.ok())
            .map(|s| s as f32 / 32768.0)
            .collect(),
        (hound::SampleFormat::Int, 24 | 32) => {
            let d = (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .filter_map(|s| s.ok())
                .map(|s| s as f32 / d)
                .collect()
        }
        (hound::SampleFormat::Int, 8) => r
            .samples::<i8>()
            .filter_map(|s| s.ok())
            .map(|s| s as f32 / 128.0)
            .collect(),
        _ => {
            return Err(MediaError::Format(format!(
                "{} bit WAV is not supported",
                spec.bits_per_sample
            )))
        }
    };
    Ok((data, spec.channels, spec.sample_rate))
}

/// Streaming reader of a WAV file: the final pass reads a long meeting in blocks and by piece, so a
/// 4 hour file never sits in memory as a whole (M10-B07).
pub struct WavBlocks {
    r: hound::WavReader<std::io::BufReader<std::fs::File>>,
    channels: u16,
    rate: u32,
    frames: u64,
}

impl WavBlocks {
    pub fn open(path: &Path) -> Result<Self> {
        let r = hound::WavReader::open(path).map_err(|e| MediaError::Format(e.to_string()))?;
        let spec = r.spec();
        if spec.sample_format != hound::SampleFormat::Int || spec.bits_per_sample != 16 {
            return Err(MediaError::Format(
                "audio.wav is not 16 bit PCM sound".into(),
            ));
        }
        let channels = spec.channels.max(1);
        let frames = r.duration() as u64;
        Ok(WavBlocks {
            channels,
            rate: spec.sample_rate,
            frames,
            r,
        })
    }
    pub fn channels(&self) -> u16 {
        self.channels
    }
    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.rate.max(1) as f64
    }

    /// `count` frames from `start` (fewer at the end), one `Vec<f32>` per channel.
    pub fn read(&mut self, start: u64, count: u64) -> Result<Vec<Vec<f32>>> {
        let ch = self.channels as usize;
        let mut out: Vec<Vec<f32>> = vec![Vec::new(); ch];
        if start >= self.frames {
            return Ok(out);
        }
        let n = count.min(self.frames - start);
        self.r
            .seek(start as u32)
            .map_err(|e| MediaError::Format(e.to_string()))?;
        for v in out.iter_mut() {
            v.reserve(n as usize);
        }
        let mut it = self.r.samples::<i16>();
        'frames: for _ in 0..n {
            for v in out.iter_mut() {
                match it.next() {
                    Some(Ok(s)) => v.push(s as f32 / 32768.0),
                    _ => break 'frames,
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-media-wav-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&d);
        d
    }

    fn tone(n: usize) -> Vec<f32> {
        (0..n).map(|i| ((i % 100) as f32 / 100.0) - 0.5).collect()
    }

    #[test]
    fn blocks_read_one_channel_at_a_position() {
        let p = tmp("blocks.wav");
        let mut w = WavAppender::create(&p, 2, 16_000).unwrap();
        // left rises, right is constant
        let mut s = Vec::new();
        for i in 0..1000 {
            s.push(i as f32 / 2000.0);
            s.push(0.25);
        }
        w.write_f32(&s).unwrap();
        w.finish().unwrap();
        let mut r = WavBlocks::open(&p).unwrap();
        assert_eq!((r.channels(), r.rate(), r.frames()), (2, 16_000, 1000));
        let b = r.read(500, 100).unwrap();
        assert_eq!(b[0].len(), 100);
        assert!((b[0][0] - 0.25).abs() < 0.001, "left at frame 500");
        assert!((b[1][5] - 0.25).abs() < 0.001);
        // a read past the end is cut, one past the whole file is empty
        assert_eq!(r.read(950, 100).unwrap()[0].len(), 50);
        assert!(r.read(2000, 10).unwrap()[0].is_empty());
    }

    #[test]
    fn written_file_reads_back_with_the_right_length() {
        let p = tmp("a.wav");
        let mut w = WavAppender::create(&p, 2, 16_000).unwrap();
        w.write_f32(&tone(2 * 16_000)).unwrap();
        assert_eq!(w.frames(), 16_000);
        w.finish().unwrap();
        let r = hound::WavReader::open(&p).unwrap();
        assert_eq!(r.spec().channels, 2);
        assert_eq!(r.duration(), 16_000);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn flushed_file_is_readable_before_it_is_finished() {
        let p = tmp("b.wav");
        let mut w = WavAppender::create(&p, 1, 16_000).unwrap();
        w.write_f32(&tone(32_000)).unwrap();
        w.flush().unwrap();
        // the writer is still open (a crash here): the flushed part is already a valid file
        let r = hound::WavReader::open(&p).unwrap();
        assert_eq!(r.duration(), 32_000);
        w.write_f32(&tone(1000)).unwrap();
        w.finish().unwrap();
        assert_eq!(hound::WavReader::open(&p).unwrap().duration(), 33_000);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn repair_fixes_a_cut_off_file() {
        let p = tmp("c.wav");
        let mut w = WavAppender::create(&p, 2, 16_000).unwrap();
        w.write_f32(&tone(2 * 16_000 * 5)).unwrap();
        w.flush().unwrap();
        drop(w);
        // a crash left the header at zero and a half frame at the end
        let mut f = OpenOptions::new().write(true).open(&p).unwrap();
        f.seek(SeekFrom::Start(40)).unwrap();
        f.write_all(&0u32.to_le_bytes()).unwrap();
        f.seek(SeekFrom::End(0)).unwrap();
        f.write_all(&[1, 2, 3]).unwrap();
        drop(f);
        let r = repair(&p).unwrap();
        assert_eq!(r.frames, 80_000);
        assert_eq!(r.cut_bytes, 3);
        assert!((r.seconds - 5.0).abs() < 1e-9);
        assert_eq!(hound::WavReader::open(&p).unwrap().duration(), 80_000);
        // repairing again changes nothing
        assert_eq!(repair(&p).unwrap().cut_bytes, 0);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn repair_refuses_other_files() {
        let p = tmp("d.wav");
        std::fs::write(&p, b"hello").unwrap();
        assert!(repair(&p).is_err());
        std::fs::write(&p, vec![0u8; 100]).unwrap();
        assert!(repair(&p).is_err());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn read_all_converts_to_f32() {
        let p = tmp("e.wav");
        let mut w = WavAppender::create(&p, 1, 8000).unwrap();
        w.write_f32(&[0.5, -0.5]).unwrap();
        w.finish().unwrap();
        let (d, ch, rate) = read_all(&p).unwrap();
        assert_eq!((ch, rate), (1, 8000));
        assert!((d[0] - 0.5).abs() < 0.001 && (d[1] + 0.5).abs() < 0.001);
        let _ = std::fs::remove_file(&p);
    }
}
