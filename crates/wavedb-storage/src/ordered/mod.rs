//! The page index of an ordered lane ([RFC 0082]).
//!
//! A lane's pages hold contiguous ranges of keys, sorted, and are found
//! through this index alone: a radix tree of 16-byte nodes reading
//! contiguous windows of a key's bits ([`tree`]), whose leaves each hold
//! the entries of up to [`MAX_LEAF_ENTRIES`] pages ([`leaf`]) — a page's
//! quantum, counted from the leaf's start, its flags, its count in a list's
//! lane, and its address and size, read through the entry's group.
//!
//! A lookup is the descent, a binary search in the leaf, and in a quantum
//! that holds a run of colliding pages, their first keys. A page boundary
//! is always an entry boundary, so it names one page. Everything that
//! reshapes the leaves — a page cut in two, a quantum refined, a long leaf
//! split, a page its group cannot reach — happens here, in RAM, in the
//! round that writes the pages. What changed is journaled, and drained
//! into the records a header carries ([`LeafRecord`]); [`Rebuild`] takes
//! them back, newest first, on a reopen, and the tree is built again from
//! its leaves.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

mod access;
pub mod bits;
mod index;
mod journal;
pub mod key;
pub mod leaf;
mod persist;
mod reshape;
mod scatter;
pub mod tree;

pub use index::{
    Found, MAX_LEAF_BYTES, MAX_LEAF_ENTRIES, PageIndex, Placed, QUANTA,
};
pub use journal::Journal;
pub use leaf::{COUNT_SATURATED, EVICTED, PENDING, Shape};
pub use persist::{EntryRecord, GroupRecord, LeafRecord, Rebuild, WholeLeaf};
pub use reshape::{Cut, CutOutcome};
pub use scatter::{SCATTERED, Scattered};
pub use tree::Slot;

#[cfg(test)]
mod tests;
