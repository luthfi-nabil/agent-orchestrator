//! Recording and speech settings and the speech model list (milestone 10, plan-m10.md 2.6, 2.9).
//!
//! Pure data: `media.json` is machine-wide (`%APPDATA%\AgentMonitor\media.json`), every field has
//! a default, an unreadable file gives the defaults. Devices, downloads and the model itself are
//! `am-media`'s.

use crate::error::Result;
use crate::fsutil;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Which language the speech model is told to expect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpeechLanguage {
    /// Indonesian or English, whichever is more likely per piece (default).
    #[default]
    #[serde(rename = "auto-id-en")]
    AutoIdEn,
    #[serde(rename = "id")]
    Indonesian,
    #[serde(rename = "en")]
    English,
    /// Any language the model knows.
    #[serde(rename = "auto")]
    AutoAny,
}

impl SpeechLanguage {
    pub const ALL: [SpeechLanguage; 4] = [
        SpeechLanguage::AutoIdEn,
        SpeechLanguage::Indonesian,
        SpeechLanguage::English,
        SpeechLanguage::AutoAny,
    ];
    /// The value written to `meeting.json` and `media.json`.
    pub fn as_str(self) -> &'static str {
        match self {
            SpeechLanguage::AutoIdEn => "auto-id-en",
            SpeechLanguage::Indonesian => "id",
            SpeechLanguage::English => "en",
            SpeechLanguage::AutoAny => "auto",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            SpeechLanguage::AutoIdEn => "Auto: Indonesian or English",
            SpeechLanguage::Indonesian => "Indonesian",
            SpeechLanguage::English => "English",
            SpeechLanguage::AutoAny => "Auto: any language",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum VideoResolution {
    /// Same as the source (default).
    #[default]
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
}

impl VideoResolution {
    /// Target height in pixels; `None` keeps the source size.
    pub fn height(self) -> Option<u32> {
        match self {
            VideoResolution::Source => None,
            VideoResolution::P1080 => Some(1080),
            VideoResolution::P720 => Some(720),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            VideoResolution::Source => "Same as the source",
            VideoResolution::P1080 => "1080p",
            VideoResolution::P720 => "720p",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoQuality {
    Low,
    #[default]
    Normal,
    High,
}

impl VideoQuality {
    pub fn label(self) -> &'static str {
        match self {
            VideoQuality::Low => "low",
            VideoQuality::Normal => "normal",
            VideoQuality::High => "high",
        }
    }
}

/// A screen or an app window picked in the start dialog; the last choice is kept.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceRef {
    /// `screen` or `window`.
    pub kind: String,
    /// `Display 1` or the window title; shown to the user and matched again at the next start.
    pub name: String,
    /// The program of a window (matches a window whose title changed).
    pub program: Option<String>,
}

/// `media.json`: every field has a default (plan-m10.md 2.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaSettings {
    /// Name from [`MODELS`] (or the name of a file the user picked).
    pub speech_model: String,
    pub language: SpeechLanguage,
    /// Words the model should expect (names, product terms); cut at 200 with the automatic ones.
    pub hint_words: Vec<String>,
    pub use_gpu: bool,
    pub resolution: VideoResolution,
    /// Pictures per second: 15 or 30.
    pub fps: u32,
    pub quality: VideoQuality,
    /// The last screen or window chosen; offered first at the next start.
    pub last_source: Option<SourceRef>,
    /// Output device to record (system audio); `None` is the Windows default.
    pub output_device: Option<String>,
    /// Input device; `None` is the Windows default.
    pub microphone: Option<String>,
    /// "Write notes with an agent after a meeting".
    pub notes: bool,
    /// Provider and model of the notes temp; `None` is the floor's orchestrator's.
    pub notes_provider: Option<String>,
    pub notes_model: Option<String>,
    /// Push-to-talk shortcut, as shown to the user.
    pub push_to_talk: String,
    /// Longest voice input, in seconds.
    pub voice_max_seconds: u32,
    /// Longest recording, in seconds (4 hours).
    pub longest_recording_seconds: u64,
    /// The first-use notice about telling the other people was shown (F18.9b).
    pub notice_shown: bool,
    /// A speech model file the user picked ("use a file I already have"), by model name.
    pub model_files: Vec<ModelFile>,
    /// The "Meeting assistant" group (milestone 11, plan-m11.md 2.10).
    pub assist: crate::assist::AssistSettings,
}

/// A model the user pointed at ("use a file I already have").
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelFile {
    pub name: String,
    pub path: String,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            speech_model: DEFAULT_MODEL.to_owned(),
            language: SpeechLanguage::default(),
            hint_words: vec![],
            use_gpu: true,
            resolution: VideoResolution::default(),
            fps: 15,
            quality: VideoQuality::default(),
            last_source: None,
            output_device: None,
            microphone: None,
            notes: true,
            notes_provider: None,
            notes_model: None,
            push_to_talk: "Ctrl+Alt+Space".to_owned(),
            voice_max_seconds: 120,
            longest_recording_seconds: 4 * 3600,
            notice_shown: false,
            model_files: vec![],
            assist: Default::default(),
        }
    }
}

