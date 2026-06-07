//! The page index as a tree of bit windows ([RFC 0082]) across a reopen:
//! a lane of many collections, whose leaves sit under inner nodes, and one
//! whose keys share their first 64 bytes, whose pages are cut as runs —
//! written, settled, changed, settled again, and read back by span after
//! each reopen, from the headers alone. Plain and counted lanes alike.
//!
//! [RFC 0082]: ../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

use std::collections::BTreeMap;
use std::path::Path;

use futures::executor::block_on;
use wavedb_core::store::{Span, read_count, read_span};
use wavedb_core::{Store, Write};
use wavedb_storage::{PageStore, StoreOptions, StructStorage};

const LANE: u64 = 0x0082_0005_7EE5_0001;
static SLOT: StructStorage = StructStorage::new(LANE);
const COUNTED: u64 = 0x0082_0005_7EE5_0002;
static COUNTED_SLOT: StructStorage = StructStorage::new(COUNTED).counted();

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

/// Collections of the lane: each a 17-byte prefix, as a chain's — enough
/// that their pages pass a leaf's 1 024 entries, so leaves split.
const COLLECTIONS: u32 = 3_000;
/// The collection whose keys collide past 64 bytes.
const COLLIDING: u32 = COLLECTIONS;

/// Opened without deltas: this test is about the page index's own shape, so
/// every key reaches a page (RFC 0087 §3 has its own tests, `deltas.rs`).
fn open(dir: &Path) -> PageStore {
    let options = StoreOptions {
        deltas: false,
        ..StoreOptions::default()
    };
    PageStore::open_with(dir, &[&SLOT, &COUNTED_SLOT], options).expect("open")
}

/// A collection's prefix: 16 bytes spread like a pivot `Id`'s, then a
/// declaration byte.
fn prefix(collection: u32) -> Vec<u8> {
    let spread = u64::from(collection).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut p = spread.to_be_bytes().to_vec();
    p.extend_from_slice(&u64::from(collection).to_be_bytes());
    p.push(1);
    p
}

/// Key `at` of `collection`. The colliding one's keys share 64 bytes —
/// its prefix and a long field — and part after.
fn key(collection: u32, at: u64) -> Vec<u8> {
    let mut k = prefix(collection);
    if collection == COLLIDING {
        k.resize(64, b'x');
    }
    k.extend_from_slice(&at.to_be_bytes());
    k
}

/// A value: ~2 KiB in the colliding collection, so its keys fill pages and
/// they are cut; short elsewhere.
fn value(collection: u32, at: u64, version: u8) -> Vec<u8> {
    let len = if collection == COLLIDING { 2_000 } else { 40 };
    // Bytes that do not compress away, so pages fill and are cut.
    let mut x = (u64::from(collection) << 32 ^ at ^ u64::from(version) << 56)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()[0]
        })
        .collect()
}

fn write(store: &PageStore, model: &mut Model, writes: &[Write]) {
    for w in writes {
        match w {
            Write::Set(_, k, v) => {
                model.insert(k.clone(), v.clone());
            }
            Write::Unset(_, k) => {
                model.remove(k);
            }
            _ => {}
        }
    }
    block_on(store.apply(writes)).expect("apply");
}

/// Spans over a collection: whole both ways, skipped, and bounded inside.
fn spans(collection: u32) -> Vec<Span> {
    let whole = Span::prefix(&prefix(collection), usize::MAX);
    let bounded = Span {
        lo: key(collection, 30),
        hi: Some(key(collection, 170)),
        rev: false,
        skip: 0,
        limit: usize::MAX,
    };
    let skipped = Span {
        skip: 17,
        limit: 9,
        ..whole.clone()
    };
    vec![
        whole.clone(),
        whole.reversed(),
        bounded.clone(),
        bounded.reversed(),
        skipped,
    ]
}

/// Every collection read by span agrees with the model, and its counts.
fn agrees(store: &PageStore, lane: u64, model: &Model, when: &str) {
    let some = (0..COLLECTIONS)
        .step_by(37)
        .chain([COLLECTIONS - 1, COLLIDING]);
    for collection in some {
        for span in spans(collection) {
            let got = block_on(store.scan(lane, &span)).expect("scan");
            assert_eq!(got, read_span(model, &span), "{when}: {span:?}");
            let counted =
                block_on(store.count(lane, &span.lo, span.hi.as_deref()))
                    .expect("count");
            let want = read_count(model, &span.lo, span.hi.as_deref());
            assert_eq!(counted, want, "{when}: {span:?}");
        }
    }
    // And every key alone, the colliding ones through their run.
    for (k, v) in model.iter().step_by(7) {
        let span = Span {
            lo: k.clone(),
            hi: None,
            rev: false,
            skip: 0,
            limit: 1,
        };
        let got = block_on(store.scan(lane, &span)).expect("scan");
        assert_eq!(got.first().map(|e| (&e.0, &e.1)), Some((k, v)), "{when}");
    }
}

fn survives_reopens(lane: u64) {
    let dir = tempfile::tempdir().unwrap();
    let mut model = Model::new();
    let collections = (0..COLLECTIONS).chain([COLLIDING]);
    {
        let store = open(dir.path());
        let mut writes = Vec::new();
        for collection in collections.clone() {
            for at in 0..200u64 {
                writes.push(Write::Set(
                    lane,
                    key(collection, at),
                    value(collection, at, 1),
                ));
            }
        }
        write(&store, &mut model, &writes);
        block_on(store.apply_durable(&[])).expect("settle");
        agrees(&store, lane, &model, "settled");
    }
    {
        let store = open(dir.path());
        agrees(&store, lane, &model, "reopened");
        // Removals, rewrites and keys between: the colliding run cut again
        // and given entries back.
        let mut writes = Vec::new();
        for collection in collections.step_by(3) {
            for at in (0..200u64).step_by(5) {
                writes.push(Write::Unset(lane, key(collection, at)));
                writes.push(Write::Set(
                    lane,
                    key(collection, at + 1_000),
                    value(collection, at, 2),
                ));
            }
        }
        for at in (0..200u64).step_by(2) {
            writes.push(Write::Set(
                lane,
                key(COLLIDING, at),
                value(COLLIDING, at, 3),
            ));
        }
        write(&store, &mut model, &writes);
        block_on(store.apply_durable(&[])).expect("settle");
        agrees(&store, lane, &model, "changed");
    }
    let store = open(dir.path());
    agrees(&store, lane, &model, "reopened after the changes");
    let census = store.census().expect("census");
    let c = census
        .iter()
        .find(|c| c.struct_hash == lane)
        .expect("the lane");
    assert!(c.leaves > 2, "{c:?}");
    assert!(c.collisions > 0, "{c:?}");
}

#[test]
fn a_tree_of_many_leaves_and_runs_survives_reopens() {
    survives_reopens(LANE);
}

#[test]
fn a_counted_tree_of_many_leaves_and_runs_survives_reopens() {
    survives_reopens(COUNTED);
}
