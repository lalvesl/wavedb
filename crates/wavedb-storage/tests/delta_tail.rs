//! What an append costs with deltas on ([RFC 0087] §3): every insert reads
//! the collection's two chain tails for its instant floor, exactly where the
//! appends pile up as deltas. Those reads must stay cheap: the pages they
//! meet are held decoded, so a run of appends reads a handful of pages from
//! the files, not one per insert.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]

use std::time::{Duration, Instant};

use futures::executor::block_on;
use wavedb_core::store::{Span, read_span};
use wavedb_core::{CollectionHandle, Id, LocalHandle, U48};
use wavedb_core::{Store, Write};
use wavedb_macros::wavedb;
use wavedb_storage::{PageStore, StoreOptions};

mod delta_model;
use delta_model::{
    Model, PLAIN, agrees, open, set, settle, settled, unset, write,
};

#[wavedb(NonUnique)]
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Row {
    pub title: String,
    pub count: u64,
}

fn row(at: usize, count: u64) -> Row {
    Row {
        title: format!("row-{at:08}-{}", "x".repeat(40)),
        count,
    }
}

/// A line in the probe's log, when there is one: where a phase starts.
fn mark(line: &str) {
    use std::io::Write as _;
    if let Some(path) = std::env::var_os("WAVEDB_PROBE")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

/// What a phase cost.
struct Phase {
    ops: usize,
    time: Duration,
    settling: Duration,
    reads: u64,
    delta_pages: usize,
}

/// `ops` writes, `batch` of them between two settles.
async fn phase(
    store: &PageStore,
    ops: usize,
    batch: usize,
    mut write: impl AsyncFnMut(usize),
) -> Phase {
    let reads = store.page_reads();
    mark(&format!("phase ops={ops} batch={batch}"));
    let start = Instant::now();
    let mut settling = Duration::ZERO;
    for at in 0..ops {
        write(at).await;
        if (at + 1) % batch == 0 {
            let from = Instant::now();
            store.drain().unwrap();
            settling += from.elapsed();
        }
    }
    let from = Instant::now();
    store.drain().unwrap();
    settling += from.elapsed();
    Phase {
        ops,
        time: start.elapsed(),
        settling,
        reads: store.page_reads() - reads,
        delta_pages: store
            .delta_page_count(Row::recency_lane_storage().struct_hash()),
    }
}

/// An insert phase and an update phase over one collection, `deltas` on or
/// off.
fn run(deltas: bool, ops: usize, batch: usize) -> (Phase, Phase) {
    let dir = tempfile::tempdir().unwrap();
    let store = PageStore::open_with(
        dir.path(),
        &Row::storage_entries(),
        StoreOptions {
            deltas,
            ..StoreOptions::default()
        },
    )
    .unwrap();
    block_on(async {
        let db = LocalHandle::new(&store, U48::from(7u32));
        let pivot = Row::create_pivot(&db).await.unwrap();
        let col: CollectionHandle<Row> = Row::collection(pivot);
        let ids = std::cell::RefCell::new(Vec::<Id>::new());
        let inserted = phase(&store, ops, batch, async |at| {
            let id = col.insert(&db, &row(at, 0)).await.unwrap();
            ids.borrow_mut().push(id);
        })
        .await;
        let ids = ids.into_inner();
        let updated = phase(&store, ops, batch, async |at| {
            col.save(&db, ids[at], &row(at, 1)).await.unwrap();
        })
        .await;
        (inserted, updated)
    })
}

fn report(name: &str, deltas: bool, p: &Phase) {
    #[allow(clippy::cast_precision_loss)]
    let per = p.time.as_secs_f64() * 1e6 / p.ops as f64;
    #[allow(clippy::cast_precision_loss)]
    let settling = p.settling.as_secs_f64() * 1e6 / p.ops as f64;
    eprintln!(
        "{name} deltas={deltas}: {} ops in {:?} ({per:.0} us/op, {settling:.0} of it settling), \
         page reads {}, delta pages {}",
        p.ops, p.time, p.reads, p.delta_pages
    );
}

/// The timing of both phases, on and off: `cargo test -p wavedb-storage
/// --release --test delta_tail -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, not a check"]
fn timing_of_appends_and_saves_with_deltas_on_and_off() {
    for deltas in [true, false] {
        mark(&format!("run deltas={deltas}"));
        let batch = std::env::var("DELTA_TAIL_BATCH")
            .ok()
            .and_then(|b| b.parse().ok())
            .unwrap_or(700);
        let (inserted, updated) = run(deltas, 8000, batch);
        report("insert", deltas, &inserted);
        report("update", deltas, &updated);
    }
}

/// A lane of a thousand settled keys, then three settles of 150 appended
/// keys each: the tail's entry meets deltas in several delta pages.
fn tail_piled_with_deltas(store: &PageStore) -> Model {
    let mut model = settled(store, PLAIN);
    for round in 0..3 {
        let writes: Vec<Write> = (0..150)
            .map(|at| set(&model, PLAIN, 5_000 + round * 150 + at, 2))
            .collect();
        write(store, &mut model, &writes);
        settle(store);
    }
    assert!(store.delta_page_count(PLAIN) > 0, "the appends are deltas");
    model
}

#[test]
fn a_scan_for_the_last_key_copies_a_few_deltas_not_the_entrys_every_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let model = tail_piled_with_deltas(&store);
    let last = Span::prefix(&[7; 16], 1).reversed();
    let first = Span::prefix(&[7; 16], 1);
    let scans = 200;
    let before = store.deltas_copied();
    for _ in 0..scans {
        let got = block_on(store.scan(PLAIN, &last)).unwrap();
        assert_eq!(got, read_span(&model, &last));
        let got = block_on(store.scan(PLAIN, &first)).unwrap();
        assert_eq!(got, read_span(&model, &first));
    }
    let copied = store.deltas_copied() - before;
    // A first window of deltas — a handful — a scan, where every delta of the
    // entry (450) was copied before.
    assert!(
        copied <= scans * 2 * 8,
        "{copied} deltas copied by {} one-key scans",
        scans * 2
    );
}

/// Tombstones over the tail and the head, more than a first window of
/// deltas holds: a scan wanting a few entries passes them window by window
/// and still finds what the model does.
#[test]
fn scans_pass_more_tombstones_than_a_window_holds() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut model = tail_piled_with_deltas(&store);
    let mut writes = Vec::new();
    for at in 700..1_000 {
        writes.push(unset(&model, PLAIN, at * 2));
    }
    for at in 0..300 {
        writes.push(unset(&model, PLAIN, at * 2));
    }
    write(&store, &mut model, &writes);
    settle(&store);
    for (skip, limit) in [(0, 1), (0, 3), (2, 2), (150, 5), (400, 3)] {
        let span = Span {
            skip,
            limit,
            ..Span::prefix(&[7; 16], usize::MAX)
        };
        for span in [span.clone(), span.reversed()] {
            let got = block_on(store.scan(PLAIN, &span)).unwrap();
            assert_eq!(got, read_span(&model, &span), "{span:?}");
        }
    }
    agrees(&store, PLAIN, &model);
}
