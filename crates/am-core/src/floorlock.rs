//! `<project>\.agentmonitor\.lock`: an operating-system file lock held while a floor is open, so
//! the same folder cannot be opened twice, not even by a second app window. The lock goes away
//! with the process, so a crash never leaves a stale lock behind.

use crate::error::{Error, Result};
use crate::layout::FloorLayout;
use std::fs::{File, OpenOptions};
use std::io::Write;

#[derive(Debug)]
pub struct FloorLock {
    // Held for its lifetime; dropping the file releases the lock.
    _file: File,
}

impl FloorLock {
    /// Take the lock. `Error::Exists` means another floor (this process or another) holds it.
    pub fn acquire(layout: &FloorLayout) -> Result<Self> {
        let path = layout.lock();
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| Error::io(p, e))?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(&path, e))?;
        match fs4::FileExt::try_lock(&file) {
            Ok(()) => {}
            Err(fs4::TryLockError::WouldBlock) => {
                return Err(Error::Exists(format!(
                    "{} is already open in another window",
                    layout.project().display()
                )))
            }
            Err(fs4::TryLockError::Error(e)) => return Err(Error::io(&path, e)),
        }
        // harmless: a tab that is not known is not an error
        let _ = file.set_len(0);
        // harmless: stderr or the lock file cannot be written; nothing else to tell
        let _ = write!(file, "{}", std::process::id());
        Ok(Self { _file: file })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    #[test]
    fn second_lock_is_refused_until_the_first_is_dropped() {
        let l = FloorLayout::new(tempdir());
        let a = FloorLock::acquire(&l).unwrap();
        assert!(matches!(FloorLock::acquire(&l), Err(Error::Exists(_))));
        drop(a);
        assert!(FloorLock::acquire(&l).is_ok());
    }
}
