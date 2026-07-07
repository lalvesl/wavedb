//! The cleaner folds deltas ([RFC 0087] phase 4): a compaction takes every
//! entry that holds deltas into its page, oldest first, and the inline
//! consolidation folds the entries of the runs it merges. Every key reads
//! back as written, the counts stay exact, and a crash in the middle loses
//! nothing that was durable.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

mod delta_model;

use delta_model::{
    COUNTED, COUNTED_SLOT, Model, PLAIN, PLAIN_SLOT, agrees, big, crash, key,
    open, over_the_pages, settle, settled, unset, write,
};
use std::path::Path;

use futures::executor::block_on;
use wavedb_core::store::{Span, read_span};
use wavedb_core::{Store, Write};
use wavedb_storage::{Compacting, PageStore, StoreOptions};

fn total(store: &PageStore, lane: u64) -> u64 {
    block_on(store.count(lane, &[], None)).unwrap()
}

/// Settled pages with deltas over them, the model beside: the writes of a
/// round, as `over_the_pages` makes them, and a few rounds more.
fn with_deltas(store: &PageStore, lane: u64) -> Model {
    let mut model = settled(store, lane);
    over_the_pages(store, &mut model, lane);
    settle(store);
    assert!(store.delta_page_count(lane) > 0, "the writes became deltas");
    model
}

/// A compaction folds every entry's deltas into its page: the delta slot is
/// empty after it, every key reads back both ways, the counts are exact,
/// and so is a reopened database.
#[test]
fn a_compaction_folds_every_entry_with_deltas() {
    for lane in [PLAIN, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let model = with_deltas(&store, lane);
        agrees(&store, lane, &model);

        store.compact().unwrap();
        assert_eq!(store.delta_page_count(lane), 0, "no delta is left");
        agrees(&store, lane, &model);
        if lane == COUNTED {
            assert_eq!(total(&store, lane), model.len() as u64);
        }
        drop(store);

        let store = open(dir.path());
        assert_eq!(store.delta_page_count(lane), 0, "and none comes back");
        agrees(&store, lane, &model);
    }
}

/// A fold frees the delta pages it consumes like any superseded page: the
/// compaction ends, and the database reopens without them, to the same
/// reads, after more writes and a second compaction.
#[test]
fn a_folded_lane_takes_new_deltas_and_folds_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut model = with_deltas(&store, COUNTED);
    store.compact().unwrap();
    assert_eq!(store.delta_page_count(COUNTED), 0);

    over_the_pages(&store, &mut model, COUNTED);
    let more: Vec<Write> = (0..1_000)
        .step_by(3)
        .map(|at| unset(&model, COUNTED, at * 2))
        .collect();
    write(&store, &mut model, &more);
    settle(&store);
    assert!(store.delta_page_count(COUNTED) > 0, "new deltas");
    agrees(&store, COUNTED, &model);

    store.compact().unwrap();
    assert_eq!(store.delta_page_count(COUNTED), 0);
    drop(store);
    let store = open(dir.path());
    agrees(&store, COUNTED, &model);
    assert_eq!(total(&store, COUNTED), model.len() as u64);
}

/// A tombstone of a key the entry never held — a release build's wrong
/// assertion — finds no key under it when the cleaner folds the entry: it is
/// dropped, and the count it took off is put back, with no read of the entry
/// to heal it.
#[test]
fn the_cleaner_drops_a_tombstone_that_took_out_no_key() {
    let dir = tempfile::tempdir().unwrap();
    let model = {
        let store = open(dir.path());
        let model = settled(&store, COUNTED);
        store.without_presence_checks();
        // Odd keys are absent: this unset claims the key is held.
        block_on(store.apply(&[Write::UnsetPresent(COUNTED, key(1))])).unwrap();
        settle(&store);
        assert_eq!(total(&store, COUNTED), 999, "the count took the claim");
        assert!(store.delta_page_count(COUNTED) > 0);

        store.compact().unwrap();
        assert_eq!(store.delta_page_count(COUNTED), 0);
        assert_eq!(total(&store, COUNTED), 1_000, "the fold put it right");
        settle(&store); // the header that names the count
        model
    };
    let store = open(dir.path());
    assert_eq!(total(&store, COUNTED), 1_000, "and it stays right");
    agrees(&store, COUNTED, &model);
}

