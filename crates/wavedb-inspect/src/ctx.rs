//! What a view reads: the snapshot, the schema's slot names and the scope.

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::{Snapshot, StorageShard};

use crate::error::Error;
use crate::slots::Slots;

/// Everything a view needs.
pub struct Ctx<'a, R: Registry> {
    pub snap: &'a Snapshot,
    pub registry: &'a R,
    pub slots: Slots,
    /// `--storage-shard`.
    pub storage: Option<usize>,
    /// `--data-shard`.
    pub data: Option<usize>,
}

impl<R: Registry> Ctx<'_, R> {
    /// The storage shards in scope.
    pub fn shards(&self) -> impl Iterator<Item = &StorageShard> {
        self.snap
            .storage_shards
            .iter()
            .filter(|s| self.storage.is_none_or(|n| n == s.index))
            .filter(|s| {
                self.data.is_none_or(|p| {
                    self.snap
                        .data_shard(p)
                        .is_some_and(|(s2, _)| s2.index == s.index)
                })
            })
    }

    /// Whether data shard `p` is in scope.
    #[must_use]
    pub fn wants_data(&self, p: usize) -> bool {
        self.data.is_none_or(|d| d == p)
    }

    /// The one storage shard a request about an address means.
    ///
    /// # Errors
    /// Several shards are in scope: an address is only one in its own.
    pub fn one_shard(&self) -> Result<&StorageShard, Error> {
        let mut shards = self.shards();
        match (shards.next(), shards.next()) {
            (Some(shard), None) => Ok(shard),
            (None, _) => Err(Error::Usage("no such shard in this database".into())),
            (Some(_), Some(_)) => Err(Error::Usage(
                "an address belongs to one storage shard: give --storage-shard \
                 (or --data-shard)"
                    .into(),
            )),
        }
    }
}
