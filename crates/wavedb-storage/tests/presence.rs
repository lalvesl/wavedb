//! The asserting lane writes (`Write::SetNew`, `Write::UnsetPresent`;
//! [RFC 0087] §4) against the page engine: a claim the state contradicts is
//! refused as `Error::PresenceMismatch` before the batch commits, whether
//! the key is in the record cache, in a settled page, or behind a reopen.
//!
//! The page engine checks only in a debug build — a release build commits
//! blind — so this file is a debug build's.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

#![cfg(debug_assertions)]
// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

use std::path::Path;

use futures::executor::block_on;
use wavedb_core::store::Span;
use wavedb_core::{Error, Store, Write};
use wavedb_storage::{PageStore, StructStorage};

const LANE: u64 = 0x0087_0001_1A4E_0001;
static SLOT: StructStorage = StructStorage::new(LANE);
const COUNTED: u64 = 0x0087_0001_1A4E_0002;
static COUNTED_SLOT: StructStorage = StructStorage::new(COUNTED).counted();

fn open(dir: &Path) -> PageStore {
    PageStore::open(dir, &[&SLOT, &COUNTED_SLOT]).expect("open")
}

fn key(at: u64) -> Vec<u8> {
    let mut key = vec![7; 16];
    key.extend_from_slice(&at.to_be_bytes());
    key
}

fn set(lane: u64, at: u64) -> Write {
    Write::Set(lane, key(at), at.to_le_bytes().to_vec())
}

fn set_new(lane: u64, at: u64) -> Write {
    Write::SetNew(lane, key(at), at.to_le_bytes().to_vec())
}

fn apply(store: &PageStore, writes: &[Write]) -> Result<(), Error> {
    block_on(store.apply(writes))
}

fn settle(store: &PageStore) {
    block_on(store.apply_durable(&[])).expect("settle");
}

fn held(store: &PageStore, lane: u64, at: u64) -> bool {
    let span = Span::prefix(&key(at), 1);
    !block_on(store.scan(lane, &span)).expect("scan").is_empty()
}

fn already_held(lane: u64, at: u64) -> Result<(), Error> {
    Err(Error::PresenceMismatch {
        lane,
        key: key(at),
        expected_present: false,
    })
}

fn not_there(lane: u64, at: u64) -> Result<(), Error> {
    Err(Error::PresenceMismatch {
        lane,
        key: key(at),
        expected_present: true,
    })
}

#[test]
fn a_new_key_held_in_the_record_cache_is_refused() {
    for lane in [LANE, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        apply(&store, &[set(lane, 1)]).unwrap();

        let refused = apply(&store, &[set_new(lane, 2), set_new(lane, 1)]);
        assert_eq!(refused, already_held(lane, 1));
        assert!(!held(&store, lane, 2), "a refused batch writes nothing");
    }
}

#[test]
fn a_present_key_absent_everywhere_is_refused() {
    for lane in [LANE, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());

        let refused = apply(&store, &[Write::UnsetPresent(lane, key(1))]);
        assert_eq!(refused, not_there(lane, 1));
    }
}

#[test]
fn a_key_unset_in_the_record_cache_is_absent_for_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    apply(&store, &[set(LANE, 1)]).unwrap();
    settle(&store);
    // The page still holds the key; the cache's tombstone is the newer word.
    apply(&store, &[Write::Unset(LANE, key(1))]).unwrap();

    assert_eq!(
        apply(&store, &[Write::UnsetPresent(LANE, key(1))]),
        not_there(LANE, 1)
    );
    apply(&store, &[set_new(LANE, 1)]).unwrap();
    assert!(held(&store, LANE, 1));
}

#[test]
fn asserting_writes_over_a_settled_page_are_checked_against_it() {
    for lane in [LANE, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let writes: Vec<Write> = (0..500).map(|at| set(lane, at)).collect();
        apply(&store, &writes).unwrap();
        settle(&store);

        assert_eq!(
            apply(&store, &[set_new(lane, 250)]),
            already_held(lane, 250)
        );
        assert_eq!(
            apply(&store, &[Write::UnsetPresent(lane, key(900))]),
            not_there(lane, 900)
        );
        apply(&store, &[Write::UnsetPresent(lane, key(250))]).unwrap();
        apply(&store, &[set_new(lane, 900)]).unwrap();
        assert!(!held(&store, lane, 250) && held(&store, lane, 900));
    }
}

#[test]
fn a_batch_is_checked_in_order_against_its_own_writes() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    apply(&store, &[set(LANE, 1)]).unwrap();

    // Out and back in.
    apply(
        &store,
        &[Write::UnsetPresent(LANE, key(1)), set_new(LANE, 1)],
    )
    .unwrap();
    // New twice in one batch.
    assert_eq!(
        apply(&store, &[set_new(LANE, 2), set_new(LANE, 2)]),
        already_held(LANE, 2)
    );
}

#[test]
fn what_was_written_before_a_reopen_is_held_after_it() {
    for lane in [LANE, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = open(dir.path());
            let writes: Vec<Write> = (0..500).map(|at| set(lane, at)).collect();
            apply(&store, &writes).unwrap();
            settle(&store);
        }
        let store = open(dir.path());

        // Nothing is in the record cache now: the pages answer.
        assert_eq!(
            apply(&store, &[set_new(lane, 123)]),
            already_held(lane, 123)
        );
        apply(&store, &[Write::UnsetPresent(lane, key(123))]).unwrap();
        assert_eq!(
            apply(&store, &[Write::UnsetPresent(lane, key(123))]),
            not_there(lane, 123)
        );
        apply(&store, &[set_new(lane, 123)]).unwrap();
        assert!(held(&store, lane, 123));
    }
}
