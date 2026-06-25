//! The index rebuilt from its headers, and what each header records.

use super::*;

/// A leaf as the tests compare it: start, resolution, groups, entries,
/// runs' first keys.
type Seen = (
    Vec<u8>,
    usize,
    Vec<super::super::leaf::Group>,
    Vec<u64>,
    Vec<Vec<u8>>,
);

/// The leaves of `ix`, comparable.
pub(super) fn leaves_of(ix: &PageIndex) -> Vec<Seen> {
    ix.leaves()
        .map(|(_, leaf, place)| {
            (
                place.start.trimmed(),
                place.bits,
                leaf.all_groups(),
                leaf.all_entries(),
                leaf.tails().map(<[u8]>::to_vec).collect(),
            )
        })
        .collect()
}

/// Rebuild from `headers`, newest last, as a reopen would read them back.
pub(super) fn rebuilt(
    headers: &[(usize, Vec<LeafRecord>)],
    seed: Shape,
) -> PageIndex {
    let (live, _) = headers.last().unwrap();
    let mut rebuild = Rebuild::new(*live as u32);
    for (_, records) in headers.iter().rev() {
        if rebuild.is_done() {
            break;
        }
        rebuild.take(records).unwrap();
    }
    rebuild.finish(seed).unwrap()
}

/// A lane whose changes go into a header every `every` inserts, `room`
/// bytes a header; what does not fit waits for the next. Returns the index
/// rebuilt from the headers, once it equals the lane's.
pub(super) fn persisted_lane(
    mut lane: Lane,
    keys: &[Vec<u8>],
    every: usize,
    room: usize,
) -> PageIndex {
    let seed = lane.ix.seed();
    let mut headers = Vec::new();
    for (n, key) in keys.iter().enumerate() {
        lane.insert(key.clone());
        if n % every == 0 {
            lane.ix.split_long();
            let (records, _) = lane.ix.drain(room);
            headers.push((lane.ix.leaf_count(), records));
        }
    }
    for key in keys.iter().step_by(3) {
        lane.remove(key);
    }
    lane.ix.split_long();
    while lane.ix.has_unrecorded() {
        // A header grows to hold one record, however small its room.
        let mut room = room;
        let records = loop {
            let (records, _) = lane.ix.drain(room);
            if !records.is_empty() {
                break records;
            }
            room = room.saturating_mul(2);
        };
        headers.push((lane.ix.leaf_count(), records));
    }
    let again = rebuilt(&headers, seed);
    assert_eq!(leaves_of(&again), leaves_of(&lane.ix));
    lane.verify();
    check(&again);
    again
}

#[test]
fn a_rebuild_from_every_header_is_the_index() {
    let mut rng = Rng(23);
    let keys = time_keys(&mut rng, 3000);
    persisted_lane(Lane::new(shape(15), 16, 3), &keys, 7, usize::MAX);
    let keys: Vec<_> = (0..3000).map(|_| rng.bytes(16)).collect();
    persisted_lane(Lane::new(Shape::DISK, 16, 3), &keys, 5, usize::MAX);
}

/// A counted lane keeps every page's count through its reshapes and through
/// a rebuild from its headers — a list's length and its skips are sums of
/// them.
#[test]
fn a_counted_lane_keeps_its_counts_through_a_rebuild() {
    let mut rng = Rng(37);
    let keys = time_keys(&mut rng, 3000);
    let mut lane = Lane::counted(shape(12), 16, 3);
    lane.run(&keys, 1000);
    let lane = Lane::counted(shape(12), 16, 3);
    persisted_lane(lane, &keys, 7, usize::MAX);
    let keys: Vec<_> = (0..2000).map(|_| rng.bytes(16)).collect();
    let mut lane = Lane::counted(Shape::DISK, 12, 2);
    lane.run(&keys, 700);
    let lane = Lane::counted(Shape::DISK, 16, 3);
    let again = persisted_lane(lane, &keys, 3, 600);
    assert!(again.is_counted());
    assert!(again.pages().all(|(at, _)| again.count_at(at).is_some()));
}

#[test]
fn what_a_header_has_no_room_for_waits_for_the_next() {
    let mut rng = Rng(29);
    let keys: Vec<_> = (0..2000).map(|_| rng.bytes(16)).collect();
    // A room of about two whole leaves: most changes wait.
    let lane = Lane::new(Shape::DISK, 16, 3);
    persisted_lane(lane, &keys, 3, 600);
}

