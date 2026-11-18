//! A page index as a snapshot shows it: the tree's inner nodes and the
//! leaves, each leaf's entries read through its groups.

use tools::Either;

use super::header_view::{EntryInfo, GroupInfo, entry_info};
use crate::ordered::PageIndex;
use crate::ordered::tree::Inner;

/// What an inner node holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexChildren {
    /// Inner nodes below it.
    Nodes(Vec<IndexNode>),
    /// Leaves below it: how many (they are in [`SlotIndex::leaves`], in key
    /// order).
    Leaves(usize),
}

/// An inner node of the tree: it reads a window of its keys' bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexNode {
    /// The bit its window starts at.
    pub offset: usize,
    /// The window's width in bits.
    pub cons: usize,
    /// The bits of its keys' window that lead here.
    pub prefix: u64,
    /// Bytes the node alone takes in RAM (its children's are theirs).
    pub ram_bytes: u64,
    pub children: IndexChildren,
}

/// A leaf: up to 1024 entries, each a page or a hole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafInfo {
    /// Its start, the key bits it begins at, trailing zero bytes trimmed.
    pub start: Vec<u8>,
    /// Its resolution in bits: its quanta are units of this bit.
    pub bits: usize,
    /// Its parent's window: offset and width.
    pub parent_offset: usize,
    pub parent_cons: usize,
    /// Whether its entries carry their pages' counts.
    pub counted: bool,
    /// Bytes its block takes in RAM.
    pub bytes: usize,
    pub groups: Vec<GroupInfo>,
    pub entries: Vec<EntryInfo>,
    /// The key each entry's quantum stands for: the leaf's start plus the
    /// quantum at its resolution, trailing zero bytes trimmed (empty past
    /// the last key). One a entry, in order.
    pub keys: Vec<Vec<u8>>,
}

/// One slot's page index, rebuilt from the headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotIndex {
    pub struct_hash: u64,
    /// The slot this is the delta slot of, when its base is named by a
    /// header.
    pub delta_of: Option<u64>,
    pub counted: bool,
    pub root: IndexNode,
    pub leaves: Vec<LeafInfo>,
}

fn node(inner: &Inner, offset: usize) -> IndexNode {
    let cons = inner.cons();
    let children = match inner.children() {
        Either::Left(inners) => IndexChildren::Nodes(
            inners.iter().map(|i| node(i, offset + cons)).collect(),
        ),
        Either::Right(leaves) => IndexChildren::Leaves(leaves.len()),
    };
    IndexNode {
        offset,
        cons,
        prefix: inner.prefix(),
        ram_bytes: Inner::own_ram_bytes(),
        children,
    }
}

/// `index` of slot `struct_hash`, as the snapshot shows it.
pub(super) fn slot_index(
    struct_hash: u64,
    delta_of: Option<u64>,
    index: &PageIndex,
) -> SlotIndex {
    let leaves = index
        .leaves()
        .map(|(_, leaf, place)| {
            let layout = leaf.layout();
            let groups: Vec<_> =
                (0..leaf.groups()).map(|g| leaf.group(g)).collect();
            let entries: Vec<EntryInfo> = (0..leaf.len())
                .map(|i| {
                    let g = leaf.group_of(i);
                    entry_info(
                        layout,
                        leaf.entry(i),
                        (g, groups.get(g).copied()),
                        leaf.tail(i).map(<[u8]>::to_vec),
                    )
                })
                .collect();
            let keys = entries
                .iter()
                .map(|e| {
                    place
                        .start
                        .plus(place.bits, u32::from(e.quantum))
                        .map_or_else(Vec::new, |b| b.trimmed())
                })
                .collect();
            LeafInfo {
                start: place.start.trimmed(),
                bits: place.bits,
                parent_offset: place.o,
                parent_cons: place.cons,
                counted: layout.counted(),
                bytes: leaf.bytes(),
                groups: groups.into_iter().map(GroupInfo::of).collect(),
                entries,
                keys,
            }
        })
        .collect();
    SlotIndex {
        struct_hash,
        delta_of,
        counted: index.is_counted(),
        root: node(index.tree().root(), 0),
        leaves,
    }
}
