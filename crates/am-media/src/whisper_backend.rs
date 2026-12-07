//! Whisper through whisper.cpp (`whisper-rs`), behind the `whisper` feature (`vulkan` for the graphics
//! card). The build recipe for the GNU toolchain is in `docs/spike-media.md` 3.2 and `docs/run.md`.
//!
//! Settings that follow the spike (`examples/whisper_bench.rs`): greedy sampling, no context between
//! pieces, 4 threads, the Silero voice model run on the processor.

use crate::chunker::VoiceDetector;
use crate::speech::{Backend, LoadInfo, LoadRequest, Segment};
use crate::{MediaError, Result};
use std::path::Path;
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
    WhisperVadContext, WhisperVadContextParams, WhisperVadParams,
};

/// Names and total video memory (bytes) of the graphics cards whisper.cpp can use
/// ("NVIDIA GeForce RTX 4060"), best first. Empty when built without `vulkan` or when no card is found.
pub fn gpu_devices_with_memory() -> Vec<(String, u64)> {
    #[cfg(feature = "vulkan")]
    {
        whisper_rs::vulkan::list_devices()
            .iter()
            .map(|d| (d.name.clone(), d.vram.total as u64))
            .collect()
    }
    #[cfg(not(feature = "vulkan"))]
    {
        Vec::new()
    }
}

/// Names of the graphics cards whisper.cpp can use ("NVIDIA GeForce RTX 4060"), best first. Empty when
/// built without `vulkan` or when no card is found.
pub fn gpu_devices() -> Vec<String> {
    gpu_devices_with_memory()
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

pub struct WhisperBackend {
    // the state borrows nothing from the context in whisper-rs 0.16 (it holds an Arc), so both live here
    ctx: Option<WhisperContext>,
    state: Option<WhisperState>,
    threads: i32,
}

impl Default for WhisperBackend {
    fn default() -> Self {
        WhisperBackend {
            ctx: None,
            state: None,
            threads: 4,
        }
    }
}

impl WhisperBackend {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&mut self) -> Result<&mut WhisperState> {
        self.state
            .as_mut()
            .ok_or_else(|| MediaError::Speech("the speech model is not loaded".into()))
    }
}

impl Backend for WhisperBackend {
    fn load(&mut self, req: &LoadRequest) -> Result<LoadInfo> {
        let devices = gpu_devices_with_memory();
        let gpu = req.use_gpu && !devices.is_empty();
        let mut cp = WhisperContextParameters::default();
        cp.use_gpu(gpu);
        let path = req
            .model
            .to_str()
            .ok_or_else(|| MediaError::Speech("the model path is not text".into()))?;
        let ctx = WhisperContext::new_with_params(path, cp)
            .map_err(|e| MediaError::Speech(format!("could not load the model: {e}")))?;
        let state = ctx
            .create_state()
            .map_err(|e| MediaError::Speech(format!("could not prepare the model: {e}")))?;
        self.ctx = Some(ctx);
        self.state = Some(state);
        Ok(LoadInfo {
            gpu,
            device: if gpu {
                format!("{} (Vulkan)", devices[0].0)
            } else {
                "processor".into()
            },
            memory_bytes: if gpu { devices[0].1 } else { 0 },
        })
    }

    fn lang_probs(&mut self, audio: &[f32]) -> Result<Vec<(String, f32)>> {
        let threads = self.threads as usize;
        let state = self.state()?;
        state
            .pcm_to_mel(audio, threads)
            .map_err(|e| MediaError::Speech(e.to_string()))?;
        let (_, probs) = state
            .lang_detect(0, threads)
            .map_err(|e| MediaError::Speech(e.to_string()))?;
        let mut out = Vec::new();
        for code in ["id", "en", "ms"] {
            if let Some(i) = whisper_rs::get_lang_id(code) {
                if let Some(p) = probs.get(i as usize) {
                    out.push((code.to_string(), *p));
                }
            }
        }
        if let Some((i, p)) = probs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        {
            if let Some(code) = whisper_rs::get_lang_str(i as i32) {
                if !out.iter().any(|(c, _)| c == code) {
                    out.push((code.to_string(), *p));
                }
            }
        }
        Ok(out)
    }

    fn transcribe(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        prompt: &str,
    ) -> Result<Vec<Segment>> {
        let threads = self.threads;
        let state = self.state()?;
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(language);
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        p.set_n_threads(threads);
        p.set_no_context(true);
        if !prompt.is_empty() {
            p.set_initial_prompt(prompt);
        }
        state
            .full(p, audio)
            .map_err(|e| MediaError::Speech(format!("transcription failed: {e}")))?;
        let lang = whisper_rs::get_lang_str(state.full_lang_id_from_state()).map(str::to_string);
        let mut out = Vec::new();
        for seg in state.as_iter() {
            out.push(Segment {
                start: seg.start_timestamp() as f64 / 100.0,
                end: seg.end_timestamp() as f64 / 100.0,
                text: seg.to_string(),
                lang: lang.clone(),
                no_speech_prob: seg.no_speech_probability(),
            });
        }
        Ok(out)
    }

    fn unload(&mut self) {
        self.state = None;
        self.ctx = None;
    }
}

/// The Silero voice model through whisper.cpp, run on the processor.
pub struct SileroVad {
    ctx: WhisperVadContext,
    max_speech_secs: f32,
}

impl SileroVad {
    pub fn new(model: &Path) -> Result<Self> {
        let mut p = WhisperVadContextParams::default();
        p.set_n_threads(2);
        p.set_use_gpu(false);
        let path = model
            .to_str()
            .ok_or_else(|| MediaError::Speech("the voice model path is not text".into()))?;
        let ctx = WhisperVadContext::new(path, p)
            .map_err(|e| MediaError::Speech(format!("could not load the voice model: {e}")))?;
        Ok(SileroVad {
            ctx,
            max_speech_secs: 28.0,
        })
    }
}

impl VoiceDetector for SileroVad {
    fn speech_ranges(&mut self, samples: &[f32]) -> Result<Vec<(f64, f64)>> {
        let mut p = WhisperVadParams::new();
        p.set_max_speech_duration(self.max_speech_secs);
        let segs = self
            .ctx
            .segments_from_samples(p, samples)
            .map_err(|e| MediaError::Speech(format!("voice detection failed: {e}")))?;
        let mut out = Vec::new();
        for i in 0..segs.num_segments() {
            if let Some(s) = segs.get_segment(i) {
                // centiseconds
                out.push((s.start as f64 / 100.0, s.end as f64 / 100.0));
            }
        }
        Ok(out)
    }
}
