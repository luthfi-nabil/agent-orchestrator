//! Encrypted file secret store for Linux / Docker (M20-B2): no Credential Manager and no D-Bus
//! keyring inside a headless container.
//!
//! `secrets.enc` holds `nonce(12) || ChaCha20-Poly1305(JSON map account -> value)`, mode 0600.
//! The key is `AM_SECRETS_KEY` (hashed with SHA-256) or an auto-generated `.secrets-key` beside the
//! file (mode 0600). The code is portable so the tests run on every platform; only non-Windows
//! builds use it by default (`secrets::default_store`).

use crate::secrets::SecretStore;
use am_core::appstate;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct FileSecretStore {
    file: PathBuf,
    key_file: PathBuf,
    env_key: Option<String>,
    lock: Mutex<()>,
}

impl FileSecretStore {
    pub fn new(dir: &Path, env_key: Option<String>) -> Self {
        Self {
            file: dir.join("secrets.enc"),
            key_file: dir.join(".secrets-key"),
            env_key: env_key.filter(|k| !k.is_empty()),
            lock: Mutex::new(()),
        }
    }

    /// `$AM_DATA_DIR` (else the app data folder) and `AM_SECRETS_KEY`.
    pub fn default_location() -> Self {
        Self::new(&appstate::data_dir(), std::env::var("AM_SECRETS_KEY").ok())
    }

    fn key(&self) -> Result<[u8; 32], String> {
        if let Some(k) = &self.env_key {
            return Ok(Sha256::digest(k.as_bytes()).into());
        }
        if let Ok(text) = std::fs::read_to_string(&self.key_file) {
            return match decode_hex(text.trim()) {
                Ok(b) if b.len() == 32 => {
                    let mut k = [0u8; 32];
                    k.copy_from_slice(&b);
                    Ok(k)
                }
                _ => Err("secret store: the key file is damaged".into()),
            };
        }
        let mut k = [0u8; 32];
        getrandom::fill(&mut k).map_err(|e| format!("secret store: random source: {e}"))?;
        if let Some(parent) = self.key_file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("secret store: {e}"))?;
        }
        write_private(&self.key_file, encode_hex(&k).as_bytes())?;
        Ok(k)
    }

    fn read_map(&self) -> Result<BTreeMap<String, String>, String> {
        let bytes = match std::fs::read(&self.file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(format!("secret store: {e}")),
        };
        if bytes.len() < 13 {
            return Err("secret store: the file is damaged".into());
        }
        let key = self.key()?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
        let plain = cipher
            .decrypt(Nonce::from_slice(&bytes[..12]), &bytes[12..])
            .map_err(|_| "secret store: cannot decrypt (wrong AM_SECRETS_KEY?)".to_string())?;
        serde_json::from_slice(&plain).map_err(|_| "secret store: the file is damaged".to_string())
    }

    fn write_map(&self, map: &BTreeMap<String, String>) -> Result<(), String> {
        let key = self.key()?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
        let mut nonce = [0u8; 12];
        getrandom::fill(&mut nonce).map_err(|e| format!("secret store: random source: {e}"))?;
        let plain = serde_json::to_vec(map).map_err(|e| format!("secret store: {e}"))?;
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce), plain.as_ref())
            .map_err(|_| "secret store: encryption failed".to_string())?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("secret store: {e}"))?;
        }
        write_private(&self.file, &out)
    }
}

fn encode_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn decode_hex(s: &str) -> Result<Vec<u8>, ()> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return Err(());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| ()))
        .collect()
}

/// Write a temp file created with mode 0600 (POSIX), then rename it over `path`.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp).map_err(|e| format!("secret store: {e}"))?;
    f.write_all(bytes)
        .map_err(|e| format!("secret store: {e}"))?;
    f.sync_all().map_err(|e| format!("secret store: {e}"))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| format!("secret store: {e}"))
}

impl SecretStore for FileSecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        let _g = self.lock.lock().unwrap();
        Ok(self.read_map()?.get(account).cloned())
    }
    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        let _g = self.lock.lock().unwrap();
        let mut m = self.read_map()?;
        m.insert(account.into(), value.into());
        self.write_map(&m)
    }
    fn delete(&self, account: &str) -> Result<(), String> {
        let _g = self.lock.lock().unwrap();
        let mut m = self.read_map()?;
        if m.remove(account).is_some() {
            self.write_map(&m)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-fss-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn round_trip_is_encrypted_and_survives_reopen() {
        let d = dir("rt");
        let s = FileSecretStore::new(&d, None);
        assert_eq!(s.get("secret/A").unwrap(), None);
        s.set("secret/A", "hunter2-value").unwrap();
        s.set("webhook/w1", "zzz").unwrap();
        let raw = std::fs::read(d.join("secrets.enc")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("hunter2"));
        let s2 = FileSecretStore::new(&d, None);
        assert_eq!(
            s2.get("secret/A").unwrap().as_deref(),
            Some("hunter2-value")
        );
        s2.delete("secret/A").unwrap();
        s2.delete("secret/missing").unwrap();
        assert_eq!(s2.get("secret/A").unwrap(), None);
        assert_eq!(s2.get("webhook/w1").unwrap().as_deref(), Some("zzz"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn env_key_is_used_and_wrong_key_fails() {
        let d = dir("env");
        let s = FileSecretStore::new(&d, Some("k1".into()));
        s.set("secret/A", "v").unwrap();
        assert!(!d.join(".secrets-key").exists());
        let wrong = FileSecretStore::new(&d, Some("k2".into()));
        assert!(wrong.get("secret/A").is_err());
        let right = FileSecretStore::new(&d, Some("k1".into()));
        assert_eq!(right.get("secret/A").unwrap().as_deref(), Some("v"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn files_are_mode_0600() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("mode");
        let s = FileSecretStore::new(&d, None);
        s.set("secret/A", "v").unwrap();
        for f in ["secrets.enc", ".secrets-key"] {
            let m = std::fs::metadata(d.join(f)).unwrap().permissions().mode() & 0o777;
            assert_eq!(m, 0o600, "{f}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
