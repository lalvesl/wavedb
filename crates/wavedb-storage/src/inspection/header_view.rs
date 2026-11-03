//! A header as a snapshot shows it: what it names, and each type's index
//! diffs (the [`LeafRecord`]s a batch wrote).

use crate::header::{Header, HeaderLink, TypeEntry};
use crate::ordered::leaf::{EVICTED, Group, Layout, PENDING, RUN};
use crate::ordered::{GroupRecord, LeafRecord};

/// A header's place: its first block and its length in blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub addr: u64,
    pub blocks: u16,
}

impl Link {
    /// The link, if it leads anywhere.
    #[must_use]
    pub const fn of(link: HeaderLink) -> Option<Self> {
        if link.is_some() {
            Some(Self {
                addr: link.at,
                blocks: link.blocks,
            })
        } else {
            None
        }
    }
}

/// How a header stands in the snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderState {
    /// In the chain a reopen reads: a root, or one the walk named.
    Live,
    /// Below the root and still in the files, but no reopen reads it.
    Dead,
    /// Above the newest whole batch: a window cut, or still being written.
    Incomplete,
}

/// A group of a leaf or of a record: entries counting from a base of their
/// own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupInfo {
    /// Its first entry.
    pub first: u16,
    /// The block its addresses count from.
    pub base_block: u64,
    /// Blocks an address unit is, and a size unit (`0, 0`: a shape that is
    /// not one).
    pub address_factor: u8,
    pub size_factor: u8,
}

/// An entry of a leaf: one page of the index, or a hole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryInfo {
    /// Its quantum, counted from the leaf's start.
    pub quantum: u16,
    /// The raw flags (`PENDING` 1, `EVICTED` 2, `RUN` 4).
    pub flags: u8,
    /// Whether it begins a run of pages whose keys collide past 64 bytes.
    pub run: bool,
    pub pending: bool,
    pub evicted: bool,
    /// Records its page holds, in a list's lane (`None` elsewhere;
    /// 4095 means "read it").
    pub count: Option<u16>,
    /// The group it counts through.
    pub group: usize,
    /// The page, `(address, blocks)`; `None` for a hole.
    pub page: Option<(u64, u64)>,
    /// A run's later page's first key, where the leaf holds one.
    pub tail: Option<Vec<u8>>,
}

impl GroupInfo {
    pub(super) const fn of(group: Group) -> Self {
        Self {
            first: group.first,
            base_block: group.base_block,
            address_factor: group.shape.address_factor(),
            size_factor: group.shape.size_factor(),
        }
    }

    fn of_record(record: GroupRecord) -> Self {
        record.group().map_or(
            Self {
                first: record.first,
                base_block: record.base_block,
                address_factor: 0,
                size_factor: 0,
            },
            Self::of,
        )
    }
}

/// The entry `word` is, read through `group`.
pub(super) fn entry_info(
    layout: Layout,
    word: u64,
    group: (usize, Option<Group>),
    tail: Option<Vec<u8>>,
) -> EntryInfo {
    let flags = layout.flags(word);
    EntryInfo {
        quantum: layout.q(word),
        flags,
        run: flags & RUN != 0,
        pending: flags & PENDING != 0,
        evicted: flags & EVICTED != 0,
        count: layout.counted().then(|| layout.count(word)),
        group: group.0,
        page: group.1.and_then(|g| g.decode(layout, layout.field(word))),
        tail,
    }
}

/// What kind of record a header holds for a leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    /// The leaf in full.
    Whole,
    /// Some of its entries, with its groups restated.
    Entries,
    /// No leaf starts there any more.
    Gone,
}

/// One leaf's record in a header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafDiff {
    /// The leaf's name (its trimmed start, escaped, and a run's tail).
    pub name: Vec<u8>,
    pub kind: DiffKind,
    /// A whole record's start (trimmed) and resolution in bits.
    pub start: Option<Vec<u8>>,
    pub bits: Option<u16>,
    pub counted: bool,
    pub groups: Vec<GroupInfo>,
    /// Its entries: all of a whole record's, those restated otherwise.
    pub entries: Vec<EntryInfo>,
    /// A whole record's runs' later pages' first keys.
    pub tails: Vec<Vec<u8>>,
}

