//! Reshaping leaves ([RFC 0082] §5–§6): a page cut in two, a page in one
//! quantum given a leaf of its own, a long leaf split, colliding keys cut
//! as a run. All of it in RAM, in the round that writes the pages; no
//! reshape moves a page.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use std::cmp::Ordering;
use std::ops::Range;

use super::bits::{Bits, DEPTH, first_difference};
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
        right: Placed<M>,
    ) -> CutOutcome {
        if cmp_padded(keys.left_last, keys.right_first) != Ordering::Less {
            return CutOutcome::Inseparable;
        }
        let mut at = at;
        loop {
            let quanta =
                [keys.first, keys.left_last, keys.right_first, keys.last]
                    .map(|k| self.quantum_of(at, k));
            let [Some(first), Some(left), Some(right_q), Some(last)] = quanta
            else {
                return CutOutcome::Inseparable;
            };
            if left < right_q {
                return self
                    .insert_after(at, right_q, right)
                    .map_or(CutOutcome::Inseparable, CutOutcome::Cut);
            }
            if first != left || right_q != last {
                return CutOutcome::Elsewhere(at);
            }
            match self.refine(at, left) {
                Some(moved) => at = moved,
                None => return CutOutcome::Inseparable,
            }
        }
    }

    /// A new entry for `page` right after `at`, starting at quantum `q`.
    fn insert_after(
        &mut self,
        at: Slot,
        q: u16,
        page: Placed<M>,
    ) -> Option<Slot> {
        let r = self.ranges.get_mut(at.range)?;
        let slot = Slot {
            range: at.range,
            entry: at.entry + 1,
        };
        if let Some(entry) = r.head.encode(q, page.address, page.blocks) {
            r.entries.insert(slot.entry, entry, page.meta);
            // The sub-header is as it was: a header names the entry alone.
            self.note_entry(slot);
            return Some(slot);
        }
        let hole = r.head.hole(q);
        r.entries.insert(slot.entry, hole, M::default());
        self.isolate(slot, page)
    }

    /// Give quantum `q` of `at`'s range a range of its own holding `at`'s
    /// page alone — the page's keys all lie in `q`. The new range's prefix
    /// is 16 bits longer: this one's and `q`. The page's other quanta become
    /// holes on either side. Returns the page's slot.
    fn refine(&mut self, at: Slot, q: u16) -> Option<Slot> {
        let Range { head, entries } = self.ranges.get(at.range)?;
        let middle_head = head.refined(q)?;
        let page = entries.pages[at.entry];
        let middle = Range {
            head: middle_head,
            entries: Entries::one(
                with_q(page, 0),
                entries.meta[at.entry],
                entries.count(at.entry),
            ),
        };
        let own = u32::from(q_of(page));
        let end = entries.end_of(at.entry);
        let mut left = entries.head(at.entry);
        if own < u32::from(q) {
            left.insert(left.len(), head.hole(q_of(page)), M::default());
        }
        let after = u32::from(q) + 1;
        let right = self.right_of(at, after, end);
        Some(self.splice(at.range, left, middle, right))
    }

    /// Give `at` — a page or a hole — a range of its own pointing at `page`,
    /// based at the page's address and with a size unit large enough for it.
    /// The range covers the entry's quanta; the entries on either side keep
    /// the old range's shape and base — and the new range folds into a
    /// neighbour that can address it ([`fold_around`](Self::fold_around)).
    /// Returns the page's slot.
    pub(super) fn isolate(
        &mut self,
        at: Slot,
        page: Placed<M>,
    ) -> Option<Slot> {
        let Range { head, entries } = self.ranges.get(at.range)?;
        let own = q_of(*entries.pages.get(at.entry)?);
        let end = entries.end_of(at.entry);
        let middle_head = SubHeader {
            base_block: page.address,
            shape: head.shape.sized_for(page.blocks)?,
            ..head.from_quantum(own)
        };
        let entry = middle_head.encode(own, page.address, page.blocks)?;
        let middle = Range {
            head: middle_head,
            // The page moves, its entries with it.
            entries: Entries::one(entry, page.meta, entries.count(at.entry)),
        };
        let left = entries.head(at.entry);
        let right = self.right_of(at, end, end);
        let at = self.splice(at.range, left, middle, right);
        Some(self.fold_around(at))
    }

    /// The part of `at`'s range from quantum `from` on: a hole up to `end`
    /// (where `at`'s entry stopped covering) when `from` is short of it,
    /// then the entries after `at`. `None` when that leaves nothing, or
    /// `from` is past the prefix's last quantum.
    ///
    /// A part holding only a hole is kept: a key arriving there later fills
    /// it with this range's quantization, where a range opened afresh could
    /// only guess one.
    ///
    /// A range's quanta run on past the next range's start — a key belongs
    /// to the last range starting at or before it — so a part holding only
    /// a hole is dropped when it would start where the next range already
    /// does: its quanta are that range's.
    fn right_of(&self, at: Slot, from: u32, end: u32) -> Option<Range<M>> {
        let Range { head, entries } = &self.ranges[at.range];
        let tail = at.entry + 1 < entries.len();
        if from >= end && !tail {
            return None;
        }
        let from = u16::try_from(from).ok()?;
        let right_head = head.from_quantum(from);
        let shadowed = self.ranges.get(at.range + 1).is_some_and(|next| {
            next.head.start_cmp(&right_head.start()) != Ordering::Greater
        });
        if !tail && shadowed {
            return None;
        }
        let mut right = entries.tail(at.entry + 1);
        if u32::from(from) < end {
            right.insert(0, right_head.hole(from), M::default());
        }
        Some(Range {
            head: right_head,
            entries: right,
        })
    }

    /// Replace range `i` with `left` (unless empty), `middle` and `right`;
    /// the slot of `middle`'s one entry.
    fn splice(
        &mut self,
        i: usize,
        left: Entries<M>,
        middle: Range<M>,
        right: Option<Range<M>>,
    ) -> Slot {
        let head = self.ranges[i].head.clone();
        let mut pieces = Vec::with_capacity(3);
        if left.len() > 0 {
            pieces.push(Range {
                head,
                entries: left,
            });
        }
        let range = i + pieces.len();
        pieces.push(middle);
        pieces.extend(right);
        let made = pieces.len();
        self.ranges.splice(i..=i, pieces);
        for piece in i..i + made {
            self.note_whole(piece);
        }
        Slot { range, entry: 0 }
    }
}
