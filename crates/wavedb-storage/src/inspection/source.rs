//! Where a snapshot reads a run's bytes from: one place, an enum.

use super::remote_source::RemoteSource;
use crate::block::Run;
use crate::block_file::BlockFile;
use crate::error::StorageResult;

/// The bytes behind a storage shard's snapshot — never a `dyn`.
#[derive(Debug)]
pub enum Source {
    /// The storage shard's data files, opened read-only and unlocked.
    Dir(BlockFile),
    /// The storage shard's files in an object store: `GET` and `LIST`
    /// only (RFC 0089 phase 4).
    Remote(RemoteSource),
}

impl Source {
    /// The bytes of `run`.
    ///
    /// # Errors
    /// A run past its file, or a read fault.
    pub fn read_run(&self, run: Run) -> StorageResult<Vec<u8>> {
        match self {
            Self::Dir(file) => file.read_run(run),
            Self::Remote(remote) => remote.read_run(run),
        }
    }

    /// Every file as `(first block, end)`.
    #[must_use]
    pub fn layout(&self) -> Vec<(u64, u64)> {
        match self {
            Self::Dir(file) => file.layout(),
            Self::Remote(remote) => remote.layout(),
        }
    }
}