#[test]
fn a_rewrite_in_place_is_recorded_as_an_entries_record() {
    let mut ix = PageIndex::new(Shape::DISK);
    let at = ix.place(&[0, 0, 0, 0, 0, 0, 0, 1], page(10)).unwrap();
    let (first, _) = ix.drain(usize::MAX);
    assert!(matches!(first[..], [LeafRecord::Whole(_)]));
    let moved = Placed {
        address: 11,
        blocks: 1,
        flags: super::super::PENDING,
    };
    ix.retarget(at, moved).unwrap();
    let (second, _) = ix.drain(usize::MAX);
    assert!(
        matches!(&second[..], [LeafRecord::Entries { entries, .. }] if entries.len() == 1),
        "{second:?}"
    );
    assert!(!ix.has_unrecorded());
    let again = rebuilt(&[(1, first), (1, second)], ix.seed());
    assert_eq!(leaves_of(&again), leaves_of(&ix));
    assert_eq!(
        ix.find(&[0, 0, 0, 0, 0, 0, 0, 1]),
        again.find(&[0, 0, 0, 0, 0, 0, 0, 1])
    );
}

/// A cut within the group leaves the leaf's shape as it was: a header names
/// the new entry alone, and a rebuild puts it among the leaf's.
#[test]
fn a_cut_within_the_group_is_recorded_as_its_new_entry() {
    let mut ix = PageIndex::new(Shape::DISK);
    let key = |b: u8| [b, 0];
    let at = ix.place(&key(1), page(10)).unwrap();
    let (first, _) = ix.drain(usize::MAX);
    let cut = Cut {
        first: &key(1),
        left_last: &key(1),
        right_first: &key(9),
        last: &key(9),
    };
    assert!(matches!(ix.cut(at, &cut, page(11)), CutOutcome::Cut(_)));
    let (second, _) = ix.drain(usize::MAX);
    assert!(
        matches!(&second[..], [LeafRecord::Entries { entries, .. }] if entries.len() == 1),
        "{second:?}"
    );
    let again = rebuilt(&[(1, first), (1, second)], ix.seed());
    assert_eq!(leaves_of(&again), leaves_of(&ix));
    check(&again);
}

#[test]
fn a_leaf_gone_is_recorded_gone() {
    let mut ix = PageIndex::new(Shape::DISK);
    let at = ix.place(&[0, 0, 0, 0, 0, 0, 0, 1], page(10)).unwrap();
    let (first, _) = ix.drain(usize::MAX);
    ix.remove(at).unwrap();
    let (second, _) = ix.drain(usize::MAX);
    assert!(matches!(second[..], [LeafRecord::Gone { .. }]));
    let again = rebuilt(&[(1, first), (0, second)], ix.seed());
    assert_eq!(again.leaf_count(), 0);
}

#[test]
fn a_long_leaf_splits_and_every_key_stays_findable() {
    let mut rng = Rng(31);
    let keys = time_keys(&mut rng, 6000);
    // Pages of four keys: well past a leaf's entries.
    let mut lane = Lane::new(Shape::DISK, 4, 1);
    for key in &keys {
        lane.insert(key.clone());
    }
    lane.ix.split_long();
    assert!(
        lane.ix
            .leaves()
            .all(|(_, leaf, _)| leaf.len() <= MAX_LEAF_ENTRIES)
    );
    lane.verify();
}

#[test]
fn a_canonical_size_is_whole_units_of_the_index_rule() {
    let ix = PageIndex::new(shape(4));
    assert_eq!(ix.canonical(5), 5);
    assert_eq!(ix.canonical(16), 16);
    // Past 16 blocks the unit grows: 17 takes units of two.
    assert_eq!(ix.canonical(17), 18);
    assert_eq!(ix.canonical(33), 33);
    assert_eq!(ix.canonical(35), 36);
    let mut ix = PageIndex::new(shape(4));
    let blocks = ix.canonical(35);
    let placed = Placed {
        address: 1000,
        blocks,
        flags: 0,
    };
    let at = ix.place(&[1, 2, 3], placed).unwrap();
    assert_eq!(ix.page_at(at), Some(placed));
}
