//! A read-only snapshot of a database directory (RFC 0089 phase 2), proved
//! against the engine that wrote it: the live pages are the ones its
//! indexes name, a page reads back what was written, the header chain holds
//! the batches, the allocator adds up — all of it while the store still has
//! the directory open.

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]
#![cfg(feature = "inspection")]

mod delta_model;
mod inspection_common;

use std::collections::BTreeSet;

use delta_model::{
    COUNTED, COUNTED_SLOT, Model, PLAIN, PLAIN_SLOT, over_the_pages, set,
    settle, settled, write,
};
use futures::executor::block_on;
use inspection_common::{all_records_of, indexed};
use wavedb_core::{Id, U48, Write};
use wavedb_storage::inspection::{
    HeaderState, PageKind, PageState, RangeState, Snapshot,
};
use wavedb_storage::{PageStore, StorageError, StoreOptions, StructStorage};

fn open_with(dir: &std::path::Path, options: StoreOptions) -> PageStore {
    PageStore::open_with(dir, &[&PLAIN_SLOT, &COUNTED_SLOT], options)
        .expect("open")
}

/// The live pages of a snapshot are the pages the engine's indexes name:
/// the same leaves, entries, runs and blocks, slot by slot, deltas'
/// included.
#[test]
fn live_pages_are_the_ones_the_engines_indexes_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = delta_model::open(dir.path());
    settled(&store, PLAIN);
    let mut model = settled(&store, COUNTED);
    over_the_pages(&store, &mut model, COUNTED);
    settle(&store);

    // The store still holds the directory: the snapshot takes no lock.
    let snap = Snapshot::open(dir.path()).expect("snapshot");
    assert!(matches!(
        PageStore::open(dir.path(), &[&PLAIN_SLOT]),
        Err(StorageError::EngineBusy)
    ));
    assert_eq!(
        (snap.manifest.data_shards, snap.manifest.storage_shards),
        (1, 1)
    );
    let storage = &snap.storage_shards[0];
    let data = &storage.data_shards[0];
    assert!(data.error.is_none() && storage.incomplete.is_none());

    let census = store.census().unwrap();
    let hashes: BTreeSet<u64> = census.iter().map(|c| c.struct_hash).collect();
    let indexed_hashes: BTreeSet<u64> =
        data.indexes.iter().map(|i| i.struct_hash).collect();
    assert_eq!(indexed_hashes, hashes, "the same slots hold an index");
    assert!(data.indexes.iter().any(|i| i.delta_of == Some(COUNTED)));
    let mut live: BTreeSet<u64> = BTreeSet::new();
    for c in &census {
        let index = data
            .indexes
            .iter()
            .find(|i| i.struct_hash == c.struct_hash)
            .unwrap();
        let entries: Vec<_> =
            index.leaves.iter().flat_map(|l| &l.entries).collect();
        let pages = indexed(data, c.struct_hash);
        assert_eq!(index.leaves.len() as u64, c.leaves);
        assert_eq!(
            entries.iter().filter(|e| e.page.is_some()).count() as u64,
            c.pages
        );
        assert_eq!(pages.len() as u64, c.runs, "distinct runs");
        assert_eq!(pages.iter().map(|p| p.1).sum::<u64>(), c.blocks);
        live.extend(pages.iter().map(|p| p.0));
    }
    let rows = storage.pages();
    let live_rows: BTreeSet<u64> = rows
        .iter()
        .filter(|r| r.state == PageState::Live)
        .filter(|r| !matches!(r.kind, PageKind::Header | PageKind::Roots))
        .map(|r| r.addr)
        .collect();
    assert_eq!(
        live_rows, live,
        "the live rows are exactly the indexed runs"
    );
    assert!(
        rows.iter()
            .any(|r| r.kind == PageKind::Delta && r.delta_of == Some(COUNTED)),
        "the writes over the pages are delta pages"
    );
}

