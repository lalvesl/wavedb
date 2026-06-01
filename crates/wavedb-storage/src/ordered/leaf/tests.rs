//! The leaf against a model: a vector of what each entry should say.

use super::super::bits::Wide;
use super::*;

const LAYOUTS: [Layout; 2] = [Layout::PLAIN, Layout::COUNTED];

/// xorshift64: deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

type Page = Option<(u64, u64)>;

/// What one entry should say.
#[derive(Clone, Debug)]
struct Ent {
    q: u16,
    flags: u8,
    count: u16,
    page: Page,
    tail: Option<Vec<u8>>,
}

fn residue(width: usize, salt: u8) -> Wide {
    let key: Vec<u8> = (0..80u8)
        .map(|i| i.wrapping_mul(37).wrapping_add(11 + salt))
        .collect();
    Wide::of(&key, 3, width)
}

fn empty(layout: Layout, base_block: u64) -> LeafNode {
    let g = Group {
        first: 0,
        base_block,
        shape: Shape::DISK,
    };
    LeafNode::new(layout, 0, &Wide::small(0, 0), &[g], &[], &[])
}

/// A leaf of entries of quanta `qs`, one group at `base`, entry `i` at
/// block `base + 10 i`, one block each.
fn leaf_of(layout: Layout, qs: &[u16]) -> LeafNode {
    let g = Group {
        first: 0,
        base_block: 1000,
        shape: Shape::DISK,
    };
    let words: Vec<u64> = qs
        .iter()
        .enumerate()
        .map(|(i, &q)| {
            let field = g.encode(layout, 1000 + 10 * i as u64, 1).unwrap();
            layout.word(q, 0, 0, field)
        })
        .collect();
    LeafNode::new(layout, 0, &Wide::small(0, 0), &[g], &words, &[])
}

fn check(leaf: &LeafNode, model: &[Ent], what: &str) {
    let layout = leaf.layout();
    assert_eq!(leaf.len(), model.len(), "{what}: len");
    for (i, e) in model.iter().enumerate() {
        assert_eq!(leaf.q(i), e.q, "{what}: q of {i}");
        assert_eq!(leaf.flags(i), e.flags, "{what}: flags of {i}");
        assert_eq!(
            layout.count(leaf.entry(i)),
            if layout.counted() { e.count } else { 0 },
            "{what}: count of {i}"
        );
        assert_eq!(leaf.page(i), e.page, "{what}: page of {i}");
        assert_eq!(leaf.tail(i), e.tail.as_deref(), "{what}: tail of {i}");
    }
    let tails: Vec<&[u8]> =
        model.iter().filter_map(|e| e.tail.as_deref()).collect();
    assert_eq!(leaf.tails().collect::<Vec<_>>(), tails, "{what}: tails");
    // Groups: first at 0, strictly increasing, none empty.
    assert!(leaf.groups() >= 1, "{what}: no group");
    assert_eq!(leaf.group(0).first, 0, "{what}: first group");
    for g in 1..leaf.groups() {
        assert!(
            leaf.group(g - 1).first < leaf.group(g).first,
            "{what}: groups not increasing"
        );
    }
    if !model.is_empty() {
        for g in 0..leaf.groups() {
            let (first, end) =
                (usize::from(leaf.group(g).first), leaf.group_end(g));
            assert!(first < end, "{what}: group {g} empty");
            for i in first..end {
                assert_eq!(leaf.group_of(i), g, "{what}: group of {i}");
            }
        }
    }
}

fn random_page(rng: &mut Rng, base: u64) -> Page {
    let blocks = Shape::DISK.canonical(1 + rng.below(40));
    match rng.below(5) {
        0 => None,
        1 | 2 => Some((base + rng.below(200), blocks)),
        3 => Some((base + rng.below(60_000), blocks)),
        _ => Some((rng.below(1 << 40), blocks)),
    }
}

