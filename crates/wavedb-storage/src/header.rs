//! The header that closes every batch ([RFC 0072] §3) — today the head of
//! every uploaded file ([RFC 0070] §5–§6) — and the chain the headers form,
//! which a reconstruction walks.
//!
//! - **A header names the types its batch changed**, each with the ranges
//!   its index holds, the ranges that changed (RFC 0078 §6),
//!   and `last` — the header before it with entries for that type.
//!   Following `last`, a type's index is rebuilt newest first.
//! - **Spare room restates old addresses** (`crate::upload_file`): the type
//!   restated longest ago gets its addresses rewritten from a rotating
//!   cursor, so every type — one never written included — keeps appearing
//!   near the head of the chain and a reconstruction reads a bounded number
//!   of headers.
//! - **`prev` names the header before**, whatever types it holds: the way
//!   back to a type the newer headers do not name, and the check that a
//!   batch spread over several headers is whole — every header back to the
//!   previous `end_of_batch` present.
//! - **`horizon` bounds the way back**: every type that existed when the
//!   header was written is named at or above it (the spare room's
//!   rotations, `crate::restate::horizon`), so a walk rooted here never
//!   reads below it, and a registered type still unnamed there is new — and
//!   empty.
//!
//! No hash links the headers: nothing is written twice — a file number is
//! never reused, every PUT is create-only — so a header's crc and its own
//! `at` are the whole check.
//!
//! [RFC 0070]: ../../../rfcs/0070-object-storage-backend.md
//! [RFC 0072]: ../../../rfcs/0072-the-settle-is-the-durability-point.md

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use wavedb_core::wire::{CRC_PREFIX_LEN, END_BYTES, WaveWire, decode, encode};

use crate::block::{BLOCK_SIZE, Run};
use crate::error::{StorageError, StorageResult};
use crate::ordered::LeafRecord;

/// "No such header" in a link.
pub const NO_FILE: u64 = u64::MAX;

/// Where a header is and how many blocks it takes ([RFC 0079] §1): every
/// link to a header carries its length, so following one is one read of
/// exactly the header.
///
/// [RFC 0079]: ../../../rfcs/0079-headers-sized-to-their-change-WIP.md
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, WaveWire)]
pub struct HeaderLink {
    /// The block it starts at ([`NO_FILE`]: no header).
    pub at: u64,
    /// Its length in 4 KiB blocks.
    pub blocks: u16,
}

impl HeaderLink {
    /// No header.
    pub const NONE: Self = Self {
        at: NO_FILE,
        blocks: 0,
    };

    /// The header of `blocks` blocks at `at`.
    #[must_use]
    pub const fn new(at: u64, blocks: u16) -> Self {
        Self { at, blocks }
    }

    /// This link, if it leads anywhere.
    #[must_use]
    pub const fn some(self) -> Option<Self> {
        if self.at == NO_FILE { None } else { Some(self) }
    }

    /// Whether it leads anywhere.
    #[must_use]
    pub const fn is_some(self) -> bool {
        self.at != NO_FILE
    }

    /// The blocks it takes.
    #[must_use]
    pub const fn run(self) -> Run {
        Run::new(self.at, self.blocks as u64)
    }

    /// The bytes it takes.
    #[must_use]
    pub const fn byte_len(self) -> u64 {
        self.blocks as u64 * BLOCK_SIZE as u64
    }
}

/// The header closing a batch, or a part of one.
#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct Header {
    /// Where this header is — the file's own number: a copy of it under
    /// another key is not it.
    pub at: u64,
    /// The blocks it takes, its trailer in the last: with `at`, the link that
    /// names it, for a reconstruction that found it from the file's end.
    pub blocks: u16,
    /// The header before this one ([`HeaderLink::NONE`] for the first).
    pub prev: HeaderLink,
    /// The lowest header a walk rooted here reads: every type that existed
    /// when this one was written is named at or above it.
    pub horizon: u64,
    /// The data shard it belongs to, by its position in its storage shard
    /// (RFC 0073 §5): a `prev` or a `last` landing on another's header is
    /// corrupt.
    pub shard: u32,
    /// On disk: the newest roots block written before this header
    /// ([`NO_FILE`] before any; `crate::roots`) — where a reconstruction
    /// that found this header goes for every data shard's root.
    pub roots: u64,
    /// Whether this header ends a batch: with the headers before it, it
    /// holds every write up to a point and none in part. A reconstruction
    /// roots only in one.
    pub end_of_batch: bool,
    /// The types this header names: changed, then restated.
    pub types: Vec<TypeEntry>,
    /// On disk, in disk + object mode: the object store's directories, the
    /// same way — each entry's `last` the disk header before with an entry
    /// for that type's remote directory. Empty in an object store's file.
    pub remote: Vec<TypeEntry>,
    /// On disk, in disk + object mode: where the object store's chain of
    /// files stands. `None` in an object store's file.
    pub chain: Option<ChainRecord>,
}