/// A page read back by its address gives the records the test wrote, keys
/// and bytes, each at its place in the decoded body.
#[test]
fn a_page_reads_back_what_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let store = delta_model::open(dir.path());
    let model = settled(&store, PLAIN);
    let snap = Snapshot::open(dir.path()).expect("snapshot");
    let storage = &snap.storage_shards[0];

    assert_eq!(all_records_of(&snap, PLAIN), model);
    let rows: Vec<_> = storage
        .pages()
        .into_iter()
        .filter(|r| r.kind == PageKind::Page && r.state == PageState::Live)
        .collect();
    assert!(!rows.is_empty(), "the thousand keys sit in pages");
    for row in rows {
        let view = storage.page(row.addr, None).expect("read");
        let [section] = view.sections.as_slice() else {
            panic!("a page is one section");
        };
        assert_eq!(view.blocks, row.blocks);
        assert!(section.crc_ok && section.error.is_none());
        assert_eq!(section.slot, Some(PLAIN));
        assert_eq!(section.records.len() as u64, row.records.unwrap());
        assert_eq!(
            row.first_key.as_ref(),
            section.records.first().map(|r| &r.key)
        );
        assert_eq!(
            row.last_key.as_ref(),
            section.records.last().map(|r| &r.key)
        );
        let mut at = None;
        for r in &section.records {
            assert_eq!(r.len, r.value.len());
            assert!(at.is_none_or(|next| next == r.at), "records back to back");
            at = Some(r.at + r.len);
        }
        let body = section.body_bytes.unwrap();
        assert!(at.unwrap() <= body, "the records lie in the body");
    }
}

/// The header chain holds the batches written: each batch's end, newest
/// first, linked by `prev`, the newest the root.
#[test]
fn the_header_chain_holds_the_batches() {
    let dir = tempfile::tempdir().unwrap();
    let off = StoreOptions {
        deltas: false,
        ..StoreOptions::default()
    };
    let store = open_with(dir.path(), off);
    let mut model = Model::new();
    for round in 0..4u64 {
        let writes: Vec<Write> = (0..200)
            .map(|k| set(&model, PLAIN, round * 1_000 + k, 1))
            .collect();
        write(&store, &mut model, &writes);
        settle(&store);
    }
    let snap = Snapshot::open(dir.path()).expect("snapshot");
    let data = &snap.storage_shards[0].data_shards[0];
    let ends: Vec<_> = data.headers.iter().filter(|h| h.end_of_batch).collect();
    assert!(ends.len() >= 4, "{} batches", ends.len());
    assert_eq!(data.root.map(|l| l.addr), Some(ends[0].addr));
    assert_eq!(ends[0].state, HeaderState::Live);
    for pair in data.headers.windows(2) {
        assert!(pair[0].addr > pair[1].addr, "newest first");
        assert_eq!(pair[0].prev.map(|l| l.addr), Some(pair[1].addr));
    }
    let named: BTreeSet<u64> = data
        .headers
        .iter()
        .flat_map(|h| h.types.iter().map(|t| t.struct_hash))
        .collect();
    assert!(named.contains(&PLAIN));
    assert!(
        data.headers
            .iter()
            .flat_map(|h| &h.types)
            .any(|t| !t.changed.is_empty()),
        "the headers carry index diffs"
    );
    assert_eq!(all_records_of(&snap, PLAIN), model);
}

/// With deltas off a rewrite leaves the old page behind: it is listed as
/// dead, marked, and still reads.
#[test]
fn superseded_pages_are_dead_and_still_decode() {
    let dir = tempfile::tempdir().unwrap();
    let off = StoreOptions {
        deltas: false,
        ..StoreOptions::default()
    };
    let store = open_with(dir.path(), off);
    let mut model = settled(&store, PLAIN);
    over_the_pages(&store, &mut model, PLAIN);
    settle(&store);
    let snap = Snapshot::open(dir.path()).expect("snapshot");
    let storage = &snap.storage_shards[0];
    let indexed_now = indexed(&storage.data_shards[0], PLAIN);
    let dead: Vec<_> = storage
        .pages()
        .into_iter()
        .filter(|r| r.kind == PageKind::Page && r.state == PageState::Dead)
        .collect();
    assert!(!dead.is_empty(), "the pages the rewrite replaced");
    for row in &dead {
        assert!(!indexed_now.iter().any(|p| p.0 == row.addr));
        let view = storage.page(row.addr, None).expect("a dead page reads");
        let section = &view.sections[0];
        assert!(section.crc_ok);
        assert_eq!(section.slot, Some(PLAIN));
        assert_ne!(section.records.len(), 0);
    }
}

