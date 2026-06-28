//! Leaves as built, residues, and searches.

use super::*;

#[test]
fn a_leaf_as_built_reads_back_its_groups_entries_and_tails() {
    for layout in LAYOUTS {
        let g0 = Group {
            first: 0,
            base_block: 10,
            shape: Shape::DISK,
        };
        let g1 = Group {
            first: 2,
            base_block: 5000,
            shape: Shape::REMOTE,
        };
        let run = RUN;
        let words = [
            layout.word(0, 0, 3, g0.encode(layout, 12, 4).unwrap()),
            layout.word(5, run, 4, g0.encode(layout, 20, 1).unwrap()),
            layout.word(
                5,
                run | PENDING,
                5,
                g1.encode(layout, 5100, 64).unwrap(),
            ),
            layout.word(9, EVICTED, 6, g1.hole(layout)),
        ];
        let tails = vec![b"abc".to_vec(), Vec::new()];
        let leaf = LeafNode::new(
            layout,
            0x1234_5678_9ABC_DEF0,
            &Wide::small(0, 0),
            &[g0, g1],
            &words,
            &tails,
        );
        assert_eq!(leaf.word(), 0x1234_5678_9ABC_DEF0);
        assert_eq!(leaf.layout(), layout);
        assert_eq!(leaf.all_groups(), vec![g0, g1]);
        assert_eq!(leaf.all_entries(), words);
        assert_eq!(leaf.page(0), Some((12, 4)));
        assert_eq!(leaf.page(1), Some((20, 1)));
        assert_eq!(leaf.page(2), Some((5100, 64)));
        assert_eq!(leaf.page(3), None);
        assert_eq!(leaf.tail(0), None);
        assert_eq!(leaf.tail(1), Some(&b"abc"[..]));
        assert_eq!(leaf.tail(2), Some(&b""[..]));
        assert_eq!(leaf.tail(3), None);
        assert!(leaf.ram_bytes() > 0);
    }
}

#[test]
fn a_residue_of_any_width_round_trips_through_the_block() {
    for layout in LAYOUTS {
        for width in [0, 1, 37, 38, 39, 64, 100, 512] {
            let r = residue(width, 0);
            let g = Group {
                first: 0,
                base_block: 0,
                shape: Shape::DISK,
            };
            let leaf = LeafNode::new(layout, 7, &r, &[g], &[], &[]);
            assert_eq!(leaf.width(), width);
            assert_eq!(leaf.word(), 7);
            assert_eq!(leaf.residue(), r, "width {width}");
        }
    }
}

#[test]
fn a_residue_of_any_width_takes_its_bytes_ahead_of_the_groups() {
    let g = Group {
        first: 0,
        base_block: 77,
        shape: Shape::DISK,
    };
    let none = LeafNode::new(Layout::PLAIN, 0, &residue(0, 0), &[g], &[], &[]);
    assert_eq!(none.bytes(), GROUP_BYTES);
    for width in [1, 8, 9, 37, 38, 39, 40, 64, 65, 100, 512] {
        let r = residue(width, 0);
        let leaf = LeafNode::new(Layout::PLAIN, 0, &r, &[g], &[], &[]);
        let bytes = width.div_ceil(8);
        assert_eq!(leaf.width(), width);
        assert_eq!(leaf.bytes(), bytes + GROUP_BYTES, "width {width}");
        assert_eq!(leaf.ram_bytes() - none.ram_bytes(), bytes as u64);
        assert_eq!(leaf.group(0), g, "width {width}");
        assert_eq!(leaf.residue(), r, "width {width}");
    }
}

#[test]
fn a_leaf_is_16_bytes_in_its_parent() {
    assert_eq!(size_of::<LeafNode>(), 16);
}

#[test]
fn a_word_of_every_bit_set_reads_back_and_gives_its_top_bits_as_its_value() {
    let g = Group {
        first: 0,
        base_block: 0,
        shape: Shape::DISK,
    };
    let leaf = LeafNode::new(
        Layout::PLAIN,
        u64::MAX,
        &residue(100, 0),
        &[g],
        &[],
        &[],
    );
    assert_eq!(leaf.word(), u64::MAX);
    for cons in 0..=64u32 {
        let want = if cons == 0 {
            0
        } else {
            u64::MAX >> (64 - cons)
        };
        assert_eq!(leaf.value(cons as usize), want, "cons {cons}");
    }
}

