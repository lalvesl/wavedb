//! What the delta tests share ([RFC 0087] §3): two lanes, one counted, a
//! sorted map beside the store holding what was written, and the checks that
//! hold every read and count of the store to it.
//!
//! [RFC 0087]: ../../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

// Each test binary uses its own subset.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

use futures::executor::block_on;
use wavedb_core::store::{Span, read_count, read_span};
use wavedb_core::{Store, Write};
use wavedb_storage::{PageStore, StructStorage};

pub const PLAIN: u64 = 0x0087_0002_1A4E_0001;
pub static PLAIN_SLOT: StructStorage = StructStorage::new(PLAIN);
pub const COUNTED: u64 = 0x0087_0002_1A4E_0002;
pub static COUNTED_SLOT: StructStorage = StructStorage::new(COUNTED).counted();

pub type Model = BTreeMap<Vec<u8>, Vec<u8>>;

pub fn open(dir: &Path) -> PageStore {
    PageStore::open(dir, &[&PLAIN_SLOT, &COUNTED_SLOT]).expect("open")
}

/// A key of the lane: a 16-byte prefix, then a big-endian position.
pub fn key(at: u64) -> Vec<u8> {
    let mut key = vec![7; 16];
    key.extend_from_slice(&at.to_be_bytes());
    key
}

/// 120 bytes, so a thousand keys take several pages.
pub fn value(at: u64, version: u8) -> Vec<u8> {
    let mut bytes = at.to_le_bytes().to_vec();
    bytes.resize(120, version);
    bytes
}

/// A write that says what it knows, as a counted lane's writers do: new
/// when the model lacks the key, a replace otherwise.
pub fn set(model: &Model, lane: u64, at: u64, version: u8) -> Write {
    let (k, v) = (key(at), value(at, version));
    if lane == COUNTED && !model.contains_key(&k) {
        Write::SetNew(lane, k, v)
    } else {
        Write::Set(lane, k, v)
    }
}

/// An unset that says the key is held, when the model holds it.
pub fn unset(model: &Model, lane: u64, at: u64) -> Write {
    let k = key(at);
    if lane == COUNTED && model.contains_key(&k) {
        Write::UnsetPresent(lane, k)
    } else {
        Write::Unset(lane, k)
    }
}

/// Apply `writes` to the store and the model alike.
pub fn write(store: &PageStore, model: &mut Model, writes: &[Write]) {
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

pub fn settle(store: &PageStore) {
    block_on(store.apply_durable(&[])).expect("settle");
}

/// Every span worth checking, whole, bounded, skipped and limited, both
/// ways — and every count over them.
pub fn agrees(store: &PageStore, lane: u64, model: &Model) {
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
pub fn settled(store: &PageStore, lane: u64) -> Model {
    let mut model = Model::new();
    let writes: Vec<Write> =
        (0..1_000).map(|at| set(&model, lane, at * 2, 1)).collect();
    write(store, &mut model, &writes);
    settle(store);
    model
}

/// Sets, removals and appends over the settled pages: the writes a round
/// turns into deltas.
pub fn over_the_pages(store: &PageStore, model: &mut Model, lane: u64) {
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

/// 3 KiB that do not compress away, so a few of them fill a delta page.
pub fn big(at: u64, version: u8) -> Vec<u8> {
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

/// What a crash leaves: the database's files, copied as they are.
pub fn crash(from: &Path, to: &Path) {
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
