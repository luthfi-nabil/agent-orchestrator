//! The one network use of this crate: a file download that continues where it stopped, can be cancelled,
//! and is checked against a size and a SHA-256 before it gets its final name (F18.4a, F18.4b, F18.4c).
//! Nothing else in the crate opens a connection (a test below reads the sources to make sure).

use crate::{MediaError, Result};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Downloading,
    /// The checksum is being computed.
    Verifying,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
}

const CHUNK: usize = 256 * 1024;
const REPORT_EVERY: Duration = Duration::from_millis(200);

struct Reporter<'a> {
    cb: &'a mut dyn FnMut(&Progress),
    last: Option<Instant>,
}

impl Reporter<'_> {
    fn report(&mut self, p: Progress, force: bool) {
        if force || self.last.is_none_or(|t| t.elapsed() >= REPORT_EVERY) {
            (self.cb)(&p);
            self.last = Some(Instant::now());
        }
    }
}

/// SHA-256 of a file, as lower-case hex. `progress` gets `Verifying` updates.
pub fn sha256_file(
    path: &Path,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let total = f.metadata()?.len();
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    let mut rep = Reporter {
        cb: progress,
        last: None,
    };
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(MediaError::Cancelled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        rep.report(
            Progress {
                phase: Phase::Verifying,
                done,
                total,
            },
            false,
        );
    }
    rep.report(
        Progress {
            phase: Phase::Verifying,
            done: total,
            total,
        },
        true,
    );
    Ok(hex(&h.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".part");
    dest.with_file_name(name)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        // a stalled connection ends the try; the part file stays and the next try continues
        .timeout_recv_body(Some(Duration::from_secs(120)))
        .build()
        .into()
}

/// Downloads `url` to `dest` through `dest.part`. A part file from an earlier try is continued with a
/// `Range` request. The finished part must have `expected_bytes` and, when given, the `sha256`; a wrong
/// checksum deletes the part and is an error (the file is never used). On `cancel` the part is kept.
pub fn fetch(
    url: &str,
    dest: &Path,
    expected_bytes: u64,
    sha256: Option<&str>,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let part = part_path(dest);
    let mut rep = Reporter {
        cb: progress,
        last: None,
    };
    let mut offset = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if offset > expected_bytes {
        let _ = std::fs::remove_file(&part);
        offset = 0;
    }
    let mut retried_from_zero = false;
    while offset < expected_bytes {
        if cancel.load(Ordering::Relaxed) {
            return Err(MediaError::Cancelled);
        }
        let mut req = agent().get(url);
        if offset > 0 {
            req = req.header("Range", format!("bytes={offset}-"));
        }
        let resp = req
            .call()
            .map_err(|e| MediaError::Download(e.to_string()))?;
        let status = resp.status().as_u16();
        let append = match status {
            206 => {
                let from_ok = resp
                    .headers()
                    .get("content-range")
                    .and_then(|v| v.to_str().ok())
                    .map(|v| v.trim_start().starts_with(&format!("bytes {offset}-")))
                    .unwrap_or(false);
                if !from_ok {
                    return Err(MediaError::Download(
                        "the server answered a different range".into(),
                    ));
                }
                true
            }
            200 => false, // the server ignored the range: start again from the beginning
            416 if !retried_from_zero => {
                let _ = std::fs::remove_file(&part);
                offset = 0;
                retried_from_zero = true;
                continue;
            }
            s => {
                return Err(MediaError::Download(format!(
                    "the server answered HTTP {s}"
                )))
            }
        };
        let mut file = if append {
            OpenOptions::new().append(true).create(true).open(&part)?
        } else {
            offset = 0;
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&part)?
        };
        let mut reader = resp.into_body().into_reader();
        let mut buf = vec![0u8; CHUNK];
        let mut done = offset;
        rep.report(
            Progress {
                phase: Phase::Downloading,
                done,
                total: expected_bytes,
            },
            true,
        );
        loop {
            if cancel.load(Ordering::Relaxed) {
                file.flush()?;
                return Err(MediaError::Cancelled);
            }
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    file.flush()?;
                    return Err(MediaError::Download(format!(
                        "connection broke after {done} bytes: {e}"
                    )));
                }
            };
            file.write_all(&buf[..n])?;
            done += n as u64;
            rep.report(
                Progress {
                    phase: Phase::Downloading,
                    done,
                    total: expected_bytes,
                },
                false,
            );
            if done > expected_bytes {
                break;
            }
        }
        file.flush()?;
        drop(file);
        offset = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if offset < expected_bytes {
            return Err(MediaError::Download(format!(
                "the download ended early ({offset} of {expected_bytes} bytes)"
            )));
        }
    }
    let size = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if size != expected_bytes {
        let _ = std::fs::remove_file(&part);
        return Err(MediaError::Format(format!(
            "wrong size: {size} bytes, expected {expected_bytes}"
        )));
    }
    rep.report(
        Progress {
            phase: Phase::Downloading,
            done: expected_bytes,
            total: expected_bytes,
        },
        true,
    );
    if let Some(want) = sha256 {
        let got = sha256_file(&part, &mut |p| rep.report(*p, false), cancel)?;
        if !got.eq_ignore_ascii_case(want) {
            let _ = std::fs::remove_file(&part);
            return Err(MediaError::Format(
                "the downloaded file does not match its checksum; it was deleted".into(),
            ));
        }
    }
    if dest.exists() {
        std::fs::remove_file(dest)?;
    }
    std::fs::rename(&part, dest)?;
    Ok(dest.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    struct Server {
        url: String,
        /// The `Range` header of every request, in order (`None` when there was none).
        ranges: Arc<Mutex<Vec<Option<u64>>>>,
        /// Number of bytes after which the next response is cut (then reset to None).
        cut_after: Arc<Mutex<Option<usize>>>,
        support_range: Arc<AtomicBool>,
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    fn serve(body: Vec<u8>) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model.bin", l.local_addr().unwrap());
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let cut_after = Arc::new(Mutex::new(None::<usize>));
        let support_range = Arc::new(AtomicBool::new(true));
        let (r2, c2, s2) = (ranges.clone(), cut_after.clone(), support_range.clone());
        std::thread::spawn(move || {
            for stream in l.incoming() {
                let Ok(mut s) = stream else { break };
                let mut rd = BufReader::new(s.try_clone().unwrap());
                let mut range = None;
                loop {
                    let mut line = String::new();
                    if rd.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = v.trim().trim_end_matches('-').parse::<u64>().ok();
                    }
                }
                r2.lock().unwrap().push(range);
                let (from, code) = match (range, s2.load(Ordering::Relaxed)) {
                    (Some(r), true) if (r as usize) < body.len() => {
                        (r as usize, "206 Partial Content")
                    }
                    (Some(_), true) => {
                        let _ = s.write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        continue;
                    }
                    _ => (0, "200 OK"),
                };
                let rest = &body[from..];
                let mut head = format!(
                    "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    rest.len()
                );
                if from > 0 {
                    head += &format!(
                        "Content-Range: bytes {from}-{}/{}\r\n",
                        body.len() - 1,
                        body.len()
                    );
                }
                head += "\r\n";
                let _ = s.write_all(head.as_bytes());
                let cut = c2.lock().unwrap().take();
                let n = cut.map(|c| c.min(rest.len())).unwrap_or(rest.len());
                let _ = s.write_all(&rest[..n]);
                let _ = s.flush();
                // dropping the stream with fewer bytes than announced is the broken connection
            }
        });
        Server {
            url,
            ranges,
            cut_after,
            support_range,
        }
    }

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-media-dl-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    /// F18.4a: the file arrives whole and gets its name only after the checks.
    #[test]
    fn downloads_checks_and_renames() {
        let body = data(900_000);
        let srv = serve(body.clone());
        let d = tmpdir("ok");
        let dest = d.join("m.bin");
        let mut last = None;
        let cancel = AtomicBool::new(false);
        let out = fetch(
            &srv.url,
            &dest,
            body.len() as u64,
            Some(&sha(&body)),
            &mut |p| last = Some(*p),
            &cancel,
        )
        .unwrap();
        assert_eq!(out, dest);
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert!(!part_path(&dest).exists());
        assert_eq!(last.unwrap().done, last.unwrap().total);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// F18.4b: a download broken off continues where it stopped.
    #[test]
    fn a_broken_download_continues_from_the_part_file() {
        let body = data(1_000_000);
        let srv = serve(body.clone());
        *srv.cut_after.lock().unwrap() = Some(400_000);
        let d = tmpdir("resume");
        let dest = d.join("m.bin");
        let cancel = AtomicBool::new(false);
        let first = fetch(
            &srv.url,
            &dest,
            body.len() as u64,
            Some(&sha(&body)),
            &mut |_| {},
            &cancel,
        );
        assert!(matches!(first, Err(MediaError::Download(_))), "{first:?}");
        let kept = std::fs::metadata(part_path(&dest)).unwrap().len();
        assert!(kept > 0 && kept <= 400_000, "{kept}");
        assert!(!dest.exists());
        let mut first_progress = None;
        fetch(
            &srv.url,
            &dest,
            body.len() as u64,
            Some(&sha(&body)),
            &mut |p| {
                first_progress.get_or_insert(*p);
            },
            &cancel,
        )
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        // the second try asked for the rest, not the whole file
        let ranges = srv.ranges.lock().unwrap().clone();
        assert_eq!(ranges, vec![None, Some(kept)]);
        assert_eq!(first_progress.unwrap().done, kept);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_server_without_range_support_restarts_from_the_beginning() {
        let body = data(300_000);
        let srv = serve(body.clone());
        srv.support_range.store(false, Ordering::Relaxed);
        let d = tmpdir("norange");
        let dest = d.join("m.bin");
        std::fs::write(part_path(&dest), &body[..1000]).unwrap();
        let cancel = AtomicBool::new(false);
        fetch(
            &srv.url,
            &dest,
            body.len() as u64,
            Some(&sha(&body)),
            &mut |_| {},
            &cancel,
        )
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// F18.4b: a file with a wrong checksum is refused and not used.
    #[test]
    fn a_wrong_checksum_is_refused_and_the_part_deleted() {
        let body = data(200_000);
        let srv = serve(body.clone());
        let d = tmpdir("badsum");
        let dest = d.join("m.bin");
        let cancel = AtomicBool::new(false);
        let r = fetch(
            &srv.url,
            &dest,
            body.len() as u64,
            Some(&sha(b"something else")),
            &mut |_| {},
            &cancel,
        );
        assert!(matches!(r, Err(MediaError::Format(_))), "{r:?}");
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_wrong_size_is_refused() {
        let body = data(200_000);
        let srv = serve(body.clone());
        let d = tmpdir("badsize");
        let dest = d.join("m.bin");
        let cancel = AtomicBool::new(false);
        // the caller expects fewer bytes than the server has: the part is cut at the end and fails
        let r = fetch(&srv.url, &dest, 100_000, None, &mut |_| {}, &cancel);
        assert!(r.is_err(), "{r:?}");
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_stops_and_keeps_the_part() {
        let body = data(2_000_000);
        let srv = serve(body.clone());
        let d = tmpdir("cancel");
        let dest = d.join("m.bin");
        let cancel = AtomicBool::new(false);
        let r = fetch(
            &srv.url,
            &dest,
            body.len() as u64,
            None,
            &mut |p| {
                let _ = p;
                cancel.store(true, Ordering::Relaxed);
            },
            &cancel,
        );
        assert_eq!(r, Err(MediaError::Cancelled));
        assert!(part_path(&dest).exists());
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_http_error_is_reported() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", l.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let d = tmpdir("404");
        let r = fetch(
            &url,
            &d.join("m.bin"),
            10,
            None,
            &mut |_| {},
            &AtomicBool::new(false),
        );
        assert!(
            matches!(&r, Err(MediaError::Download(m)) if m.contains("404")),
            "{r:?}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sha256_of_a_file() {
        let d = tmpdir("sha");
        let p = d.join("a");
        std::fs::write(&p, b"abc").unwrap();
        let got = sha256_file(&p, &mut |_| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            got,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// F18.4c: the crate opens no network connection except in this file.
    #[test]
    fn only_this_file_uses_the_network() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(src).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().is_none_or(|e| e != "rs") || p.file_name().unwrap() == "download.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            // build the words from parts so this file does not match itself
            for word in [
                ["ur", "eq::"].concat(),
                ["Tcp", "Stream"].concat(),
                ["Tcp", "Listener"].concat(),
                ["Udp", "Socket"].concat(),
            ] {
                let used = text
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .any(|l| l.contains(&word));
                assert!(!used, "{} uses {word}", p.display());
            }
        }
    }

    #[test]
    #[ignore = "uses the real network: downloads the 885 KB voice model from Hugging Face"]
    fn real_download_of_the_voice_model() {
        let d = tmpdir("real");
        let spec = &crate::model::VAD_MODEL;
        let p = fetch(
            spec.url,
            &spec.path_in(&d),
            spec.bytes,
            Some(spec.sha256),
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(std::fs::metadata(p).unwrap().len(), spec.bytes);
        let _ = std::fs::remove_dir_all(&d);
    }
}
