//! The page index's tree ([RFC 0082] §2): inner nodes reading contiguous
//! windows of a key, leaves at the bottom.
//!
//! A key is routed by its bits, each read once: at an inner node, to the
//! last child whose prefix is at or below the key's window value —
//! descending where they are equal, the child's last entry where the key is
//! past it, the subtree before the path's last entry where no child is at
//! or below it; at a node over leaves, to the last leaf starting at or
//! before the key; in the leaf, by its quantum.
//!
//! The tree's shape is what its build makes of its leaves; a change rebuilds
//! the smallest subtree that holds it.
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

mod build;
mod node;
#[cfg(test)]
mod tests;

use std::cmp::Ordering;

use tools::Either;

use super::bits::{Bits, Diff, Wide, cmp_bits, quanta_of, window};
use super::key::cmp_padded;
use super::leaf::{LeafNode, RUN};
pub use build::Built;
pub use node::{FANOUT, Inner, MAX_DEPTH, Slot};

/// Where a leaf lies: its parent's offset and window, and its start and
/// resolution in bits.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    /// The offset of its parent's window.
    pub o: usize,
    /// Its parent's window.
    pub cons: usize,
    pub start: Bits,
    /// Its resolution: its quanta are units of this bit.
    pub bits: usize,
}

impl Place {
    /// Where the residue starts: below the parent's window.
    #[must_use]
    pub const fn base(&self) -> usize {
        self.o + self.cons
    }
}

/// The tree: its root, an inner node at offset 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    root: Inner,
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            root: Inner::over_leaves(0, 0, Vec::new()),
        }
    }
}

/// Whether `leaf`, the child of a node over leaves whose residues start at
/// `base`, starts at or before `key`, whose 64 bits from the node's offset
/// read `w`: the leaf's word against them, and only a tie reads its residue
/// from the block.
fn starts_by(leaf: &LeafNode, w: u64, key: &[u8], base: usize) -> bool {
    match leaf.word().cmp(&w) {
        Ordering::Less => true,
        Ordering::Greater => false,
        Ordering::Equal => leaf.read_residue(|be| {
            cmp_bits(key, base, be, leaf.width()) != Ordering::Less
        }),
    }
}

impl Tree {
    /// The entry covering `key`; `None` before every leaf.
    #[must_use]
    pub fn locate(&self, key: &[u8]) -> Option<Slot> {
        let (mut node, mut offset, mut slot) = (&self.root, 0, Slot::ROOT);
        let mut before: Option<Slot> = None;
        loop {
            let cons = node.cons();
            let value = window(key, offset, cons as u32);
            match node.children() {
                Either::Left(inners) => {
                    let i =
                        inners.iter().filter(|n| n.prefix() <= value).count();
                    if i == 0 {
                        return before.and_then(|b| self.last_under(b));
                    }
                    if i >= 2 {
                        before = Some(slot.child(i - 2));
                    }
                    let here = slot.child(i - 1);
                    if inners[i - 1].prefix() < value {
                        return self.last_under(here);
                    }
                    (node, offset, slot) =
                        (&inners[i - 1], offset + cons, here);
                }
                Either::Right(leaves) => {
                    let base = offset + cons;
                    let w = window(key, offset, 64);
                    let i =
                        leaves.partition_point(|l| starts_by(l, w, key, base));
                    if i == 0 {
                        return before.and_then(|b| self.last_under(b));
                    }
                    let leaf = &leaves[i - 1];
                    let last = leaf.len().checked_sub(1)?;
                    // Past the leaf's window value: past every quantum but the
                    // last, whose run, if it has one, still parts the key.
                    if leaf.value(cons) < value {
                        return Some(slot.at(i - 1, in_run(leaf, last, key)));
                    }
                    let diff = quanta(leaf, base, key);
                    let entry = match diff {
                        Diff::At(q) => in_run(leaf, leaf.search(q), key),
                        Diff::Past => in_run(leaf, last, key),
                        Diff::Before => return None,
                    };
                    return Some(slot.at(i - 1, entry));
                }
            }
        }
    }

    /// The node `path` leads to.
    fn node(&self, path: &[u8]) -> Option<&Inner> {
        let mut node = &self.root;
        for &i in path {
            node = match node.children() {
                Either::Left(inners) => inners.get(usize::from(i))?,
                Either::Right(_) => return None,
            };
        }
        Some(node)
    }

    /// The node `path` leads to, to change.
    pub(super) fn node_mut(&mut self, path: &[u8]) -> Option<&mut Inner> {
        let mut node = &mut self.root;
        for &i in path {
            node = match node.children_mut() {
                Either::Left(inners) => inners.get_mut(usize::from(i))?,
                Either::Right(_) => return None,
            };
        }
        Some(node)
    }

    /// The leaf `at` names.
    #[must_use]
    pub fn leaf(&self, at: Slot) -> Option<&LeafNode> {
        match self.node(at.path())?.children() {
            Either::Right(leaves) => leaves.get(usize::from(at.leaf)),
            Either::Left(_) => None,
        }
    }

