//! Which leaf, and which entry of it, a key belongs to ([RFC 0082] §2,
//! [RFC 0088] §2).
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
//! [RFC 0088]: ../../../../../rfcs/0088-a-leaf-splits-inside-a-run.md

use std::cmp::Ordering;

use super::super::bits::{Diff, cmp_bits, quanta_of};
use super::super::key::cmp_padded;
use super::super::leaf::{LeafNode, RUN};

/// Whether `leaf`, the child of a node over leaves whose residues start at
/// `base`, starts at or before `key`, whose 64 bits from the node's offset
/// read `w`: the leaf's word against them, and only a tie reads its residue
/// from the block.
///
/// A leaf that begins inside a run is not past a key of its first quantum
/// until the key reaches its first tail: the quantum is the leaf before's
/// too, and the first page of this one starts there.
pub(super) fn starts_by(
    leaf: &LeafNode,
    w: u64,
    key: &[u8],
    base: usize,
) -> bool {
    let begun = match leaf.word().cmp(&w) {
        Ordering::Less => true,
        Ordering::Greater => false,
        Ordering::Equal => leaf.read_residue(|be| {
            cmp_bits(key, base, be, leaf.width()) != Ordering::Less
        }),
    };
    if !begun {
        return false;
    }
    leaf.first_tail().is_none_or(|first| {
        cmp_padded(key, first) != Ordering::Less
            || quanta(leaf, base, key) != Diff::At(0)
    })
}

/// How many quanta past `leaf`'s start `key` lies, the leaf's residue
/// starting at bit `base`: the difference of their bits, less those finer
/// than its resolution.
#[must_use]
pub fn quanta(leaf: &LeafNode, base: usize, key: &[u8]) -> Diff {
    let width = leaf.width();
    let shift = (base + width).saturating_sub(leaf.resolution());
    leaf.read_residue(|be| quanta_of(key, base, be, width, shift))
}

/// The entry of `leaf` a key lands on, `entry` the last of its quantum:
/// back along the quantum's run while the run's page starts past the key —
/// to the leaf's first entry at the furthest, whose page starts where the
/// leaf's keys do.
pub(super) fn in_run(leaf: &LeafNode, mut entry: usize, key: &[u8]) -> usize {
    if leaf.flags(entry) & RUN == 0 {
        return entry;
    }
    // The run's first keys read once: `tail` walks the block each call.
    let mut k = (0..entry).filter(|&j| leaf.flags(j) & RUN != 0).count();
    let tails: Vec<&[u8]> = leaf.tails().take(k + 1).collect();
    while entry > 0 && leaf.flags(entry) & RUN != 0 {
        let before = tails
            .get(k)
            .is_some_and(|first| cmp_padded(key, first) == Ordering::Less);
        if !before {
            break;
        }
        entry -= 1;
        k = k.saturating_sub(1);
    }
    entry
}
