//! Deltas ([RFC 0087] §3): a lane's writes over a page an entry already has
//! are written as small pages of a delta slot, not into the page, and read
//! back merged — the same before a settle, after it, and after a reopen.
//!
//! Every read is checked against a sorted map holding what was written,
//! read by the same span (`read_span`), and every count against the map's
//! (`read_count`): the counts of a counted lane are kept by the deltas
//! without reading the page, so they are exact or the test fails.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

mod delta_model;

use delta_model::{
    COUNTED, COUNTED_SLOT, PLAIN, PLAIN_SLOT, agrees, open, over_the_pages,
    settle, settled,
};
use wavedb_storage::{PageStore, StoreOptions};

fn reads_the_same(lane: u64) {
    let dir = tempfile::tempdir().unwrap();
    let model = {
        let store = open(dir.path());
        let mut model = settled(&store, lane);
        agrees(&store, lane, &model);

        over_the_pages(&store, &mut model, lane);
        agrees(&store, lane, &model);

        settle(&store);
        assert!(
            store.delta_page_count(lane) > 0,
            "the writes over the pages are deltas"
        );
        agrees(&store, lane, &model);
        model
    };
    let store = open(dir.path());
    agrees(&store, lane, &model);
    assert!(store.delta_page_count(lane) > 0, "the deltas come back");
}

#[test]
fn a_lane_reads_its_deltas_before_a_settle_after_it_and_after_a_reopen() {
    reads_the_same(PLAIN);
}

#[test]
fn a_counted_lane_keeps_exact_counts_through_its_deltas() {
    reads_the_same(COUNTED);
}

/// A store opened with `deltas: false` rewrites pages as the engine did, and
/// still reads the deltas a database holds: reopened with deltas on or off,
/// the same keys come back.
#[test]
fn deltas_off_writes_pages_and_still_reads_the_deltas_there_are() {
    let dir = tempfile::tempdir().unwrap();
    let off = || StoreOptions {
        deltas: false,
        ..StoreOptions::default()
    };
    let model = {
        let store = open(dir.path());
        let mut model = settled(&store, COUNTED);
        over_the_pages(&store, &mut model, COUNTED);
        settle(&store);
        assert!(store.delta_page_count(COUNTED) > 0);
        model
    };
    let store =
        PageStore::open_with(dir.path(), &[&PLAIN_SLOT, &COUNTED_SLOT], off())
            .unwrap();
    agrees(&store, COUNTED, &model);
    let mut model = model;
    over_the_pages(&store, &mut model, COUNTED);
    let before = store.delta_page_count(COUNTED);
    settle(&store);
    assert_eq!(
        store.delta_page_count(COUNTED),
        before,
        "no delta is written with deltas off"
    );
    agrees(&store, COUNTED, &model);
}
