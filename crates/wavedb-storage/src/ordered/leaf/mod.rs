//! A leaf of the page index's tree ([RFC 0082] §4): 16 bytes in its
//! parent, a word and one block.
//!
//! The word is the first 64 bits of the leaf's start read from its node's
//! offset, zero-padded: a key to compare with, whatever window the node
//! reads, and the one thing every probe reads in the parent's array. Its
//! value of the node's window is its top `cons` bits ([`LeafNode::value`]).
//! The rest is in the block, one allocation that a probe whose key ties the
//! word reaches anyway: its head holds the `width` of the leaf's
//! **residue**, its start's bits below the window, and its first bytes the
//! residue itself (the word repeats up to 64 bits of it).
//!
//! ```text
//! [residue: width.div_ceil(8) B][groups: 10 B each]
//! [entries: 5 or 6 B each][the first keys of its runs' later pages]
//! ```
//!
//! The leaf's quanta are units of its start's last bit, its resolution: a
//! key `d` quanta past the start is in the last entry whose `q` is at or
//! before `d`. Entries sorted by `q`; a quantum's run repeats it, its pages
//! past the first flagged [`RUN`] with their first keys kept, in order, at
//! the block's end (RFC 0082 §6).
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

mod edit;
pub mod entry;
mod group;
mod groups;

pub use groups::Pointed;
use tools::ThinSlice;

use super::bits::Wide;
pub use entry::{CALLER_FLAGS, COUNT_SATURATED, EVICTED, Layout, PENDING, RUN};
pub use group::{GROUP_BYTES, Group, Shape};

/// In the block's header, beside its length.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LeafHead {
    pub entries: u16,
    pub groups: u8,
    /// 5, or 6 in a list's lane.
    pub entry_bytes: u8,
    /// Its resolution: its quanta are units of this bit of the key, its
    /// start as fine as its residue says.
    pub bits: u16,
    /// Its residue's width in bits, at most the depth keys resolve to.
    pub width: u16,
}

/// A leaf: its block and its word, its start's first 64 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafNode {
    block: ThinSlice<u8, LeafHead>,
    word: u64,
}

impl LeafNode {
    /// A leaf of `word` and `residue`, its groups, entries (each with
    /// the group it belongs to by index) and its runs' first keys.
    #[must_use]
    pub fn new(
        layout: Layout,
        word: u64,
        residue: &Wide,
        groups: &[Group],
        entries: &[u64],
        tails: &[Vec<u8>],
    ) -> Self {
        let outline = residue.be().len();
        let eb = layout.bytes();
        let tail_bytes: usize = tails.iter().map(|t| 2 + t.len()).sum();
        let len = outline + GROUP_BYTES * groups.len() + eb * entries.len();
        let mut bytes = vec![0u8; len + tail_bytes];
        bytes[..outline].copy_from_slice(residue.be());
        let mut at = outline;
        for g in groups {
            g.write(&mut bytes[at..at + GROUP_BYTES]);
            at += GROUP_BYTES;
        }
        for &e in entries {
            layout.write(e, &mut bytes[at..at + eb]);
            at += eb;
        }
        for t in tails {
            let n = u16::try_from(t.len()).unwrap_or(u16::MAX);
            bytes[at..at + 2].copy_from_slice(&n.to_le_bytes());
            bytes[at + 2..at + 2 + t.len()].copy_from_slice(t);
            at += 2 + t.len();
        }
        let head = LeafHead {
            entries: u16::try_from(entries.len()).unwrap_or(u16::MAX),
            groups: u8::try_from(groups.len()).unwrap_or(u8::MAX),
            entry_bytes: eb as u8,
            bits: 0,
            width: residue.width() as u16,
        };
        Self {
            block: ThinSlice::with_head(head, bytes),
            word,
        }
    }

    /// The first 64 bits of its start from its node's offset.
    #[must_use]
    pub const fn word(&self) -> u64 {
        self.word
    }

    /// Its value of its node's `cons`-bit window: the word's top bits.
    #[must_use]
    pub const fn value(&self, cons: usize) -> u64 {
        if cons == 0 {
            0
        } else {
            self.word >> (64 - cons)
        }
    }

    /// The residue's width in bits.
    #[must_use]
    pub fn width(&self) -> usize {
        usize::from(self.block.head().width)
    }

    /// The bytes before the groups: the residue.
    fn outline(&self) -> usize {
        self.width().div_ceil(8)
    }

    /// The start's bits below the parent's window.
    #[must_use]
    pub fn residue(&self) -> Wide {
        self.read_residue(|be| Wide::from_be(be, self.width()))
    }

