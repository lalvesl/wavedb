//! Pointing pages, groups starting, and groups merging.

use super::*;

#[test]
fn a_page_in_its_groups_reach_is_pointed_in_place() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1, 2]);
    let before = leaf.all_groups();
    assert_eq!(leaf.point(1, Some((1500, 8))), Some(Pointed::InPlace));
    assert_eq!(leaf.all_groups(), before);
    assert_eq!(leaf.page(1), Some((1500, 8)));
    assert_eq!(leaf.page(0), Some((1000, 1)));
    assert_eq!(leaf.page(2), Some((1020, 1)));
}

#[test]
fn pointing_keeps_the_quantum_flags_and_count() {
    let layout = Layout::COUNTED;
    let mut leaf = leaf_of(layout, &[10, 20, 30]);
    let w = leaf.entry(1);
    leaf.set_entry(1, layout.with_count(layout.with_flags(w, PENDING), 77));
    leaf.point(1, Some((1_000_000_000, 4))).unwrap();
    assert_eq!(leaf.q(1), 20);
    assert_eq!(leaf.flags(1), PENDING);
    assert_eq!(layout.count(leaf.entry(1)), 77);
    assert_eq!(leaf.page(1), Some((1_000_000_000, 4)));
}

#[test]
fn a_hole_is_pointed_in_place_and_decodes_to_nothing() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1]);
    assert_eq!(leaf.point(0, None), Some(Pointed::InPlace));
    assert_eq!(leaf.page(0), None);
    assert_eq!(leaf.page(1), Some((1010, 1)));
    assert_eq!(leaf.groups(), 1);
}

#[test]
fn a_page_out_of_its_group_s_reach_starts_a_group_of_its_own() {
    for layout in LAYOUTS {
        let mut leaf = leaf_of(layout, &[0, 1, 2, 3, 4]);
        let old: Vec<Page> = (0..5).map(|i| leaf.page(i)).collect();
        assert_eq!(
            leaf.point(2, Some((1_000_000_000, 4))),
            Some(Pointed::Regrouped)
        );
        assert_eq!(leaf.groups(), 3);
        assert_eq!(leaf.group(1).first, 2);
        assert_eq!(leaf.group(1).base_block, 1_000_000_000);
        assert_eq!(leaf.group(2).first, 3);
        assert_eq!(leaf.group(2).base_block, 1000);
        for i in [0, 1, 3, 4] {
            assert_eq!(leaf.page(i), old[i], "entry {i}");
        }
        assert_eq!(leaf.page(2), Some((1_000_000_000, 4)));
    }
}

#[test]
fn a_page_out_of_reach_at_the_last_entry_needs_no_group_after_it() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1, 2]);
    assert_eq!(leaf.point(2, Some((1 << 35, 2))), Some(Pointed::Regrouped));
    assert_eq!(leaf.groups(), 2);
    assert_eq!(leaf.page(2), Some((1 << 35, 2)));
    assert_eq!(leaf.page(1), Some((1010, 1)));
}

#[test]
fn a_page_out_of_reach_at_the_first_entry_replaces_the_first_group() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1, 2]);
    assert_eq!(leaf.point(0, Some((1 << 35, 2))), Some(Pointed::Regrouped));
    assert_eq!(leaf.groups(), 2);
    assert_eq!(leaf.group(0).first, 0);
    assert_eq!(leaf.group(1).first, 1);
    assert_eq!(leaf.page(0), Some((1 << 35, 2)));
    assert_eq!(leaf.page(1), Some((1010, 1)));
    assert_eq!(leaf.page(2), Some((1020, 1)));
}

#[test]
fn a_page_of_a_larger_size_unit_gets_a_group_of_that_unit() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1, 2]);
    assert_eq!(leaf.point(1, Some((1010, 34))), Some(Pointed::Regrouped));
    assert_eq!(leaf.page(1), Some((1010, 34)));
    assert_eq!(leaf.page(0), Some((1000, 1)));
    assert_eq!(leaf.page(2), Some((1020, 1)));
    assert!((0..leaf.groups()).any(|g| leaf.group(g).shape.size_factor() == 2));
}

