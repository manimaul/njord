//! The ingest/export lock that every process on a data volume shares.
//!
//! The semantics are pinned by `testdata/concurrency/lock_semantics.json`, and the file protocol is
//! the one existing data volumes already use: `<chartTempData>/lock` holds the owner's uuid as text
//! while held and is empty (or missing) while free. Acquiring writes the uuid to `lock.<random>`
//! beside it and renames that over the lock; clearing renames an empty file over it. Anyone may
//! clear: clearing is the operator's abort (`DELETE /v1/enc_save`), and there is no liveness
//! information on shared storage that would make ownership meaningful.
//!
//! For the same reason the lock of a process that was killed stays held. The workers free it
//! when they next start ([`crate::ingest::recover`]), which is why only one process may run them
//! on a data volume. Servers with ingestion off share the file too: they read it for the upload
//! status and clear it for the operator's reset.
//!
//! There is no check-then-rename window: after the rename the acquirer waits
//! [`DistributedLock::SETTLE`] and re-reads, and holds the lock only if the file still names it.
//! Two instances that both saw an empty file and both renamed therefore both re-read the same
//! winner, and the loser reports failure instead of running.
//!
//! [`DistributedLock::acquired`] reads the file each time rather than caching it behind a file
//! watch: it is a few bytes, it is asked a few times per layer at most, and a read is never
//! staler than a watch.
//!
//! A read that fails says nothing about who holds the lock: a process at its open file limit and
//! a storage server that is restarting both fail reads for a moment. Such a lock counts as
//! neither held nor free, and [`DistributedLock::still_acquired`], which decides whether an
//! ingest was aborted, reads again until it has an answer.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::signature::random_uuid;

/// The lock file at `<chartTempData>/lock`, as seen by one instance.
pub struct DistributedLock {
    path: PathBuf,
    uuid: String,
    settle: Duration,
    patience: Duration,
}

impl DistributedLock {
    /// How long an acquirer waits before re-reading the lock.
    ///
    /// It is longer than one second, so an instance that polls the lock directory once a second
    /// (the fallback when a file watch is unavailable) has seen the change.
    pub const SETTLE: Duration = Duration::from_millis(1500);

    /// How long [`still_acquired`](Self::still_acquired) keeps reading a lock that cannot be read.
    pub const PATIENCE: Duration = Duration::from_secs(10);

    /// A lock on `path` (`<chartTempData>/lock`) with a fresh instance uuid.
    pub fn new(path: impl Into<PathBuf>) -> DistributedLock {
        DistributedLock {
            path: path.into(),
            uuid: random_uuid(),
            settle: Self::SETTLE,
            patience: Self::PATIENCE,
        }
    }

    /// A shorter settle, for tests that exercise the protocol rather than the race.
    pub fn with_settle(self, settle: Duration) -> DistributedLock {
        DistributedLock { settle, ..self }
    }

    /// A shorter patience, for tests of a lock that stays unreadable.
    pub fn with_patience(self, patience: Duration) -> DistributedLock {
        DistributedLock { patience, ..self }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// This instance's uuid, the text the lock file holds while this instance owns it.
    pub fn uuid(&self) -> &str {
        &self.uuid
    }

    /// The lock file's text, `""` when it is missing.
    fn read(&self) -> std::io::Result<String> {
        match std::fs::read_to_string(&self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            read => read,
        }
    }

    /// The uuid of the instance that holds the lock, `""` when it is free or cannot be read.
    pub fn holder(&self) -> String {
        self.read().unwrap_or_else(|e| {
            tracing::warn!("read lock {}: {e}", self.path.display());
            String::new()
        })
    }

    /// Whether the lock names this instance, as far as one read can tell: `false` when it
    /// cannot be read. Work that must stop when the lock is lost asks
    /// [`still_acquired`](Self::still_acquired).
    pub fn acquired(&self) -> bool {
        self.read().is_ok_and(|holder| holder == self.uuid)
    }

    /// Whether the lock is known not to name this instance; `false` when it cannot be read.
    pub fn lost(&self) -> bool {
        self.read().is_ok_and(|holder| holder != self.uuid)
    }

    /// Whether this instance, which acquired the lock, still holds it.
    ///
    /// A lock that cannot be read is read again until it can, for up to
    /// [`PATIENCE`](Self::PATIENCE), so a passing error is not taken for the operator's abort.
    /// After that the answer is `false`: another process may hold the lock by then.
    pub async fn still_acquired(&self) -> bool {
        let started = tokio::time::Instant::now();
        let mut pause = Duration::from_millis(10);
        loop {
            match self.read() {
                Ok(holder) => return holder == self.uuid,
                Err(e) if started.elapsed() >= self.patience => {
                    tracing::error!("lock {} given up: {e}", self.path.display());
                    return false;
                }
                Err(e) => tracing::warn!("read lock {}, trying again: {e}", self.path.display()),
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_secs(1));
        }
    }

    /// Whether nobody holds the lock; `false` when it cannot be read.
    pub fn is_free(&self) -> bool {
        self.read().is_ok_and(|holder| holder.is_empty())
    }

    /// Claims the lock if the file is empty or missing, settles, and answers whether this
    /// instance holds it afterwards.
    pub async fn try_acquire(&self) -> bool {
        if self.is_free() {
            if let Err(e) = self.rename_over(self.uuid.as_bytes()) {
                tracing::warn!("lock {}: {e}", self.path.display());
            }
            tokio::time::sleep(self.settle).await;
        }
        let acquired = self.still_acquired().await;
        tracing::info!("try acquire lock acquired = {acquired}");
        acquired
    }

    /// Frees the lock whoever holds it, logging the evicted uuid.
    ///
    /// Returns `false` only when the file could not be written.
    pub fn try_clear(&self) -> bool {
        let holder = self.holder();
        if !holder.is_empty() && holder != self.uuid {
            tracing::warn!("clearing lock held by {holder}");
        }
        match self.rename_over(b"") {
            Ok(()) => true,
            Err(e) => {
                tracing::error!("clear lock {}: {e}", self.path.display());
                false
            }
        }
    }

    /// Writes `content` to `lock.<random>` in the lock directory and renames it over the lock.
    fn rename_over(&self, content: &[u8]) -> std::io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("lock.{}", uuid::Uuid::new_v4().simple()));
        std::fs::write(&tmp, content)?;
        std::fs::rename(&tmp, &self.path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }
}
