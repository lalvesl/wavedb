//! What the store asks of an index besides lookups: walking its pages,
//! naming a page by a key, its counts and flags, sizing a page.

use super::index::{Found, PageIndex, Placed};
use super::leaf::{
    CALLER_FLAGS, COUNT_SATURATED, GROUP_BYTES, LeafNode, RUN, Shape,
};
use super::tree::{Place, Slot};

impl PageIndex {
    /// How many entries `at`'s page holds — `None` where the index counts
    /// nothing, or the page holds [`COUNT_SATURATED`] or more.
    #[must_use]
    pub fn count_at(&self, at: Slot) -> Option<u64> {
        if !self.is_counted() {
            return None;
        }
        let leaf = self.tree.leaf(at)?;
        let n = leaf.layout().count(leaf.entry(at.entry()));
        (n < COUNT_SATURATED).then_some(u64::from(n))
    }

    /// `at`'s page holds `n` entries — kept in a counted index, saturating
    /// at [`COUNT_SATURATED`].
    pub fn set_count(&mut self, at: Slot, n: usize) -> Option<()> {
        if !self.is_counted() {
            return None;
        }
        let leaf = self.tree.leaf_mut(at)?;
        let i = at.entry();
        if i >= leaf.len() {
            return None;
        }
        let n = u16::try_from(n)
            .unwrap_or(COUNT_SATURATED)
            .min(COUNT_SATURATED);
        let layout = leaf.layout();
        let word = leaf.entry(i);
        if layout.count(word) != n {
            leaf.set_entry(i, layout.with_count(word, n));
            self.note_entry(at);
        }
        Some(())
    }

    /// The shape new groups take.
    #[must_use]
    pub const fn seed(&self) -> Shape {
        self.seed
    }

    /// Leaves held.
    #[must_use]
    pub const fn leaf_count(&self) -> usize {
        self.leaves
    }

    /// Pages and holes under every leaf.
    #[must_use]
    pub fn entries(&self) -> usize {
        self.leaves().map(|(_, leaf, _)| leaf.len()).sum()
    }

    /// Bytes an entry takes.
    #[must_use]
    pub const fn entry_bytes(&self) -> u64 {
        self.layout.bytes() as u64
    }

    /// Bytes a group takes: what a group folded into its neighbour gives
    /// back.
    #[must_use]
    pub const fn group_bytes(&self) -> u64 {
        GROUP_BYTES as u64
    }

    /// The RAM the index holds: its nodes, leaves and their blocks.
    #[must_use]
    pub fn ram_bytes(&self) -> u64 {
        self.tree.ram_bytes()
    }

    /// The blocks a page of `blocks` is given, so its entry names its run
    /// exactly ([`Shape::canonical`]).
    #[must_use]
    pub const fn canonical(&self, blocks: u64) -> u64 {
        self.seed.canonical(blocks)
    }

