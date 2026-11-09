//! A read-only snapshot of an object store (RFC 0089 phase 4), proved against
//! a real S3 server and the engine that wrote it: the live pages are the
//! ones the engine's indexes name, a page reads back the records written,
//! the header chain holds the uploads — and the bucket is not touched.

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]
#![cfg(feature = "inspection")]

mod common;
mod inspection_common;

use std::collections::BTreeMap;

use common::{Fixture, RECORDS, SH, fill, record, upload_all};
use inspection_common::{all_records_of, indexed};
use wavedb_platform::carrier::block_on;
use wavedb_storage::inspection::{
    HeaderState, ManifestOrigin, PageKind, PageState, RangeState, Snapshot,
};

/// Every object of the bucket, bytes and all.
fn bucket_state(fx: &Fixture) -> BTreeMap<String, Vec<u8>> {
    let bucket = fx.server.bucket();
    block_on(async {
        let mut state = BTreeMap::new();
        for o in bucket.list("").await.unwrap() {
            let bytes = bucket.get(&o.key, None).await.unwrap().unwrap();
            assert_eq!(bytes.len() as u64, o.size);
            state.insert(o.key, bytes);
        }
        state
    })
}

fn snapshot(fx: &Fixture) -> Snapshot {
    Snapshot::open_remote(fx.server.bucket(), "db/").expect("snapshot")
}

/// The records an engine wrote, as a snapshot reads them back.
fn written(version: u64) -> BTreeMap<Vec<u8>, Vec<u8>> {
    (0..RECORDS)
        .map(|k| {
            (
                common::id(k).raw().to_be_bytes().to_vec(),
                record(k, version),
            )
        })
        .collect()
}

/// An object-mode database, written and uploaded: its live remote pages are
/// the ones the engine names, they read back what was written, and the
/// headers hold the uploads.
#[test]
fn an_object_mode_database_reads_back_as_the_engine_names_it() {
    let fx = Fixture::new();
    let space = {
        let s = fx.open_object();
        fill(&s, 0..RECORDS, 0);
        upload_all(&s);
        fill(&s, (0..RECORDS).filter(|k| k % 5 == 0), 1);
        upload_all(&s);
        s.remote_space()
    };
    let snap = snapshot(&fx);
    assert_eq!(snap.manifest.origin, ManifestOrigin::Bucket);
    assert_eq!(
        (snap.manifest.data_shards, snap.manifest.storage_shards),
        (1, 1)
    );
    assert!(snap.manifest.object_backed);
    let storage = &snap.storage_shards[0];
    let data = &storage.data_shards[0];
    assert!(data.error.is_none() && storage.incomplete.is_none());
    assert!(data.root.is_some());

    // The engine's live blocks, from its own accounting.
    let engine_live = space.file_blocks - space.free_blocks;
    let live_pages: Vec<_> = storage
        .pages()
        .into_iter()
        .filter(|r| r.state == PageState::Live)
        .filter(|r| !matches!(r.kind, PageKind::Header | PageKind::Roots))
        .collect();
    assert_eq!(
        live_pages.iter().map(|r| r.blocks).sum::<u64>(),
        engine_live
    );
    let indexed_pages = indexed(data, SH);
    assert_eq!(
        live_pages
            .iter()
            .map(|r| (r.addr, r.blocks))
            .collect::<std::collections::BTreeSet<_>>(),
        indexed_pages,
        "the live rows are exactly the indexed runs"
    );
    assert_eq!(
        storage.allocator.files.iter().map(|f| f.live).sum::<u64>(),
        engine_live,
        "the allocator view sums to the same live share"
    );
    assert!(
        storage
            .allocator
            .files
            .iter()
            .all(|f| f.free == f.blocks - f.live)
    );
    assert!(
        storage
            .allocator
            .ranges
            .iter()
            .any(|r| matches!(r.state, RangeState::Live { .. }))
    );

    // What a page holds: the records of the second round over the first.
    let mut want = written(0);
    for k in (0..RECORDS).filter(|k| k % 5 == 0) {
        want.insert(common::id(k).raw().to_be_bytes().to_vec(), record(k, 1));
    }
    assert_eq!(all_records_of(&snap, SH), want);
    for row in &live_pages {
        let view = storage.page(row.addr, None).expect("read");
        assert_eq!(view.blocks, row.blocks);
        assert!(view.sections.iter().all(|s| s.crc_ok && s.error.is_none()));
    }

    // Two uploads: two files' headers, a batch end each, the newer first.
    assert!(data.headers.len() >= 2, "{} headers", data.headers.len());
    assert!(
        data.headers
            .iter()
            .all(|h| h.state != HeaderState::Incomplete)
    );
    assert!(data.headers.iter().any(|h| h.end_of_batch));
    assert!(data.headers.windows(2).all(|w| w[0].addr > w[1].addr));
    assert!(storage.roots.iter().any(|r| r.live));
    assert_ne!(storage.files.len(), 0);
}

