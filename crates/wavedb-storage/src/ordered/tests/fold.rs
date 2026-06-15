//! Groups: a page out of its group's reach starts one, pages side by side
//! merge, and scattered runs are named for the cleaner.

use super::*;

/// A key in quantum `n` of the coarsest quantization.
fn key(n: u8) -> [u8; 8] {
    (u64::from(n) << 48).to_be_bytes()
}

/// `n` pages of one leaf under `shape`, side by side from block 10, a
/// quantum each.
fn side_by_side(shape: Shape, n: u8) -> PageIndex {
    let mut ix = PageIndex::new(shape);
    let mut at = ix.place(&key(0), page(10)).unwrap();
    for n in 1..n {
        let cut = Cut {
            first: &key(n - 1),
            left_last: &key(n - 1),
            right_first: &key(n),
            last: &key(n),
        };
        let CutOutcome::Cut(right) = ix.cut(at, &cut, page(10 + u64::from(n)))
        else {
            panic!("distinct quanta cut");
        };
        at = right;
    }
    assert_eq!(ix.leaf_count(), 1);
    assert_eq!(ix.group_count(), 1);
    ix
}

/// Three pages, a window of 31 blocks.
fn three() -> PageIndex {
    side_by_side(shape(16), 3)
}

/// Twenty pages, a window of 255 blocks.
fn twenty() -> PageIndex {
    side_by_side(shape(13), 20)
}

fn rewrite(ix: &mut PageIndex, n: u8, address: u64) {
    let Found::Page { at, .. } = ix.find(&key(n)) else {
        panic!("a page");
    };
    ix.retarget(at, page(address)).unwrap();
    check(ix);
}

fn address_of(ix: &PageIndex, n: u8) -> u64 {
    match ix.find(&key(n)) {
        Found::Page { page, .. } => page.address,
        other => panic!("lost: {other:?}"),
    }
}

fn bases(ix: &PageIndex) -> Vec<u64> {
    ix.leaves()
        .flat_map(|(_, l, _)| l.all_groups())
        .map(|g| g.base_block)
        .collect()
}

#[test]
fn a_retarget_out_of_reach_adds_groups_not_leaves() {
    let mut ix = three();
    rewrite(&mut ix, 1, 900);
    assert_eq!(ix.leaf_count(), 1);
    assert_eq!(ix.group_count(), 3, "the page's own, and the one after");
    assert_eq!([0, 1, 2].map(|n| address_of(&ix, n)), [10, 900, 12]);
}

#[test]
fn a_retarget_back_within_reach_merges_the_groups() {
    let mut ix = three();
    rewrite(&mut ix, 1, 900);
    assert_eq!(ix.group_count(), 3);
    rewrite(&mut ix, 1, 11);
    assert_eq!(ix.group_count(), 1);
    assert_eq!(ix.leaf_count(), 1);
    assert_eq!([0, 1, 2].map(|n| address_of(&ix, n)), [10, 11, 12]);
}

#[test]
fn pages_rewritten_side_by_side_merge_into_one_group() {
    let mut ix = three();
    rewrite(&mut ix, 1, 900);
    assert_eq!(ix.group_count(), 3, "isolated between two");
    rewrite(&mut ix, 2, 901);
    assert_eq!(ix.group_count(), 2, "the second merges in");
    assert_eq!(bases(&ix), [10, 900]);
    assert_eq!([0, 1, 2].map(|n| address_of(&ix, n)), [10, 900, 901]);
}

#[test]
fn pages_far_apart_stay_in_groups_of_their_own() {
    let mut ix = three();
    rewrite(&mut ix, 1, 900);
    rewrite(&mut ix, 2, 2000);
    assert_eq!(ix.group_count(), 3);
    assert_eq!([0, 1, 2].map(|n| address_of(&ix, n)), [10, 900, 2000]);
}

#[test]
fn a_merge_is_recorded_as_the_leaf_whole() {
    let mut ix = three();
    ix.drain(usize::MAX);
    rewrite(&mut ix, 1, 900);
    rewrite(&mut ix, 2, 901);
    let (records, _) = ix.drain(usize::MAX);
    assert!(
        matches!(&records[..], [LeafRecord::Whole(w)] if w.groups.len() == 2)
    );
}

#[test]
fn scattered_groups_are_named_as_one_run_in_key_order() {
    let mut ix = three();
    rewrite(&mut ix, 1, 900);
    rewrite(&mut ix, 2, 2000);
    assert_eq!(ix.group_count(), 3);
    let runs = ix.scattered(128);
    // A page is named by its quantum's first key, 16 bits here.
    let want: Vec<Vec<u8>> = (0..3).map(|n| key(n)[..2].to_vec()).collect();
    assert_eq!(runs, std::slice::from_ref(&want));
    // A round moves two pages at most: the run stops short.
    assert_eq!(ix.scattered(2), [want[..2].to_vec()]);
}

#[test]
fn moved_side_by_side_a_run_becomes_one_group() {
    let mut ix = three();
    rewrite(&mut ix, 1, 900);
    rewrite(&mut ix, 2, 2000);
    for (n, address) in [(0, 5000), (1, 5001), (2, 5002)] {
        rewrite(&mut ix, n, address);
    }
    assert_eq!(ix.group_count(), 1);
    assert_eq!([0, 1, 2].map(|n| address_of(&ix, n)), [5000, 5001, 5002]);
    assert_eq!(ix.scattered(128), Vec::<Vec<Vec<u8>>>::new());
}

/// A page rewritten far away — a span over a cold page — cuts its group in
/// three, the two either side as large as before: the run takes them, or
/// it would never be one group again.
#[test]
fn a_page_isolated_between_two_large_groups_takes_them_with_it() {
    let mut ix = twenty();
    rewrite(&mut ix, 10, 5000);
    assert_eq!(ix.group_count(), 3);
    let runs = ix.scattered_runs(128);
    assert_eq!(runs.len(), 1);
    assert_eq!((runs[0].keys.len(), runs[0].groups), (20, 3));
    // Moved side by side, they merge back into one.
    for n in 0..20 {
        rewrite(&mut ix, n, 6000 + u64::from(n));
    }
    assert_eq!(ix.group_count(), 1);
    assert_eq!(ix.scattered(128), Vec::<Vec<Vec<u8>>>::new());
}

/// Two large groups side by side give back one group for every page moved:
/// not worth it.
#[test]
fn two_large_neighbouring_groups_are_not_scattered() {
    let mut ix = twenty();
    for n in 10..20 {
        rewrite(&mut ix, n, 5000 + u64::from(n));
    }
    assert_eq!(ix.group_count(), 2);
    assert_eq!(ix.scattered(128), Vec::<Vec<Vec<u8>>>::new());
}
