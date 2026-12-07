//! am-media: sound, picture and speech for meetings (milestone 10, `docs/plan-m10.md` 2.4 to 2.6, 2.14).
//!
//! Knows nothing about floors or the engine; it depends on nothing in the workspace. Threads inside:
//! the device callbacks, one mixer and writer, the screen capture thread, the encoder's own thread, one
//! speech worker, one download. They talk to the caller through channels only.
//!
//! * Sound (M10-B03): [`devices`], [`resample`], [`mix`], [`wav`], [`capture`], [`audio`].
//! * Picture (M10-B04): [`screen`], [`video`].
//! * Speech (M10-B05): [`model`], [`download`], [`chunker`], [`speech`], [`cleanup`].
//!
//! Windows-only code is behind `cfg(windows)`; elsewhere a start returns [`MediaError::NotSupported`].

pub mod audio;
pub mod capture;
pub mod chunker;
pub mod cleanup;
pub mod devices;
pub mod download;
pub mod mix;
pub mod model;
pub mod resample;
pub mod screen;
pub mod speech;
pub mod video;
pub mod wav;

#[cfg(feature = "whisper")]
pub mod whisper_backend;

pub use audio::{AudioConfig, AudioEvent, AudioRecorder, AudioSummary, Source};
pub use mix::{Levels, TapPiece, Track};

/// Text shown when a start is asked on a system without the feature.
pub const NOT_SUPPORTED: &str = "not supported on this system";

/// Sample rate of the speech tracks (what Whisper reads).
pub const RATE_SPEECH: u32 = 16_000;
/// Sample rate of the sound in the MP4 pieces.
pub const RATE_VIDEO: u32 = 48_000;

pub type Result<T> = std::result::Result<T, MediaError>;

/// Every failure of this crate, with a reason a person can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaError {
    NotSupported,
    /// A sound or screen device could not be listed or opened.
    Device(String),
    Io(String),
    /// A file is not what it should be (header, checksum, size).
    Format(String),
    Download(String),
    /// A job or download was stopped on request.
    Cancelled,
    Speech(String),
}

impl std::fmt::Display for MediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MediaError::NotSupported => f.write_str(NOT_SUPPORTED),
            MediaError::Device(s) => write!(f, "device: {s}"),
            MediaError::Io(s) => write!(f, "file: {s}"),
            MediaError::Format(s) => write!(f, "format: {s}"),
            MediaError::Download(s) => write!(f, "download: {s}"),
            MediaError::Cancelled => f.write_str("stopped"),
            MediaError::Speech(s) => write!(f, "speech: {s}"),
        }
    }
}

impl std::error::Error for MediaError {}

impl From<std::io::Error> for MediaError {
    fn from(e: std::io::Error) -> Self {
        MediaError::Io(e.to_string())
    }
}