/// One type in a header.
#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct TypeEntry {
    pub struct_hash: u64,
    /// The ranges the type's index holds as of this header ([RFC 0078]):
    /// a rebuild is done once it knows that many.
    ///
    /// [RFC 0078]: ../../../rfcs/0078-ordered-lanes-over-a-quantized-page-index-WIP.md
    pub ranges: u32,
    /// The header before this one with entries for this type
    /// ([`HeaderLink::NONE`]).
    pub last: HeaderLink,
    /// The ranges the batch changed, then those the spare room restates.
    pub changed: Vec<LeafRecord>,
}

/// Bytes a type's entry takes with no `changed` record: its stack, and its
/// end in the list of entries (RFC 0086).
pub const ENTRY_BYTES: usize = TypeEntry::STACK_SIZE + END_BYTES;

/// A header's encoded length with no type in it.
pub const BARE_BYTES: usize = 4 + CRC_PREFIX_LEN + Header::STACK_SIZE;

impl Header {
    /// Its encoded length (`[len u32][crc][wire]`), without encoding it.
    pub fn encoded_len(&self) -> usize {
        BARE_BYTES + self.heap_size()
    }

    /// `[len u32 LE][crc32][wire]` — the envelope a page uses.
    pub fn encode(&self) -> Vec<u8> {
        let payload = encode(self).checked().to_bytes();
        let mut out = Vec::with_capacity(4 + payload.len());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    /// Read a header from the bytes its first block starts — past the page
    /// it shares that block with, if the block is its last and its trailer
    /// says so (RFC 0081 §1).
    ///
    /// # Errors
    /// [`StorageError::Corrupt`] when the bytes are not a header.
    pub fn decode(bytes: &[u8]) -> StorageResult<Self> {
        let first = bytes.get(..crate::block::BLOCK_SIZE).unwrap_or(bytes);
        let bytes = bytes
            .get(crate::trailer::offset_of(first)..)
            .ok_or(StorageError::Corrupt("header offset"))?;
        let len = bytes
            .get(..4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or(StorageError::Corrupt("header length"))?
            as usize;
        let envelope = bytes
            .get(4..4 + len)
            .ok_or(StorageError::Corrupt("header cut short"))?;
        decode(envelope)
            .checked()
            .value()
            .map_err(|_| StorageError::Corrupt("header"))
    }
}

/// Where a type stands in the chain of headers. RAM only but `last`, which
/// the newest headers record; after a reopen the rotation starts over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rotation {
    /// The newest header with entries for the type.
    pub last: HeaderLink,
    /// The start of the range restated last: the next restates from the
    /// one after it (`None`: from the first).
    pub cursor: Option<Vec<u8>>,
    /// The header in which spare room last restated it — what the spare
    /// room is handed out by, the oldest first. `None`: never.
    pub shifted: Option<u64>,
    /// The header the running rotation began in.
    pub began: Option<u64>,
    /// The header the last whole rotation began in: every bucket of the type
    /// is named at or after it, so a reconstruction reads nothing older for
    /// it (`crate::restate::horizon`).
    pub covered: Option<u64>,
}

impl Default for Rotation {
    fn default() -> Self {
        Self {
            last: HeaderLink::NONE,
            cursor: None,
            shifted: None,
            began: None,
            covered: None,
        }
    }
}

/// Where an object-backed store's chain of files stands — in RAM, and
/// recorded in the disk's headers ([`ChainRecord`]).
#[derive(Debug, Default, Clone)]
pub struct Chain {
    /// The next remote block an upload writes at.
    pub end: u64,
    /// The oldest live file.
    pub start: u64,
    /// The newest section header uploaded, once anything was.
    pub tail: Option<HeaderLink>,
    /// The newest one ending a batch — this data shard's root in the object
    /// store's roots blocks (RFC 0073 §8).
    pub cut: Option<HeaderLink>,
    /// The newest roots block written at a file's head.
    pub roots: Option<u64>,
    /// The newest section's horizon ([`Header::horizon`]): where the next
    /// one's stays until the rotations pass it.
    pub floor: u64,
    /// Per type: where it stands in the chain.
    pub types: BTreeMap<u64, Rotation>,
    /// RAM only: the section headers written since the store opened at or
    /// above the floor — the walk a recovery from the newest makes, as far
    /// as this store knows it (RFC 0079 §5).
    pub walk: BTreeSet<u64>,
    /// RAM only: headers written since the last restating one, and when
    /// that was (or the first header since the store opened).
    pub since_restate: usize,
    pub restated_at: Option<Instant>,
}

/// A [`Chain`] as an addressing chunk records it.
#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
pub struct ChainRecord {
    pub end: u64,
    pub start: u64,
    pub tail: HeaderLink,
    pub cut: HeaderLink,
    pub roots: u64,
    pub floor: u64,
    pub last: Vec<(u64, HeaderLink)>,
}

impl Chain {
    /// The newest header with entries for `struct_hash`.
    pub fn last(&self, struct_hash: u64) -> HeaderLink {
        self.types
            .get(&struct_hash)
            .map_or(HeaderLink::NONE, |r| r.last)
    }