/// A disk database with an object store behind it: the directory and the
/// bucket are two sources of one database, and agree on its records and on
/// its facts.
#[test]
fn the_disk_and_the_bucket_agree_on_the_records() {
    let fx = Fixture::new();
    let s = fx.open();
    fill(&s, 0..RECORDS, 0);
    upload_all(&s);

    // The store still holds the directory and the bucket: a snapshot of
    // each takes nothing from it.
    let disk = Snapshot::open(fx.db()).expect("disk");
    let remote = snapshot(&fx);
    assert_eq!(disk.manifest.origin, ManifestOrigin::Dir);
    assert_eq!(remote.manifest.origin, ManifestOrigin::Bucket);
    assert_eq!(disk.manifest.seed, remote.manifest.seed);
    assert!(disk.manifest.object_backed && remote.manifest.object_backed);
    let from_disk = all_records_of(&disk, SH);
    assert_eq!(from_disk.len() as u64, RECORDS);
    assert_eq!(from_disk, all_records_of(&remote, SH));
    assert_eq!(from_disk, written(0));
    drop(s);
}

/// An inspection only reads: every object of the bucket, listed and read,
/// is the same before and after — and the snapshot's code names no write.
#[test]
fn an_inspection_leaves_the_bucket_as_it_found_it() {
    let fx = Fixture::new();
    {
        let s = fx.open_object();
        fill(&s, 0..RECORDS, 0);
        upload_all(&s);
    }
    let before = bucket_state(&fx);
    assert!(before.len() >= 2, "a MANIFEST and files: {}", before.len());
    let snap = snapshot(&fx);
    for storage in &snap.storage_shards {
        let _ = storage.pages();
        for row in storage.pages() {
            let _ = storage.page(row.addr, None);
        }
    }
    assert_eq!(bucket_state(&fx), before);

    // The writing verbs appear nowhere in the code that reads the bucket.
    let src =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/inspection");
    for entry in std::fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for verb in [".put(", ".delete(", "When::"] {
            assert!(!text.contains(verb), "{} names {verb}", path.display());
        }
    }
}

/// A bucket with no `MANIFEST` is read from its files: the counts are what
/// they show, and the snapshot says so.
#[test]
fn a_bucket_without_a_manifest_shows_its_counts_from_the_files() {
    let fx = Fixture::new();
    {
        let s = fx.open_object();
        fill(&s, 0..RECORDS, 0);
        upload_all(&s);
    }
    let bucket = fx.server.bucket();
    block_on(bucket.delete("db/MANIFEST")).unwrap();
    let snap = snapshot(&fx);
    assert_eq!(snap.manifest.origin, ManifestOrigin::Files);
    assert_eq!(
        (snap.manifest.data_shards, snap.manifest.storage_shards),
        (1, 1)
    );
    assert_eq!(snap.manifest.seed, [0; 4]);
    assert_eq!(all_records_of(&snap, SH), written(0));

    let empty = Snapshot::open_remote(fx.server.bucket(), "elsewhere/");
    assert!(matches!(
        empty,
        Err(wavedb_storage::StorageError::NoDatabase)
    ));
}

/// The prefix is a key prefix the engine uses verbatim: `db`, `db/` and the
/// empty prefix are three places, and a snapshot opens each as written.
#[test]
fn a_snapshot_addresses_the_prefix_exactly_as_the_engine_wrote_it() {
    for prefix in ["db", "db/", ""] {
        let fx = Fixture::new();
        {
            let s = fx.open_object_under(prefix);
            fill(&s, 0..RECORDS, 0);
            upload_all(&s);
        }
        let snap = Snapshot::open_remote(fx.server.bucket(), prefix)
            .unwrap_or_else(|e| panic!("prefix {prefix:?}: {e}"));
        assert_eq!(snap.manifest.origin, ManifestOrigin::Bucket);
        assert_eq!(all_records_of(&snap, SH), written(0), "prefix {prefix:?}");
    }
}