impl MediaSettings {
    /// Read `path`; a missing, empty or broken file gives the defaults (never an error), and a
    /// value out of range is put back to its default.
    pub fn load(path: &Path) -> Self {
        let mut s: MediaSettings = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        s.sanitize();
        s
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        fsutil::atomic_write_json(path, self)
    }

    /// Put values that make no sense back to the defaults.
    pub fn sanitize(&mut self) {
        let d = MediaSettings::default();
        if self.speech_model.trim().is_empty() {
            self.speech_model = d.speech_model;
        }
        if self.fps != 15 && self.fps != 30 {
            self.fps = d.fps;
        }
        if self.voice_max_seconds == 0 {
            self.voice_max_seconds = d.voice_max_seconds;
        }
        if self.longest_recording_seconds == 0 {
            self.longest_recording_seconds = d.longest_recording_seconds;
        }
        if self.push_to_talk.trim().is_empty() {
            self.push_to_talk = d.push_to_talk;
        }
        self.hint_words.retain(|w| !w.trim().is_empty());
        self.assist.sanitize();
    }
}

/// The default speech model (user decision U3).
pub const DEFAULT_MODEL: &str = "large-v3-turbo";

/// One speech model of the store (plan-m10.md 2.6). English-only models are not offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelInfo {
    pub name: &'static str,
    /// `ggml-<name>.bin` in the model folder.
    pub file: &'static str,
    /// Exact size in bytes of the file in the store (the check after a download).
    pub bytes: u64,
    /// SHA-256 as lower case hex; `None` until recorded in M10-B05.
    pub sha256: Option<&'static str>,
    pub note: &'static str,
}

/// Models offered, default first. Sizes are those of the `whisper.cpp` store on Hugging Face.
pub const MODELS: [ModelInfo; 5] = [
    ModelInfo {
        name: "large-v3-turbo",
        file: "ggml-large-v3-turbo.bin",
        bytes: 1_624_555_275,
        sha256: None,
        note: "default, fast and accurate",
    },
    ModelInfo {
        name: "large-v3-turbo-q5_0",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: None,
        note: "smaller, a little less exact",
    },
    ModelInfo {
        name: "large-v3",
        file: "ggml-large-v3.bin",
        bytes: 3_095_033_483,
        sha256: None,
        note: "most exact, several times slower",
    },
    ModelInfo {
        name: "medium",
        file: "ggml-medium.bin",
        bytes: 1_533_763_059,
        sha256: None,
        note: "",
    },
    ModelInfo {
        name: "small",
        file: "ggml-small.bin",
        bytes: 487_601_967,
        sha256: None,
        note: "for use without a graphics card",
    },
];

impl ModelInfo {
    pub fn find(name: &str) -> Option<&'static ModelInfo> {
        MODELS.iter().find(|m| m.name == name)
    }
    /// The partial file while downloading: `<file>.part`.
    pub fn part_file(&self) -> String {
        format!("{}.part", self.file)
    }
}

/// `%APPDATA%\AgentMonitor\media.json`; `None` when `APPDATA` is not set.
pub fn settings_path() -> Option<PathBuf> {
    if let Some(d) = crate::appstate::data_dir_override() {
        return Some(d.join("media.json"));
    }
    std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("AgentMonitor").join("media.json"))
}

