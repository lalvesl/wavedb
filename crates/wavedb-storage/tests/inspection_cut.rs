//! A batch cut mid-write (RFC 0089 phase 2): a crash, or a live database
//! caught writing. The snapshot opens anyway, roots where a reopen would —
//! the newest whole batch — lists the earlier batches whole and reports
//! what lies above them as incomplete. It repairs nothing: the files are
//! the bytes they were.

// The engine is used from one thread; its futures are not `Send` (lib.rs).
#![allow(clippy::future_not_send)]
#![cfg(feature = "inspection")]

mod delta_model;
mod inspection_common;

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use delta_model::{
    COUNTED_SLOT, Model, PLAIN, PLAIN_SLOT, agrees, set, settle, write,
};
use inspection_common::all_records_of;
use wavedb_storage::inspection::{HeaderState, Snapshot};
use wavedb_storage::{BLOCK_SIZE, PageStore, StoreOptions};

fn options() -> StoreOptions {
    StoreOptions {
        deltas: false,
        ..StoreOptions::default()
    }
}

/// Three batches of new keys; the model after the first two, and after all.
fn written(dir: &Path) -> (Model, Model) {
    let store =
        PageStore::open_with(dir, &[&PLAIN_SLOT, &COUNTED_SLOT], options())
            .unwrap();
    let mut model = Model::new();
    let mut before_last = Model::new();
    for round in 0..3u64 {
        if round == 2 {
            before_last = model.clone();
        }
        let writes: Vec<_> = (0..200)
            .map(|k| set(&model, PLAIN, round * 1_000 + k, 1))
            .collect();
        write(&store, &mut model, &writes);
        settle(&store);
    }
    (before_last, model)
}

fn newest_file(dir: &Path) -> PathBuf {
    let shard = wavedb_storage::shard_set::storage_dir(dir, 0);
    let mut files: Vec<_> = std::fs::read_dir(shard)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    files.sort();
    files.pop().unwrap()
}

/// Every file of the database, by path, with its bytes.
fn bytes_of(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let shard = wavedb_storage::shard_set::storage_dir(dir, 0);
    let mut files: Vec<_> = std::fs::read_dir(shard)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let bytes = std::fs::read(&p).unwrap();
            (p, bytes)
        })
        .collect()
}

/// The snapshot of a database as it stands after `cut` ran on a copy of
/// it: rooted at the batch before the last, the last one reported cut, the
/// engine agreeing on what is there, nothing written.
fn check_cut(cut: impl FnOnce(&Path, u64), torn: bool) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let (model, all) = written(&db);
    assert_ne!(model, all);
    let whole = Snapshot::open(&db).expect("whole snapshot");
    let whole_data = &whole.storage_shards[0].data_shards[0];
    let ends: Vec<_> = whole_data
        .headers
        .iter()
        .filter(|h| h.end_of_batch)
        .collect();
    assert!(ends.len() >= 3 && whole.storage_shards[0].incomplete.is_none());

    let file_blocks: u64 =
        whole.storage_shards[0].files.iter().map(|f| f.blocks).sum();
    let batch = file_blocks - (ends[1].addr + u64::from(ends[1].blocks));
    cut(&db, batch);
    let files = bytes_of(&db);
    let snap = Snapshot::open(&db).expect("the cut database opens");
    assert_eq!(bytes_of(&db), files, "a snapshot repairs nothing");

    let storage = &snap.storage_shards[0];
    let data = &storage.data_shards[0];
    assert!(data.error.is_none());
    assert_eq!(
        data.root.map(|l| l.addr),
        Some(ends[1].addr),
        "the batch before"
    );
    let cut = storage.incomplete.as_ref().expect("incomplete");
    assert!(cut.blocks > 0);
    assert_eq!(cut.addr, ends[1].addr + u64::from(ends[1].blocks));
    assert_eq!(cut.torn_header.is_some(), torn, "{cut:?}");
    let live: Vec<_> = data
        .headers
        .iter()
        .filter(|h| h.state == HeaderState::Live)
        .map(|h| h.addr)
        .collect();
    assert!(live.contains(&ends[1].addr) && !live.contains(&ends[0].addr));
    assert!(
        data.headers
            .iter()
            .filter(|h| h.state == HeaderState::Incomplete)
            .all(|h| h.addr > ends[1].addr)
    );
    assert_eq!(
        all_records_of(&snap, PLAIN),
        model,
        "the earlier batches, whole"
    );
    for f in &storage.allocator.files {
        assert_eq!(f.live + f.holes + f.free_tail, f.blocks);
    }
    assert!(
        storage.allocator.files.iter().any(|f| f.free_tail > 0),
        "the cut part is what a reopen would cut"
    );

    // The engine reopening the same bytes agrees on what is left.
    let store =
        PageStore::open_with(&db, &[&PLAIN_SLOT, &COUNTED_SLOT], options())
            .unwrap();
    agrees(&store, PLAIN, &model);
}

/// The file loses its last block: the last batch's header.
#[test]
fn a_file_cut_short_roots_in_the_batch_before() {
    check_cut(
        |db, _batch| {
            let file = newest_file(db);
            let len = std::fs::metadata(&file).unwrap().len();
            let f = OpenOptions::new().write(true).open(&file).unwrap();
            f.set_len(len - BLOCK_SIZE as u64).unwrap();
        },
        false,
    );
}

/// The last block is there but its header is not whole: its trailer says
/// how long it was, and the snapshot names it as the torn header.
#[test]
fn a_torn_header_is_reported_with_its_length() {
    check_cut(
        |db, _batch| {
            use std::os::unix::fs::FileExt;
            let file = newest_file(db);
            let len = std::fs::metadata(&file).unwrap().len();
            let f = OpenOptions::new()
                .write(true)
                .read(true)
                .open(&file)
                .unwrap();
            let at = len - BLOCK_SIZE as u64;
            let mut block = vec![0u8; BLOCK_SIZE - 16];
            f.read_exact_at(&mut block, at).unwrap();
            for b in block.iter_mut().step_by(7) {
                *b ^= 0xFF;
            }
            f.write_all_at(&block, at).unwrap();
        },
        true,
    );
}

/// Several blocks lost: the window of the last batch is cut mid-way.
#[test]
fn a_window_cut_mid_way_is_one_incomplete_range() {
    check_cut(
        |db, batch| {
            let file = newest_file(db);
            let len = std::fs::metadata(&file).unwrap().len();
            let f = OpenOptions::new().write(true).open(&file).unwrap();
            assert!(batch > 1, "a window of several blocks");
            f.set_len(len - (batch - 1) * BLOCK_SIZE as u64).unwrap();
        },
        false,
    );
}
