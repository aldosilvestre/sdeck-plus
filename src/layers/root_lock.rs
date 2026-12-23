//! Who may write, or repair, a configuration root right now.
//!
//! An `flock` on the root folder itself, so there is no lock file: the kernel drops it when its
//! holder exits or crashes, and it can be taken on a folder that cannot be written. Every save
//! and import holds it, and so does whatever reads `layers.conf` and `touchscreen.json` as a
//! pair, so a save journal the holder finds was left by a writer that is gone.

use std::{
    fs::{self, File},
    io,
    os::unix::fs::MetadataExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// How long to wait for another save, import or open of the same root before giving up. A save
/// takes milliseconds; the window waits here too, so it stays short.
const WAIT: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_millis(5);

/// Holds a root while it lives.
#[derive(Debug)]
pub(crate) struct RootLock(Option<File>);

impl RootLock {
    /// Whether the root really is held. It is not where the filesystem cannot lock a folder
    /// (NFS) or the folder cannot be opened: nothing then proves that a save journal has no
    /// live writer, and only a save may act on it.
    pub(crate) fn held(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for RootLock {
    fn drop(&mut self) {
        // Released now even if a process spawned meanwhile still has a copy of the descriptor.
        if let Some(folder) = &self.0 {
            platform::unlock(folder);
        }
    }
}

/// Take `root`, waiting a bounded time for whoever has it. Never take a root twice on one
/// thread: the second wait cannot end.
///
/// # Errors
/// `ErrorKind::TimedOut` while the other holder does not finish; a missing `root`.
pub(crate) fn acquire(root: &Path) -> io::Result<RootLock> {
    let deadline = Instant::now() + WAIT;
    let mut pause = Duration::from_micros(100);
    loop {
        let folder = match File::open(root) {
            Ok(folder) => folder,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Ok(RootLock(None))
            }
            Err(error) => return Err(error),
        };
        match platform::try_lock(&folder) {
            // An import may have put another folder at this path while this one waited.
            Ok(()) if same_folder(&folder, root)? => return Ok(RootLock(Some(folder))),
            Ok(()) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return Ok(RootLock(None)),
        }
        drop(folder);
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "{} is still being saved by another task or copy of sdeck-plus; try again",
                    root.display()
                ),
            ));
        }
        thread::sleep(pause);
        pause = (pause * 2).min(LONGEST_PAUSE);
    }
}

/// Whether `error` says that the folder cannot be written at all.
pub(crate) fn cannot_write(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied || platform::read_only_filesystem(error)
}

fn same_folder(folder: &File, root: &Path) -> io::Result<bool> {
    let (held, named) = (folder.metadata()?, fs::metadata(root)?);
    Ok((held.dev(), held.ino()) == (named.dev(), named.ino()))
}

#[cfg(target_os = "linux")]
mod platform {
    use std::{fs::File, io, os::fd::AsRawFd};

    fn flock(folder: &File, operation: libc::c_int) -> io::Result<()> {
        // SAFETY: `folder` owns an open descriptor for the whole call.
        if unsafe { libc::flock(folder.as_raw_fd(), operation) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub(super) fn try_lock(folder: &File) -> io::Result<()> {
        flock(folder, libc::LOCK_EX | libc::LOCK_NB)
    }

    pub(super) fn unlock(folder: &File) {
        // Closing the descriptor releases it too.
        let _ = flock(folder, libc::LOCK_UN);
    }

    pub(super) fn read_only_filesystem(error: &io::Error) -> bool {
        error.raw_os_error() == Some(libc::EROFS)
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use std::{fs::File, io};

    pub(super) fn try_lock(_: &File) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn unlock(_: &File) {}

    pub(super) fn read_only_filesystem(_: &io::Error) -> bool {
        false
    }
}