    /// The leaf `at` names, to change in place.
    pub fn leaf_mut(&mut self, at: Slot) -> Option<&mut LeafNode> {
        match self.node_mut(at.path())?.children_mut() {
            Either::Right(leaves) => leaves.get_mut(usize::from(at.leaf)),
            Either::Left(_) => None,
        }
    }

    /// The leaf `at` names, and where it lies.
    #[must_use]
    pub fn place(&self, at: Slot) -> Option<(&LeafNode, Place)> {
        let (mut node, mut o) = (&self.root, 0);
        let mut start = Bits::of(&[], 0);
        for &i in at.path() {
            let c = node.cons();
            let Either::Left(inners) = node.children() else {
                return None;
            };
            node = inners.get(usize::from(i))?;
            start.put(o, &Wide::small(node.prefix(), c));
            o += c;
        }
        let Either::Right(leaves) = node.children() else {
            return None;
        };
        let leaf = leaves.get(usize::from(at.leaf))?;
        let cons = node.cons();
        start.put(o, &Wide::small(leaf.value(cons), cons));
        start.put(o + cons, &leaf.residue());
        let bits = leaf.resolution();
        Some((
            leaf,
            Place {
                o,
                cons,
                start,
                bits,
            },
        ))
    }

    /// The first entry under the node `under` has reached.
    fn first_under(&self, under: Slot) -> Option<Slot> {
        let (mut node, mut slot) = (self.node(under.path())?, under);
        loop {
            match node.children() {
                Either::Left(inners) => {
                    node = inners.first()?;
                    slot = slot.child(0);
                }
                Either::Right(leaves) => {
                    return (!leaves.is_empty()).then(|| slot.at(0, 0));
                }
            }
        }
    }

    /// The last entry under the node `under` has reached.
    fn last_under(&self, under: Slot) -> Option<Slot> {
        let (mut node, mut slot) = (self.node(under.path())?, under);
        loop {
            match node.children() {
                Either::Left(inners) => {
                    slot = slot.child(inners.len().checked_sub(1)?);
                    node = inners.last()?;
                }
                Either::Right(leaves) => {
                    let leaf = leaves.last()?;
                    let last = leaf.len().checked_sub(1)?;
                    return Some(slot.at(leaves.len() - 1, last));
                }
            }
        }
    }

    /// The first entry, in key order.
    #[must_use]
    pub fn first(&self) -> Option<Slot> {
        self.first_under(Slot::ROOT)
    }

    /// The last entry, in key order.
    #[must_use]
    pub fn last(&self) -> Option<Slot> {
        self.last_under(Slot::ROOT)
    }

    /// The entry after `at`, in key order.
    #[must_use]
    pub fn next(&self, at: Slot) -> Option<Slot> {
        let node = self.node(at.path())?;
        let Either::Right(leaves) = node.children() else {
            return None;
        };
        let leaf = leaves.get(usize::from(at.leaf))?;
        if at.entry() + 1 < leaf.len() {
            return Some(at.with_entry(at.entry() + 1));
        }
        if usize::from(at.leaf) + 1 < leaves.len() {
            return Some(at.at(usize::from(at.leaf) + 1, 0));
        }
        for depth in (0..at.path().len()).rev() {
            let up = at.up_to(depth);
            let i = usize::from(at.path()[depth]);
            if i + 1 < self.node(up.path())?.len() {
                return self.first_under(up.child(i + 1));
            }
        }
        None
    }

    /// The entry before `at`, in key order.
    #[must_use]
    pub fn prev(&self, at: Slot) -> Option<Slot> {
        if at.entry() > 0 {
            return Some(at.with_entry(at.entry() - 1));
        }
        if at.leaf > 0 {
            let leaf = at.at(usize::from(at.leaf) - 1, 0);
            let len = self.leaf(leaf)?.len();
            return Some(leaf.with_entry(len.checked_sub(1)?));
        }
        for depth in (0..at.path().len()).rev() {
            let i = usize::from(at.path()[depth]);
            if i > 0 {
                return self.last_under(at.up_to(depth).child(i - 1));
            }
        }
        None
    }

    /// The first entry of the leaf after `at`'s, in key order.
    #[must_use]
    pub fn next_leaf(&self, at: Slot) -> Option<Slot> {
        let len = self.leaf(at)?.len();
        self.next(at.with_entry(len.checked_sub(1)?))
    }

    /// Bytes the tree holds.
    #[must_use]
    pub fn ram_bytes(&self) -> u64 {
        self.root.ram_bytes()
    }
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
/// back along the quantum's run while the run's page starts past the key.
fn in_run(leaf: &LeafNode, mut entry: usize, key: &[u8]) -> usize {
    while leaf.flags(entry) & RUN != 0
        && leaf
            .tail(entry)
            .is_some_and(|first| cmp_padded(key, first) == Ordering::Less)
    {
        entry -= 1;
    }
    entry
}
