//! The entry point over an object store: [`Snapshot::open_remote`].

use std::path::PathBuf;

use futures::executor::block_on;
use wavedb_platform::s3::Bucket;

use super::remote_source::RemoteSource;
use super::shard::StorageShard;
use super::snapshot::{ManifestInfo, ManifestOrigin, Snapshot};
use crate::error::{StorageError, StorageResult};
use crate::manifest::read_remote;
use crate::recover_headers::Headers;
use crate::remote::Remote;

/// The shard counts the files show, for a bucket with no `MANIFEST`: the
/// storage shards are the numbers found under `storage/`, the data shards
/// per storage shard what the newest roots block of the first one names.
fn derived(remote: &Remote) -> StorageResult<ManifestInfo> {
    let under = format!("{}storage/", remote.prefix());
    let numbers: Vec<usize> = block_on(remote.bucket().list(&under))?
        .iter()
        .filter_map(|o| {
            let rest = o.key.strip_prefix(&under)?;
            usize::from_str_radix(rest.split('/').next()?, 16).ok()
        })
        .collect();
    let (Some(&first), Some(&last)) =
        (numbers.iter().min(), numbers.iter().max())
    else {
        return Err(StorageError::NoDatabase);
    };
    let shard = RemoteSource::list(remote.storage(first))?;
    let headers = Headers::new(shard.remote());
    let mut per = 1;
    for &(file, _) in shard.files().iter().rev() {
        if let Some(roots) = block_on(headers.roots(file))? {
            per = roots.by_shard.len().max(1);
            break;
        }
    }
    let storage = last + 1;
    Ok(ManifestInfo {
        version: 0,
        data_shards: storage * per,
        storage_shards: storage,
        per_storage: per,
        seed: [0; 4],
        object_backed: true,
        origin: ManifestOrigin::Files,
    })
}

impl Snapshot {
    /// Read the database an object store holds under `prefix` of `bucket`:
    /// `GET` and `LIST` only — nothing written, deleted or fenced, whoever
    /// writes the prefix meanwhile. The state is as of each storage shard's
    /// listing of its files.
    ///
    /// The shard counts come from the bucket's `MANIFEST` (what the engine
    /// writes there when it creates the database); a bucket without one
    /// ([`ManifestOrigin::Files`]) gets them from its files.
    ///
    /// # Errors
    /// [`StorageError::NoDatabase`] when the prefix holds no `MANIFEST` and
    /// no storage shard; the `MANIFEST`'s faults; object-store faults.
    pub fn open_remote(bucket: Bucket, prefix: &str) -> StorageResult<Self> {
        let prefix = if prefix.is_empty() || prefix.ends_with('/') {
            prefix.to_owned()
        } else {
            format!("{prefix}/")
        };
        let remote = Remote::new(bucket, prefix.clone());
        let manifest = match read_remote(&remote)? {
            Some(m) => ManifestInfo::of(&m, ManifestOrigin::Bucket),
            None => derived(&remote)?,
        };
        let storage_shards = (0..manifest.storage_shards)
            .map(|n| {
                StorageShard::open_remote(
                    remote.storage(n),
                    n,
                    manifest.per_storage,
                )
            })
            .collect::<StorageResult<Vec<_>>>()?;
        Ok(Self {
            dir: PathBuf::from(prefix),
            manifest,
            storage_shards,
        })
    }
}
