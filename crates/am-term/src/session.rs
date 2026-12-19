//! One PTY session: spawn, read (into a vt100 grid), write, resize, kill.

use crate::keys::paste_bytes;
use crate::snapshot::{from_screen, Snapshot};
use crate::stream::{OutputReceiver, OutputStream};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
pub enum TermError {
    #[error("pty error: {0}")]
    Pty(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// What a session reports to its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermEvent {
    /// New output was processed (redraw). Fires per chunk; throttle in the renderer.
    Output,
    /// The child process ended.
    Exited(Option<i32>),
}

pub type Notify = Arc<dyn Fn(TermEvent) + Send + Sync>;

#[derive(Clone)]
pub struct SpawnConfig {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    /// Environment variables removed from the inherited environment.
    pub env_remove: Vec<String>,
    pub rows: u16,
    pub cols: u16,
    /// Rows of scrollback history kept.
    pub scrollback: usize,
    pub notify: Option<Notify>,
}

impl SpawnConfig {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: vec![],
            cwd: None,
            env: vec![],
            env_remove: vec![],
            rows: 30,
            cols: 100,
            scrollback: 5000,
            notify: None,
        }
    }
}

struct Shared {
    parser: Mutex<vt100::Parser>,
    /// Raw output tap for browser terminals (replay ring + live fan-out).
    stream: OutputStream,
    started: Instant,
    last_output_ms: AtomicU64,
    last_user_input_ms: AtomicI64,
    output_bytes: AtomicU64,
    exited: AtomicBool,
    exit_code: Mutex<Option<i32>>,
}

pub struct PtySession {
    shared: Arc<Shared>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
    /// Per-session Job Object: stop kills the whole process tree (review M1).
    job: Option<crate::job::SessionJob>,
    /// Set between an injected paste and its Enter. Holds the user's keys typed in that window
    /// so they cannot land inside the injected prompt (review M4).
    inject: Mutex<Option<InjectState>>,
}

struct InjectState {
    since: Instant,
    held_user_bytes: Vec<u8>,
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap()
}

