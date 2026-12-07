//! The speech models: the list with sizes and checksums, what is on disk, delete (plan-m10 2.6, F18.4a,
//! F18.4b). Sizes and SHA-256 are those of the `whisper.cpp` store on Hugging Face (`X-Linked-ETag` and
//! `X-Linked-Size` headers, read 2026-11-18); `large-v3-turbo` and the voice model were also checked
//! against the files downloaded in the spike (spike-media.md 2.2).

use crate::download::{self, Progress};
use crate::{MediaError, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// One model file in the public `whisper.cpp` store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelSpec {
    /// The name the settings keep (`MediaSettings::speech_model`).
    pub name: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub url: &'static str,
    pub note: &'static str,
}

/// Models offered, default first. English-only models are not offered.
pub const MODELS: [ModelSpec; 5] = [
    ModelSpec {
        name: "large-v3-turbo",
        file: "ggml-large-v3-turbo.bin",
        bytes: 1_624_555_275,
        sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
        note: "default, fast and accurate",
    },
    ModelSpec {
        name: "large-v3-turbo-q5_0",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        url:
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        note: "smaller, a little less exact",
    },
    ModelSpec {
        name: "large-v3",
        file: "ggml-large-v3.bin",
        bytes: 3_095_033_483,
        sha256: "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin",
        note: "most exact, several times slower",
    },
    ModelSpec {
        name: "medium",
        file: "ggml-medium.bin",
        bytes: 1_533_763_059,
        sha256: "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.bin",
        note: "",
    },
    ModelSpec {
        name: "small",
        file: "ggml-small.bin",
        bytes: 487_601_967,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
        note: "for use without a graphics card",
    },
];

/// The small voice-detection model (Silero), downloaded with the speech model.
pub const VAD_MODEL: ModelSpec = ModelSpec {
    name: "silero-v5.1.2",
    file: "ggml-silero-v5.1.2.bin",
    bytes: 885_098,
    sha256: "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf",
    url: "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin",
    note: "cuts the sound at silences",
};

impl ModelSpec {
    pub fn find(name: &str) -> Option<&'static ModelSpec> {
        MODELS.iter().find(|m| m.name == name)
    }
    pub fn part_file(&self) -> String {
        format!("{}.part", self.file)
    }
    pub fn path_in(&self, dir: &Path) -> PathBuf {
        dir.join(self.file)
    }
}

/// `%LOCALAPPDATA%\AgentMonitor\models`.
pub fn models_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("AgentMonitor").join("models"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Missing,
    /// A download was broken off; it continues from `bytes`.
    Partial {
        bytes: u64,
    },
    /// The file is there with the right size.
    Ready,
    /// A file with the name is there but its size is wrong.
    WrongSize {
        bytes: u64,
    },
}

