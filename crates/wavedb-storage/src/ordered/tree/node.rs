//! The tree's inner node and the slot naming an entry by its path
//! ([RFC 0082] §2–§3, §7).
//!
//! An inner node is 16 bytes: its children — inner nodes or leaves, never
//! both — behind one pointer, and a word, its `prefix`, all 64 bits: its
//! value of its parent's window, what every probe reads. It reads the
//! `cons` bits of a key after that window, its own **window**, 0 to 64; a
//! child holds the keys of one value there. The `cons` is in the head of
//! the children's block, which a probe reads next anyway.
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use tools::{Either, ThinEither, ThinSlice};

use super::super::leaf::LeafNode;

/// Children a node holds at most, but for leaves no window can tell
/// apart.
pub const FANOUT: usize = 128;

/// Inner levels a path crosses at most; below them, leaves.
pub const MAX_DEPTH: usize = 16;

/// Widest window of a node over inner nodes.
pub const INNER_CONS: usize = 64;

/// Widest window of a node over leaves: the word of a leaf.
pub const LEAF_CONS: usize = 64;

/// The children of a node, the head of either block its window's width.
pub type Children = ThinEither<ThinSlice<Inner, u8>, ThinSlice<LeafNode, u8>>;

/// An inner node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inner {
    children: Children,
    word: u64,
}

impl Inner {
    /// A node over `inners`, its window `cons` bits.
    #[must_use]
    pub fn over_inners(prefix: u64, cons: usize, inners: Vec<Self>) -> Self {
        Self {
            children: ThinEither::new_left(
                ThinSlice::with_head(cons as u8, inners),
                0,
            ),
            word: prefix,
        }
    }

    /// A node over `leaves`, its window `cons` bits.
    #[must_use]
    pub fn over_leaves(
        prefix: u64,
        cons: usize,
        leaves: Vec<LeafNode>,
    ) -> Self {
        Self {
            children: ThinEither::new_right(
                ThinSlice::with_head(cons as u8, leaves),
                0,
            ),
            word: prefix,
        }
    }

    /// Its value of its parent's window.
    #[must_use]
    pub const fn prefix(&self) -> u64 {
        self.word
    }

    /// Its window's width, from the head of the side it holds.
    #[must_use]
    pub fn cons(&self) -> usize {
        match self.children.get() {
            Either::Left(inners) => usize::from(*inners.head()),
            Either::Right(leaves) => usize::from(*leaves.head()),
        }
    }

    pub const fn set_prefix(&mut self, prefix: u64) {
        self.word = prefix;
    }

    #[must_use]
    pub fn children(&self) -> Either<&[Self], &[LeafNode]> {
        self.children.slices()
    }

    pub fn children_mut(&mut self) -> Either<&mut [Self], &mut [LeafNode]> {
        self.children.slices_mut()
    }

    /// Children held.
    #[must_use]
    pub fn len(&self) -> usize {
        match self.children() {
            Either::Left(c) => c.len(),
            Either::Right(c) => c.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Change the children's slices themselves: insert, remove.
    pub fn edit<T>(
        &mut self,
        f: impl FnOnce(
            Either<&mut ThinSlice<Self, u8>, &mut ThinSlice<LeafNode, u8>>,
        ) -> T,
    ) -> T {
        self.children.with_mut(f)
    }

    /// Its children, out of it, and it left empty over leaves, its window
    /// as it was.
    pub fn take(&mut self) -> Either<Vec<Self>, Vec<LeafNode>> {
        let cons = self.cons() as u8;
        let empty =
            ThinEither::new_right(ThinSlice::with_head(cons, Vec::new()), 0);
        match std::mem::replace(&mut self.children, empty).into_inner() {
            Either::Left(inners) => Either::Left(inners.into_vec()),
            Either::Right(leaves) => Either::Right(leaves.into_vec()),
        }
    }

    /// Bytes the node alone holds: its 16, and its children's block head
    /// (length and window, padded).
    #[must_use]
    pub const fn own_ram_bytes() -> u64 {
        (size_of::<Self>() + 2 * size_of::<usize>()) as u64
    }

    /// Bytes its subtree holds, leaves and all.
    #[must_use]
    pub fn ram_bytes(&self) -> u64 {
        Self::own_ram_bytes()
            + match self.children() {
                Either::Left(c) => c.iter().map(Self::ram_bytes).sum::<u64>(),
                Either::Right(c) => c.iter().map(LeafNode::ram_bytes).sum(),
            }
    }
}

/// An entry, named by its path: the child taken at each inner level, the
/// leaf, the entry. Ordered as the keys are; valid until the index
/// changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot {
    path: [u8; MAX_DEPTH],
    depth: u8,
    pub(super) leaf: u16,
    pub(in super::super) entry: u16,
}

impl Slot {
    /// The root, before any child is taken.
    pub(super) const ROOT: Self = Self {
        path: [0; MAX_DEPTH],
        depth: 0,
        leaf: 0,
        entry: 0,
    };

    /// The inner child `i` of the node this slot has reached.
    pub(super) fn child(mut self, i: usize) -> Self {
        self.path[usize::from(self.depth)] = i as u8;
        self.depth += 1;
        self
    }

    /// Leaf `i` of the node reached, entry `entry`.
    pub(super) const fn at(mut self, leaf: usize, entry: usize) -> Self {
        self.leaf = leaf as u16;
        self.entry = entry as u16;
        self
    }

    /// The path's inner children.
    pub(super) fn path(&self) -> &[u8] {
        &self.path[..usize::from(self.depth)]
    }

    /// The path cut to its first `depth` children.
    pub(super) fn up_to(mut self, depth: usize) -> Self {
        self.path[depth..].fill(0);
        self.depth = depth as u8;
        self.leaf = 0;
        self.entry = 0;
        self
    }

    /// The entry within its leaf.
    #[must_use]
    pub const fn entry(&self) -> usize {
        self.entry as usize
    }

    /// Whether `other` names an entry of the same leaf.
    #[must_use]
    pub fn same_leaf(&self, other: &Self) -> bool {
        self.path() == other.path() && self.leaf == other.leaf
    }

    /// The same leaf's entry `entry`.
    #[must_use]
    pub const fn with_entry(mut self, entry: usize) -> Self {
        self.entry = entry as u16;
        self
    }
}