impl PtySession {
    pub fn spawn(cfg: SpawnConfig) -> Result<Self, TermError> {
        let pty = native_pty_system();
        let size = PtySize {
            rows: cfg.rows.max(1),
            cols: cfg.cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = pty
            .openpty(size)
            .map_err(|e| TermError::Pty(e.to_string()))?;

        let mut cmd = CommandBuilder::new(&cfg.program);
        for a in &cfg.args {
            cmd.arg(a);
        }
        if let Some(c) = &cfg.cwd {
            cmd.cwd(c);
        }
        for k in &cfg.env_remove {
            cmd.env_remove(k);
        }
        for (k, v) in &cfg.env {
            cmd.env(k, v);
        }
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| TermError::Pty(e.to_string()))?;
        drop(pair.slave);
        let pid = child.process_id();
        let killer = child.clone_killer();
        // App-wide job first, then the per-agent job nested under it, so an app crash still
        // kills everything and a stop kills only this agent's tree.
        if let Some(pid) = pid {
            crate::job::assign_app(pid);
        }
        let job = pid.and_then(crate::job::SessionJob::for_pid);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| TermError::Pty(e.to_string()))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| TermError::Pty(e.to_string()))?;

        let shared = Arc::new(Shared {
            parser: Mutex::new(vt100::Parser::new(
                nz(cfg.rows),
                nz(cfg.cols),
                cfg.scrollback,
            )),
            stream: OutputStream::default(),
            started: Instant::now(),
            last_output_ms: AtomicU64::new(0),
            last_user_input_ms: AtomicI64::new(-1),
            output_bytes: AtomicU64::new(0),
            exited: AtomicBool::new(false),
            exit_code: Mutex::new(None),
        });

        let session = PtySession {
            shared: shared.clone(),
            writer: Arc::new(Mutex::new(writer)),
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            pid,
            job,
            inject: Mutex::new(None),
        };

        // Reader thread: bytes -> emulator, answer terminal queries, notify.
        {
            let shared = shared.clone();
            let notify = cfg.notify.clone();
            let writer_for_replies = session.writer.clone();
            std::thread::Builder::new()
                .name("am-term-reader".into())
                .spawn(move || {
                    let mut buf = [0u8; 16 * 1024];
                    let mut carry: Vec<u8> = Vec::new();
                    loop {
                        let n = match reader.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        let chunk = &buf[..n];
                        let (cursor, queries) = {
                            let mut p = shared.parser.lock().unwrap();
                            p.process(chunk);
                            (p.screen().cursor_position(), count_queries(&carry, chunk))
                        };
                        shared.stream.push(chunk);
                        // Keep the tail so a query split across two reads is still seen.
                        carry.extend_from_slice(chunk);
                        let keep = carry.len().saturating_sub(8);
                        carry.drain(..keep);

                        if queries.cursor_pos > 0 || queries.device_attrs > 0 {
                            let mut out = Vec::new();
                            for _ in 0..queries.cursor_pos {
                                out.extend_from_slice(
                                    format!("\x1b[{};{}R", cursor.0 + 1, cursor.1 + 1).as_bytes(),
                                );
                            }
                            for _ in 0..queries.device_attrs {
                                out.extend_from_slice(b"\x1b[?1;2c");
                            }
                            if let Ok(mut w) = writer_for_replies.lock() {
                                let _ = w.write_all(&out);
                                let _ = w.flush();
                            }
                        }
                        shared.output_bytes.fetch_add(n as u64, Ordering::Relaxed);
                        shared.last_output_ms.store(
                            shared.started.elapsed().as_millis() as u64 + 1,
                            Ordering::Relaxed,
                        );
                        if let Some(f) = &notify {
                            f(TermEvent::Output);
                        }
                    }
                    // Reader ended (child gone): close live subscribers so browsers can reattach.
                    shared.stream.close();
                })
                .map_err(TermError::Io)?;
        }

        // Waiter thread: owns the child, reports the exit.
        {
            let shared = shared.clone();
            let notify = cfg.notify.clone();
            std::thread::Builder::new()
                .name("am-term-waiter".into())
                .spawn(move || {
                    let code = child.wait().ok().map(|s| s.exit_code() as i32);
                    // Let the reader drain what the child printed last.
                    std::thread::sleep(Duration::from_millis(150));
                    *shared.exit_code.lock().unwrap() = code;
                    shared.exited.store(true, Ordering::SeqCst);
                    if let Some(f) = &notify {
                        f(TermEvent::Exited(code));
                    }
                })
                .map_err(TermError::Io)?;
        }
        Ok(session)
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Replay bytes (newest 256 KB of raw output) plus a live receiver, taken atomically.
    pub fn subscribe_output(&self) -> (Vec<u8>, OutputReceiver) {
        self.shared.stream.subscribe()
    }

    /// Current `(rows, cols)` of the emulated screen.
    pub fn size(&self) -> (u16, u16) {
        let p = self.shared.parser.lock().unwrap();
        let (r, c) = p.screen().size();
        (r.get(), c.get())
    }

    pub fn is_exited(&self) -> bool {
        self.shared.exited.load(Ordering::SeqCst)
    }

    pub fn exit_code(&self) -> Option<i32> {
        *self.shared.exit_code.lock().unwrap()
    }

    /// Bytes the user typed or pasted. Records the time so injected text can wait. While an
    /// injection waits for its Enter the bytes are held and sent right after it.
    pub fn write_user(&self, bytes: &[u8]) -> Result<(), TermError> {
        self.shared.last_user_input_ms.store(
            self.shared.started.elapsed().as_millis() as i64,
            Ordering::Relaxed,
        );
        {
            let mut inj = self.inject.lock().unwrap();
            if let Some(st) = inj.as_mut() {
                st.held_user_bytes.extend_from_slice(bytes);
                return Ok(());
            }
        }
        self.write_raw(bytes)
    }

    /// Step 1 of an injection: write the (sanitised) text as one bracketed paste and start
    /// holding user keys. Does not wait. The caller sends Enter later with `inject_finish`,
    /// once `inject_enter_ready` says the TUI has taken the paste in.
    pub fn inject_begin(&self, text: &str) -> Result<(), TermError> {
        let bracketed = self
            .shared
            .parser
            .lock()
            .unwrap()
            .screen()
            .bracketed_paste();
        let bytes = paste_bytes(text, bracketed);
        // Start holding before the paste is written so no user key can slip in between.
        *self.inject.lock().unwrap() = Some(InjectState {
            since: Instant::now(),
            held_user_bytes: Vec::new(),
        });
        if let Err(e) = self.write_raw(&bytes) {
            self.inject_abort();
            return Err(e);
        }
        Ok(())
    }

    /// True between `inject_begin` and `inject_finish`.
    pub fn inject_pending(&self) -> bool {
        self.inject.lock().unwrap().is_some()
    }

    /// True when Enter may be sent: at least 300 ms after the paste and the terminal quiet for
    /// 250 ms, or 4 s after the paste whatever the output does.
    pub fn inject_enter_ready(&self) -> bool {
        let Some(since) = self.inject.lock().unwrap().as_ref().map(|s| s.since) else {
            return false;
        };
        let age = since.elapsed();
        if age < Duration::from_millis(300) {
            return false;
        }
        age >= Duration::from_secs(4)
            || self
                .since_output()
                .is_none_or(|d| d >= Duration::from_millis(250))
    }

    /// Step 2: send Enter, then release the user's held keys in order.
    pub fn inject_finish(&self) -> Result<(), TermError> {
        let held = {
            let mut inj = self.inject.lock().unwrap();
            let Some(st) = inj.take() else { return Ok(()) };
            st.held_user_bytes
        };
        self.write_raw(&[0x0d])?;
        if !held.is_empty() {
            self.write_raw(&held)?;
        }
        Ok(())
    }

    /// Drop a pending injection without sending Enter; held keys are released.
    pub fn inject_abort(&self) {
        let held = self
            .inject
            .lock()
            .unwrap()
            .take()
            .map(|s| s.held_user_bytes);
        if let Some(h) = held.filter(|h| !h.is_empty()) {
            // harmless: a dead terminal is found by the session exit check
            let _ = self.write_raw(&h);
        }
    }

    /// Blocking form of an injection (paste, wait, Enter) for callers outside the engine tick,
    /// such as the spike example. The engine uses `inject_begin` / `inject_finish`.
    pub fn inject_line(&self, text: &str) -> Result<(), TermError> {
        self.inject_begin(text)?;
        while !self.inject_enter_ready() {
            if self.is_exited() {
                self.inject_abort();
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.inject_finish()
    }

    pub fn write_raw(&self, bytes: &[u8]) -> Result<(), TermError> {
        let mut w = self.writer.lock().unwrap();
        w.write_all(bytes)?;
        w.flush()?;
        Ok(())
    }

    pub fn resize(&self, rows: u16, cols: u16) -> Result<(), TermError> {
        let (rows, cols) = (rows.max(1), cols.max(1));
        self.master
            .lock()
            .unwrap()
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| TermError::Pty(e.to_string()))?;
        self.shared
            .parser
            .lock()
            .unwrap()
            .set_size(nz(rows), nz(cols));
        Ok(())
    }

    /// Stop the process and everything it started: terminate the per-session job (the whole
    /// tree), fall back to killing the direct child, then wait (up to 5 s) until the child is
    /// gone so a restart or a worktree removal does not race the dying tree.
    pub fn kill(&self) {
        if self.is_exited() {
            return;
        }
        let job_ok = self.job.as_ref().is_some_and(|j| j.terminate());
        if !job_ok {
            // harmless: the process already ended
            let _ = self.killer.lock().unwrap().kill();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.is_exited() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Some(j) = &self.job {
            // Wait for stragglers that were not the direct child.
            let deadline = Instant::now() + Duration::from_secs(2);
            while j.active_processes() > 0 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Processes still alive in this session's job (Windows; `None` elsewhere).
    pub fn job_process_count(&self) -> Option<u32> {
        self.job.as_ref().map(|j| j.active_processes())
    }

    /// Time since the PTY last produced output (`None` if it never did).
    pub fn since_output(&self) -> Option<Duration> {
        let t = self.shared.last_output_ms.load(Ordering::Relaxed);
        if t == 0 {
            return None;
        }
        let now = self.shared.started.elapsed().as_millis() as u64 + 1;
        Some(Duration::from_millis(now.saturating_sub(t)))
    }

    /// Time since the user last typed (`None` if never).
    pub fn since_user_input(&self) -> Option<Duration> {
        let t = self.shared.last_user_input_ms.load(Ordering::Relaxed);
        if t < 0 {
            return None;
        }
        let now = self.shared.started.elapsed().as_millis() as i64;
        Some(Duration::from_millis((now - t).max(0) as u64))
    }

    pub fn output_bytes(&self) -> u64 {
        self.shared.output_bytes.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> Snapshot {
        from_screen(self.shared.parser.lock().unwrap().screen())
    }

    /// Plain text of the visible screen.
    pub fn text(&self) -> String {
        self.snapshot().text()
    }

    /// The newest `max` rows of scrollback history, oldest first, as cells.
    pub fn history_rows(&self, max: usize) -> Vec<Vec<crate::snapshot::Cell>> {
        let mut p = self.shared.parser.lock().unwrap();
        let saved = p.screen().scrollback();
        p.screen_mut().set_scrollback(usize::MAX);
        let total = p.screen().scrollback();
        let rows = p.screen().size().0.get() as usize;
        let mut out = Vec::new();
        let mut idx = total.saturating_sub(max);
        while idx < total {
            let offset = total - idx;
            p.screen_mut().set_scrollback(offset);
            let take = rows.min(offset);
            let snap = from_screen(p.screen());
            for r in 0..take {
                let start = r * snap.cols as usize;
                out.push(snap.cells[start..start + snap.cols as usize].to_vec());
            }
            idx += take;
        }
        p.screen_mut().set_scrollback(saved);
        out
    }

    /// Text of the whole history: scrollback rows first, then the visible screen.
    pub fn full_text(&self) -> String {
        let mut p = self.shared.parser.lock().unwrap();
        let saved = p.screen().scrollback();
        p.screen_mut().set_scrollback(usize::MAX);
        let total = p.screen().scrollback();
        let rows = p.screen().size().0.get() as usize;
        let mut lines: Vec<String> = Vec::new();
        let mut offset = total;
        while offset > 0 {
            p.screen_mut().set_scrollback(offset);
            let take = rows.min(offset);
            let snap = from_screen(p.screen());
            for r in 0..take {
                lines.push(snap.row_text(r as u16));
            }
            offset -= take;
        }
        p.screen_mut().set_scrollback(0);
        let snap = from_screen(p.screen());
        for r in 0..snap.rows {
            lines.push(snap.row_text(r));
        }
        p.screen_mut().set_scrollback(saved);
        lines.join(
            "
",
        )
    }

    /// Set how many rows the view is scrolled back (0 = live). Clamped to the history.
    pub fn scroll_to(&self, offset: usize) {
        self.shared
            .parser
            .lock()
            .unwrap()
            .screen_mut()
            .set_scrollback(offset);
    }

    pub fn scroll_by(&self, delta: isize) {
        let mut p = self.shared.parser.lock().unwrap();
        let cur = p.screen().scrollback() as isize;
        p.screen_mut().set_scrollback((cur + delta).max(0) as usize);
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        if !self.is_exited() {
            self.kill();
        } else if let Some(j) = &self.job {
            // POSIX: grandchildren can outlive the leader; sweep the process group (no-op on Windows,
            // where dropping the job handle already kills the rest).
            #[cfg(unix)]
            j.terminate();
            #[cfg(not(unix))]
            let _ = j;
        }
    }
}

// ---- terminal queries ----------------------------------------------------------------------

#[derive(Default, Debug, PartialEq, Eq)]
struct Queries {
    cursor_pos: usize,
    device_attrs: usize,
}

/// Count `ESC[6n` (cursor position) and `ESC[c` / `ESC[0c` (device attributes) that END inside
/// `chunk`, looking back into `carry` so a split sequence is found once.
fn count_queries(carry: &[u8], chunk: &[u8]) -> Queries {
    let mut all = Vec::with_capacity(carry.len() + chunk.len());
    all.extend_from_slice(carry);
    all.extend_from_slice(chunk);
    let new_from = carry.len();
    let mut q = Queries::default();
    let pats: [(&[u8], bool); 3] = [(b"\x1b[6n", true), (b"\x1b[c", false), (b"\x1b[0c", false)];
    for (pat, is_pos) in pats {
        let mut i = 0;
        while i + pat.len() <= all.len() {
            if &all[i..i + pat.len()] == pat {
                if i + pat.len() > new_from {
                    if is_pos {
                        q.cursor_pos += 1;
                    } else {
                        q.device_attrs += 1;
                    }
                }
                i += pat.len();
            } else {
                i += 1;
            }
        }
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[cfg(windows)]
    fn shell() -> SpawnConfig {
        SpawnConfig::new("cmd.exe")
    }
    #[cfg(not(windows))]
    fn shell() -> SpawnConfig {
        SpawnConfig::new("sh")
    }

    fn wait_for(s: &PtySession, needle: &str) -> bool {
        for _ in 0..200 {
            if s.text().contains(needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn query_counting_finds_split_sequences_once() {
        assert_eq!(count_queries(b"", b"a[6nb").cursor_pos, 1);
        assert_eq!(count_queries(b"xx[", b"6n").cursor_pos, 1);
        // already counted in a previous chunk: not again
        assert_eq!(count_queries(b"[6n", b"z").cursor_pos, 0);
        assert_eq!(count_queries(b"", b"[c[0c").device_attrs, 2);
    }

    #[test]
    fn runs_a_command_and_reports_exit() {
        let (tx, rx) = mpsc::channel();
        let mut cfg = shell();
        #[cfg(windows)]
        cfg.args.extend(["/c".into(), "echo hello-pty".into()]);
        #[cfg(not(windows))]
        cfg.args.extend(["-c".into(), "echo hello-pty".into()]);
        cfg.notify = Some(Arc::new(move |e| {
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = tx.send(e);
        }));
        let s = PtySession::spawn(cfg).unwrap();
        let mut exited = false;
        while let Ok(ev) = rx.recv_timeout(Duration::from_secs(10)) {
            if let TermEvent::Exited(code) = ev {
                assert_eq!(code, Some(0));
                exited = true;
                break;
            }
        }
        assert!(exited, "no exit event");
        assert!(s.is_exited());
        assert!(wait_for(&s, "hello-pty"), "screen: {:?}", s.text());
    }

    #[test]
    fn interactive_write_and_resize_and_kill() {
        let mut cfg = shell();
        cfg.cols = 80;
        let s = PtySession::spawn(cfg).unwrap();
        assert!(s.pid().is_some());
        s.write_user(b"echo typed-ok\r").unwrap();
        assert!(wait_for(&s, "typed-ok"), "screen: {:?}", s.text());
        assert!(s.since_user_input().is_some());
        assert!(s.since_output().is_some());
        assert!(s.output_bytes() > 0);

        s.resize(20, 60).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.rows, snap.cols), (20, 60));
        assert_eq!(snap.cells.len(), 20 * 60);

        s.kill();
        for _ in 0..100 {
            if s.is_exited() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(s.is_exited(), "kill did not end the process");
    }

    #[test]
    fn scrollback_collects_history() {
        let mut cfg = shell();
        cfg.rows = 5;
        let s = PtySession::spawn(cfg).unwrap();
        for i in 0..20 {
            s.write_user(format!("echo line-{i}\r").as_bytes()).unwrap();
        }
        assert!(wait_for(&s, "line-19"));
        std::thread::sleep(Duration::from_millis(300));
        let snap = s.snapshot();
        assert!(snap.scrollback_len > 0, "no history kept");
        s.scroll_by(3);
        assert_eq!(s.snapshot().scroll_offset, 3);
        s.scroll_to(0);
        assert_eq!(s.snapshot().scroll_offset, 0);
        s.kill();
    }

    #[test]
    fn subscribe_output_replays_and_streams_raw_bytes() {
        let s = PtySession::spawn(shell()).unwrap();
        s.write_user(b"echo raw-one\r").unwrap();
        assert!(wait_for(&s, "raw-one"));
        let (replay, rx) = s.subscribe_output();
        assert!(String::from_utf8_lossy(&replay).contains("raw-one"));
        s.write_user(b"echo raw-two\r").unwrap();
        let mut live = Vec::new();
        for _ in 0..100 {
            if let Ok(Some(c)) = rx.recv_timeout(Duration::from_millis(100)) {
                live.extend_from_slice(&c);
            }
            if String::from_utf8_lossy(&live).contains("raw-two") {
                break;
            }
        }
        assert!(String::from_utf8_lossy(&live).contains("raw-two"));
        s.kill();
    }

    #[test]
    fn size_follows_resize() {
        let mut cfg = shell();
        cfg.rows = 24;
        cfg.cols = 90;
        let s = PtySession::spawn(cfg).unwrap();
        assert_eq!(s.size(), (24, 90));
        s.resize(31, 77).unwrap();
        assert_eq!(s.size(), (31, 77));
        s.kill();
    }

    #[cfg(windows)]
    #[test]
    fn kill_ends_the_whole_process_tree() {
        // cmd.exe runs ping as a child; killing the session must end both (review M1).
        let mut cfg = shell();
        cfg.args
            .extend(["/c".into(), "ping -n 60 127.0.0.1 >nul".into()]);
        let s = PtySession::spawn(cfg).unwrap();
        let mut n = 0;
        for _ in 0..100 {
            n = s.job_process_count().unwrap_or(0);
            if n >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(n >= 2, "expected cmd + ping in the job, saw {n}");
        let t = Instant::now();
        s.kill();
        assert!(s.is_exited(), "child still alive after kill returned");
        assert_eq!(s.job_process_count(), Some(0), "descendants survived kill");
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn inject_does_not_block_and_holds_user_keys_until_enter() {
        // Review M4: step 1 returns at once, a user key typed before Enter is held and goes
        // after the injected line, never inside it.
        let mut cfg = shell();
        cfg.cols = 100;
        let s = PtySession::spawn(cfg).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let t = Instant::now();
        s.inject_begin("echo INJECTED-A").unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(250),
            "inject_begin blocked"
        );
        assert!(s.inject_pending());
        s.write_user(b"echo USER-B\r").unwrap(); // held
        std::thread::sleep(Duration::from_millis(400));
        assert!(!s.text().contains("USER-B\r"));
        assert!(
            s.text().matches("USER-B").count() == 0,
            "user key leaked: {:?}",
            s.text()
        );
        while !s.inject_enter_ready() {
            std::thread::sleep(Duration::from_millis(50));
        }
        s.inject_finish().unwrap();
        assert!(!s.inject_pending());
        assert!(wait_for(&s, "USER-B"), "screen: {:?}", s.text());
        let text = s.text();
        let a = text.rfind("INJECTED-A").unwrap();
        let b = text.rfind("USER-B").unwrap();
        assert!(a < b, "order wrong: {text:?}");
        s.kill();
    }

    #[cfg(unix)]
    #[test]
    fn kill_ends_the_whole_process_group() {
        let mut cfg = shell();
        cfg.args
            .extend(["-c".into(), "sleep 60 & sleep 60; wait".into()]);
        let s = PtySession::spawn(cfg).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(s.job_process_count(), Some(1));
        s.kill();
        assert!(s.is_exited());
        assert_eq!(s.job_process_count(), Some(0), "group members survived");
    }
}