    pub fn record(&self) -> ChainRecord {
        ChainRecord {
            end: self.end,
            start: self.start,
            tail: self.tail.unwrap_or(HeaderLink::NONE),
            cut: self.cut.unwrap_or(HeaderLink::NONE),
            roots: self.roots.unwrap_or(NO_FILE),
            floor: self.floor,
            last: self.types.iter().map(|(&h, r)| (h, r.last)).collect(),
        }
    }

    pub fn from_record(record: &ChainRecord) -> Self {
        Self {
            end: record.end,
            start: record.start,
            tail: record.tail.some(),
            cut: record.cut.some(),
            roots: (record.roots != NO_FILE).then_some(record.roots),
            floor: record.floor,
            walk: BTreeSet::new(),
            since_restate: 0,
            restated_at: None,
            types: record
                .last
                .iter()
                .map(|&(h, last)| {
                    let rotation = Rotation {
                        last,
                        ..Rotation::default()
                    };
                    (h, rotation)
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BARE_BYTES, ENTRY_BYTES, Header, HeaderLink, NO_FILE, TypeEntry,
    };
    use crate::ordered::{EntryRecord, GroupRecord, LeafRecord};

    fn header() -> Header {
        Header {
            at: 7,
            blocks: 1,
            prev: HeaderLink::new(6, 8),
            horizon: 0,
            shard: 0,
            roots: NO_FILE,
            end_of_batch: true,
            types: vec![TypeEntry {
                struct_hash: 5,
                ranges: 1,
                last: HeaderLink::NONE,
                changed: vec![LeafRecord::Entries {
                    name: vec![1, 2],
                    counted: true,
                    groups: vec![GroupRecord {
                        first: 0,
                        base_block: 9,
                        shape: [5, 1, 1],
                    }],
                    entries: vec![
                        EntryRecord {
                            q: 3,
                            run: 0,
                            group: 0,
                            word: 7,
                        },
                        EntryRecord {
                            q: 4,
                            run: 1,
                            group: 0,
                            word: 255,
                        },
                    ],
                }],
            }],
            remote: Vec::new(),
            chain: None,
        }
    }

    #[test]
    fn a_header_roundtrips_and_its_length_is_known_ahead() {
        let h = header();
        let bytes = h.encode();
        assert_eq!(bytes.len(), h.encoded_len());
        let mut padded = bytes;
        padded.resize(32 * 1024, 0);
        assert_eq!(Header::decode(&padded).unwrap(), h);
    }

    /// The constants the packer budgets with match the encoding.
    #[test]
    fn entries_and_items_cost_what_the_budget_says() {
        let mut h = header();
        h.types.clear();
        assert_eq!(h.encoded_len(), BARE_BYTES);
        assert_eq!(h.encode().len(), BARE_BYTES);
        h.types.push(TypeEntry {
            struct_hash: 1,
            ranges: 0,
            last: HeaderLink::NONE,
            changed: Vec::new(),
        });
        assert_eq!(h.encoded_len(), BARE_BYTES + ENTRY_BYTES);
        let record = LeafRecord::Gone { name: vec![9; 5] };
        let len = record.wire_len();
        h.types[0].changed.push(record);
        assert_eq!(h.encoded_len(), BARE_BYTES + ENTRY_BYTES + len);
        assert_eq!(h.encode().len(), h.encoded_len());
    }

    /// A link names the blocks a header takes; no link leads nowhere.
    #[test]
    fn a_link_names_the_run_of_its_header() {
        let link = HeaderLink::new(40, 3);
        assert_eq!(link.some(), Some(link));
        assert_eq!((link.run().start, link.run().count), (40, 3));
        assert_eq!(link.byte_len(), 3 * 4096);
        assert_eq!(HeaderLink::NONE.some(), None);
        assert!(!HeaderLink::NONE.is_some());
    }

    #[test]
    fn bytes_that_are_not_a_header_are_refused() {
        assert!(Header::decode(&[]).is_err());
        assert!(Header::decode(&[9, 0, 0, 0, 1, 2]).is_err());
        let mut bytes = header().encode();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(Header::decode(&bytes).is_err(), "a flipped bit");
    }
}
