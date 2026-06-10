//! Deltas folded, healed and cut ([RFC 0087] §3): an entry past its share
//! of deltas takes them into its page, a wrong assertion is put right by the
//! next read of its entry, and a cut batch of deltas comes back not at all.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

mod delta_model;

use delta_model::{
    COUNTED, Model, PLAIN, agrees, big, crash, key, open, over_the_pages, set,
    settle, settled, unset, write,
};
use futures::executor::block_on;
use wavedb_core::store::Span;
use wavedb_core::{Store, Write};
use wavedb_storage::PageStore;

/// An entry that already has its share of deltas takes them, and the
/// round's writes, into its page: the delta pages stay bounded however many
/// rounds write, and everything reads and counts as written.
#[test]
fn an_entry_with_its_deltas_folds_them_into_its_page() {
    for lane in [PLAIN, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let mut model = Model::new();
        let writes: Vec<Write> = (0..60)
            .map(|at| {
                let (k, v) = (key(at * 4), big(at, 0));
                model.insert(k.clone(), v.clone());
                if lane == COUNTED {
                    Write::SetNew(lane, k, v)
                } else {
                    Write::Set(lane, k, v)
                }
            })
            .collect();
        block_on(store.apply(&writes)).unwrap();
        settle(&store);

        let (mut most, mut folds) = (0, 0);
        for round in 1..=24u8 {
            let mut writes = Vec::new();
            for i in 0..6u64 {
                let at = (u64::from(round) * 7 + i * 9) % 60 * 4;
                let (k, v) = (key(at), big(at, round));
                model.insert(k.clone(), v.clone());
                writes.push(Write::Set(lane, k, v));
            }
            block_on(store.apply(&writes)).unwrap();
            let before = store.delta_page_count(lane);
            settle(&store);
            let after = store.delta_page_count(lane);
            folds += usize::from(after < before && round > 4);
            most = most.max(after);
            agrees(&store, lane, &model);
        }
        assert!(folds > 0, "a fold emptied some deltas ({most} at most)");
        drop(store);
        let store = open(dir.path());
        agrees(&store, lane, &model);
    }
}

/// A release build checks no assertion: an unset that says "held" of a key
/// the entry never held takes one off the count. A read of the whole entry
/// finds that out and puts the count right, and it stays right.
#[test]
fn a_wrong_assertion_is_healed_by_the_next_read_of_the_entry() {
    let dir = tempfile::tempdir().unwrap();
    let model = {
        let store = open(dir.path());
        let model = settled(&store, COUNTED);
        let all =
            |s: &PageStore| block_on(s.count(COUNTED, &[], None)).unwrap();
        assert_eq!(all(&store), 1_000);

        store.without_presence_checks();
        // Odd keys are absent: this unset claims the key is held.
        block_on(store.apply(&[Write::UnsetPresent(COUNTED, key(1))])).unwrap();
        settle(&store);
        assert_eq!(all(&store), 999, "the count took the claim at its word");

        // A walk of the whole lane reads each entry whole: its keys say 1000.
        let whole = Span::prefix(&[], usize::MAX);
        let rows = block_on(store.scan(COUNTED, &whole)).unwrap();
        assert_eq!(rows.len(), 1_000);
        assert_eq!(all(&store), 1_000, "the walk put the count right");
        settle(&store); // the header that names the healed count
        model
    };
    let store = open(dir.path());
    assert_eq!(
        block_on(store.count(COUNTED, &[], None)).unwrap(),
        1_000,
        "and it is right after a reopen"
    );
    agrees(&store, COUNTED, &model);
}

/// A batch of deltas cut after some of its rounds — its end not written —
/// comes back as the batch before it, counts and all: the counts and the
/// delta pages of a round are in the batch together or not at all.
#[test]
fn a_cut_batch_of_deltas_comes_back_not_at_all() {
    for lane in [PLAIN, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        let after = tempfile::tempdir().unwrap();
        let crashed = after.path().join("db");
        let store = open(dir.path());
        let mut model = settled(&store, lane);
        over_the_pages(&store, &mut model, lane);
        store.drain().unwrap();
        let durable = model.clone();

        // The batch the crash cuts: more of the same, two rounds written.
        let mut more = Vec::new();
        for at in 4_000..4_300 {
            more.push(set(&model, lane, at, 7));
        }
        write(&store, &mut model, &more);
        for at in (0..1_000).step_by(5) {
            let w = unset(&model, lane, at * 2);
            write(&store, &mut model, &[w]);
        }
        assert!(store.begin_cycle().unwrap());
        for _ in 0..2 {
            store.cycle_step(64).unwrap();
        }
        assert!(store.is_cycling(), "the batch is cut mid-way");
        crash(dir.path(), &crashed);
        drop(store);

        let store = open(&crashed);
        agrees(&store, lane, &durable);
        assert_ne!(durable, model, "the cut batch had something to show");
    }
}