    /// `read` of the residue's bytes, big-endian: the number in their last
    /// [`Self::width`] bits.
    pub fn read_residue<R>(&self, read: impl FnOnce(&[u8]) -> R) -> R {
        read(&self.block[..self.outline()])
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        if self.block.head().entry_bytes == 6 {
            Layout::COUNTED
        } else {
            Layout::PLAIN
        }
    }

    /// Its resolution: a quantum is one unit of bit `resolution() - 1`.
    #[must_use]
    pub fn resolution(&self) -> usize {
        usize::from(self.block.head().bits)
    }

    /// Set its resolution, its quanta as they are.
    pub fn set_resolution(&mut self, bits: usize) {
        self.block.head_mut().bits = u16::try_from(bits).unwrap_or(u16::MAX);
    }

    /// Entries held.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.block.head().entries)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Groups held.
    #[must_use]
    pub fn groups(&self) -> usize {
        usize::from(self.block.head().groups)
    }

    fn groups_at(&self) -> usize {
        self.outline()
    }

    fn entries_at(&self) -> usize {
        self.groups_at() + GROUP_BYTES * self.groups()
    }

    fn tails_at(&self) -> usize {
        self.entries_at() + self.layout().bytes() * self.len()
    }

    /// Group `g`.
    #[must_use]
    pub fn group(&self, g: usize) -> Group {
        let at = self.groups_at() + GROUP_BYTES * g;
        Group::read(&self.block[at..at + GROUP_BYTES])
    }

    /// Entry `i`'s word.
    #[must_use]
    pub fn entry(&self, i: usize) -> u64 {
        let eb = self.layout().bytes();
        let at = self.entries_at() + eb * i;
        self.layout().read(&self.block[at..at + eb])
    }

    /// Entry `i`'s quantum.
    #[must_use]
    pub fn q(&self, i: usize) -> u16 {
        self.layout().q(self.entry(i))
    }

    /// Entry `i`'s flags.
    #[must_use]
    pub fn flags(&self, i: usize) -> u8 {
        self.layout().flags(self.entry(i))
    }

    /// The group entry `i` belongs to: the last whose first is at or
    /// before it.
    #[must_use]
    pub fn group_of(&self, i: usize) -> usize {
        let (mut lo, mut hi) = (0, self.groups());
        while hi - lo > 1 {
            let mid = usize::midpoint(lo, hi);
            if usize::from(self.group(mid).first) <= i {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// Entry `i`'s page, `(address, blocks)`; `None` for a hole.
    #[must_use]
    pub fn page(&self, i: usize) -> Option<(u64, u64)> {
        let word = self.entry(i);
        self.group(self.group_of(i))
            .decode(self.layout(), self.layout().field(word))
    }

    /// The last entry whose quantum is at or before `d`: the entry a key
    /// `d` quanta past the start is in, before its run is searched.
    #[must_use]
    pub fn search(&self, d: u16) -> usize {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            if self.q(mid) <= d {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo.saturating_sub(1)
    }

    /// The first key of entry `i`'s page, if it is a run's later page.
    #[must_use]
    pub fn tail(&self, i: usize) -> Option<&[u8]> {
        if self.flags(i) & RUN == 0 {
            return None;
        }
        let k = (0..i).filter(|&j| self.flags(j) & RUN != 0).count();
        self.tails().nth(k)
    }

    /// The first key of the leaf's first page, if the leaf begins inside a
    /// run: its quantum is the previous leaf's, and this key tells the two
    /// apart (RFC 0088).
    #[must_use]
    pub fn first_tail(&self) -> Option<&[u8]> {
        if self.is_empty() {
            return None;
        }
        self.tail(0)
    }

    /// The runs' first keys, in entry order.
    pub fn tails(&self) -> impl Iterator<Item = &[u8]> {
        let mut rest = &self.block[self.tails_at()..];
        std::iter::from_fn(move || {
            let (len, after) = rest.split_first_chunk::<2>()?;
            let n = usize::from(u16::from_le_bytes(*len));
            let (tail, after) = after.split_at(n.min(after.len()));
            rest = after;
            Some(tail)
        })
    }

    /// Every group, in order.
    #[must_use]
    pub fn all_groups(&self) -> Vec<Group> {
        (0..self.groups()).map(|g| self.group(g)).collect()
    }

    /// Every entry's word, in order.
    #[must_use]
    pub fn all_entries(&self) -> Vec<u64> {
        (0..self.len()).map(|i| self.entry(i)).collect()
    }

    /// Bytes its block holds.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.block.len()
    }

    /// Bytes it holds: its 16 in its parent, and its block.
    #[must_use]
    pub fn ram_bytes(&self) -> u64 {
        (size_of::<Self>()
            + size_of::<usize>()
            + size_of::<LeafHead>()
            + self.block.len()) as u64
    }
}

#[cfg(test)]
mod tests;