/// A crash in the middle of a compaction — some of its fold rounds written,
/// the batch that ends over them not — reopens to what was durable: a fold
/// changes no key, so every read and count is the model's either way.
#[test]
fn a_crash_in_the_middle_of_the_folds_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let after = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let model = with_deltas(&store, COUNTED);
    store.drain().unwrap();

    // One small pass: a round or so of folds, the rest of the queue waiting.
    let step = store.compact_step(1).unwrap();
    assert!(matches!(step, Compacting::Moved { .. }), "{step:?}");
    assert!(store.is_compacting(), "the compaction is cut half-way");
    crash(dir.path(), &after.path().join("db"));
    drop(store);

    let store = open(&after.path().join("db"));
    agrees(&store, COUNTED, &model);
    assert_eq!(total(&store, COUNTED), model.len() as u64);
}

/// The store over `path` with deltas written or not, and an index budget.
fn open_with(path: &Path, deltas: bool, budget: usize) -> PageStore {
    let options = StoreOptions {
        index_budget_bytes: budget,
        deltas,
        ..StoreOptions::default()
    };
    PageStore::open_with(path, &[&PLAIN_SLOT, &COUNTED_SLOT], options).unwrap()
}

/// Past the index budget a batch's first round consolidates the runs of
/// small pages, and folds the deltas over them. A lane of 3 KiB values is
/// emptied to a ninth with no deltas (its pages are left small), tombstones
/// are then written over what is left, and a store with no budget to spare
/// opens a batch whose own write is far from every entry: its
/// consolidation round takes the tombstones into the merged pages. Every
/// read and count agrees with the model throughout, and after a reopen.
#[test]
fn the_consolidation_folds_the_deltas_of_the_runs_it_merges() {
    let dir = tempfile::tempdir().unwrap();
    let roomy = StoreOptions::default().index_budget_bytes;
    let lane = COUNTED;
    let mut model = Model::new();
    {
        let store = open_with(dir.path(), false, roomy);
        let fill: Vec<Write> = (0..600)
            .map(|at| Write::SetNew(lane, key(at), big(at, 0)))
            .collect();
        write(&store, &mut model, &fill);
        settle(&store);
        let gone: Vec<Write> = (0..600)
            .filter(|at| at % 9 != 8)
            .map(|at| unset(&model, lane, at))
            .collect();
        write(&store, &mut model, &gone);
        settle(&store);
    }
    let buckets = {
        let store = open_with(dir.path(), true, roomy);
        let gone: Vec<Write> = (0..600)
            .filter(|at| at % 18 == 8)
            .map(|at| unset(&model, lane, at))
            .collect();
        write(&store, &mut model, &gone);
        settle(&store);
        assert!(
            store.delta_key_count(lane) > 0,
            "tombstones over small pages"
        );
        agrees_with(&store, lane, &model);
        store.bucket_count(lane)
    };
    let store = open_with(dir.path(), true, 0);
    let before = store.delta_key_count(lane);
    let far = Write::SetNew(lane, key(9_000_000), big(1, 1));
    write(&store, &mut model, &[far]);
    settle(&store);
    assert!(store.bucket_count(lane) < buckets, "the small pages merged");
    let after = store.delta_key_count(lane);
    assert!(
        after * 4 < before,
        "folded by the merge: {before} -> {after}"
    );
    agrees_with(&store, lane, &model);
    drop(store);
    let store = open_with(dir.path(), true, 0);
    assert!(store.delta_key_count(lane) <= after);
    agrees_with(&store, lane, &model);
}

/// Every key reads, forth and back, and the whole lane counts, as the model says.
fn agrees_with(store: &PageStore, lane: u64, model: &Model) {
    let whole = Span::prefix(&[7; 16], usize::MAX);
    let got = block_on(store.scan(lane, &whole)).unwrap();
    assert_eq!(got, read_span(model, &whole));
    let back = block_on(store.scan(lane, &whole.reversed())).unwrap();
    assert!(back.iter().eq(got.iter().rev()), "back is forth reversed");
    assert_eq!(total(store, lane), model.len() as u64);
}
