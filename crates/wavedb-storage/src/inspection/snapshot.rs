//! The entry point: a database directory, read once.

use std::path::{Path, PathBuf};

use super::shard::StorageShard;
use crate::error::{StorageError, StorageResult};
use crate::manifest::{FORMAT_VERSION, Manifest, read_local};
use crate::shard_set::storage_dir;

/// The `MANIFEST`'s facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestInfo {
    pub version: u32,
    /// Data shards, `P`.
    pub data_shards: usize,
    /// Storage shards, `S`, dividing `P`.
    pub storage_shards: usize,
    /// Data shards per storage shard, `P / S`.
    pub per_storage: usize,
    /// The hash seed records are routed with.
    pub seed: [u64; 4],
    /// Whether the pages live in an object store, the disk caching them.
    pub object_backed: bool,
    /// Where these facts were read from.
    pub origin: ManifestOrigin,
}

/// Where a snapshot's [`ManifestInfo`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestOrigin {
    /// The directory's `MANIFEST`.
    Dir,
    /// The `MANIFEST` object under the object store's prefix.
    Bucket,
    /// The bucket holds no `MANIFEST`: the shard counts are what its files
    /// show (the storage shards found under `storage/`, the data shards a
    /// roots block names), the seed unknown (zero) and the version 0.
    Files,
}

impl ManifestInfo {
    pub(super) const fn of(
        manifest: &Manifest,
        origin: ManifestOrigin,
    ) -> Self {
        Self {
            version: FORMAT_VERSION,
            data_shards: manifest.shards(),
            storage_shards: manifest.storage_shards(),
            per_storage: manifest.per_storage(),
            seed: manifest.seed(),
            object_backed: manifest.object_backed(),
            origin,
        }
    }
}

/// A database directory as it stood when [`open`](Self::open) read it.
#[derive(Debug)]
pub struct Snapshot {
    pub dir: PathBuf,
    pub manifest: ManifestInfo,
    /// By number: `storage/00`, `storage/01`, …
    pub storage_shards: Vec<StorageShard>,
}

impl Snapshot {
    /// Read the database in `dir`: no lock taken, nothing written, nothing
    /// repaired — a store or a node may have it open meanwhile.
    ///
    /// # Errors
    /// [`StorageError::NoDatabase`] without a `MANIFEST`; its faults
    /// (`BadMagic`, `BadVersion`, `Corrupt`); read faults. A batch cut
    /// mid-write is not one: it is [`StorageShard::incomplete`].
    pub fn open(dir: impl AsRef<Path>) -> StorageResult<Self> {
        let dir = dir.as_ref();
        let manifest: Manifest =
            read_local(dir)?.ok_or(StorageError::NoDatabase)?;
        let storage_shards = (0..manifest.storage_shards())
            .map(|n| StorageShard::open(&storage_dir(dir, n), n, &manifest))
            .collect::<StorageResult<Vec<_>>>()?;
        Ok(Self {
            dir: dir.to_path_buf(),
            manifest: ManifestInfo::of(&manifest, ManifestOrigin::Dir),
            storage_shards,
        })
    }

    /// The storage shard data shard `shard` writes through, and the data
    /// shard.
    #[must_use]
    pub fn data_shard(
        &self,
        shard: usize,
    ) -> Option<(&StorageShard, &super::DataShard)> {
        let per = self.manifest.per_storage;
        let storage = self.storage_shards.get(shard.checked_div(per)?)?;
        let data = storage.data_shards.get(shard % per)?;
        Some((storage, data))
    }
}
