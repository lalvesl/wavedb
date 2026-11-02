//! An index as the headers record it ([RFC 0082] §8), and its rebuilding
//! from them, newest header first.
//!
//! Only leaves are recorded, each named by its **start**, trailing zero
//! bytes trimmed — and, for a leaf that begins inside a run, its first tail
//! ([`name_of`], RFC 0088): leaves of one run can share a start. Three
//! records name a leaf:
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

use wavedb_core::wire::{END_BYTES, WaveWire};

mod rebuild;

use super::leaf::{Group, Layout, LeafNode, RUN, Shape};
use super::tree::Place;
use crate::error::{StorageError, StorageResult};
pub use rebuild::Rebuild;

/// One leaf's record in a header.
#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub enum LeafRecord {
    Whole(WholeLeaf),
    Entries {
        /// The leaf's name ([`name_of`]).
        name: Vec<u8>,
        counted: bool,
        groups: Vec<GroupRecord>,
        entries: Vec<EntryRecord>,
    },
    Gone {
        /// The leaf's name ([`name_of`]).
        name: Vec<u8>,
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
    /// The group it restates.
    ///
    /// # Errors
    /// [`StorageError::Corrupt`] for a shape or a base that is not one.
    pub fn group(self) -> StorageResult<Group> {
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

/// The record naming `leaf`, placed at `place`, whole.
pub(super) fn whole_of(leaf: &LeafNode, place: &Place) -> LeafRecord {
    LeafRecord::Whole(WholeLeaf {
        start: place.start.trimmed(),
        bits: place.bits as u16,
        counted: leaf.layout().counted(),
        groups: groups_of(leaf),
        entries: WholeLeaf::pack(leaf.layout().counted(), &leaf.all_entries()),
        tails: leaf.tails().map(<[u8]>::to_vec).collect(),
    })
}

/// A leaf's name: its start, trimmed, escaped so a zero byte is `00 FF`, a
/// terminator `00 00`, and its first tail when it begins inside a run. Names
/// sort as the leaves do, and tell apart the leaves of one run, which can
/// share a start.
#[must_use]
pub(super) fn name_of(start: &[u8], first_tail: Option<&[u8]>) -> Vec<u8> {
    let mut name = Vec::with_capacity(start.len() + 2);
    for &b in start {
        name.push(b);
        if b == 0 {
            name.push(0xFF);
        }
    }
    name.extend([0, 0]);
    name.extend_from_slice(first_tail.unwrap_or_default());
    name
}

/// A key that finds the leaf `name` names: its first tail if it has one,
/// else its start.
#[must_use]
pub(super) fn probe_of(name: &[u8]) -> Vec<u8> {
    let (mut start, mut i) = (Vec::new(), 0);
    while i < name.len() {
        match (name[i], name.get(i + 1)) {
            (0, Some(0xFF)) => {
                start.push(0);
                i += 2;
            }
            (0, _) => {
                i += 2;
                break;
            }
            (b, _) => {
                start.push(b);
                i += 1;
            }
        }
    }
    match name.get(i..) {
        Some(tail) if !tail.is_empty() => tail.to_vec(),
        _ => start,
    }
}

pub(super) const fn layout(counted: bool) -> Layout {
    if counted {
        Layout::COUNTED
    } else {
        Layout::PLAIN
    }
}

impl WholeLeaf {
    /// The name of the leaf it holds ([`name_of`]).
    #[must_use]
    pub fn name(&self) -> Vec<u8> {
        let begins_in_run = self
            .words()
            .and_then(|w| w.first().copied())
            .is_some_and(|e| layout(self.counted).flags(e) & RUN != 0);
        let tail = begins_in_run.then(|| self.tails.first()).flatten();
        name_of(&self.start, tail.map(Vec::as_slice))
    }

    /// `words` as a record holds them.
    #[must_use]
    pub fn pack(counted: bool, words: &[u64]) -> Vec<u8> {
        let layout = layout(counted);
        let mut out = vec![0u8; layout.bytes() * words.len()];
        for (word, at) in words.iter().zip(out.chunks_exact_mut(layout.bytes()))
        {
            layout.write(*word, at);
        }
        out
    }

    /// Its entries' words; `None` when its bytes are not whole entries.
    #[must_use]
    pub fn words(&self) -> Option<Vec<u64>> {
        let layout = layout(self.counted);
        let bytes = layout.bytes();
        self.entries.len().is_multiple_of(bytes).then(|| {
            self.entries
                .chunks_exact(bytes)
                .map(|e| layout.read(e))
                .collect()
        })
    }
}

impl LeafRecord {
    /// Bytes it takes in a header: its stack, its end in the list of
    /// records, and its heap (RFC 0086).
    #[must_use]
    pub fn wire_len(&self) -> usize {
        Self::STACK_SIZE + END_BYTES + self.heap_size()
    }

    /// The name of the leaf it names.
    #[must_use]
    pub fn name(&self) -> Vec<u8> {
        match self {
            Self::Whole(w) => w.name(),
            Self::Entries { name, .. } | Self::Gone { name } => name.clone(),
        }
    }

    /// The pages it names, `(address, blocks)` — holes left out; none for
    /// a record whose groups are not ones.
    #[must_use]
    pub fn pages(&self) -> Vec<(u64, u64)> {
        let (counted, groups, labelled): (
            bool,
            &[GroupRecord],
            Vec<(usize, u64)>,
        ) = match self {
            Self::Whole(w) => {
                let firsts: Vec<usize> =
                    w.groups.iter().map(|g| usize::from(g.first)).collect();
                let label = |i: usize| {
                    firsts.partition_point(|&f| f <= i).saturating_sub(1)
                };
                let labelled = w
                    .words()
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(i, e)| (label(i), e))
                    .collect();
                (w.counted, &w.groups, labelled)
            }
            Self::Entries {
                counted,
                groups,
                entries,
                ..
            } => {
                let labelled = entries
                    .iter()
                    .map(|e| (usize::from(e.group), e.word))
                    .collect();
                (*counted, groups, labelled)
            }
            Self::Gone { .. } => return Vec::new(),
        };
        let layout = layout(counted);
        labelled
            .into_iter()
            .filter_map(|(g, word)| {
                let group = groups.get(g)?.group().ok()?;
                group.decode(layout, layout.field(word))
            })
            .collect()
    }
}