pub fn status(dir: &Path, spec: &ModelSpec) -> Status {
    match std::fs::metadata(spec.path_in(dir)) {
        Ok(m) if m.len() == spec.bytes => return Status::Ready,
        Ok(m) => return Status::WrongSize { bytes: m.len() },
        Err(_) => {}
    }
    match std::fs::metadata(dir.join(spec.part_file())) {
        Ok(m) if m.len() > 0 => Status::Partial { bytes: m.len() },
        _ => Status::Missing,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRow {
    pub spec: ModelSpec,
    pub status: Status,
    pub path: PathBuf,
}

/// The list the settings screen shows, in the order of [`MODELS`].
pub fn list(dir: &Path) -> Vec<ModelRow> {
    MODELS
        .iter()
        .map(|s| ModelRow {
            spec: *s,
            status: status(dir, s),
            path: s.path_in(dir),
        })
        .collect()
}

/// The file of a model when it is there and whole.
pub fn path_if_ready(dir: &Path, name: &str) -> Option<PathBuf> {
    let spec = ModelSpec::find(name)?;
    (status(dir, spec) == Status::Ready).then(|| spec.path_in(dir))
}

/// Removes the model file and any half download.
pub fn delete(dir: &Path, spec: &ModelSpec) -> Result<()> {
    for f in [spec.file.to_string(), spec.part_file()] {
        match std::fs::remove_file(dir.join(&f)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Downloads a model (and with `with_vad` the voice model) into `dir`, continuing a half download.
/// This is the only network use of the crate. Progress is for the file in work; `cancel` stops it and
/// leaves the part file for the next try.
pub fn download(
    dir: &Path,
    spec: &ModelSpec,
    with_vad: bool,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = download::fetch(
        spec.url,
        &spec.path_in(dir),
        spec.bytes,
        Some(spec.sha256),
        progress,
        cancel,
    )?;
    if with_vad && status(dir, &VAD_MODEL) != Status::Ready {
        download::fetch(
            VAD_MODEL.url,
            &VAD_MODEL.path_in(dir),
            VAD_MODEL.bytes,
            Some(VAD_MODEL.sha256),
            progress,
            cancel,
        )?;
    }
    Ok(path)
}

/// Checks the SHA-256 of a model file on disk (the settings "check" button). Slow for big files.
pub fn verify(
    path: &Path,
    spec: &ModelSpec,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<()> {
    let got = download::sha256_file(path, progress, cancel)?;
    if got.eq_ignore_ascii_case(spec.sha256) {
        Ok(())
    } else {
        Err(MediaError::Format(format!(
            "{} does not match its checksum",
            spec.file
        )))
    }
}

/// "Use a file I already have": accepts a whisper `ggml` model file. The magic number of such a file is
/// the four bytes `lmgg`; a file of a few bytes or another type is refused. The checksum is not known for
/// an unknown file, so it is not checked.
pub fn check_user_file(path: &Path) -> Result<u64> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic)
        .map_err(|_| MediaError::Format("the file is too short to be a model".into()))?;
    if &magic != b"lmgg" {
        return Err(MediaError::Format(
            "this is not a whisper.cpp model file (ggml)".into(),
        ));
    }
    if len < 10_000_000 {
        return Err(MediaError::Format(
            "the file is too small to be a speech model".into(),
        ));
    }
    Ok(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-media-model-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn list_matches_the_plan_and_the_core_names() {
        assert_eq!(MODELS[0].name, "large-v3-turbo");
        assert_eq!(MODELS[0].bytes, 1_624_555_275);
        assert_eq!(MODELS.len(), 5);
        for m in MODELS.iter().chain([&VAD_MODEL]) {
            assert_eq!(m.sha256.len(), 64, "{}", m.name);
            assert!(m.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(m.url.starts_with("https://huggingface.co/") && m.url.ends_with(m.file));
        }
        assert!(ModelSpec::find("small").is_some());
        assert!(ModelSpec::find("nothing").is_none());
    }

    #[test]
    fn status_follows_the_files() {
        let d = tmpdir("status");
        let spec = ModelSpec {
            bytes: 10,
            ..MODELS[4]
        };
        assert_eq!(status(&d, &spec), Status::Missing);
        std::fs::write(d.join(spec.part_file()), b"123").unwrap();
        assert_eq!(status(&d, &spec), Status::Partial { bytes: 3 });
        std::fs::write(d.join(spec.file), b"12345").unwrap();
        assert_eq!(status(&d, &spec), Status::WrongSize { bytes: 5 });
        std::fs::write(d.join(spec.file), b"1234567890").unwrap();
        assert_eq!(status(&d, &spec), Status::Ready);
        delete(&d, &spec).unwrap();
        assert_eq!(status(&d, &spec), Status::Missing);
        delete(&d, &spec).unwrap(); // deleting what is not there is fine
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn list_and_path_if_ready() {
        let d = tmpdir("list");
        let rows = list(&d);
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|r| r.status == Status::Missing));
        assert!(path_if_ready(&d, "small").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn user_file_must_be_a_ggml_model() {
        let d = tmpdir("user");
        let p = d.join("x.bin");
        std::fs::write(&p, b"hi").unwrap();
        assert!(check_user_file(&p).is_err());
        std::fs::write(&p, b"RIFFxxxxxxxx").unwrap();
        assert!(check_user_file(&p).is_err());
        let mut big = b"lmgg".to_vec();
        big.extend(vec![0u8; 100]);
        std::fs::write(&p, &big).unwrap();
        assert!(check_user_file(&p)
            .unwrap_err()
            .to_string()
            .contains("too small"));
        big.extend(vec![0u8; 10_000_000]);
        std::fs::write(&p, &big).unwrap();
        assert!(check_user_file(&p).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }
}
