//! Reshaping leaves ([RFC 0082] §5–§6): a page cut in two, a page in one
//! quantum given a leaf of its own, a long leaf split, colliding keys cut
//! as a run. All of it in RAM, in the round that writes the pages; no
//! reshape moves a page.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use std::cmp::Ordering;
use std::ops::Range;

use super::bits::{Bits, DEPTH, difference_bit, first_difference};
use super::index::{
    MAX_LEAF_BYTES, MAX_LEAF_ENTRIES, PageIndex, Placed, QUANTA, quantum,
};
use super::key::cmp_padded;
use super::leaf::{CALLER_FLAGS, Group, LeafNode, Pointed, RUN};
use super::tree::{Built, Slot};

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

/// Bits a leaf opened past its neighbour's quanta leaves the page cut: the
/// page spans at most 2^`SPREAD` of the 65 536, so ~1 000 pages like it —
/// a stream's next ones — fill the leaf before a key passes its quanta.
const SPREAD: usize = 6;

/// The resolution of a leaf a cut opens past its neighbour's quanta:
/// `SPREAD` bits below where the page's span — its last key less its first —
/// begins. The leaf starts at the right page's first key itself, so the
/// cut's two keys need no quantum between them.
fn resolution(keys: &Cut<'_>) -> Option<usize> {
    let parted = first_difference(keys.left_last, keys.right_first)?;
    let span = difference_bit(keys.first, keys.last).unwrap_or(parted);
    Some((span + SPREAD).min(DEPTH))
}

/// A leaf's parts over `range` of its entries, their quanta less `less`:
/// its groups, entries and runs' first keys.
type Parts = (Vec<Group>, Vec<u64>, Vec<Vec<u8>>);

fn parts(leaf: &LeafNode, range: Range<usize>, less: u16) -> Parts {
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
            layout.with_q(word, layout.q(word) - less)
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
    /// leaf; when the whole page lies in one quantum, it gets a leaf of its
    /// own, finer, until the two keys part; keys sharing [`DEPTH`] bits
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
                let q = right_q as u16;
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

    /// Give `at`'s page, all of whose keys lie in its quantum, a leaf of
    /// its own: its quanta the 16 bits after those its first and last keys
    /// share — finer if the cut's two keys share them too — starting where
    /// those shared bits do, so the keys that come to them later find its
    /// quanta too. The entries before stay, a hole where the page's quantum
    /// began, when the leaf starts past it; those after go to a leaf
    /// starting at the next entry. Returns the page's slot.
    fn refine(&mut self, at: Slot, keys: &Cut<'_>) -> Option<Slot> {
        let (leaf, place) = self.tree.place(at)?;
        let i = at.entry();
        let parted = first_difference(keys.left_last, keys.right_first)?;
        let shared = first_difference(keys.first, keys.last).unwrap_or(parted);
        let bits = (shared + 16).max(parted + 1).min(DEPTH);
        let layout = leaf.layout();
        let own = place.start.plus(place.bits, u32::from(leaf.q(i)))?;
        // Never before the page's entry: the keys there are the entry's before.
        let start = Bits::of(keys.first, (bits - 16).max(place.bits)).max(own);
        // The page's own leaf: its entry at quantum 0, its group with it.
        let (groups, entries, _) = parts(leaf, i..i + 1, leaf.q(i));
        let middle = self.leaf_of(&groups, &entries, &[]);
        // The entries after, from the next one's start.
        let right = (i + 1 < leaf.len()).then(|| {
            let next = leaf.q(i + 1);
            let (groups, entries, tails) = parts(leaf, i + 1..leaf.len(), next);
            let from = place.start.plus(place.bits, u32::from(next));
            (from, self.leaf_of(&groups, &entries, &tails))
        });
        // The entries before, and a hole for the page's quantum up to where
        // its leaf starts.
        let hole = own < start;
        let keep = i + usize::from(hole);
        let left = (keep > 0).then(|| {
            let (groups, mut entries, tails) = parts(leaf, 0..keep, 0);
            if hole {
                let group = leaf.group(leaf.group_of(i));
                entries[i] = layout.with_count(
                    layout.with_field(entries[i], group.hole(layout)),
                    0,
                );
                entries[i] = layout.with_flags(entries[i], 0);
            }
            self.leaf_of(&groups, &entries, &tails)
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
        self.tree.locate(start.bytes())
    }

    /// Split `at`'s leaf before entry `m` — or the nearest entry before it
    /// that starts a quantum: the right half starts at that entry's
    /// quantum, its quanta less it.
    pub(super) fn split(&mut self, at: Slot, m: usize) {
        let first = at.with_entry(0);
        let Some((leaf, place)) = self.tree.place(first) else {
            return;
        };
        let mut m = m.min(leaf.len() - 1);
        while m > 0 && leaf.flags(m) & RUN != 0 {
            m -= 1;
        }
        if m == 0 {
            return;
        }
        let at_q = leaf.q(m);
        let (groups, entries, tails) = parts(leaf, 0..m, 0);
        let left = self.leaf_of(&groups, &entries, &tails);
        let (groups, entries, tails) = parts(leaf, m..leaf.len(), at_q);
        let right = self.leaf_of(&groups, &entries, &tails);
        let Some(from) = place.start.plus(place.bits, u32::from(at_q)) else {
            return;
        };
        let (start, bits) = (place.start, place.bits);
        self.note_whole(first);
        if self.tree.remove(first).is_none() {
            return;
        }
        self.leaves -= 1;
        self.add_leaf(Built::new(start, bits, left));
        self.add_leaf(Built::new(from, bits, right));
    }

    /// Split every leaf over [`MAX_LEAF_ENTRIES`] entries, or whose block
    /// passes [`MAX_LEAF_BYTES`] — its runs' keys — in two at its middle,
    /// until none is but one whose run no start can part.
    pub fn split_long(&mut self) {
        let mut cursor: Option<Vec<u8>> = None;
        loop {
            let past =
                |start: &[u8]| cursor.as_deref().is_none_or(|c| start > c);
            let long = self
                .leaves()
                .filter(|(_, _, place)| past(&place.start.trimmed()))
                .find(|(_, leaf, _)| {
                    leaf.len() > MAX_LEAF_ENTRIES
                        || leaf.bytes() > MAX_LEAF_BYTES
                })
                .map(|(at, leaf, place)| (at, leaf.len(), place.start));
            let Some((at, len, start)) = long else { return };
            let before = self.leaves;
            self.split(at, len / 2);
            if self.leaves == before {
                // One run fills it: nothing to part it at, so the next.
                cursor = Some(start.trimmed());
            }
        }
    }
}
