//! Reshaping leaves ([RFC 0082] §5–§6): a page cut in two, a page in one
//! quantum given finer quanta (`refine`), a long leaf split (`split`),
//! colliding keys cut as a run. All of it in RAM, in the round that writes
//! the pages; no reshape moves a page.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use std::cmp::Ordering;
use std::ops::Range;

use super::bits::{Bits, DEPTH, difference_bit, first_difference};
use super::index::{PageIndex, Placed, QUANTA, quantum};
use super::key::cmp_padded;
use super::leaf::{CALLER_FLAGS, Group, LeafNode, Pointed, RUN};
use super::tree::{Built, Slot};

mod refine;
mod split;

/// The keys around a cut of one page: its first and last, and the two the
/// cut falls between.
#[derive(Debug, Clone, Copy)]
pub struct Cut<'a> {
    pub first: &'a [u8],
    pub left_last: &'a [u8],
    pub right_first: &'a [u8],
    pub last: &'a [u8],
}

/// What became of a cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutOutcome {
    /// The right half's page has its entry, here.
    Cut(Slot),
    /// The two keys share a quantum, but the page's keys do not all: cut at
    /// a quantum boundary between them instead ([`PageIndex::quantum_of`]
    /// finds one). The page is at this slot now — a refinement may have
    /// moved it before the cut gave up.
    Elsewhere(Slot),
    /// The two keys are one key to the index (equal padded with zeros), a
    /// key lies outside the page, or the right page cannot be named.
    Inseparable,
}

/// Bits a leaf opened past its neighbour's quanta resolves below where the
/// page's span begins: the page spans at most 2^`SPREAD` of the 65 536, so
/// ~1 000 pages like it — a stream's next ones — fill the leaf before a key
/// passes its quanta. A leaf a cut opens counts the gap to its left
/// neighbour as a span too ([`resolution`]); a refined leaf has a spread of
/// its own (`REFINE_SPREAD` in `refine`).
const SPREAD: usize = 6;

/// The resolution of a leaf a cut opens past its neighbour's quanta:
/// `SPREAD` bits below where the coarser of two begins: the page's span —
/// its last key less its first — and `parted`, the gap to the left
/// neighbour (the first bit where the cut's two keys differ). A carry can part
/// the cut's keys high where the page's span, a subtraction, begins low: the
/// leaf then reaches the stride of the gap that opened it, not the page's
/// width. A smaller bit is coarser.
/// The leaf starts at the right page's first key itself, so the
/// cut's two keys need no quantum between them.
fn resolution(keys: &Cut<'_>) -> Option<usize> {
    let parted = first_difference(keys.left_last, keys.right_first)?;
    let span = difference_bit(keys.first, keys.last).unwrap_or(parted);
    Some((span.min(parted) + SPREAD).min(DEPTH))
}

/// A leaf's parts over `range` of its entries, their quanta less `less`
/// and `finer` bits finer: its groups, entries and runs' first keys.
type Parts = (Vec<Group>, Vec<u64>, Vec<Vec<u8>>);

fn parts(
    leaf: &LeafNode,
    range: Range<usize>,
    less: u16,
    finer: usize,
) -> Parts {
    let layout = leaf.layout();
    let mut groups = Vec::new();
    for g in 0..leaf.groups() {
        let group = leaf.group(g);
        let (from, end) = (usize::from(group.first), leaf.group_end(g));
        if end <= range.start || from >= range.end {
            continue;
        }
        let first = from.max(range.start) - range.start;
        groups.push(Group {
            first: first as u16,
            ..group
        });
    }
    let entries = range
        .clone()
        .map(|i| {
            let word = leaf.entry(i);
            let q = u32::from(layout.q(word) - less) << finer;
            layout.with_q(word, u16::try_from(q).unwrap_or(u16::MAX))
        })
        .collect();
    let tails = range
        .filter_map(|i| leaf.tail(i).map(<[u8]>::to_vec))
        .collect();
    (groups, entries, tails)
}

