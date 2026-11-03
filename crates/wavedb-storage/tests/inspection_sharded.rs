//! A sharded database through a snapshot (RFC 0089 phase 2): four data
//! shards writing through two storage shards, read while its stores are
//! open.

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]
#![cfg(feature = "inspection")]

mod inspection_common;

use futures::executor::block_on;
use inspection_common::all_records_of;
use wavedb_core::{Id, Store, U48, Write};
use wavedb_storage::inspection::Snapshot;
use wavedb_storage::{StoreOptions, StructStorage, open_shards_with};

const SH: u64 = 0x0089_0004_5A4E_D001;
static SLOT: StructStorage = StructStorage::new(SH);

fn id(k: u64) -> Id {
    Id::new(k, U48::from(1u32), false, 1)
}

fn record(k: u64, version: u8) -> Vec<u8> {
    let mut bytes = SH.to_le_bytes().to_vec();
    bytes.extend_from_slice(&k.to_le_bytes());
    bytes.resize(16 + 200, version);
    bytes
}

/// Each storage shard has a roots block naming both its data shards, each
/// data shard its chain; every record comes back from the pages.
#[test]
fn a_sharded_database_is_read_shard_by_shard() {
    let dir = tempfile::tempdir().unwrap();
    let options = StoreOptions {
        storage_shards: 2,
        ..StoreOptions::default()
    };
    let stores = open_shards_with(dir.path(), &[&SLOT], options, 4, 2).unwrap();
    for round in 0..3u8 {
        for (i, s) in stores.iter().enumerate() {
            for k in 0..30 {
                let k = i as u64 * 1_000 + k;
                let put = Write::Put(id(k), record(k, round));
                block_on(s.apply(&[put])).unwrap();
            }
            s.drain().unwrap();
        }
    }

    // The stores hold the directory: the snapshot takes no lock.
    let snap = Snapshot::open(dir.path()).expect("snapshot");
    let m = snap.manifest;
    assert_eq!((m.data_shards, m.storage_shards, m.per_storage), (4, 2, 2));
    assert_eq!(snap.storage_shards.len(), 2);
    for (n, storage) in snap.storage_shards.iter().enumerate() {
        assert!(storage.incomplete.is_none());
        let newest = storage.roots.iter().find(|r| r.live).expect("roots");
        assert_eq!(newest.roots.len(), 2);
        assert!(newest.roots.iter().all(Option::is_some));
        for (position, data) in storage.data_shards.iter().enumerate() {
            let shard = n * 2 + position;
            assert_eq!(data.shard, shard);
            assert_eq!(data.root, newest.roots[position], "the root it names");
            assert!(data.error.is_none());
            assert!(data.headers.iter().all(|h| h.data_shard == shard));
            assert!(data.indexes.iter().any(|i| i.struct_hash == SH));
        }
        for f in &storage.allocator.files {
            assert_eq!(f.live + f.holes + f.free_tail, f.blocks);
        }
        assert!(snap.data_shard(n * 2 + 1).is_some());
    }
    assert!(snap.data_shard(4).is_none());
    let all = all_records_of(&snap, SH);
    assert_eq!(all.len(), 4 * 30);
    for i in 0..4u64 {
        for k in 0..30 {
            let k = i * 1_000 + k;
            let key = id(k).raw().to_be_bytes().to_vec();
            assert_eq!(all.get(&key), Some(&record(k, 2)), "{k}");
        }
    }
}
