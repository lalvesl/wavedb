//! What changed in an index since a header last named it ([RFC 0082] §8),
//! and the records that name it — drained as far as a header's room goes,
//! the rest left for the next header.
//!
//! A leaf is named by its start, trimmed: whole, or some of its entries,
//! each by its quantum and its place in the quantum's run.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use std::collections::{BTreeMap, BTreeSet};

use super::index::PageIndex;
use super::leaf::LeafNode;
use super::persist::{EntryRecord, LeafRecord, groups_of, whole_of};
use super::tree::Slot;

/// An entry as a record names it: its quantum, its place in the quantum.
type Named = (u16, u16);

/// Leaves an index changed, by start: whole (`None`) or some entries.
#[derive(Debug, Clone, Default)]
pub struct Journal {
    leaves: BTreeMap<Vec<u8>, Option<BTreeSet<Named>>>,
}

impl Journal {
    /// Nothing changed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            leaves: BTreeMap::new(),
        }
    }

    /// Whether anything is waiting for a header.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }

    /// Everything `other` names, named here too.
    pub fn merge(&mut self, other: &Self) {
        for (start, named) in &other.leaves {
            match (self.leaves.get_mut(start), named) {
                (Some(Some(mine)), Some(theirs)) => mine.extend(theirs),
                (Some(mine), None) => *mine = None,
                (Some(None), Some(_)) => {}
                (None, _) => {
                    self.leaves.insert(start.clone(), named.clone());
                }
            }
        }
    }

    /// Every leaf of `pages` named whole.
    pub fn whole_all(&mut self, pages: &PageIndex) {
        for (_, _, place) in pages.leaves() {
            self.whole(place.start.trimmed());
        }
    }

    pub(super) fn whole(&mut self, start: Vec<u8>) {
        self.leaves.insert(start, None);
    }

    fn entry(&mut self, start: Vec<u8>, named: Named) {
        if let Some(set) = self
            .leaves
            .entry(start)
            .or_insert_with(|| Some(BTreeSet::new()))
        {
            set.insert(named);
        }
    }
}

/// Entry `i` of `leaf` as a record names it.
fn named(leaf: &LeafNode, i: usize) -> Named {
    let q = leaf.q(i);
    let before = (0..i).rev().take_while(|&j| leaf.q(j) == q).count();
    (q, before as u16)
}

impl PageIndex {
    /// The start of `at`'s leaf, as records name it.
    fn start_of(&self, at: Slot) -> Option<Vec<u8>> {
        Some(self.tree.place(at)?.1.start.trimmed())
    }

    /// `at`'s leaf changed shape: a header names it whole — or gone, if no
    /// leaf starts there by then.
    pub(super) fn note_whole(&mut self, at: Slot) {
        if let Some(start) = self.start_of(at) {
            self.journal.whole(start);
        }
    }

    /// The entry at `at` changed in place.
    pub(super) fn note_entry(&mut self, at: Slot) {
        let Some((leaf, place)) = self.tree.place(at) else {
            return;
        };
        let named = named(leaf, at.entry());
        self.journal.entry(place.start.trimmed(), named);
    }

    /// Whether anything is waiting for a header.
    #[must_use]
    pub fn has_unrecorded(&self) -> bool {
        !self.journal.is_empty()
    }

    /// Name everything: every leaf whole, for the next header.
    pub fn record_all(&mut self) {
        let mut journal = std::mem::take(&mut self.journal);
        journal.whole_all(self);
        self.journal = journal;
    }

    /// The leaf starting at `start`, if one does.
    fn leaf_at(&self, start: &[u8]) -> Option<Slot> {
        let at = self.tree.locate(start)?.with_entry(0);
        (self.start_of(at)? == start).then_some(at)
    }

    /// The first leaf starting after `cursor` (or the first of all) — the
    /// spare room's rotation, which goes by start so a leaf added or gone
    /// meanwhile never makes it skip one.
    #[must_use]
    pub fn leaf_after(&self, cursor: Option<&[u8]>) -> Option<Slot> {
        let Some(cursor) = cursor else {
            return self.tree.first();
        };
        let at = self.tree.locate(cursor).map(|at| at.with_entry(0));
        match at {
            Some(at)
                if self.start_of(at).is_some_and(|s| s.as_slice() > cursor) =>
            {
                Some(at)
            }
            Some(at) => self.tree.next_leaf(at),
            None => self.tree.first(),
        }
    }

    /// The record naming `at`'s leaf whole, and its start.
    #[must_use]
    pub fn whole_record(&self, at: Slot) -> Option<(Vec<u8>, LeafRecord)> {
        let (leaf, place) = self.tree.place(at)?;
        Some((place.start.trimmed(), whole_of(leaf, &place)))
    }

    /// Drain what changed into records, as many as `room` bytes hold; what
    /// does not fit stays for the next header. Returns the records and the
    /// bytes they take.
    pub fn drain(&mut self, room: usize) -> (Vec<LeafRecord>, usize) {
        let mut journal = std::mem::take(&mut self.journal);
        let drained = self.drain_from(&mut journal, room);
        self.journal = journal;
        drained
    }

    /// Bytes the records naming what `journal` holds take — what a header
    /// draining all of it spends.
    #[must_use]
    pub fn pending_len_from(&self, journal: &Journal) -> usize {
        journal
            .leaves
            .keys()
            .map(|start| self.record_for(journal, start).wire_len())
            .sum()
    }

    /// [`drain`](Self::drain), from a journal kept outside the index — a
    /// second reader of its changes.
    pub fn drain_from(
        &self,
        journal: &mut Journal,
        room: usize,
    ) -> (Vec<RangeRecord>, usize) {
        let mut records = Vec::new();
        let mut used = 0;
        let starts: Vec<Vec<u8>> = journal.ranges.keys().cloned().collect();
        for start in starts {
            let record = self.record_for(journal, &start);
            let len = record.wire_len();
            if used + len > room {
                break;
            }
            used += len;
            records.push(record);
            journal.ranges.remove(&start);
        }
        (records, used)
    }

    /// What changed since a header last named it — for a second reader to
    /// take a copy of.
    #[must_use]
    pub const fn journal(&self) -> &Journal {
        &self.journal
    }

    /// The record naming what changed of the range at `start` now.
    fn record_for(&self, journal: &Journal, start: &[u8]) -> RangeRecord {
        let Some(range) = self.range_at(start) else {
            return RangeRecord::Gone {
                start: start.to_vec(),
            };
        };
        let r = &self.ranges[range];
        match journal.ranges.get(start) {
            Some(Some(qs)) => {
                let named: Vec<usize> = (0..r.entries.len())
                    .filter(|&i| qs.contains(&q_of(r.entries.pages[i])))
                    .collect();
                let entries = named
                    .iter()
                    .map(|&i| (r.entries.pages[i], r.entries.meta[i]))
                    .collect();
                let counts =
                    named.iter().filter_map(|&i| r.entries.count(i)).collect();
                RangeRecord::Entries {
                    start: start.to_vec(),
                    base_block: r.head.base_block,
                    shape: r.head.shape.to_bytes(),
                    entries,
                    counts,
                }
            }
            _ => whole_of(r),
        }
    }
}
