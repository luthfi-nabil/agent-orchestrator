//! Raw PTY output tap for browser terminals (M20-B1).
//!
//! `OutputStream` keeps the newest bytes the PTY produced (a bounded replay ring) and fans new
//! chunks out to subscribers. It uses only `std` channels, so `am-term` stays free of an async
//! runtime. A subscriber that cannot keep up is dropped instead of blocking the PTY reader.

use std::collections::VecDeque;
use std::sync::mpsc::{
    sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError,
};
use std::sync::Mutex;
use std::time::Duration;

/// Default replay size: 256 KB of raw output.
pub const DEFAULT_REPLAY_BYTES: usize = 256 * 1024;
/// Chunks a subscriber may fall behind before it is dropped.
const SUBSCRIBER_QUEUE: usize = 4096;

struct Inner {
    ring: VecDeque<u8>,
    subs: Vec<SyncSender<Vec<u8>>>,
}

/// Bounded replay buffer plus live fan-out of raw PTY bytes.
pub struct OutputStream {
    cap: usize,
    inner: Mutex<Inner>,
}

/// Live side of a subscription. `Disconnected` also means "dropped for being too slow" or
/// "session ended"; the owner should re-subscribe in the first case.
pub struct OutputReceiver {
    rx: Receiver<Vec<u8>>,
}

impl OutputReceiver {
    /// Next chunk, waiting up to `timeout`. `Ok(None)` on timeout, `Err(())` when closed.
    #[allow(clippy::result_unit_err)] // `Err(())` means "closed"; no other error exists.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<Vec<u8>>, ()> {
        match self.rx.recv_timeout(timeout) {
            Ok(v) => Ok(Some(v)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(()),
        }
    }

    /// Next chunk without waiting. `Ok(None)` when nothing is ready, `Err(())` when closed.
    #[allow(clippy::result_unit_err)] // `Err(())` means "closed"; no other error exists.
    pub fn try_recv(&self) -> Result<Option<Vec<u8>>, ()> {
        match self.rx.try_recv() {
            Ok(v) => Ok(Some(v)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }

    /// Blocking receive. `None` when closed.
    pub fn recv(&self) -> Option<Vec<u8>> {
        self.rx.recv().ok()
    }
}

impl Default for OutputStream {
    fn default() -> Self {
        Self::new(DEFAULT_REPLAY_BYTES)
    }
}

impl OutputStream {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            inner: Mutex::new(Inner {
                ring: VecDeque::new(),
                subs: Vec::new(),
            }),
        }
    }

    /// Record a chunk and hand it to every live subscriber (never blocks).
    pub fn push(&self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let mut g = self.inner.lock().unwrap();
        // Chunk larger than the ring: only its tail can matter.
        let chunk_tail = if chunk.len() > self.cap {
            &chunk[chunk.len() - self.cap..]
        } else {
            chunk
        };
        let overflow = (g.ring.len() + chunk_tail.len()).saturating_sub(self.cap);
        if overflow > 0 {
            let n = overflow.min(g.ring.len());
            g.ring.drain(..n);
        }
        g.ring.extend(chunk_tail.iter().copied());
        g.subs.retain(|s| match s.try_send(chunk.to_vec()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
        });
    }

    /// Atomically snapshot the replay bytes and register a live receiver: nothing is missed or
    /// repeated between the two.
    pub fn subscribe(&self) -> (Vec<u8>, OutputReceiver) {
        let (tx, rx) = sync_channel(SUBSCRIBER_QUEUE);
        let mut g = self.inner.lock().unwrap();
        let replay: Vec<u8> = g.ring.iter().copied().collect();
        g.subs.push(tx);
        (replay, OutputReceiver { rx })
    }

    /// Close every subscriber (the session ended).
    pub fn close(&self) {
        self.inner.lock().unwrap().subs.clear();
    }

    pub fn subscriber_count(&self) -> usize {
        self.inner.lock().unwrap().subs.len()
    }

    pub fn replay_len(&self) -> usize {
        self.inner.lock().unwrap().ring.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_then_live_without_gap_or_duplicate() {
        let s = OutputStream::new(1024);
        s.push(b"abc");
        let (replay, rx) = s.subscribe();
        assert_eq!(replay, b"abc");
        s.push(b"def");
        assert_eq!(rx.try_recv().unwrap().unwrap(), b"def");
        assert_eq!(rx.try_recv().unwrap(), None);
    }

    #[test]
    fn ring_keeps_only_the_newest_bytes() {
        let s = OutputStream::new(8);
        s.push(b"12345");
        s.push(b"6789A");
        assert_eq!(s.subscribe().0, b"3456789A");
        s.push(b"0123456789ABCDEF");
        assert_eq!(s.subscribe().0, b"89ABCDEF");
        assert_eq!(s.replay_len(), 8);
    }

    #[test]
    fn slow_subscriber_is_dropped_and_never_blocks() {
        let s = OutputStream::new(64);
        let (_replay, rx) = s.subscribe();
        for _ in 0..(SUBSCRIBER_QUEUE + 10) {
            s.push(b"x");
        }
        assert_eq!(s.subscriber_count(), 0);
        // Queued chunks stay readable, then the channel reports closed.
        let mut n = 0;
        while let Ok(Some(_)) = rx.try_recv() {
            n += 1;
        }
        assert_eq!(n, SUBSCRIBER_QUEUE);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn dropped_receiver_is_pruned() {
        let s = OutputStream::new(64);
        let (_r, rx) = s.subscribe();
        drop(rx);
        s.push(b"a");
        assert_eq!(s.subscriber_count(), 0);
    }

    #[test]
    fn close_ends_subscribers() {
        let s = OutputStream::new(64);
        let (_r, rx) = s.subscribe();
        s.close();
        assert!(rx.recv().is_none());
    }
}
