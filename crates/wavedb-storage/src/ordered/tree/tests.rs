//! Nodes and leaves as words, and the tree's routing by them.

use super::super::bits::{Bits, Wide};
use super::super::leaf::{Group, Layout, LeafNode, RUN, Shape};
use super::*;

const LAYOUT: Layout = Layout::PLAIN;

/// A leaf of entries of quanta `qs`, one block each.
fn leaf_of(qs: &[u16]) -> LeafNode {
    let g = Group {
        first: 0,
        base_block: 1000,
        shape: Shape::DISK,
    };
    let words: Vec<u64> = qs
        .iter()
        .enumerate()
        .map(|(i, &q)| {
            let field = g.encode(LAYOUT, 1000 + 10 * i as u64, 1).unwrap();
            LAYOUT.word(q, 0, 0, field)
        })
        .collect();
    LeafNode::new(LAYOUT, 0, &Wide::small(0, 0), &[g], &words, &[])
}

fn leaf(word: u64) -> LeafNode {
    LeafNode::new(LAYOUT, word, &Wide::small(0, 0), &[], &[], &[])
}

/// A leaf starting at `key`'s first `bits` bits, its entries at `qs`.
fn built(key: &[u8], bits: usize, qs: &[u16]) -> Built {
    Built::new(Bits::of(key, bits), bits, leaf_of(qs))
}

/// `head` and zeros, `len` bytes, with byte `at` set to `byte`.
fn key(head: &[u8], len: usize, at: usize, byte: u8) -> Vec<u8> {
    let mut k = head.to_vec();
    k.resize(len, 0);
    k[at] = byte;
    k
}

#[test]
fn a_node_and_a_leaf_are_16_bytes_in_their_parent() {
    assert_eq!(size_of::<Inner>(), 16);
    assert_eq!(size_of::<LeafNode>(), 16);
}

#[test]
fn a_window_of_any_width_up_to_64_reads_back_from_the_children() {
    for cons in 0..=64 {
        let over_leaves = Inner::over_leaves(u64::MAX, cons, vec![leaf(1)]);
        assert_eq!(over_leaves.cons(), cons, "leaves, {cons}");
        assert_eq!(over_leaves.prefix(), u64::MAX);
        let over_inners = Inner::over_inners(7, cons, vec![over_leaves]);
        assert_eq!(over_inners.cons(), cons, "inners, {cons}");
        assert_eq!(over_inners.prefix(), 7);
    }
}

#[test]
fn an_empty_node_still_has_its_window() {
    assert_eq!(Inner::over_leaves(0, 64, Vec::new()).cons(), 64);
    assert_eq!(Inner::over_inners(0, 33, Vec::new()).cons(), 33);
}

#[test]
fn a_node_emptied_by_take_keeps_its_window_and_prefix() {
    let mut node = Inner::over_leaves(9, 40, vec![leaf(1), leaf(2)]);
    let Either::Right(taken) = node.take() else {
        panic!("a node over leaves gave inners");
    };
    assert_eq!(taken.len(), 2);
    assert!(node.is_empty());
    assert_eq!((node.cons(), node.prefix()), (40, 9));
}

#[test]
fn a_window_survives_the_children_growing_and_shrinking() {
    let mut node = Inner::over_leaves(0, 64, Vec::new());
    for i in 0..200 {
        node.edit(|side| {
            if let Either::Right(leaves) = side {
                let _ = leaves.insert(0, leaf(i));
            }
        });
    }
    assert_eq!((node.len(), node.cons()), (200, 64));
    for _ in 0..200 {
        node.edit(|side| {
            if let Either::Right(leaves) = side {
                drop(leaves.remove(0));
            }
        });
    }
    assert_eq!((node.len(), node.cons()), (0, 64));
}

#[test]
fn a_leaf_has_the_top_bits_of_its_word_as_its_value() {
    let l = leaf(0xF000_0000_0000_0001);
    assert_eq!(l.value(0), 0);
    assert_eq!(l.value(4), 0xF);
    assert_eq!(l.value(63), 0xF000_0000_0000_0001 >> 1);
    assert_eq!(l.value(64), 0xF000_0000_0000_0001);
}

/// The leaf `tree` routes `k` to, `None` before every leaf.
fn route(tree: &Tree, k: &[u8]) -> Option<usize> {
    tree.locate(k).map(|s| usize::from(s.leaf))
}

#[test]
fn leaves_differing_only_past_64_bits_of_the_offset_route_by_their_residues() {
    // Sorted: a < c < b, all three one word in their first 64 bits.
    let a = key(&[0xAB; 8], 17, 16, 0);
    let c = key(&[0xAB; 8], 17, 16, 0x40);
    let b = key(&[0xAB; 8], 17, 12, 0x10);
    let tree = Tree::from_leaves(vec![
        built(&a, 136, &[0]),
        built(&c, 136, &[0]),
        built(&b, 136, &[0]),
    ]);
    assert_eq!(tree.root.cons(), 64);
    let words: Vec<u64> = match tree.root.children() {
        Either::Right(l) => l.iter().map(LeafNode::word).collect(),
        Either::Left(_) => panic!("inner nodes over three leaves"),
    };
    assert_eq!(words, vec![words[0]; 3]);
    assert_eq!(route(&tree, &a), Some(0));
    assert_eq!(route(&tree, &c), Some(1));
    assert_eq!(route(&tree, &b), Some(2));
    assert_eq!(route(&tree, &key(&[0xAB; 8], 17, 16, 0x20)), Some(0));
    assert_eq!(route(&tree, &key(&[0xAB; 8], 17, 16, 0xFF)), Some(1));
    assert_eq!(route(&tree, &key(&[0xAB; 8], 17, 12, 0x11)), Some(2));
    // Before the first, and after the last, off the tie.
    assert_eq!(route(&tree, &key(&[0xAA; 8], 17, 16, 0xFF)), None);
    assert_eq!(route(&tree, &[0xAC; 9]), Some(2));
}