#[test]
fn a_new_position_changes_word_width_and_residue_only() {
    let widths = [0, 1, 37, 38, 39, 64, 100, 512];
    for layout in LAYOUTS {
        for from in widths {
            for to in widths {
                let g0 = Group {
                    first: 0,
                    base_block: 40,
                    shape: Shape::DISK,
                };
                let g1 = Group {
                    first: 1,
                    base_block: 900_000,
                    shape: Shape::DISK,
                };
                let words = [
                    layout.word(1, 0, 8, g0.encode(layout, 41, 2).unwrap()),
                    layout.word(
                        2,
                        RUN,
                        9,
                        g1.encode(layout, 900_001, 3).unwrap(),
                    ),
                    layout.word(3, RUN | PENDING, 10, g1.hole(layout)),
                ];
                let tails = vec![b"xy".to_vec(), b"longer tail".to_vec()];
                let mut leaf = LeafNode::new(
                    layout,
                    1,
                    &residue(from, 0),
                    &[g0, g1],
                    &words,
                    &tails,
                );
                let pages: Vec<Page> = (0..3).map(|i| leaf.page(i)).collect();
                let r = residue(to, 9);
                leaf.set_position(0xBEEF_0000_0000_0000, &r);
                let ctx = format!("{from} -> {to}");
                assert_eq!(leaf.word(), 0xBEEF_0000_0000_0000, "{ctx}");
                assert_eq!(leaf.width(), to, "{ctx}");
                assert_eq!(leaf.residue(), r, "{ctx}");
                assert_eq!(leaf.all_entries(), words, "{ctx}");
                assert_eq!(leaf.all_groups(), vec![g0, g1], "{ctx}");
                assert_eq!(
                    leaf.tails().collect::<Vec<_>>(),
                    [&b"xy"[..], b"longer tail"],
                    "{ctx}"
                );
                assert_eq!(
                    (0..3).map(|i| leaf.page(i)).collect::<Vec<_>>(),
                    pages,
                    "{ctx}"
                );
            }
        }
    }
}

#[test]
fn a_leaf_edited_after_a_wide_residue_keeps_it() {
    let mut leaf = leaf_of(Layout::PLAIN, &[1, 2, 3]);
    leaf.set_position(5, &residue(100, 0));
    leaf.insert_entry(1, Layout::PLAIN.word(9, 0, 0, 0), None);
    leaf.remove_entry(0);
    assert_eq!(leaf.residue(), residue(100, 0));
    assert_eq!(leaf.len(), 3);
    assert_eq!(leaf.q(0), 9);
}

#[test]
fn a_search_finds_the_last_entry_at_or_before_a_quantum() {
    for layout in LAYOUTS {
        let leaf = leaf_of(layout, &[3, 7, 7, 20]);
        assert_eq!(leaf.search(0), 0);
        assert_eq!(leaf.search(2), 0);
        assert_eq!(leaf.search(3), 0);
        assert_eq!(leaf.search(6), 0);
        assert_eq!(leaf.search(7), 2);
        assert_eq!(leaf.search(19), 2);
        assert_eq!(leaf.search(20), 3);
        assert_eq!(leaf.search(u16::MAX), 3);
    }
}

#[test]
fn a_search_agrees_with_a_scan_of_the_quanta() {
    let mut rng = Rng(5);
    let mut qs: Vec<u16> = (0..40).map(|_| rng.below(500) as u16).collect();
    qs.sort_unstable();
    let leaf = leaf_of(Layout::COUNTED, &qs);
    for d in 0..=520u16 {
        let want = qs.iter().rposition(|&q| q <= d).unwrap_or(0);
        assert_eq!(leaf.search(d), want, "d {d}");
    }
}

#[test]
fn a_search_of_an_empty_leaf_is_zero() {
    assert_eq!(empty(Layout::PLAIN, 0).search(100), 0);
}