/// `%LOCALAPPDATA%\AgentMonitor\models`; `None` when `LOCALAPPDATA` is not set.
pub fn models_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("AgentMonitor").join("models"))
}

/// `%TEMP%\AgentMonitor\drafts\voice-<stamp>.wav`: a voice input draft, next to pasted images.
pub fn voice_draft_path(drafts_dir: &Path, stamp: &str) -> PathBuf {
    drafts_dir.join(format!("voice-{stamp}.wav"))
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default, clippy::cloned_ref_to_slice_refs)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_plan() {
        let s = MediaSettings::default();
        assert_eq!(s.speech_model, "large-v3-turbo");
        assert_eq!(s.language, SpeechLanguage::AutoIdEn);
        assert!(s.use_gpu && s.notes);
        assert_eq!((s.fps, s.voice_max_seconds), (15, 120));
        assert_eq!(s.longest_recording_seconds, 14_400);
        assert_eq!(s.push_to_talk, "Ctrl+Alt+Space");
        assert_eq!(s.resolution, VideoResolution::Source);
        assert_eq!(s.quality, VideoQuality::Normal);
        assert!(!s.notice_shown);
    }

    #[test]
    fn empty_object_and_unknown_fields_load_as_defaults() {
        let s: MediaSettings = serde_json::from_str(r#"{"futureField":1}"#).unwrap();
        assert_eq!(s, MediaSettings::default());
        let s: MediaSettings =
            serde_json::from_str(r#"{"language":"id","resolution":"720p","fps":30}"#).unwrap();
        assert_eq!(s.language, SpeechLanguage::Indonesian);
        assert_eq!(s.resolution.height(), Some(720));
        assert_eq!(s.fps, 30);
        assert!(s.use_gpu, "missing fields keep their defaults");
    }

    #[test]
    fn load_missing_or_broken_file_gives_defaults_and_bad_values_are_fixed() {
        let d = crate::testutil::tempdir();
        assert_eq!(
            MediaSettings::load(&d.join("none.json")),
            MediaSettings::default()
        );
        let p = d.join("media.json");
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(MediaSettings::load(&p), MediaSettings::default());
        std::fs::write(
            &p,
            r#"{"fps":24,"speechModel":" ","voiceMaxSeconds":0,"hintWords":["Anna"," "]}"#,
        )
        .unwrap();
        let s = MediaSettings::load(&p);
        assert_eq!(s.fps, 15);
        assert_eq!(s.speech_model, "large-v3-turbo");
        assert_eq!(s.voice_max_seconds, 120);
        assert_eq!(s.hint_words, vec!["Anna"]);
    }

    #[test]
    fn save_then_load_round_trips() {
        let d = crate::testutil::tempdir();
        let p = d.join("sub").join("media.json");
        let mut s = MediaSettings::default();
        s.language = SpeechLanguage::English;
        s.last_source = Some(SourceRef {
            kind: "window".into(),
            name: "Zoom".into(),
            program: Some("zoom.exe".into()),
        });
        s.save(&p).unwrap();
        assert_eq!(MediaSettings::load(&p), s);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("\"language\": \"en\"") || text.contains("\"language\":\"en\""));
    }

    #[test]
    fn language_values_are_the_stable_strings() {
        for l in SpeechLanguage::ALL {
            let j = serde_json::to_string(&l).unwrap();
            assert_eq!(j, format!("\"{}\"", l.as_str()));
        }
    }

    #[test]
    fn model_list_is_default_first_and_has_no_english_only() {
        assert_eq!(MODELS[0].name, DEFAULT_MODEL);
        assert_eq!(MODELS[0].bytes, 1_624_555_275);
        assert!(MODELS.iter().all(|m| !m.name.ends_with(".en")));
        assert_eq!(ModelInfo::find("small").unwrap().file, "ggml-small.bin");
        assert!(ModelInfo::find("nope").is_none());
        assert_eq!(MODELS[1].part_file(), "ggml-large-v3-turbo-q5_0.bin.part");
    }

    #[test]
    fn voice_draft_name() {
        let p = voice_draft_path(Path::new("d"), "20261117-1530");
        assert_eq!(p.file_name().unwrap(), "voice-20261117-1530.wav");
    }
}
