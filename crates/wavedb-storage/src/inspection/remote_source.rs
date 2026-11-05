//! The object store as a snapshot's bytes (RFC 0089 phase 4): one storage
//! shard's files, as one LIST named them, read by ranged GETs.
//!
//! An address is a **remote block**, as the engine names remote pages
//! (`crate::remote`): file `f` owns blocks `f * 2048 ..`, so a page's file is
//! `address / 2048`, and its bytes are the range from `(address % 2048) *
//! 4096` of the object `<prefix>storage/<nn>/1seg/<!f:016x>`. A page that
//! starts in a file may run past its 8 MiB; the file numbers it covers are
//! then never used. Nothing here writes: the only requests are `GET` and
//! `LIST`.

use futures::executor::block_on;

use crate::block::{BLOCK_SIZE, Run};
use crate::error::StorageResult;
use crate::remote::{FILE_BLOCKS, Remote};

/// One storage shard's files in the object store, as they were listed.
#[derive(Debug)]
pub struct RemoteSource {
    remote: Remote,
    /// `(file number, bytes)`, ascending.
    files: Vec<(u64, u64)>,
}

impl RemoteSource {
    /// The files of `remote` (a storage shard's prefix) as listed now.
    ///
    /// # Errors
    /// An object-store fault.
    pub fn list(remote: Remote) -> StorageResult<Self> {
        let key = remote.file_key(0);
        let prefix = key.get(..key.len() - 16).unwrap_or_default();
        let mut files: Vec<(u64, u64)> =
            block_on(remote.bucket().list(prefix))?
                .into_iter()
                .filter_map(|o| {
                    let hex = o.key.get(prefix.len()..)?;
                    let n = u64::from_str_radix(hex, 16).ok()?;
                    (hex.len() == 16).then_some((!n, o.size))
                })
                .collect();
        files.sort_unstable();
        Ok(Self { remote, files })
    }

    /// The bytes of `run`: a ranged GET of the one object its start names.
    ///
    /// # Errors
    /// A file or a range that is not there; an object-store fault.
    pub fn read_run(&self, run: Run) -> StorageResult<Vec<u8>> {
        block_on(self.remote.fetch(run))
    }

    /// `(first block, end)` of each file, the end by the object's size.
    #[must_use]
    pub fn layout(&self) -> Vec<(u64, u64)> {
        self.files
            .iter()
            .map(|&(f, bytes)| {
                let start = f * FILE_BLOCKS;
                (start, start + bytes.div_ceil(BLOCK_SIZE as u64))
            })
            .collect()
    }

    /// The listed files: `(file number, bytes)`, oldest first.
    #[must_use]
    pub fn files(&self) -> &[(u64, u64)] {
        &self.files
    }

    /// The storage shard's remote, to read headers and roots with.
    #[must_use]
    pub const fn remote(&self) -> &Remote {
        &self.remote
    }
}
