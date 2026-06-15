//! Colliding keys, carries, deep trees and corrupt records.

use super::super::leaf::Layout;
use super::super::{GroupRecord, WholeLeaf};
use super::records::persisted_lane;
use super::*;
use crate::StorageError;

/// 70-byte keys equal in their first 64 bytes, differing after.
fn colliding(rng: &mut Rng, n: usize) -> Vec<Vec<u8>> {
    let head = [0xA5u8; 64];
    (0..n)
        .map(|_| {
            let mut k = head.to_vec();
            k.extend(rng.bytes(6));
            k
        })
        .collect()
}

fn has_run(ix: &PageIndex) -> bool {
    ix.leaves()
        .any(|(_, l, _)| (0..l.len()).any(|i| l.flags(i) & RUN != 0))
}

#[test]
fn keys_sharing_their_first_64_bytes_are_cut_into_a_run() {
    let mut rng = Rng(41);
    let keys = colliding(&mut rng, 600);
    let mut lane = Lane::new(Shape::DISK, 8, 2);
    lane.run(&keys, 200);
    assert!(has_run(&lane.ix), "pages of one quantum make a run");
    // A key in the middle of the run is found in its page.
    for key in keys.iter().skip(200).step_by(7) {
        let Found::Page { page, .. } = lane.ix.find(key) else {
            panic!("a key of the run is found");
        };
        assert!(lane.pages[&page.address].contains(key));
    }
}

#[test]
fn a_run_survives_a_rebuild_with_its_tails() {
    let mut rng = Rng(43);
    let keys = colliding(&mut rng, 500);
    let lane = Lane::new(Shape::DISK, 8, 2);
    let again = persisted_lane(lane, &keys, 11, usize::MAX);
    assert!(has_run(&again));
    assert!(again.leaves().any(|(_, l, _)| l.tails().count() > 0));
}

#[test]
fn a_run_survives_a_rebuild_through_small_headers() {
    let mut rng = Rng(47);
    let keys = colliding(&mut rng, 400);
    let lane = Lane::new(Shape::DISK, 8, 2);
    let again = persisted_lane(lane, &keys, 5, 700);
    assert!(has_run(&again));
}

/// A stream of 8-byte instants with noise, from `start`, stepping up to 2e6.
fn crossing(start: u64, n: usize, seed: u64) -> Lane {
    let mut rng = Rng(seed);
    let mut t = start;
    let keys: Vec<_> = (0..n)
        .map(|_| {
            t += rng.below(2_000_000);
            let mut k = t.to_be_bytes().to_vec();
            k.extend(rng.bytes(10));
            k
        })
        .collect();
    let mut lane = Lane::new(Shape::DISK, 16, 2);
    lane.run(&keys, 0);
    lane
}

#[test]
fn a_time_stream_crossing_a_carry_keeps_a_handful_of_leaves() {
    // The stream's middle sits on a carry out of the bits a leaf's 16-bit
    // quanta read: ...0FFFF -> ...10000 at every width.
    let base = crossing(1_700_000_000_000_000_000, 3000, 53);
    let most = base.ix.leaf_count() * 2 + 4;
    for k in [32u32, 40, 48, 56] {
        let start = (1u64 << k) - 1_500_000_000;
        let lane = crossing(start, 3000, 53);
        assert!(
            lane.ix.leaf_count() <= most,
            "{} leaves across 2^{k}, {} without a carry",
            lane.ix.leaf_count(),
            base.ix.leaf_count()
        );
    }
}

#[test]
fn many_long_prefixed_collections_build_a_tree_with_inner_nodes() {
    let mut rng = Rng(59);
    let prefixes: Vec<Vec<u8>> = (0..1000).map(|_| rng.bytes(17)).collect();
    let mut keys = Vec::new();
    for n in 0..12u64 {
        for p in &prefixes {
            let mut k = p.clone();
            k.extend(((n << 20) + rng.below(1 << 20)).to_be_bytes());
            keys.push(k);
        }
    }
    let lane = Lane::new(Shape::DISK, 6, 2);
    let again = persisted_lane(lane, &keys, 997, usize::MAX);
    check(&again);
    assert!(again.leaf_count() > 128, "{} leaves", again.leaf_count());
    assert!(
        again.leaves().any(|(_, _, p)| p.o > 0),
        "some leaf lies below the root"
    );
    for key in keys.iter().step_by(13) {
        assert!(matches!(again.find(key), Found::Page { .. }));
    }
}

fn valid_whole() -> WholeLeaf {
    let group = GroupRecord {
        first: 0,
        base_block: 0,
        shape: Shape::DISK.to_bytes(),
    };
    WholeLeaf {
        start: vec![0],
        bits: 16,
        counted: false,
        groups: vec![group],
        entries: WholeLeaf::pack(false, &[Layout::PLAIN.word(0, 0, 0, 0)]),
        tails: Vec::new(),
    }
}

fn rebuild_of(whole: WholeLeaf) -> Result<PageIndex, StorageError> {
    let mut rebuild = Rebuild::new(1);
    rebuild.take(&[LeafRecord::Whole(whole)])?;
    rebuild.finish(Shape::DISK)
}

#[test]
fn a_valid_whole_leaf_rebuilds() {
    let ix = rebuild_of(valid_whole()).unwrap();
    assert_eq!(ix.leaf_count(), 1);
    check(&ix);
}

#[test]
fn a_leaf_finer_than_the_deepest_key_is_corrupt() {
    let whole = WholeLeaf {
        bits: 513,
        ..valid_whole()
    };
    assert!(matches!(rebuild_of(whole), Err(StorageError::Corrupt(_))));
    let whole = WholeLeaf {
        bits: 512,
        start: vec![0; 64],
        ..valid_whole()
    };
    assert!(rebuild_of(whole).is_ok());
}

#[test]
fn a_leaf_without_entries_is_corrupt() {
    let whole = WholeLeaf {
        entries: Vec::new(),
        ..valid_whole()
    };
    assert!(matches!(rebuild_of(whole), Err(StorageError::Corrupt(_))));
}

#[test]
fn a_leaf_whose_first_quantum_is_not_zero_is_corrupt() {
    let whole = WholeLeaf {
        entries: WholeLeaf::pack(false, &[Layout::PLAIN.word(5, 0, 0, 0)]),
        ..valid_whole()
    };
    assert!(matches!(rebuild_of(whole), Err(StorageError::Corrupt(_))));
}

#[test]
fn a_leaf_whose_tails_do_not_match_its_runs_is_corrupt() {
    let l = Layout::PLAIN;
    let run = vec![l.word(0, 0, 0, 0), l.word(0, RUN, 0, 1)];
    let whole = WholeLeaf {
        entries: WholeLeaf::pack(false, &run),
        tails: Vec::new(),
        ..valid_whole()
    };
    assert!(matches!(rebuild_of(whole), Err(StorageError::Corrupt(_))));
    let whole = WholeLeaf {
        entries: WholeLeaf::pack(false, &run),
        tails: vec![vec![0, 0, 1], vec![0, 0, 2]],
        ..valid_whole()
    };
    assert!(matches!(rebuild_of(whole), Err(StorageError::Corrupt(_))));
    let whole = WholeLeaf {
        entries: WholeLeaf::pack(false, &run),
        tails: vec![vec![0, 0, 1]],
        ..valid_whole()
    };
    assert!(rebuild_of(whole).is_ok());
}
