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

mod groups;
mod model;
mod residues;