impl PageIndex {
    /// Cut `at`'s page between `keys.left_last` and `keys.right_first`, the
    /// right half going to `right`. The cut lands on the quantum boundary
    /// below `right_first`; past the leaf's quanta the right half opens a
    /// leaf; when the whole page lies in one quantum, the entries around it
    /// get finer quanta, until its keys part; keys sharing [`DEPTH`] bits
    /// make the right half the next page of their quantum's run.
    pub fn cut(
        &mut self,
        at: Slot,
        keys: &Cut<'_>,
        right: Placed,
    ) -> CutOutcome {
        if cmp_padded(keys.left_last, keys.right_first) != Ordering::Less {
            return CutOutcome::Inseparable;
        }
        let mut at = at;
        loop {
            // Room first: a page out of its group's reach adds groups, and a
            // leaf split for them moves the start the quanta are read from.
            let Some(roomy) = self.room_for_groups(at) else {
                return CutOutcome::Inseparable;
            };
            at = roomy;
            let Some((leaf, place)) = self.tree.place(at) else {
                return CutOutcome::Inseparable;
            };
            let q = |k: &[u8]| quantum(leaf, &place, k);
            let (first, left, right_q, last) = (
                q(keys.first),
                q(keys.left_last),
                q(keys.right_first),
                q(keys.last),
            );
            let (Some(left), Some(right_q)) = (left, right_q) else {
                return CutOutcome::Inseparable;
            };
            let i = at.entry();
            let next_in_run =
                i + 1 < leaf.len() && leaf.flags(i + 1) & RUN != 0;
            let in_run = leaf.flags(i) & RUN != 0 || next_in_run;
            if right_q == QUANTA {
                if i + 1 != leaf.len() {
                    return CutOutcome::Inseparable;
                }
                // A leaf opened past this one starts at the right half's
                // first [`DEPTH`] bits: for two keys sharing them that is
                // where the left half's keys are too, and both would route
                // there. The right half is the next page of the run instead,
                // in this leaf, found by its first key.
                let parted = first_difference(keys.left_last, keys.right_first);
                if parted.is_none_or(|d| d >= DEPTH) {
                    let q = leaf.q(i);
                    return self.insert_after(
                        at,
                        q,
                        right,
                        Some(keys.right_first),
                    );
                }
                return self.open_past(keys, right);
            }
            if left < right_q {
                return self.insert_after(at, right_q as u16, right, None);
            }
            if first != Some(left) || last != Some(right_q) {
                return CutOutcome::Elsewhere(at);
            }
            let parted = first_difference(keys.left_last, keys.right_first);
            if in_run
                || parted.is_none_or(|d| d >= DEPTH)
                || place.bits >= DEPTH
            {
                // The entry's own quantum, not the keys': a refine moves a
                // run to the base of its finer quantum, its keys lying in one
                // of the quanta above it, and a run repeats one quantum.
                let q = leaf.q(i);
                return self.insert_after(at, q, right, Some(keys.right_first));
            }
            match self.refine(at, keys) {
                Some(moved) => at = moved,
                None => return CutOutcome::Inseparable,
            }
        }
    }

    /// A new entry for `page` right after `at`, at quantum `q`; with
    /// `tail`, the next page of `q`'s run, starting there.
    fn insert_after(
        &mut self,
        at: Slot,
        q: u16,
        page: Placed,
        tail: Option<&[u8]>,
    ) -> CutOutcome {
        let Some(leaf) = self.tree.leaf_mut(at) else {
            return CutOutcome::Inseparable;
        };
        let layout = leaf.layout();
        let i = at.entry() + 1;
        let hole = leaf.group(leaf.group_of(at.entry())).hole(layout);
        let run = if tail.is_some() { RUN } else { 0 };
        let word = layout.word(q, (page.flags & CALLER_FLAGS) | run, 0, hole);
        leaf.insert_entry(i, word, tail);
        let slot = at.with_entry(i);
        match leaf.point(i, Some((page.address, page.blocks))) {
            None => {
                leaf.remove_entry(i);
                return CutOutcome::Inseparable;
            }
            // A run's pages are named by their place in it: the leaf whole.
            Some(Pointed::InPlace) if tail.is_none() => self.note_entry(slot),
            Some(_) => self.note_whole(slot),
        }
        CutOutcome::Cut(slot)
    }

    /// The right half of a cut past its leaf's quanta: a leaf of its own,
    /// starting at `right_first`, at the resolution [`resolution`] gives
    /// the cut.
    fn open_past(&mut self, keys: &Cut<'_>, right: Placed) -> CutOutcome {
        let Some(bits) = resolution(keys) else {
            return CutOutcome::Inseparable;
        };
        let start = Bits::of(keys.right_first, DEPTH);
        let Some(leaf) = self.one_page(right) else {
            return CutOutcome::Inseparable;
        };
        self.add_leaf(Built::new(start, bits, leaf));
        self.tree
            .locate(keys.right_first)
            .map_or(CutOutcome::Inseparable, CutOutcome::Cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(sixth: u8, seventh: u8) -> Vec<u8> {
        let mut k = vec![0; 16];
        k[6] = sixth;
        k[7] = seventh;
        k
    }

    /// A page of a few keys cut where a carry parts them: its span is small
    /// (0x102 less 0xFE), the cut's two keys differ high (0x00FF, 0x0100).
    /// The leaf resolves from the coarser, the cut's.
    #[test]
    fn a_leaf_resolves_from_the_coarser_of_span_and_cut() {
        let (first, left_last) = (key(0, 0xFE), key(0, 0xFF));
        let (right_first, last) = (key(1, 0), key(1, 2));
        let keys = Cut {
            first: &first,
            left_last: &left_last,
            right_first: &right_first,
            last: &last,
        };
        assert_eq!(difference_bit(&first, &last), Some(61));
        assert_eq!(first_difference(&left_last, &right_first), Some(55));
        assert_eq!(resolution(&keys), Some(55 + SPREAD));
    }

    /// A page spanning wider than its cut's gap keeps its span's.
    #[test]
    fn a_leaf_keeps_the_span_when_the_cut_is_finer() {
        let (first, left_last) = (key(0, 0), key(0, 0x80));
        let (right_first, last) = (key(0, 0x81), key(2, 0));
        let keys = Cut {
            first: &first,
            left_last: &left_last,
            right_first: &right_first,
            last: &last,
        };
        assert_eq!(difference_bit(&first, &last), Some(54));
        assert_eq!(resolution(&keys), Some(54 + SPREAD));
    }
}