fn run_model(layout: Layout, seed: u64) {
    let base = 1000;
    let mut rng = Rng(seed);
    let mut leaf = empty(layout, base);
    let mut model: Vec<Ent> = Vec::new();
    for step in 0..600 {
        let what = format!("{layout:?} seed {seed} step {step}");
        let op = rng.below(10);
        if op < 4 && model.len() < 60 || model.is_empty() {
            let i = rng.below(model.len() as u64 + 1) as usize;
            let run = rng.below(4) == 0;
            let flags =
                if run { RUN } else { 0 } | (rng.below(3) as u8 & CALLER_FLAGS);
            let q = rng.below(1 << 16) as u16;
            let count = rng.below(4000) as u16;
            let tail = run.then(|| {
                (0..rng.below(9))
                    .map(|_| rng.next() as u8)
                    .collect::<Vec<u8>>()
            });
            let g = leaf.group(if i == 0 { 0 } else { leaf.group_of(i - 1) });
            let word = layout.word(q, flags, count, g.hole(layout));
            leaf.insert_entry(i, word, tail.as_deref());
            let page = random_page(&mut rng, base);
            if page.is_some() {
                assert!(leaf.point(i, page).is_some(), "{what}: point refused");
            }
            model.insert(
                i,
                Ent {
                    q,
                    flags,
                    count,
                    page,
                    tail,
                },
            );
        } else if op < 6 {
            let i = rng.below(model.len() as u64) as usize;
            leaf.remove_entry(i);
            model.remove(i);
        } else if op < 8 {
            let i = rng.below(model.len() as u64) as usize;
            let word = leaf.entry(i);
            let q = rng.below(1 << 16) as u16;
            let flags =
                (rng.below(4) as u8 & CALLER_FLAGS) | (model[i].flags & RUN);
            let count = rng.below(4000) as u16;
            let word = layout.with_count(
                layout.with_flags(layout.with_q(word, q), flags),
                count,
            );
            leaf.set_entry(i, word);
            model[i].q = q;
            model[i].flags = flags;
            model[i].count = count;
        } else {
            let i = rng.below(model.len() as u64) as usize;
            let page = random_page(&mut rng, base);
            assert!(leaf.point(i, page).is_some(), "{what}: point refused");
            model[i].page = page;
        }
        check(&leaf, &model, &what);
    }
}

#[test]
fn a_plain_leaf_follows_its_model_through_random_edits() {
    for seed in [1, 0x9E37_79B9_7F4A_7C15, 42, 7_777_777] {
        run_model(Layout::PLAIN, seed);
    }
}

#[test]
fn a_counted_leaf_follows_its_model_through_random_edits() {
    for seed in [3, 0xDEAD_BEEF_CAFE_F00D, 99, 123_456_789] {
        run_model(Layout::COUNTED, seed);
    }
}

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
            0x1234,
            &Wide::small(0, 0),
            &[g0, g1],
            &words,
            &tails,
        );
        assert_eq!(leaf.prefix(), 0x1234);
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
fn a_residue_round_trips_inline_and_in_the_block() {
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
            assert_eq!(leaf.prefix(), 7);
            assert_eq!(leaf.residue(), r, "width {width}");
        }
    }
}

#[test]
fn a_residue_wider_than_the_word_takes_bytes_ahead_of_the_groups() {
    let g = Group {
        first: 0,
        base_block: 77,
        shape: Shape::DISK,
    };
    let near = LeafNode::new(Layout::PLAIN, 0, &residue(38, 0), &[g], &[], &[]);
    let far = LeafNode::new(Layout::PLAIN, 0, &residue(39, 0), &[g], &[], &[]);
    assert_eq!(far.ram_bytes() - near.ram_bytes(), 5);
    assert_eq!(far.group(0), g);
    assert_eq!(near.group(0), g);
}

#[test]
fn a_new_position_changes_prefix_width_and_residue_only() {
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
                leaf.set_position(0xBEEF, &r);
                let ctx = format!("{from} -> {to}");
                assert_eq!(leaf.prefix(), 0xBEEF, "{ctx}");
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
