//! An index as the headers record it ([RFC 0082] §8), and its rebuilding
//! from them, newest header first.
//!
//! Only leaves are recorded, each named by its **start**, trailing zero
//! bytes trimmed. Three records name a leaf:
//! - [`LeafRecord::Whole`]: its resolution, groups, entries and its runs'
//!   first keys — what any change to its shape writes (an entry dropped, a
//!   group added, a leaf opened or split), and what the spare room
//!   restates;
//! - [`LeafRecord::Entries`]: some entries, by quantum and place in the
//!   quantum's run, with the leaf's groups restated — a page rewritten in
//!   place, or cut in two within its group;
//! - [`LeafRecord::Gone`]: no leaf starts there any more.
//!
//! Read newest first, the first record naming an entry is its value now,
//! and a leaf is known whole at its first `Whole` or `Gone`. The tree is
//! built from the leaves once all are known.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use wavedb_core::wire::WaveWire;

mod rebuild;

use super::leaf::{Group, Layout, LeafNode, Shape};
use super::tree::Place;
use crate::error::{StorageError, StorageResult};
pub use rebuild::Rebuild;

/// One leaf's record in a header.
#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub enum LeafRecord {
    Whole(WholeLeaf),
    Entries {
        start: Vec<u8>,
        counted: bool,
        groups: Vec<GroupRecord>,
        entries: Vec<EntryRecord>,
    },
    Gone {
        start: Vec<u8>,
    },
}

/// A leaf in full.
#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct WholeLeaf {
    pub start: Vec<u8>,
    /// Its resolution in bits.
    pub bits: u16,
    pub counted: bool,
    pub groups: Vec<GroupRecord>,
    /// Each entry's word, in order, little-endian in 5 bytes (6 in a
    /// list's lane): a header pays what the leaf holds.
    pub entries: Vec<u8>,
    /// The first keys of its runs' later pages, in entry order.
    pub tails: Vec<Vec<u8>>,
}

/// A group: its first entry, its base, its shape ([`Shape::to_bytes`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, WaveWire)]
pub struct GroupRecord {
    pub first: u16,
    pub base_block: u64,
    pub shape: [u8; 3],
}

/// An entry restated: its quantum, its place in the quantum's run, its
/// group among the record's, its word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, WaveWire)]
pub struct EntryRecord {
    pub q: u16,
    pub run: u16,
    pub group: u8,
    pub word: u64,
}

impl GroupRecord {
    pub(super) fn group(self) -> StorageResult<Group> {
        let shape = Shape::from_bytes(self.shape)
            .ok_or(StorageError::Corrupt("a group's shape"))?;
        if !Group::holds_base(self.base_block) {
            return Err(StorageError::Corrupt("a group's base"));
        }
        Ok(Group {
            first: self.first,
            base_block: self.base_block,
            shape,
        })
    }
}

/// `leaf`'s groups as records restate them.
pub(super) fn groups_of(leaf: &LeafNode) -> Vec<GroupRecord> {
    leaf.all_groups()
        .into_iter()
        .map(|g| GroupRecord {
            first: g.first,
            base_block: g.base_block,
            shape: g.shape.to_bytes(),
        })
        .collect()
}

/// The record naming `range` whole.
pub(super) fn whole_of(range: &Range<u8>) -> RangeRecord {
    RangeRecord::Whole(WholeRange {
        prefix: range.head.prefix.to_vec(),
        prefix_bits: range.head.prefix_bits,
        start: range.head.start,
        base_block: range.head.base_block,
        shape: range.head.shape.to_bytes(),
        pages: range.entries.pages.clone(),
        meta: range.entries.meta.clone(),
        counts: range.entries.counts.clone().unwrap_or_default(),
    })
}

/// An entry as a record restates it: the entry, its flags, its count.
type Restated = (u32, u8, Option<u8>);

/// One range being gathered.
enum Building {
    /// Entries newer than any `Whole` met, by quantum.
    Open(BTreeMap<u16, Restated>),
    /// Known whole.
    Closed(Range<u8>),
    /// Known gone.
    Gone,
}

/// One index being rebuilt from its records, newest header first.
#[derive(Default)]
pub struct Rebuild {
    ranges: BTreeMap<Vec<u8>, Building>,
    /// Ranges the newest header says the index holds.
    live: usize,
    closed: usize,
    open: usize,
}

impl Rebuild {
    /// An index the newest header says holds `live` ranges.
    #[must_use]
    pub fn new(live: u32) -> Self {
        Self {
            live: live as usize,
            ..Self::default()
        }
    }

