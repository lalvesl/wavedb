//! One data shard of a snapshot: its header chain walked as a reopen walks
//! it, the page indexes that walk rebuilds, and every run the headers name.

use std::collections::{BTreeMap, BTreeSet};

use futures::FutureExt;

use super::header_view::{HeaderInfo, HeaderState, Link, header_info};
use super::index_view::{SlotIndex, slot_index};
use crate::block::Run;
use crate::block_file::BlockFile;
use crate::error::{StorageError, StorageResult};
use crate::header::{Header, HeaderLink};
use crate::ordered::PageIndex;
use crate::ordered::Shape;
use crate::pages::disk_runs;
use crate::reopen::DiskHeaders;
use crate::walk::{Lane, Walked, walk};

/// A run some header names.
#[derive(Debug)]
pub(super) struct NamedRun {
    pub blocks: u64,
    pub slots: BTreeSet<u64>,
    /// An index of the snapshot names it.
    pub live: bool,
    /// Only headers above the newest whole batch name it.
    pub incomplete: bool,
}

/// A data shard's part of a snapshot.
#[derive(Debug)]
pub struct DataShard {
    /// Among all the database's data shards.
    pub shard: usize,
    /// Its position in its storage shard.
    pub position: usize,
    /// The header ending its newest whole batch; `None` when nothing is
    /// durable yet.
    pub root: Option<Link>,
    /// Every header of its chain that is still in the files, newest first:
    /// those above the root (incomplete), then the root and down by `prev`.
    pub headers: Vec<HeaderInfo>,
    /// Its slots' page indexes, rebuilt from the headers, by `STRUCT_HASH`.
    pub indexes: Vec<SlotIndex>,
    /// The slots its headers name.
    pub slots: Vec<u64>,
    /// A fault the walk met (a header a chain names missing), if any: the
    /// chain is shown to there, the indexes not at all.
    pub error: Option<String>,
    pub(super) named: BTreeMap<u64, NamedRun>,
    pub(super) used: Vec<Run>,
}

/// Every type the headers from `top` down to its horizon name: a registry
/// that lists them all, for a walk that stops where a reopen's would.
fn registered_of(file: &BlockFile, top: &Header, link: HeaderLink) -> Vec<u64> {
    let mut probe = DiskHeaders::new(file);
    let mut hashes: BTreeSet<u64> =
        top.types.iter().map(|t| t.struct_hash).collect();
    let (mut at, mut prev) = (link.at, top.prev);
    while prev.is_some() && prev.at < at && prev.at >= top.horizon {
        let Some(h) = probe.read(prev) else { break };
        if h.shard != top.shard {
            break;
        }
        hashes.extend(h.types.iter().map(|t| t.struct_hash));
        (at, prev) = (h.at, h.prev);
    }
    hashes.into_iter().collect()
}

impl DataShard {
    /// Data shard `shard` (position `position` of its storage shard), whose
    /// newest whole batch ends at `root`; `above` are the headers found
    /// above it, any shard's.
    pub(super) fn open(
        file: &BlockFile,
        (shard, position): (usize, usize),
        root: HeaderLink,
        above: &[Header],
    ) -> Self {
        let mut me = Self {
            shard,
            position,
            root: Link::of(root),
            headers: Vec::new(),
            indexes: Vec::new(),
            slots: Vec::new(),
            error: None,
            named: BTreeMap::new(),
            used: Vec::new(),
        };
        let mut mine: Vec<&Header> = above
            .iter()
            .filter(|h| h.shard as usize == position)
            .collect();
        mine.sort_by_key(|h| std::cmp::Reverse(h.at));
        for h in mine {
            me.take(h, HeaderState::Incomplete);
        }
        let mut headers = DiskHeaders::new(file);
        let top = root
            .some()
            .and_then(|link| Some((headers.read(link)?, link)));
        if let Some((top, link)) = top
            && let Err(e) = me.walk_from(&mut headers, &top, link)
        {
            me.error = Some(e.to_string());
        }
        me.slots = me
            .headers
            .iter()
            .flat_map(|h| h.types.iter().map(|t| t.struct_hash))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        me
    }

