//! One storage shard of an object store's snapshot: its files as one LIST
//! named them, each file's roots block, the data shards' headers walked as a
//! recovery walks them, and the survey of the files.
//!
//! The state is **as of one LIST**: the files it named, and what a recovery
//! reading only those would root in. A file a live writer uploads after it
//! is not seen; one a compaction deletes after it reads as a fault on the
//! page or header that lay in it, never as a different database. Files are
//! whole objects (a PUT is all or nothing), so there is no torn tail: a
//! file above the newest cut is a batch not ended, shown as incomplete.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::data_shard::DataShard;
use super::remote_alloc::survey;
use super::remote_data::cut_of;
use super::remote_scan::scan;
use super::remote_source::RemoteSource;
use super::shard::{DataFileInfo, StorageShard};
use super::source::Source;
use crate::error::StorageResult;
use crate::recover_headers::Headers;
use crate::remote::Remote;

impl StorageShard {
    /// Storage shard `n` of the object store at `remote` (its prefix under
    /// `storage/<nn>/`), `per` data shards writing through it.
    ///
    /// # Errors
    /// An object-store fault. A data shard whose chain cannot be walked is
    /// reported on it ([`DataShard::error`]), not here.
    pub fn open_remote(
        remote: Remote,
        n: usize,
        per: usize,
    ) -> StorageResult<Self> {
        let source = RemoteSource::list(remote)?;
        let remote = source.remote().clone();
        let files: Vec<(u64, u64)> = source.files().to_vec();
        let mut headers = Headers::new(&remote);
        let newest = files.last().map(|&(f, _)| f);
        let mut cuts = Vec::new();
        for position in 0..per {
            cuts.push(match newest {
                Some(newest) => cut_of(&mut headers, newest, position)?,
                None => None,
            });
        }
        let seen = scan(&remote, &headers, &files, &cuts)?;
        let data_shards: Vec<DataShard> = cuts
            .iter()
            .zip(seen.above)
            .enumerate()
            .map(|(position, (cut, above))| {
                DataShard::open_remote(
                    &mut headers,
                    (n * per + position, position),
                    cut.as_ref(),
                    above,
                )
            })
            .collect();
        let hashes: BTreeSet<u64> =
            data_shards.iter().flat_map(|d| d.slots.clone()).collect();
        let layout = source.layout();
        let mut shard = Self {
            index: n,
            dir: PathBuf::from(remote.prefix()),
            files: layout
                .iter()
                .zip(&files)
                .map(|(&(start, end), &(f, _))| DataFileInfo {
                    start,
                    blocks: end - start,
                    path: PathBuf::from(remote.file_key(f)),
                })
                .collect(),
            roots: seen.roots,
            allocator: survey(&files, &data_shards),
            data_shards,
            incomplete: seen.incomplete,
            source: Source::Remote(source),
            hashes,
        };
        shard.name_deltas();
        Ok(shard)
    }
}
