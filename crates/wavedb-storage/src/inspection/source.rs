//! Where a snapshot reads a run's bytes from: one place, an enum.

use crate::block::Run;
use crate::block_file::BlockFile;
use crate::error::StorageResult;

/// The bytes behind a storage shard's snapshot. A directory today; the
/// object store (RFC 0089 phase 4) is a second variant, never a `dyn`.
#[derive(Debug)]
pub enum Source {
    /// The storage shard's data files, opened read-only and unlocked.
    Dir(BlockFile),
}

impl Source {
    /// The bytes of `run`.
    ///
    /// # Errors
    /// A run past its file, or a read fault.
    pub fn read_run(&self, run: Run) -> StorageResult<Vec<u8>> {
        match self {
            Self::Dir(file) => file.read_run(run),
        }
    }

    /// Every data file as `(first block, end)`.
    #[must_use]
    pub fn layout(&self) -> Vec<(u64, u64)> {
        match self {
            Self::Dir(file) => file.layout(),
        }
    }
}