    /// Whether every range is known.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.open == 0 && self.closed >= self.live
    }

    /// Take one header's records, which are older than every one taken
    /// before.
    ///
    /// # Errors
    /// [`StorageError::Corrupt`] for a record that is not a range, or a
    /// range newer records still change that an older one says is gone.
    pub fn take(&mut self, records: &[RangeRecord]) -> StorageResult<()> {
        for record in records {
            let start = record.start();
            let state = self.ranges.remove(&start);
            let next = match (state, record) {
                (Some(done @ (Building::Closed(_) | Building::Gone)), _) => {
                    done
                }
                (open, RangeRecord::Whole(whole)) => {
                    let newer = match open {
                        Some(Building::Open(newer)) => {
                            self.open -= 1;
                            newer
                        }
                        _ => BTreeMap::new(),
                    };
                    self.closed += 1;
                    Building::Closed(range_of(whole, &newer)?)
                }
                (
                    open,
                    RangeRecord::Entries {
                        entries, counts, ..
                    },
                ) => {
                    if !counts.is_empty() && counts.len() != entries.len() {
                        return Err(StorageError::Corrupt("a range's counts"));
                    }
                    let mut known = if let Some(Building::Open(known)) = open {
                        known
                    } else {
                        self.open += 1;
                        BTreeMap::new()
                    };
                    for (i, &(entry, meta)) in entries.iter().enumerate() {
                        let count = counts.get(i).copied();
                        known
                            .entry(q_of(entry))
                            .or_insert((entry, meta, count));
                    }
                    Building::Open(known)
                }
                (Some(Building::Open(_)), RangeRecord::Gone { .. }) => {
                    return Err(StorageError::Corrupt(
                        "a range changed after it was gone",
                    ));
                }
                (None, RangeRecord::Gone { .. }) => Building::Gone,
            };
            self.ranges.insert(start, next);
        }
        Ok(())
    }

    /// The index rebuilt, quantizing new ranges by `seed`.
    ///
    /// # Errors
    /// [`StorageError::Corrupt`] when a range is still partly unknown, or
    /// the ranges known are not the count the newest header gave.
    pub fn finish(self, seed: Shape) -> StorageResult<PageIndex<u8>> {
        if !self.is_done() || self.closed != self.live {
            return Err(StorageError::Corrupt("an index rebuilt in part"));
        }
        let ranges = self
            .ranges
            .into_values()
            .filter_map(|b| match b {
                Building::Closed(range) => Some(range),
                _ => None,
            })
            .collect();
        Ok(PageIndex::from_ranges(seed, ranges))
    }
}

/// The range `whole` names, with the `newer` entries over its own.
fn range_of(
    whole: &WholeRange,
    newer: &BTreeMap<u16, Restated>,
) -> StorageResult<Range<u8>> {
    let shape = Shape::from_bytes(whole.shape)
        .ok_or(StorageError::Corrupt("a range's shape"))?;
    if whole.prefix.len() != usize::from(whole.prefix_bits).div_ceil(8) {
        return Err(StorageError::Corrupt("a range's prefix"));
    }
    let n = whole.pages.len();
    let counted = !whole.counts.is_empty();
    if n == 0 || whole.meta.len() != n || (counted && whole.counts.len() != n) {
        return Err(StorageError::Corrupt("a range's entries"));
    }
    // The newer entries over the range's own, by quantum: a quantum the
    // range did not have is an entry added since — a cut, a span — which
    // changed no sub-header.
    let mut by_q: BTreeMap<u16, Restated> = (0..n)
        .map(|i| {
            let count = counted.then(|| whole.counts[i]);
            (q_of(whole.pages[i]), (whole.pages[i], whole.meta[i], count))
        })
        .collect();
    for (&q, &(entry, meta, count)) in newer {
        let held = by_q
            .entry(q)
            .or_insert_with(|| (entry, meta, count.or(Some(0))));
        *held = (entry, meta, count.or(held.2));
    }
    let mut entries = Entries {
        pages: Vec::with_capacity(by_q.len()),
        meta: Vec::with_capacity(by_q.len()),
        counts: counted.then(|| Vec::with_capacity(by_q.len())),
    };
    for (entry, meta, count) in by_q.into_values() {
        entries.pages.push(entry);
        entries.meta.push(meta);
        if let Some(counts) = &mut entries.counts {
            counts.push(count.unwrap_or(0));
        }
    }
    if q_of(entries.pages[0]) != whole.start {
        return Err(StorageError::Corrupt("a range's quanta"));
    }
    Ok(Range {
        head: SubHeader {
            base_block: whole.base_block,
            prefix: whole.prefix.clone().into_boxed_slice(),
            prefix_bits: whole.prefix_bits,
            start: whole.start,
            shape,
        },
        entries,
    })
}