#[test]
fn a_page_no_group_can_name_is_refused_and_changes_nothing() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1, 2]);
    let before = leaf.clone();
    assert_eq!(leaf.point(1, Some((1 << 43, 1))), None);
    assert_eq!(leaf, before);
    assert_eq!(leaf.point(1, Some((5000, 32 * 300))), None);
    assert_eq!(leaf, before);
}

#[test]
fn pointing_a_page_back_within_reach_merges_the_groups_again() {
    for layout in LAYOUTS {
        let mut leaf = leaf_of(layout, &[0, 1, 2, 3]);
        let old: Vec<Page> = (0..4).map(|i| leaf.page(i)).collect();
        leaf.point(1, Some((1_000_000_000, 4))).unwrap();
        let split = leaf.groups();
        assert_eq!(split, 3);
        assert_eq!(leaf.point(1, old[1]), Some(Pointed::Regrouped));
        assert!(leaf.groups() < split, "groups {}", leaf.groups());
        assert_eq!(leaf.groups(), 1);
        for (i, page) in old.iter().enumerate() {
            assert_eq!(leaf.page(i), *page, "entry {i}");
        }
    }
}

#[test]
fn a_far_page_between_far_pages_of_one_base_merges_with_them() {
    let layout = Layout::PLAIN;
    let mut leaf = leaf_of(layout, &[0, 1, 2]);
    leaf.point(0, Some((1 << 30, 1))).unwrap();
    leaf.point(2, Some((1 << 30, 1))).unwrap();
    assert_eq!(leaf.page(1), Some((1010, 1)));
    leaf.point(1, Some(((1 << 30) + 5, 1))).unwrap();
    assert_eq!(leaf.groups(), 1);
    assert_eq!(leaf.page(0), Some((1 << 30, 1)));
    assert_eq!(leaf.page(1), Some(((1 << 30) + 5, 1)));
    assert_eq!(leaf.page(2), Some((1 << 30, 1)));
}

fn two_groups(
    a: Shape,
    b: Shape,
    base_b: u64,
    pages: [(u64, u64); 2],
) -> LeafNode {
    let layout = Layout::PLAIN;
    let ga = Group {
        first: 0,
        base_block: 100,
        shape: a,
    };
    let gb = Group {
        first: 1,
        base_block: base_b,
        shape: b,
    };
    let words = [
        layout.word(
            0,
            0,
            0,
            ga.encode(layout, pages[0].0, pages[0].1).unwrap(),
        ),
        layout.word(
            1,
            0,
            0,
            gb.encode(layout, pages[1].0, pages[1].1).unwrap(),
        ),
    ];
    LeafNode::new(layout, 0, &Wide::small(0, 0), &[ga, gb], &words, &[])
}

#[test]
fn two_groups_one_base_reaches_merge_into_one() {
    let mut leaf =
        two_groups(Shape::DISK, Shape::DISK, 300, [(110, 4), (310, 2)]);
    assert!(leaf.merge(0));
    assert_eq!(leaf.groups(), 1);
    assert_eq!(leaf.group(0).base_block, 110);
    assert_eq!(leaf.page(0), Some((110, 4)));
    assert_eq!(leaf.page(1), Some((310, 2)));
}

#[test]
fn a_merge_takes_the_larger_size_unit_of_the_two() {
    let big = Shape::DISK.sized_for(64).unwrap();
    let mut leaf = two_groups(Shape::DISK, big, 300, [(110, 4), (310, 4)]);
    assert!(leaf.merge(0));
    assert_eq!(leaf.group(0).shape.size_factor(), 2);
    assert_eq!(leaf.page(0), Some((110, 4)));
    assert_eq!(leaf.page(1), Some((310, 4)));
}

#[test]
fn groups_of_different_size_bits_do_not_merge() {
    let mut leaf =
        two_groups(Shape::DISK, Shape::REMOTE, 300, [(110, 4), (310, 2)]);
    let before = leaf.clone();
    assert!(!leaf.merge(0));
    assert_eq!(leaf, before);
}

