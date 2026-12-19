//! am-term: pseudo-terminal sessions and terminal emulation.
//!
//! * [`PtySession`] spawns a program in a PTY (ConPTY on Windows), feeds its output into a
//!   `vt100` screen grid with scrollback, and lets callers write, resize and kill it.
//! * [`Snapshot`] is a plain-data copy of the visible grid for a renderer (Iced canvas).
//! * [`keys`] encodes key presses into the bytes a terminal program expects.
//!
//! No floor logic and no UI types live here.

pub mod job;
pub mod keys;
mod session;
mod snapshot;
pub mod stream;

pub use session::{PtySession, SpawnConfig, TermError, TermEvent};
pub use snapshot::{Cell, Color, MouseEncoding, MouseMode, Snapshot};
pub use stream::{OutputReceiver, OutputStream};
