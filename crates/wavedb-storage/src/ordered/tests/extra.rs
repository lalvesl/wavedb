//! Colliding keys, carries, deep trees and corrupt records.

use super::super::leaf::Layout;
use super::super::{GroupRecord, WholeLeaf};
use super::records::{leaves_of, persisted_lane, rebuilt};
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

/// Keys of one 64-byte head cut short at a length drawn from a few, then
/// six random bytes: those at 64 collide, the others part earlier.
fn colliding_short(rng: &mut Rng, n: usize) -> Vec<Vec<u8>> {
    let head = [0xA5u8; 64];
    let lengths = [17, 20, 25, 30, 40, 64, 64, 64];
    (0..n)
        .map(|_| {
            let len = lengths[rng.below(lengths.len() as u64) as usize];
            let mut k = head[..len].to_vec();
            k.extend(rng.bytes(6));
            k
        })
        .collect()
}

/// Every leaf holds at most what a header may restate: its entries, its
/// block and its groups.
fn assert_leaves_bounded(ix: &PageIndex) {
    for (_, leaf, _) in ix.leaves() {
        assert!(leaf.len() <= MAX_LEAF_ENTRIES, "{} entries", leaf.len());
        assert!(leaf.bytes() <= MAX_LEAF_BYTES, "{} bytes", leaf.bytes());
        assert!(u8::try_from(leaf.groups()).is_ok(), "u8 groups");
    }
}

#[test]
fn a_long_run_splits_into_bounded_leaves_that_find_every_key() {
    for seed in 1..=12u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9) | 1);
        let keys = colliding_short(&mut rng, 900);
        let mut lane = Lane::new(Shape::DISK, 4, 1);
        lane.run(&keys, 300);
        lane.ix.split_long();
        lane.verify();
        assert_leaves_bounded(&lane.ix);
    }
}

/// A lane over 600 keys of one 64-byte head, the leaf holding their run cut
/// in the middle of it: the second leaf begins at one of the run's pages.
fn lane_with_split_run() -> Lane {
    let mut rng = Rng(67);
    let keys = colliding(&mut rng, 600);
    let mut lane = Lane::new(Shape::DISK, 8, 2);
    lane.run(&keys, 0);
    let (at, m) = lane
        .ix
        .leaves()
        .find_map(|(at, leaf, _)| {
            let runs: Vec<usize> = (0..leaf.len())
                .filter(|&i| leaf.flags(i) & RUN != 0)
                .collect();
            (runs.len() >= 8).then(|| (at, runs[runs.len() / 2]))
        })
        .expect("a leaf holds a run");
    lane.ix.split(at, m);
    lane.verify();
    lane
}

#[test]
fn keys_before_at_and_past_a_second_leafs_first_tail_route_to_their_leaf() {
    let lane = lane_with_split_run();
    let leaves: Vec<(Slot, Option<Vec<u8>>)> = lane
        .ix
        .leaves()
        .map(|(at, leaf, _)| (at, leaf.first_tail().map(<[u8]>::to_vec)))
        .collect();
    let second = leaves
        .iter()
        .position(|(_, tail)| tail.is_some())
        .expect("a leaf begins inside the run");
    assert!(second > 0, "a leaf of the run comes before it");
    let second_at = leaves[second].0;
    let tail = leaves[second].1.clone().unwrap();
    let first_at = leaves[second - 1].0;
    let leaf_of = |key: &[u8]| match lane.ix.find(key) {
        Found::Page { at, .. } => at.with_entry(0),
        other => panic!("a key of the run has a page: {other:?}"),
    };
    let mut stored: Vec<&Vec<u8>> = lane.pages.values().flatten().collect();
    stored.sort_by(|a, b| cmp_padded(a, b));
    let i = stored
        .iter()
        .position(|k| **k == tail)
        .expect("a tail is a key");
    assert_eq!(leaf_of(stored[i - 1]), first_at, "the key before the tail");
    assert_eq!(leaf_of(&tail), second_at, "the tail itself");
    assert_eq!(leaf_of(stored[i + 1]), second_at, "the key after the tail");
    // Keys no page holds: below the tail within its quantum, and past it.
    let mut below = tail[..64].to_vec();
    below.extend([0; 6]);
    assert_eq!(leaf_of(&below), first_at, "a key just below the tail");
    let mut above = tail;
    above.extend([0xFF; 4]);
    assert_eq!(leaf_of(&above), second_at, "a key just past the tail");
}

#[test]
fn a_run_split_in_two_leaves_rebuilds_from_its_headers_and_routes_alike() {
    let mut lane = lane_with_split_run();
    lane.ix.record_all();
    let (records, _) = lane.ix.drain(usize::MAX);
    let again = rebuilt(&[(lane.ix.leaf_count(), records)], lane.ix.seed());
    assert_eq!(leaves_of(&again), leaves_of(&lane.ix));
    check(&again);
    assert!(again.leaves().any(|(_, l, _)| l.first_tail().is_some()));
    for key in lane.pages.values().flatten() {
        assert_eq!(again.find(key), lane.ix.find(key));
    }
}