#[test]
fn leaves_of_a_node_reading_no_window_route_by_their_first_64_bits() {
    // The first leaf's entries straddle the very first bit: no window.
    let first = built(&[0x00], 8, &[0, 200]);
    let second = built(&[0xD0, 0, 0, 0, 0, 0], 48, &[0]);
    let third = built(&[0xD0, 0, 0, 0, 0, 1], 48, &[0]);
    let fourth = built(&[0xD0, 0, 0, 0, 0, 1, 0, 0, 0x80], 72, &[0]);
    let tree = Tree::from_leaves(vec![first, second, third, fourth]);
    assert_eq!(tree.root.cons(), 0);
    assert_eq!(route(&tree, &[0x00]), Some(0));
    assert_eq!(route(&tree, &[0xC8]), Some(0));
    assert_eq!(route(&tree, &[0xCF, 0xFF, 0xFF]), Some(0));
    assert_eq!(route(&tree, &[0xD0, 0, 0, 0, 0, 0]), Some(1));
    assert_eq!(route(&tree, &[0xD0, 0, 0, 0, 0, 0, 0xFF]), Some(1));
    assert_eq!(route(&tree, &[0xD0, 0, 0, 0, 0, 1]), Some(2));
    assert_eq!(route(&tree, &[0xD0, 0, 0, 0, 0, 1, 0, 0, 0x7F]), Some(2));
    assert_eq!(route(&tree, &[0xD0, 0, 0, 0, 0, 1, 0, 0, 0x80]), Some(3));
    assert_eq!(route(&tree, &[0xFF; 12]), Some(3));
}

#[test]
fn a_leaf_put_in_by_insert_lands_where_its_start_says() {
    let a = key(&[0xAB; 8], 17, 16, 0);
    let c = key(&[0xAB; 8], 17, 16, 0x40);
    let b = key(&[0xAB; 8], 17, 12, 0x10);
    let mut tree =
        Tree::from_leaves(vec![built(&a, 136, &[0]), built(&b, 136, &[0])]);
    tree.insert(built(&c, 136, &[0]));
    assert_eq!(route(&tree, &a), Some(0));
    assert_eq!(route(&tree, &c), Some(1));
    assert_eq!(route(&tree, &b), Some(2));
    let starts: Vec<Vec<u8>> = tree
        .into_leaves()
        .iter()
        .map(|l| l.start.trimmed())
        .collect();
    assert_eq!(starts.len(), 3);
    assert_eq!(starts[1], Bits::of(&c, 136).trimmed());
}

/// A leaf whose start is a whole key, not its quantum's boundary — as a
/// rebuilt one is — has its last quantum reaching past the window value its
/// start is in. The node over it must not read a window that wide, or a
/// key in that quantum but past the value is taken for one past the leaf.
#[test]
fn a_leaf_whose_last_quantum_straddles_a_window_value_keeps_its_keys() {
    use super::super::bits::DEPTH;
    // 0x14F0: the 10-bit value 0x53 (0b00_0101_0011), the low bits set; a
    // quantum at bit 10 is 0x40 wide, so quantum 0 reaches to 0x1530, past
    // the value 0x54 that starts at 0x1500.
    let start = [0x14, 0xF0];
    let g = Group {
        first: 0,
        base_block: 1000,
        shape: Shape::DISK,
    };
    let word = |i: u64, flags: u8| {
        let field = g.encode(LAYOUT, 1000 + 10 * i, 1).unwrap();
        LAYOUT.word(0, flags, 0, field)
    };
    // Two pages in quantum 0: the second a run's next page, from 0x1520.
    let tail = [0x15, 0x20];
    let leaf = LeafNode::new(
        LAYOUT,
        0,
        &Wide::small(0, 0),
        &[g],
        &[word(0, 0), word(1, RUN)],
        &[tail.to_vec()],
    );
    let first = Built::new(Bits::of(&start, DEPTH), 10, leaf);
    let far = built(&[0x80], 10, &[0]);
    let tree = Tree::from_leaves(vec![first, far]);
    // In the first page's span, past the value its start is in.
    let slot = tree.locate(&[0x15, 0x10]).expect("routed");
    assert_eq!((usize::from(slot.leaf), slot.entry()), (0, 0));
    let slot = tree.locate(&[0x15, 0x28]).expect("routed");
    assert_eq!((usize::from(slot.leaf), slot.entry()), (0, 1));
}
