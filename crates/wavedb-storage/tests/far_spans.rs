//! Spans over cold pages (RFC 0081 §3, RFC 0082 §4): a page written long
//! ago lies past what its group reaches from where the next rounds land —
//! 16 MiB in a list's lane — so an update's span over it starts a group of
//! its own, and the entries after it another. The write pays its span and
//! two groups, ~20 bytes, and no more; the groups are the cleaner's to give
//! back — its regroup moves each run of them side by side, and its merge
//! consolidates the page with its spans. In a plain lane a group reaches
//! 256 MiB, and the same updates start none. Every record reads back,
//! before and after a reopen.

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

use std::collections::BTreeMap;
use std::path::Path;

use futures::executor::block_on;
use wavedb_core::{Id, Store, U48, Write};
use wavedb_storage::{PageStore, StoreOptions, StructStorage};

const A: u64 = 0x5EED_0081_0003_0001;
const B: u64 = 0x5EED_0081_0003_0002;
const C: u64 = 0x5EED_0081_0003_0003;
/// A list's lane: its pages counted, its groups reaching 16 MiB.
static SLOT_A: StructStorage = StructStorage::new(A).counted();
static SLOT_B: StructStorage = StructStorage::new(B);
/// A plain lane: its groups reach 256 MiB.
static SLOT_C: StructStorage = StructStorage::new(C);

const RECORDS: u64 = 2_000;
const UPDATES: usize = 666;

fn open(dir: &Path, options: StoreOptions) -> PageStore {
    PageStore::open_with(dir, &[&SLOT_A, &SLOT_B, &SLOT_C], options).unwrap()
}

fn id(sh: u64, k: u64) -> Id {
    Id::new(k, U48::from(1u32), false, (sh & 0x7FFF) as u16)
}

/// ~1 KiB that does not compress away.
fn record(sh: u64, k: u64, version: u64) -> Vec<u8> {
    let mut bytes = sh.to_le_bytes().to_vec();
    let mut x =
        (k ^ sh ^ version << 40).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for _ in 0..128 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    bytes
}

/// A slot's groups, leaves and index bytes, by the census.
fn census_of(store: &PageStore, sh: u64) -> (u64, u64, u64) {
    let census = store.census().unwrap();
    let c = census.iter().find(|c| c.struct_hash == sh).unwrap();
    (c.groups, c.leaves, c.index_bytes)
}

fn census_a(store: &PageStore) -> (u64, u64, u64) {
    census_of(store, A)
}

/// `sh` written, then 24 MiB of `B` after it: its pages lie past what a
/// list's group reaches from where the next rounds land. Then durable
/// updates of `sh` at random, each a batch; the versions they left.
fn cold_updates(store: &PageStore, sh: u64) -> BTreeMap<u64, u64> {
    let put = |sh, k, v| Write::Put(id(sh, k), record(sh, k, v));
    let mut versions = BTreeMap::new();
    block_on(async {
        for k in 0..RECORDS {
            store.apply(&[put(sh, k, 0)]).await.unwrap();
        }
        store.drain().unwrap();
        for k in 0..24_000 {
            store.apply(&[put(B, k, 0)]).await.unwrap();
        }
        store.drain().unwrap();
        let mut x = 7u64;
        for _ in 0..UPDATES {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let k = x % RECORDS;
            let version = versions.get(&k).copied().unwrap_or(0) + 1;
            versions.insert(k, version);
            store.apply_durable(&[put(sh, k, version)]).await.unwrap();
        }
    });
    versions
}

fn assert_of(
    store: &PageStore,
    sh: u64,
    versions: &BTreeMap<u64, u64>,
    when: &str,
) {
    store.evict_settled(0);
    block_on(async {
        for k in 0..RECORDS {
            let version = versions.get(&k).copied().unwrap_or(0);
            let got = store.get_of(sh, id(sh, k)).await.unwrap();
            assert_eq!(
                got,
                Some(record(sh, k, version).into()),
                "record {k} {when}"
            );
        }
    });
}

/// Each update writes its span, not its page — a few blocks — and in a
/// list's lane starts a group or two. A compaction gives every one back.
#[test]
fn a_compaction_gives_back_the_groups_cold_spans_started() {
    let d = tempfile::tempdir().unwrap();
    let store = open(d.path(), StoreOptions::default());
    let versions = cold_updates(&store, A);
    let (cut, leaves, cut_bytes) = census_a(&store);
    assert!(cut > UPDATES as u64 / 2, "{cut} groups after the updates");
    assert!(leaves * 8 < cut, "{leaves} leaves: the spans cut no leaf");
    assert_of(&store, A, &versions, "cut");

    store.compact().unwrap();
    let (groups, _, bytes) = census_a(&store);
    assert!(groups <= 8, "{cut} groups → {groups}");
    assert!(bytes < cut_bytes, "{cut_bytes} B → {bytes} B");
    assert!(!store.wants_regroup());
    assert_of(&store, A, &versions, "compacted");

    drop(store);
    let store = open(d.path(), StoreOptions::default());
    assert_eq!(census_a(&store).0, groups);
    assert_of(&store, A, &versions, "reopened");
}

/// In a plain lane a group reaches 256 MiB: the same updates, 24 MiB on,
/// start no group, and the index stays as it was.
#[test]
fn in_a_plain_lane_cold_spans_stay_within_their_group() {
    let d = tempfile::tempdir().unwrap();
    let store = open(d.path(), StoreOptions::default());
    let versions = cold_updates(&store, C);
    let (groups, leaves, _) = census_of(&store, C);
    assert!(groups <= leaves + 2, "{groups} groups over {leaves} leaves");
    assert_of(&store, C, &versions, "updated");
    drop(store);
    let store = open(d.path(), StoreOptions::default());
    assert_eq!(census_of(&store, C).0, groups);
    assert_of(&store, C, &versions, "reopened");
}

/// Past the index budget, the groups spans started are the cleaner's: the
/// store asks for it rather than making a write pay, and a compaction's
/// regroup answers it.
#[test]
fn past_the_budget_started_groups_ask_for_the_cleaner() {
    let d = tempfile::tempdir().unwrap();
    let options = StoreOptions {
        index_budget_bytes: 2 << 10,
        ..StoreOptions::default()
    };
    let store = open(d.path(), options.clone());
    let versions = cold_updates(&store, A);
    assert!(store.wants_regroup(), "{:?}", census_a(&store));
    store.compact().unwrap();
    assert!(!store.wants_regroup());
    assert!(census_a(&store).0 <= 8);
    assert_of(&store, A, &versions, "compacted");
    drop(store);
    let store = open(d.path(), options);
    assert_of(&store, A, &versions, "reopened");
}
