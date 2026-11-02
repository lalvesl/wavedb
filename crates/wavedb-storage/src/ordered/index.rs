//! A lane's page index: a tree of leaves, each holding the entries of up to
//! [`MAX_LEAF_ENTRIES`] pages ([RFC 0082]).
//!
//! Every key from the first leaf's start on belongs to exactly one entry —
//! the last starting at or before it — so a page boundary is always an
//! entry boundary and a lookup names one page, never two. Coverage may
//! reach over keys no page holds: a removed page's go to the entry before
//! it, and **holes** keep them where they must not move.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use super::bits::{Bits, Diff, Wide, first_difference};
use super::journal::Journal;
use super::leaf::{CALLER_FLAGS, Group, Layout, LeafNode, Pointed, RUN, Shape};
use super::tree::{Built, Place, Slot, Tree};

/// Entries a leaf holds at most once a round is done with it: one leaf,
/// restated whole, takes ~6 KiB of a header (at most 128 KiB, RFC 0079).
pub const MAX_LEAF_ENTRIES: usize = 1024;

/// Bytes a leaf's block holds at most once a round is done with it: what
/// its runs' keys add to a header's record (RFC 0088 splits a run too).
pub const MAX_LEAF_BYTES: usize = 12 << 10;

/// Quanta a leaf spans: a key past them is in its last entry.
pub const QUANTA: u32 = 1 << 16;

/// The resolution a leaf opens with where nothing tells it one: the first
/// 16 bits, as a range's quanta were.
const FIRST_BITS: usize = 16;

/// A page as the caller hands it to the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub address: u64,
    pub blocks: u64,
    /// [`PENDING`](super::PENDING), [`EVICTED`](super::EVICTED).
    pub flags: u8,
}

/// Where a key's page is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// The page whose coverage holds the key. Its blocks may be more than
    /// the page uses; the page's envelope carries its own length.
    Page { at: Slot, page: Placed },
    /// Keys no page covers: the key is absent.
    Hole(Slot),
    /// Before every leaf: the key is absent.
    Uncovered,
}

/// A lane's page index.
#[derive(Debug, Clone)]
pub struct PageIndex {
    /// The shape a group starts with.
    pub(super) seed: Shape,
    pub(super) layout: Layout,
    pub(super) tree: Tree,
    /// Leaves held.
    pub(super) leaves: usize,
    /// What changed since a header last named it.
    pub(super) journal: Journal,
}

impl PageIndex {
    /// An empty index whose groups start with `seed`.
    #[must_use]
    pub fn new(seed: Shape) -> Self {
        Self {
            seed,
            layout: Layout::PLAIN,
            tree: Tree::default(),
            leaves: 0,
            journal: Journal::new(),
        }
    }

    /// The same index, empty, counting each page's entries ([RFC 0078]
    /// §7) — a list's lane, whose entries carry a count.
    ///
    /// [RFC 0078]: ../../../../rfcs/0078-ordered-lanes-over-a-quantized-page-index-WIP.md
    #[must_use]
    pub const fn counting(mut self) -> Self {
        self.layout = Layout::COUNTED;
        self
    }

    /// Whether each page's entries are counted.
    #[must_use]
    pub const fn is_counted(&self) -> bool {
        self.layout.counted()
    }

    /// Where `key`'s page is.
    #[must_use]
    pub fn find(&self, key: &[u8]) -> Found {
        self.tree
            .locate(key)
            .and_then(|at| self.at(at))
            .unwrap_or(Found::Uncovered)
    }

    /// The tree, to read (RFC 0089).
    #[cfg(feature = "inspection")]
    #[must_use]
    pub const fn tree(&self) -> &Tree {
        &self.tree
    }

    /// What `at` names.
    #[must_use]
    pub fn at(&self, at: Slot) -> Option<Found> {
        let leaf = self.tree.leaf(at)?;
        let i = at.entry();
        if i >= leaf.len() {
            return None;
        }
        let flags = leaf.flags(i) & CALLER_FLAGS;
        Some(match leaf.page(i) {
            Some((address, blocks)) => Found::Page {
                at,
                page: Placed {
                    address,
                    blocks,
                    flags,
                },
            },
            None => Found::Hole(at),
        })
    }

    /// The entry after `at`, in key order.
    #[must_use]
    pub fn next(&self, at: Slot) -> Option<Slot> {
        self.tree.next(at)
    }

    /// The entry before `at`, in key order.
    #[must_use]
    pub fn prev(&self, at: Slot) -> Option<Slot> {
        self.tree.prev(at)
    }

    /// The last entry, in key order.
    #[must_use]
    pub fn last(&self) -> Option<Slot> {
        self.tree.last()
    }

    /// The quantum `key` falls in within `at`'s leaf: `QUANTA` past its
    /// quanta, `None` before its start.
    #[must_use]
    pub fn quantum_of(&self, at: Slot, key: &[u8]) -> Option<u32> {
        self.quantizer(at)(key)
    }

