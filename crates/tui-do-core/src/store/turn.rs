//! Whose turn it is to send the outbox.
//!
//! BUG-36: the drain reads an entry, sends it and settles it, and nothing told a second
//! process that a first was between those steps. Five `tui-do add` at once left 17 to 25
//! copies on the server, because each drained the whole queue. The drain is written for
//! one pass at a time (see `sync::queue`), so this makes that true across processes
//! instead of teaching it to share.
//!
//! An operating-system file lock rather than a row with an expiry: the kernel releases it
//! when its holder exits, however it exits, so there is no lease length to choose and no
//! crashed owner to wait out.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Store, StorePath};
use crate::error::Result;

/// How often a waiting process looks again.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// The right to send the outbox. Given up when dropped, or when the process ends.
#[derive(Debug)]
pub(crate) struct PushTurn {
    /// `None` where there is nothing to share: an in-memory store, or a filesystem that
    /// cannot lock.
    _lock: Option<File>,
}

impl Store {
    /// Wait up to `patience` for the turn to send this store's outbox. `None` means
    /// another process still had it.
    ///
    /// A lock file that cannot be made or locked grants the turn: a filesystem without
    /// locks must not stop changes being sent, and is no worse off than before.
    pub(crate) async fn push_turn(&self, patience: Duration) -> Result<Option<PushTurn>> {
        let StorePath::File(path) = &self.path else {
            return Ok(Some(PushTurn { _lock: None }));
        };
        let path = lock_path(path);
        let opened = tokio::task::spawn_blocking(move || open(&path))
            .await
            .map_err(super::join_error)?;
        let file = match opened {
            Ok(file) => file,
            Err(error) => {
                tracing::warn!(%error, "cannot open the push lock; sending without it");
                return Ok(Some(PushTurn { _lock: None }));
            }
        };
        let started = Instant::now();
        loop {
            // Never blocks, so it needs no blocking thread.
            match file.try_lock() {
                Ok(()) => return Ok(Some(PushTurn { _lock: Some(file) })),
                Err(TryLockError::WouldBlock) if started.elapsed() >= patience => return Ok(None),
                Err(TryLockError::WouldBlock) => tokio::time::sleep(LOOK_AGAIN).await,
                Err(TryLockError::Error(error)) => {
                    tracing::warn!(%error, "cannot take the push lock; sending without it");
                    return Ok(Some(PushTurn { _lock: None }));
                }
            }
        }
    }
}

/// Beside the database. Never deleted: a process that locked a deleted file would hold a
/// different lock from the next one to create it.
fn lock_path(database: &Path) -> PathBuf {
    let mut path = database.as_os_str().to_os_string();
    path.push(".push-lock");
    PathBuf::from(path)
}

fn open(path: &Path) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    crate::config::restrict_to_owner(path);
    Ok(file)
}