#[test]
fn groups_of_different_address_factors_do_not_merge() {
    let a = Shape::new(5, 1, 1).unwrap();
    let b = Shape::new(5, 2, 1).unwrap();
    let mut leaf = two_groups(a, b, 300, [(110, 4), (310, 2)]);
    assert!(!leaf.merge(0));
    assert_eq!(leaf.groups(), 2);
}

#[test]
fn groups_no_one_base_reaches_do_not_merge() {
    let mut leaf =
        two_groups(Shape::DISK, Shape::DISK, 100_000, [(110, 4), (100_010, 2)]);
    let before = leaf.clone();
    assert!(!leaf.merge(0));
    assert_eq!(leaf, before);
}

#[test]
fn the_last_group_has_no_next_to_merge_with() {
    let mut leaf =
        two_groups(Shape::DISK, Shape::DISK, 300, [(110, 4), (310, 2)]);
    assert!(!leaf.merge(1));
    assert!(!leaf.merge(5));
    assert_eq!(leaf.groups(), 2);
}

#[test]
fn a_merge_keeps_holes_as_holes() {
    let layout = Layout::PLAIN;
    let ga = Group {
        first: 0,
        base_block: 100,
        shape: Shape::DISK,
    };
    let gb = Group {
        first: 2,
        base_block: 300,
        shape: Shape::DISK,
    };
    let words = [
        layout.word(0, 0, 0, ga.encode(layout, 100, 1).unwrap()),
        layout.word(1, 0, 0, ga.hole(layout)),
        layout.word(2, 0, 0, gb.hole(layout)),
        layout.word(3, 0, 0, gb.encode(layout, 305, 1).unwrap()),
    ];
    let mut leaf =
        LeafNode::new(layout, 0, &Wide::small(0, 0), &[ga, gb], &words, &[]);
    assert!(leaf.merge(0));
    assert_eq!(leaf.page(0), Some((100, 1)));
    assert_eq!(leaf.page(1), None);
    assert_eq!(leaf.page(2), None);
    assert_eq!(leaf.page(3), Some((305, 1)));
}

#[test]
fn removing_a_groups_only_entry_drops_the_group() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1, 2]);
    leaf.point(1, Some((1 << 33, 1))).unwrap();
    assert_eq!(leaf.groups(), 3);
    leaf.remove_entry(1);
    assert_eq!(leaf.groups(), 2);
    assert_eq!(leaf.group(1).first, 1);
    assert_eq!(leaf.page(0), Some((1000, 1)));
    assert_eq!(leaf.page(1), Some((1020, 1)));
}

#[test]
fn removing_the_first_entries_of_the_first_group_keeps_the_rest_decoding() {
    let mut leaf = leaf_of(Layout::PLAIN, &[0, 1, 2]);
    leaf.point(0, Some((1 << 33, 1))).unwrap();
    leaf.remove_entry(0);
    assert_eq!(leaf.group(0).first, 0);
    assert_eq!(leaf.page(0), Some((1010, 1)));
    assert_eq!(leaf.page(1), Some((1020, 1)));
}

#[test]
fn a_run_s_later_page_keeps_its_first_key_in_entry_order() {
    let layout = Layout::PLAIN;
    let mut leaf = leaf_of(layout, &[5]);
    leaf.insert_entry(1, layout.word(5, RUN, 0, 0), Some(b"second"));
    leaf.insert_entry(1, layout.word(5, RUN, 0, 0), Some(b"first"));
    assert_eq!(leaf.tails().collect::<Vec<_>>(), [&b"first"[..], b"second"]);
    assert_eq!(leaf.tail(1), Some(&b"first"[..]));
    assert_eq!(leaf.tail(2), Some(&b"second"[..]));
    leaf.remove_entry(1);
    assert_eq!(leaf.tails().collect::<Vec<_>>(), [&b"second"[..]]);
    assert_eq!(leaf.tail(1), Some(&b"second"[..]));
}