/// A type (slot) a header names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderType {
    pub struct_hash: u64,
    /// The ranges its index holds as of this header.
    pub ranges: u32,
    /// The header before this with entries for it.
    pub last: Option<Link>,
    pub changed: Vec<LeafDiff>,
}

/// A header of a data shard's chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderInfo {
    pub addr: u64,
    pub blocks: u16,
    /// The data shard, among all of the database's.
    pub data_shard: usize,
    pub end_of_batch: bool,
    pub prev: Option<Link>,
    /// The lowest header a walk rooted here reads.
    pub horizon: u64,
    /// The newest roots block written before it, on disk.
    pub roots: Option<u64>,
    pub state: HeaderState,
    pub types: Vec<HeaderType>,
}

const fn layout(counted: bool) -> Layout {
    if counted {
        Layout::COUNTED
    } else {
        Layout::PLAIN
    }
}

fn diff(record: &LeafRecord) -> LeafDiff {
    match record {
        LeafRecord::Whole(w) => {
            let layout = layout(w.counted);
            let firsts: Vec<usize> =
                w.groups.iter().map(|g| usize::from(g.first)).collect();
            let groups: Vec<Option<Group>> =
                w.groups.iter().map(|g| g.group().ok()).collect();
            let entries = w
                .words()
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(i, word)| {
                    let g = firsts.partition_point(|&f| f <= i);
                    let g = g.saturating_sub(1);
                    let group = groups.get(g).copied().flatten();
                    entry_info(layout, word, (g, group), None)
                })
                .collect();
            LeafDiff {
                name: w.name(),
                kind: DiffKind::Whole,
                start: Some(w.start.clone()),
                bits: Some(w.bits),
                counted: w.counted,
                groups: w
                    .groups
                    .iter()
                    .map(|&g| GroupInfo::of_record(g))
                    .collect(),
                entries,
                tails: w.tails.clone(),
            }
        }
        LeafRecord::Entries {
            name,
            counted,
            groups,
            entries,
        } => {
            let layout = layout(*counted);
            let entries = entries
                .iter()
                .map(|e| {
                    let g = usize::from(e.group);
                    let group = groups.get(g).and_then(|g| g.group().ok());
                    entry_info(layout, e.word, (g, group), None)
                })
                .collect();
            LeafDiff {
                name: name.clone(),
                kind: DiffKind::Entries,
                start: None,
                bits: None,
                counted: *counted,
                groups: groups
                    .iter()
                    .map(|&g| GroupInfo::of_record(g))
                    .collect(),
                entries,
                tails: Vec::new(),
            }
        }
        LeafRecord::Gone { name } => LeafDiff {
            name: name.clone(),
            kind: DiffKind::Gone,
            start: None,
            bits: None,
            counted: false,
            groups: Vec::new(),
            entries: Vec::new(),
            tails: Vec::new(),
        },
    }
}

fn type_info(entry: &TypeEntry) -> HeaderType {
    HeaderType {
        struct_hash: entry.struct_hash,
        ranges: entry.ranges,
        last: Link::of(entry.last),
        changed: entry.changed.iter().map(diff).collect(),
    }
}

/// `header` as the snapshot shows it, data shard `shard`'s.
pub(super) fn header_info(
    header: &Header,
    shard: usize,
    state: HeaderState,
) -> HeaderInfo {
    HeaderInfo {
        addr: header.at,
        blocks: header.blocks,
        data_shard: shard,
        end_of_batch: header.end_of_batch,
        prev: Link::of(header.prev),
        horizon: header.horizon,
        roots: (header.roots != crate::header::NO_FILE).then_some(header.roots),
        state,
        types: header.types.iter().map(type_info).collect(),
    }
}
