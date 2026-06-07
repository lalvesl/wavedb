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

use std::collections::BTreeMap;
use std::path::Path;

use futures::executor::block_on;
use wavedb_core::store::{Span, read_count, read_span};
use wavedb_core::{Store, Write};
use wavedb_storage::{PageStore, StoreOptions, StructStorage};

const PLAIN: u64 = 0x0087_0002_1A4E_0001;
static PLAIN_SLOT: StructStorage = StructStorage::new(PLAIN);
const COUNTED: u64 = 0x0087_0002_1A4E_0002;
static COUNTED_SLOT: StructStorage = StructStorage::new(COUNTED).counted();

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

fn open(dir: &Path) -> PageStore {
    PageStore::open(dir, &[&PLAIN_SLOT, &COUNTED_SLOT]).expect("open")
}

/// A key of the lane: a 16-byte prefix, then a big-endian position.
fn key(at: u64) -> Vec<u8> {
    let mut key = vec![7; 16];
    key.extend_from_slice(&at.to_be_bytes());
    key
}

/// 120 bytes, so a thousand keys take several pages.
fn value(at: u64, version: u8) -> Vec<u8> {
    let mut bytes = at.to_le_bytes().to_vec();
    bytes.resize(120, version);
    bytes
}

/// A write that says what it knows, as a counted lane's writers do: new
/// when the model lacks the key, a replace otherwise.
fn set(model: &Model, lane: u64, at: u64, version: u8) -> Write {
    let (k, v) = (key(at), value(at, version));
    if lane == COUNTED && !model.contains_key(&k) {
        Write::SetNew(lane, k, v)
    } else {
        Write::Set(lane, k, v)
    }
}

/// An unset that says the key is held, when the model holds it.
fn unset(model: &Model, lane: u64, at: u64) -> Write {
    let k = key(at);
    if lane == COUNTED && model.contains_key(&k) {
        Write::UnsetPresent(lane, k)
    } else {
        Write::Unset(lane, k)
    }
}

/// Apply `writes` to the store and the model alike.
fn write(store: &PageStore, model: &mut Model, writes: &[Write]) {
    block_on(store.apply(writes)).expect("apply");
    for w in writes {
        match w {
            Write::Set(_, k, v) | Write::SetNew(_, k, v) => {
                model.insert(k.clone(), v.clone());
            }
            Write::Unset(_, k) | Write::UnsetPresent(_, k) => {
                model.remove(k);
            }
            _ => {}
        }
    }
}

fn settle(store: &PageStore) {
    block_on(store.apply_durable(&[])).expect("settle");
}

/// Every span worth checking, whole, bounded, skipped and limited, both
/// ways — and every count over them.
fn agrees(store: &PageStore, lane: u64, model: &Model) {
    let whole = Span::prefix(&[7; 16], usize::MAX);
    let mut spans = vec![whole.clone(), whole.clone().reversed()];
    for (skip, limit) in [(0, 1), (0, 9), (5, 3), (40, 25), (333, 4), (900, 50)]
    {
        let span = Span {
            skip,
            limit,
            ..whole.clone()
        };
        spans.push(span.clone().reversed());
        spans.push(span);
    }
    let bounded = Span {
        lo: key(300),
        hi: Some(key(700)),
        rev: false,
        skip: 0,
        limit: usize::MAX,
    };
    spans.push(bounded.clone().reversed());
    spans.push(bounded);
    for span in spans {
        let got = block_on(store.scan(lane, &span)).expect("scan");
        let want = read_span(model, &span);
        let keys = |entries: &[(Vec<u8>, Vec<u8>)]| {
            entries.iter().map(|e| e.0[23]).collect::<Vec<_>>()
        };
        if got != want {
            let at = got.iter().zip(&want).position(|(g, w)| g != w);
            panic!(
                "{span:?}: first difference at {at:?} of {} got, {} want: \
                 got {:?} want {:?}",
                got.len(),
                want.len(),
                at.map(|i| (got[i].0.clone(), got[i].1.len())),
                at.map(|i| (want[i].0.clone(), want[i].1.len())),
            );
        }
        let _ = keys;
        let counted = block_on(store.count(lane, &span.lo, span.hi.as_deref()))
            .expect("count");
        assert_eq!(
            counted,
            read_count(model, &span.lo, span.hi.as_deref()),
            "{span:?}"
        );
    }
}

/// A thousand keys settled into pages, the model beside them.
fn settled(store: &PageStore, lane: u64) -> Model {
    let mut model = Model::new();
    let writes: Vec<Write> =
        (0..1_000).map(|at| set(&model, lane, at * 2, 1)).collect();
    write(store, &mut model, &writes);
    settle(store);
    model
}

/// Sets, removals and appends over the settled pages: the writes a round
/// turns into deltas.
fn over_the_pages(store: &PageStore, model: &mut Model, lane: u64) {
    let mut writes = Vec::new();
    for at in (0..1_000).step_by(7) {
        writes.push(set(model, lane, at * 2, 2)); // replaced
    }
    for at in (0..1_000).step_by(11) {
        writes.push(unset(model, lane, at * 2)); // removed
    }
    for at in (0..1_000).step_by(13) {
        writes.push(set(model, lane, at * 2 + 1, 3)); // between
    }
    for at in 2_000..2_100 {
        writes.push(set(model, lane, at, 4)); // appended past the last
    }
    // A key written twice in the batch: the last word.
    writes.push(set(model, lane, 5, 5));
    // Writes that say nothing of the key — a new one set blind, an absent
    // one unset blind — whose effect on a count the round must read.
    for at in 3_000..3_010 {
        writes.push(Write::Set(lane, key(at), value(at, 6)));
    }
    writes.push(Write::Unset(lane, key(5_001)));
    write(store, model, &writes);
}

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

/// 3 KiB that do not compress away, so a few of them fill a delta page.
fn big(at: u64, version: u8) -> Vec<u8> {
    let mut x =
        (at * 256 + u64::from(version)).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..3 << 10)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()[0]
        })
        .collect()
}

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

/// What a crash leaves: the database's files, copied as they are.
fn crash(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_dir() {
            crash(&entry.path(), &to.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

/// A batch of deltas cut after some of its rounds — its end not written —
/// comes back as the batch before it, counts and all: the counts and the
/// delta pages of a round are in the batch together or not at all.
#[test]
fn a_cut_batch_of_deltas_comes_back_not_at_all() {
    for lane in [PLAIN, COUNTED] {
        let dir = tempfile::tempdir().unwrap();
        let crashed = dir.path().with_extension("crashed");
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