    /// [`Self::quantum_of`] for many keys in `at`'s leaf: where the leaf
    /// lies found once.
    pub fn quantizer(&self, at: Slot) -> impl Fn(&[u8]) -> Option<u32> + '_ {
        let placed = self.tree.place(at);
        move |key| placed.as_ref().and_then(|(leaf, p)| quantum(leaf, p, key))
    }

    /// Put a first page where `key` has none: a hole is filled, and before
    /// every leaf a new one opens at it. `None` when `key` already has a
    /// page, or `page` is larger than any size unit can say.
    pub fn place(&mut self, key: &[u8], page: Placed) -> Option<Slot> {
        match self.find(key) {
            Found::Page { .. } => None,
            Found::Hole(at) => self.retarget(at, page),
            Found::Uncovered => self.open(key, page),
        }
    }

    /// Open a leaf at `key` holding `page` alone: before the first leaf,
    /// so its start tells the key from that leaf's, and its quanta are the
    /// 16 bits after the bit they part at.
    fn open(&mut self, key: &[u8], page: Placed) -> Option<Slot> {
        let next = self.tree.first().and_then(|at| self.tree.place(at));
        let bits = next
            .and_then(|(_, p)| first_difference(key, p.start.bytes()))
            .map_or(FIRST_BITS, |d| (d + 16).min(super::bits::DEPTH));
        let start = Bits::of(key, bits);
        let leaf = self.one_page(page)?;
        self.add_leaf(Built::new(start, bits, leaf));
        self.tree.locate(key)
    }

    /// A leaf holding `page` alone at quantum 0, in a group based at it.
    pub(super) fn one_page(&self, page: Placed) -> Option<LeafNode> {
        let group = Group {
            first: 0,
            base_block: page.address,
            shape: self.seed.sized_for(page.blocks)?,
        };
        let field = group.encode(self.layout, page.address, page.blocks)?;
        let word = self.layout.word(0, page.flags & CALLER_FLAGS, 0, field);
        Some(self.leaf_of(&[group], &[word], &[]))
    }

    /// A leaf of these parts, its position set when it is placed.
    pub(super) fn leaf_of(
        &self,
        groups: &[Group],
        entries: &[u64],
        tails: &[Vec<u8>],
    ) -> LeafNode {
        LeafNode::new(
            self.layout,
            0,
            &Wide::small(0, 0),
            groups,
            entries,
            tails,
        )
    }

    /// Point `at` — a page or a hole — at `page`: rewritten elsewhere, or
    /// filled. A page its group cannot reach gets a group of its own.
    /// Returns where the entry is now; `None` when `at` names nothing or
    /// `page` is larger than any size unit can say.
    pub fn retarget(&mut self, at: Slot, page: Placed) -> Option<Slot> {
        let at = self.room_for_groups(at)?;
        let leaf = self.tree.leaf_mut(at)?;
        let i = at.entry();
        if i >= leaf.len() {
            return None;
        }
        let pointed = leaf.point(i, Some((page.address, page.blocks)))?;
        let word = leaf.entry(i);
        let kept = leaf.layout().flags(word) & RUN;
        let flags = (page.flags & CALLER_FLAGS) | kept;
        leaf.set_entry(i, leaf.layout().with_flags(word, flags));
        match pointed {
            Pointed::InPlace => self.note_entry(at),
            Pointed::Regrouped => self.note_whole(at),
        }
        Some(at)
    }

    /// `at`, after its leaf is split if its groups are near what a leaf
    /// counts — a page out of reach adds two.
    pub(super) fn room_for_groups(&mut self, at: Slot) -> Option<Slot> {
        let leaf = self.tree.leaf(at)?;
        if u8::try_from(leaf.groups() + 2).is_ok() || leaf.len() < 2 {
            return Some(at);
        }
        let key = self.key_of(at)?;
        self.split(at, leaf.len() / 2);
        self.tree.locate(&key)
    }

    /// Change the flags kept beside `at`'s page.
    pub fn set_flags(&mut self, at: Slot, flags: u8) -> Option<()> {
        let leaf = self.tree.leaf_mut(at)?;
        let i = at.entry();
        if i >= leaf.len() {
            return None;
        }
        let word = leaf.entry(i);
        let layout = leaf.layout();
        let flags = (flags & CALLER_FLAGS) | (layout.flags(word) & RUN);
        leaf.set_entry(i, layout.with_flags(word, flags));
        self.note_entry(at);
        Some(())
    }

    /// Drop `at`'s entry: its keys go to the entry before it, or, for the
    /// first of a leaf, to the one after. A leaf left empty goes.
    pub fn remove(&mut self, at: Slot) -> Option<()> {
        let len = self.tree.leaf(at)?.len();
        if at.entry() >= len {
            return None;
        }
        // Named before it may go: a leaf gone is named by its start.
        self.note_whole(at);
        if len == 1 {
            self.tree.remove(at)?;
            self.leaves -= 1;
            return Some(());
        }
        let leaf = self.tree.leaf_mut(at)?;
        let first_tail = (at.entry() == 0)
            .then(|| leaf.first_tail().map(<[u8]>::to_vec))
            .flatten();
        leaf.remove_entry(at.entry());
        if at.entry() == 0 {
            // The new first entry starts where the leaf does, a page of
            // its own — or, where the leaf began inside a run, still the
            // run's page from the removed one's first key on: the leaf before
            // it holds the keys below, and the leaf must stay told apart
            // from it.
            leaf.unrun(0);
            let word = leaf.layout().with_q(leaf.entry(0), 0);
            leaf.set_entry(0, word);
            if let Some(tail) = first_tail {
                leaf.make_run(0, &tail);
            }
        }
        Some(())
    }

    /// Put `b` in the tree, counted.
    pub(super) fn add_leaf(&mut self, b: Built) {
        self.journal.whole(b.name());
        self.tree.insert(b);
        self.leaves += 1;
    }
}

/// The quantum `key` falls in within `leaf`, placed at `place`.
pub(super) fn quantum(
    leaf: &LeafNode,
    place: &Place,
    key: &[u8],
) -> Option<u32> {
    let base = place.base();
    let shared =
        first_difference(key, place.start.bytes()).unwrap_or(usize::MAX);
    if shared < base {
        // Off the leaf's path: past its keys, or before them.
        let after = super::bits::window(key, shared, 1) == 1;
        return after.then_some(QUANTA);
    }
    match super::tree::quanta(leaf, base, key) {
        Diff::Before => None,
        Diff::At(q) => Some(u32::from(q)),
        Diff::Past => Some(QUANTA),
    }
}