    /// Every leaf in key order: its first entry's slot, the leaf, where it
    /// lies.
    pub fn leaves(
        &self,
    ) -> impl Iterator<Item = (Slot, &LeafNode, Place)> + '_ {
        let mut at = self.tree.first();
        std::iter::from_fn(move || {
            let here = at?;
            let (leaf, place) = self.tree.place(here)?;
            at = self.tree.next_leaf(here);
            Some((here, leaf, place))
        })
    }

    /// Every entry — page or hole — in key order: its slot, its page if it
    /// is one.
    pub fn entries_all(
        &self,
    ) -> impl Iterator<Item = (Slot, Option<Placed>)> + '_ {
        self.leaves().flat_map(|(at, leaf, _)| {
            (0..leaf.len()).map(move |i| {
                let flags = leaf.flags(i) & CALLER_FLAGS;
                let page = leaf.page(i).map(|(address, blocks)| Placed {
                    address,
                    blocks,
                    flags,
                });
                (at.with_entry(i), page)
            })
        })
    }

    /// Every page, in key order, with its slot.
    pub fn pages(&self) -> impl Iterator<Item = (Slot, Placed)> + '_ {
        self.entries_all()
            .filter_map(|(at, page)| Some((at, page?)))
    }

    /// A key that finds `at`: its quantum's first, or for a run's later
    /// page its own first key.
    #[must_use]
    pub fn key_of(&self, at: Slot) -> Option<Vec<u8>> {
        let (leaf, place) = self.tree.place(at)?;
        let i = at.entry();
        if i >= leaf.len() {
            return None;
        }
        if let Some(tail) = leaf.tail(i) {
            return Some(tail.to_vec());
        }
        let start = place.start.plus(place.bits, u32::from(leaf.q(i)))?;
        let len = place.bits.max(start.precision()).div_ceil(8);
        Some(start.bytes()[..len].to_vec())
    }

    /// The flags beside `at`'s entry, page or hole.
    #[must_use]
    pub fn flags_at(&self, at: Slot) -> Option<u8> {
        let leaf = self.tree.leaf(at)?;
        (at.entry() < leaf.len()).then(|| leaf.flags(at.entry()) & CALLER_FLAGS)
    }

    /// A page `at`'s group can always address, standing in for one whose
    /// address is not known yet: the group's base, one size unit. A round
    /// fills holes and cuts pages with it, and points the entries at the
    /// real runs once its window is placed.
    #[must_use]
    pub fn placeholder_at(&self, at: Slot, flags: u8) -> Option<Placed> {
        let leaf = self.tree.leaf(at)?;
        let (address, blocks) =
            leaf.group(leaf.group_of(at.entry())).stand_in();
        Some(Placed {
            address,
            blocks,
            flags,
        })
    }

    /// Make `at`'s entry a hole carrying `flags`: its keys stay its own,
    /// with no page — a page emptied whose keys another store must still
    /// learn are gone.
    pub fn punch(&mut self, at: Slot, flags: u8) -> Option<()> {
        let leaf = self.tree.leaf_mut(at)?;
        let i = at.entry();
        if i >= leaf.len() {
            return None;
        }
        leaf.point(i, None)?;
        let layout = leaf.layout();
        let word = leaf.entry(i);
        let flags = (flags & CALLER_FLAGS) | (layout.flags(word) & RUN);
        leaf.set_entry(i, layout.with_count(layout.with_flags(word, flags), 0));
        self.note_entry(at);
        Some(())
    }

    /// The first entry whose coverage reaches `key` or lies past it: the
    /// one covering `key`, or — before every leaf — the first.
    #[must_use]
    pub fn slot_from(&self, key: &[u8]) -> Option<Slot> {
        match self.find(key) {
            Found::Page { at, .. } | Found::Hole(at) => Some(at),
            Found::Uncovered => self.tree.first(),
        }
    }

    /// Whether `at` is its leaf's only entry: removing it removes the
    /// leaf, and its keys go to the leaf before.
    #[must_use]
    pub fn is_alone(&self, at: Slot) -> bool {
        self.tree.leaf(at).is_some_and(|leaf| leaf.len() == 1)
    }

    /// Whether `b` is the entry right after `a` in one leaf.
    #[must_use]
    pub fn follows(&self, a: Slot, b: Slot) -> bool {
        a.same_leaf(&b) && a.entry() + 1 == b.entry()
    }

    /// The page at `at`, if a page is there.
    #[must_use]
    pub fn page_at(&self, at: Slot) -> Option<Placed> {
        match self.at(at)? {
            Found::Page { page, .. } => Some(page),
            _ => None,
        }
    }
}

impl PageIndex {
    /// Groups held under every leaf: what a regroup gathers.
    #[must_use]
    pub fn group_count(&self) -> usize {
        self.leaves().map(|(_, leaf, _)| leaf.groups()).sum()
    }

    /// The group `at`'s entry is read through: its leaf's start and the
    /// group's place in the leaf.
    #[must_use]
    pub fn group_at(&self, at: Slot) -> Option<(Vec<u8>, usize)> {
        let (leaf, place) = self.tree.place(at)?;
        (at.entry() < leaf.len())
            .then(|| (place.start.trimmed(), leaf.group_of(at.entry())))
    }
}

impl PageIndex {
    /// Entries that are a run's later pages: keys that collide past the
    /// index's depth (RFC 0082 §6).
    #[must_use]
    pub fn collisions(&self) -> usize {
        self.leaves()
            .map(|(_, leaf, _)| {
                (0..leaf.len())
                    .filter(|&i| leaf.flags(i) & RUN != 0)
                    .count()
            })
            .sum()
    }
}