/// A round of small pages of two types is one pack: its sections, one
/// slot each, read back with their records.
#[test]
fn a_pack_shows_its_sections() {
    const A: u64 = 0x0089_0002_9AC4_0001;
    const B: u64 = 0x0089_0002_9AC4_0002;
    static SLOT_A: StructStorage = StructStorage::new(A);
    static SLOT_B: StructStorage = StructStorage::new(B);
    let id = |hash: u64, k: u64| {
        Id::new(k, U48::from(1u32), false, (hash & 0x7FFF) as u16)
    };
    let record = |hash: u64, k: u64| {
        let mut bytes = hash.to_le_bytes().to_vec();
        bytes.extend_from_slice(&k.to_le_bytes());
        bytes.resize(16 + 200, 1);
        bytes
    };
    let dir = tempfile::tempdir().unwrap();
    let store = PageStore::open(dir.path(), &[&SLOT_A, &SLOT_B]).unwrap();
    let put = |hash, k| Write::Put(id(hash, k), record(hash, k));
    block_on(store.apply_durable(&[put(A, 1), put(B, 1)])).unwrap();

    let snap = Snapshot::open(dir.path()).expect("snapshot");
    let storage = &snap.storage_shards[0];
    let packs: Vec<_> = storage
        .pages()
        .into_iter()
        .filter(|r| r.kind == PageKind::Pack)
        .collect();
    let [pack] = packs.as_slice() else {
        panic!("one pack, got {}", packs.len());
    };
    assert_eq!(pack.state, PageState::Live);
    let slots: BTreeSet<Option<u64>> =
        pack.sections.iter().map(|s| s.slot).collect();
    assert_eq!(slots, BTreeSet::from([Some(A), Some(B)]));
    assert!(pack.sections.iter().all(|s| s.records == 1));
    let view = storage.page(pack.addr, None).unwrap();
    assert_eq!(view.kind, PageKind::Pack);
    for (hash, section) in [A, B].into_iter().zip(
        [A, B]
            .map(|h| view.sections.iter().find(|s| s.slot == Some(h)).unwrap()),
    ) {
        assert_eq!(section.records[0].key, id(hash, 1).raw().to_be_bytes());
        assert_eq!(section.records[0].value, record(hash, 1));
    }
}

/// The allocator adds up: in every file live, holes and the free tail are
/// its blocks, and the live ranges are the runs the data shards name.
#[test]
fn the_allocator_adds_up_to_the_files() {
    let dir = tempfile::tempdir().unwrap();
    let off = StoreOptions {
        deltas: false,
        ..StoreOptions::default()
    };
    let store = open_with(dir.path(), off);
    let mut model = settled(&store, PLAIN);
    over_the_pages(&store, &mut model, PLAIN);
    settle(&store);
    let snap = Snapshot::open(dir.path()).expect("snapshot");
    let storage = &snap.storage_shards[0];
    let a = &storage.allocator;
    assert_ne!(a.files.len(), 0);
    for f in &a.files {
        assert_eq!(f.live + f.holes + f.free_tail, f.blocks, "{f:?}");
        assert_eq!(f.free, f.holes + f.free_tail);
    }
    assert!(
        a.files.iter().any(|f| f.holes > 0),
        "the rewrite left holes"
    );
    let ranged = |state: fn(&RangeState) -> bool| -> u64 {
        a.ranges
            .iter()
            .filter(|r| state(&r.state))
            .map(|r| r.blocks)
            .sum()
    };
    let holes: u64 = a.files.iter().map(|f| f.holes).sum();
    assert_eq!(ranged(|s| matches!(s, RangeState::Hole)), holes);
    let blocks: u64 = storage.files.iter().map(|f| f.blocks).sum();
    assert_eq!(blocks, a.files.iter().map(|f| f.blocks).sum::<u64>());
    // Every file the allocator knows is a data file on disk.
    assert!(storage.files.iter().all(|f| f.path.exists()));
}
