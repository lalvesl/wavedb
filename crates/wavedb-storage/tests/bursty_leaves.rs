//! Leaves under ids minted in bursts ([RFC 0082] §5): `key_nanos` gives a
//! millisecond's ids a counter in the sub-millisecond digits, so a page of
//! them spans a few hundred values and the next burst lies a millisecond —
//! a million nanoseconds — further on. A leaf a cut opens must be coarse
//! enough to reach the next bursts, or each opens a leaf of one entry.
//! Every key reads back, before and after a reopen.
//!
//! [RFC 0082]: ../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

use std::path::Path;

use futures::executor::block_on;
use wavedb_core::{Id, Store, U48, Write};
use wavedb_storage::{PageStore, StoreOptions, StructStorage};

const SH: u64 = 0x5EED_0082_0006_0001;
static SLOT: StructStorage = StructStorage::new(SH);

/// Ids minted in bursts of this many, a millisecond each.
const BURST: u64 = 100;
const BURSTS: u64 = 120;

fn open(dir: &Path) -> PageStore {
    PageStore::open_with(dir, &[&SLOT], StoreOptions::default()).unwrap()
}

fn id(key: u64) -> Id {
    Id::new(key, U48::from(1u32), false, (SH & 0x7FFF) as u16)
}

/// ~1 KiB that does not compress away, so pages fill and are cut.
fn record(key: u64) -> Vec<u8> {
    let mut bytes = SH.to_le_bytes().to_vec();
    let mut x = key.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for _ in 0..128 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    bytes
}

/// `key_nanos`' shape: milliseconds × 1e6 plus a counter, in bursts, the
/// bursts a few milliseconds apart.
fn bursty() -> Vec<u64> {
    let mut ms = 1_780_000_000_000_u64;
    let mut x = 0x1234_5678_9ABC_DEF1_u64;
    let mut keys = Vec::new();
    for _ in 0..BURSTS {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ms += 1 + (x >> 60) % 3;
        keys.extend((0..BURST).map(|c| ms * 1_000_000 + c));
    }
    keys
}

/// Keys spread over the whole space.
fn uniform() -> Vec<u64> {
    let mut x = 0x0DDB_1A5E_5BAD_5EED_u64;
    (0..BURST * BURSTS)
        .map(|_| {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            x ^ (x >> 29)
        })
        .collect()
}

/// One after another.
fn sequential() -> Vec<u64> {
    (0..BURST * BURSTS).map(|k| 1_000_000 + k).collect()
}

/// The slot's pages, leaves and the index's bytes.
fn shape(store: &PageStore) -> (u64, u64, u64) {
    let census = store.census().unwrap();
    let c = census.iter().find(|c| c.struct_hash == SH).unwrap();
    (c.pages, c.leaves, c.index_bytes)
}

fn fill(dir: &Path, keys: &[u64]) -> (u64, u64, u64) {
    let store = open(dir);
    block_on(async {
        for chunk in keys.chunks(50) {
            let writes: Vec<_> = chunk
                .iter()
                .map(|&k| Write::Put(id(k), record(k)))
                .collect();
            store.apply(&writes).await.unwrap();
        }
    });
    store.drain().unwrap();
    let shape = shape(&store);
    let c = store.census().unwrap();
    let c = c.iter().find(|c| c.struct_hash == SH).unwrap();
    eprintln!(
        "pages {} leaves {} index_bytes {} collisions {} holes {} groups {}",
        shape.0, shape.1, shape.2, c.collisions, c.holes, c.groups
    );
    shape
}

fn reads_back(dir: &Path, keys: &[u64]) {
    let store = open(dir);
    block_on(async {
        for &k in keys {
            let got = store.get_of(SH, id(k)).await.unwrap();
            assert_eq!(got, Some(record(k).into()), "key {k}");
        }
    });
}

#[test]
#[ignore = "the leaves come from refine (SPREAD there), not resolution; see docs/improvements.md"]
fn bursty_ids_share_leaves() {
    let keys = bursty();
    let dir = tempfile::tempdir().unwrap();
    let (pages, leaves, _) = fill(dir.path(), &keys);
    assert!(pages >= 100, "pages {pages}: too few to tell");
    // A leaf of one entry per burst would give leaves ~ pages.
    assert!(
        pages >= 6 * leaves,
        "{pages} pages in {leaves} leaves: bursts open leaves of their own"
    );
}

#[test]
fn bursty_ids_read_back_after_a_reopen() {
    let keys = bursty();
    let dir = tempfile::tempdir().unwrap();
    fill(dir.path(), &keys);
    reads_back(dir.path(), &keys);
}

#[test]
fn uniform_and_sequential_ids_keep_their_leaves() {
    for keys in [uniform(), sequential()] {
        let dir = tempfile::tempdir().unwrap();
        let (pages, leaves, _) = fill(dir.path(), &keys);
        assert!(pages >= 100, "pages {pages}");
        assert!(pages >= 6 * leaves, "{pages} pages in {leaves} leaves");
        reads_back(dir.path(), &keys);
    }
}