    /// The root's walk, then the rest of the chain below it.
    fn walk_from(
        &mut self,
        headers: &mut DiskHeaders<'_>,
        top: &Header,
        link: HeaderLink,
    ) -> StorageResult<()> {
        let registered = registered_of(headers.file, top, link);
        headers.keep(link, top.clone());
        let walked =
            walk(headers, (top, link), &registered, Lane::Types, Shape::DISK)
                .now_or_never()
                .unwrap_or(Err(StorageError::Corrupt(
                    "a walk over the disk waited",
                )))?;
        let live: BTreeSet<u64> = headers
            .read_so_far()
            .into_iter()
            .filter(|(l, _)| l.at <= top.at)
            .map(|(l, _)| l.at)
            .collect();
        let mut chain = vec![(link, top.clone())];
        let (mut at, mut prev) = (link.at, top.prev);
        while prev.is_some() && prev.at < at {
            let Some(h) = headers.read(prev) else { break };
            if h.shard != top.shard {
                break;
            }
            (at, prev) = (h.at, h.prev);
            chain.push((HeaderLink::new(h.at, h.blocks), h));
        }
        self.take_chain(&chain, &live);
        self.adopt(walked, |index| disk_runs(index).collect());
        Ok(())
    }

    /// The chain below the root: the headers in `live` were read by the
    /// walk, the rest are dead.
    pub(super) fn take_chain(
        &mut self,
        chain: &[(HeaderLink, Header)],
        live: &BTreeSet<u64>,
    ) {
        for (l, h) in chain {
            let alive = live.contains(&l.at);
            if alive {
                self.used.push(l.run());
            }
            let state = if alive {
                HeaderState::Live
            } else {
                HeaderState::Dead
            };
            self.take(h, state);
        }
    }

    /// The indexes a walk rebuilt, and the runs `runs` says each names.
    pub(super) fn adopt(
        &mut self,
        walked: Vec<Walked>,
        runs: impl Fn(&PageIndex) -> Vec<Run>,
    ) {
        for w in walked {
            let Some(index) = &w.index else { continue };
            for run in runs(index) {
                self.used.push(run);
                let n =
                    self.named.entry(run.start).or_insert_with(|| NamedRun {
                        blocks: run.count,
                        slots: BTreeSet::new(),
                        live: true,
                        incomplete: false,
                    });
                n.blocks = n.blocks.max(run.count);
                n.live = true;
                n.incomplete = false;
                n.slots.insert(w.struct_hash);
            }
            self.indexes.push(slot_index(w.struct_hash, None, index));
        }
        self.indexes.sort_by_key(|i| i.struct_hash);
    }

    /// Add `header`, and the runs it names, to what the shard shows.
    pub(super) fn take(&mut self, header: &Header, state: HeaderState) {
        let above = state == HeaderState::Incomplete;
        for entry in &header.types {
            for record in &entry.changed {
                for (addr, blocks) in record.pages() {
                    let n =
                        self.named.entry(addr).or_insert_with(|| NamedRun {
                            blocks: 0,
                            slots: BTreeSet::new(),
                            live: false,
                            incomplete: true,
                        });
                    n.blocks = n.blocks.max(blocks);
                    n.incomplete &= above;
                    n.slots.insert(entry.struct_hash);
                }
            }
        }
        self.headers.push(header_info(header, self.shard, state));
    }

    /// The runs it names, by address.
    pub(super) const fn named_runs(&self) -> &BTreeMap<u64, NamedRun> {
        &self.named
    }

    /// The runs a reopen would keep for it: its indexes' pages, its live
    /// headers.
    pub(super) fn used_runs(&self) -> &[Run] {
        &self.used
    }
}
