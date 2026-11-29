//! A page in one quantum given finer quanta ([RFC 0082] §5, §10): the
//! entries around it re-quantized, the whole leaf when it can.
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use super::{Cut, parts};
use crate::ordered::bits::{DEPTH, difference_bit};
use crate::ordered::index::{PageIndex, QUANTA};
use crate::ordered::leaf::{LeafNode, RUN};
use crate::ordered::tree::{Built, Slot};

/// Bits a refined leaf resolves below where the page's span begins: the
/// page spans 2^`REFINE_SPREAD` quanta, so the 65 536 of a leaf reach as
/// far as they can (at 1, 32 768 pages' width). A stream of bursts needs
/// that: its pages crowd one quantum of the leaf they were cut from, and
/// the next burst lies a millisecond on, past a leaf resolved finer (at 6 a
/// page was 64 quanta and a leaf reached little beyond its burst, so each
/// burst took leaves of its own). Over bursty, uniform and sequential ids
/// (RFC 0082 §10) 1 gave the fewest leaves with no more refines on uniform
/// or sequential keys, and 0 no fewer leaves than 1 with more refines.
const REFINE_SPREAD: usize = 1;

impl PageIndex {
    /// Give the entries around `at`'s page, all of whose keys lie in its
    /// quantum, finer quanta: [`REFINE_SPREAD`] bits below where the page's
    /// span begins, up to 16 bits finer. The entries whose quanta the finer leaf
    /// still reaches — the whole leaf, when it can — go to a leaf of their
    /// own, starting where the first of them does; those before and after
    /// keep theirs. A stream's pages, each in a quantum once the first page
    /// a leaf opened for was cut down to them, so share one leaf again.
    /// Returns the page's slot.
    pub(super) fn refine(&mut self, at: Slot, keys: &Cut<'_>) -> Option<Slot> {
        let (leaf, place) = self.tree.place(at)?;
        let span = difference_bit(keys.first, keys.last).unwrap_or(DEPTH);
        let bits = (span + REFINE_SPREAD)
            .clamp(place.bits + 1, place.bits + 16)
            .min(DEPTH);
        let finer = bits.checked_sub(place.bits).filter(|&f| f <= 16)?;
        let (a, b) = finer_window(leaf, at.entry(), QUANTA >> finer)?;
        let len = leaf.len();
        // The first entry keeps the leaf's start: keys before its quantum
        // are its page's.
        let less = if a == 0 { 0 } else { leaf.q(a) };
        let start = place.start.plus(place.bits, u32::from(less))?;
        let (groups, entries, tails) = parts(leaf, a..b + 1, less, finer);
        let middle = self.leaf_of(&groups, &entries, &tails);
        let left = (a > 0).then(|| {
            let (groups, entries, tails) = parts(leaf, 0..a, 0, 0);
            self.leaf_of(&groups, &entries, &tails)
        });
        let right = (b + 1 < len).then(|| {
            let next = leaf.q(b + 1);
            let (groups, entries, tails) = parts(leaf, b + 1..len, next, 0);
            let from = place.start.plus(place.bits, u32::from(next));
            (from, self.leaf_of(&groups, &entries, &tails))
        });
        let (old_start, old_bits) = (place.start, place.bits);
        let first_slot = at.with_entry(0);
        self.note_whole(first_slot);
        self.tree.remove(first_slot)?;
        self.leaves -= 1;
        if let Some(left) = left {
            self.add_leaf(Built::new(old_start, old_bits, left));
        }
        self.add_leaf(Built::new(start, bits, middle));
        if let Some((Some(from), leaf)) = right {
            self.add_leaf(Built::new(from, old_bits, leaf));
        }
        self.tree.locate(keys.first)
    }
}

/// The entries around entry `i` a leaf `budget` of whose quanta are as
/// wide as its own 65 536 can hold, as its first and last: grown one entry
/// — a run whole — either way in turn while their quanta fit, the first
/// entry's counted from the leaf's start. `None` when `i`'s alone does not.
fn finer_window(
    leaf: &LeafNode,
    i: usize,
    budget: u32,
) -> Option<(usize, usize)> {
    let len = leaf.len();
    let low = |a: usize| if a == 0 { 0 } else { u32::from(leaf.q(a)) };
    let fits = |a: usize, b: usize| u32::from(leaf.q(b)) + 1 - low(a) <= budget;
    let (mut a, mut b) = (i, i);
    while a > 0 && leaf.flags(a) & RUN != 0 {
        a -= 1;
    }
    while b + 1 < len && leaf.flags(b + 1) & RUN != 0 {
        b += 1;
    }
    if !fits(a, b) {
        return None;
    }
    loop {
        let mut grew = false;
        if b + 1 < len {
            let mut next = b + 1;
            while next + 1 < len && leaf.flags(next + 1) & RUN != 0 {
                next += 1;
            }
            if fits(a, next) {
                (b, grew) = (next, true);
            }
        }
        if a > 0 {
            let mut prev = a - 1;
            while prev > 0 && leaf.flags(prev) & RUN != 0 {
                prev -= 1;
            }
            if fits(prev, b) {
                (a, grew) = (prev, true);
            }
        }
        if !grew {
            return Some((a, b));
        }
    }
}
