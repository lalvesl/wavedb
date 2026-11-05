//! One storage shard of a snapshot: its data files, its roots blocks, the
//! data shards writing through it, and its allocator.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::alloc_view::{Allocator, survey};
use super::data_shard::DataShard;
use super::header_view::Link;
use super::page_list::{PageInfo, list};
use super::page_view::{PageView, read};
use super::source::Source;
use super::tail::{self, Incomplete, end_of};
use crate::block::Run;
use crate::block_file::BlockFile;
use crate::data_file::name_of;
use crate::error::StorageResult;
use crate::header::{HeaderLink, NO_FILE};
use crate::manifest::Manifest;
use crate::reopen::DiskHeaders;
use crate::roots::{ROOTS_BLOCKS, Roots};
use crate::roots_find::{find_own_root, find_roots, read_roots};
use crate::struct_storage::delta_hash;

/// One data file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFileInfo {
    /// Its first block: its name, in 16 hex digits.
    pub start: u64,
    /// Whole blocks it holds.
    pub blocks: u64,
    pub path: PathBuf,
}

/// A roots block: the root each data shard of the storage shard has in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootsBlock {
    pub addr: u64,
    /// The roots block before it.
    pub prev: Option<u64>,
    /// Per position in the storage shard: the root, if the data shard ever
    /// ended a batch.
    pub roots: Vec<Option<Link>>,
    /// The newest whole one: the block a reopen roots in.
    pub live: bool,
    /// Above the newest whole write: cut, or being written.
    pub incomplete: bool,
}

impl RootsBlock {
    pub(super) fn of(roots: &Roots, live: bool, incomplete: bool) -> Self {
        Self {
            addr: roots.at,
            prev: (roots.prev != NO_FILE).then_some(roots.prev),
            roots: roots.by_shard.iter().map(|&l| Link::of(l)).collect(),
            live,
            incomplete,
        }
    }
}

/// A storage shard of a snapshot.
#[derive(Debug)]
pub struct StorageShard {
    /// Its number: `storage/NN/`.
    pub index: usize,
    pub dir: PathBuf,
    pub files: Vec<DataFileInfo>,
    /// Newest first: the ones above the newest whole write (incomplete),
    /// the one a reopen roots in, and the ones before it still in the
    /// files. None in a store writing its own files (one data shard to the
    /// storage shard), which writes no roots block.
    pub roots: Vec<RootsBlock>,
    pub data_shards: Vec<DataShard>,
    /// What lies above the newest whole batch, if anything.
    pub incomplete: Option<Incomplete>,
    pub allocator: Allocator,
    pub(super) source: Source,
    pub(super) hashes: BTreeSet<u64>,
}

impl StorageShard {
    /// Storage shard `n` of the database `manifest` describes, its data
    /// files in `dir`.
    ///
    /// # Errors
    /// A read fault; a data shard whose chain cannot be walked is reported
    /// on it ([`DataShard::error`]), not here.
    pub fn open(
        dir: &Path,
        n: usize,
        manifest: &Manifest,
    ) -> StorageResult<Self> {
        let file = BlockFile::open_read_only(
            dir,
            manifest.seed(),
            manifest.object_backed(),
        )?;
        let per = manifest.per_storage();
        let mut headers = DiskHeaders::new(&file);
        let (found, by_shard, durable_end) = if per > 1 {
            let found = find_roots(&mut headers, per)?;
            let by_shard: Vec<HeaderLink> = (0..per)
                .map(|i| {
                    found
                        .as_ref()
                        .and_then(|r| r.root(i))
                        .unwrap_or(HeaderLink::NONE)
                })
                .collect();
            let end = found.as_ref().map(|r| r.at + ROOTS_BLOCKS);
            (found, by_shard, end)
        } else {
            let link = find_own_root(&mut headers)?;
            let root = link.unwrap_or(HeaderLink::NONE);
            (None, vec![root], link.map(end_of))
        };
        let layout = file.layout();
        let from = durable_end
            .unwrap_or_else(|| layout.first().map_or(0, |&(start, _)| start));
        let tail = tail::scan(&file, from);
        let mut roots = Vec::new();
        for at in tail.incomplete.iter().flat_map(|i| i.roots.iter()) {
            if let Some(r) = read_roots(&file, *at) {
                roots.push(RootsBlock::of(&r, false, true));
            }
        }
        roots.sort_by_key(|r| std::cmp::Reverse(r.addr));
        let mut next = found.clone();
        while let Some(r) = next {
            roots.push(RootsBlock::of(
                &r,
                roots.iter().all(|b| b.incomplete),
                false,
            ));
            next = read_roots(&file, r.prev).filter(|p| p.at < r.at);
        }
        let data_shards: Vec<DataShard> = by_shard
            .iter()
            .enumerate()
            .map(|(position, &root)| {
                DataShard::open(
                    &file,
                    (n * per + position, position),
                    root,
                    &tail.headers,
                )
            })
            .collect();
        let mut used: Vec<(Run, Option<usize>)> = found
            .iter()
            .map(|r| (Run::new(r.at, ROOTS_BLOCKS), None))
            .collect();
        for ds in &data_shards {
            used.extend(ds.used_runs().iter().map(|&r| (r, Some(ds.shard))));
        }
        let hashes: BTreeSet<u64> =
            data_shards.iter().flat_map(|d| d.slots.clone()).collect();
        let files = layout
            .iter()
            .map(|&(start, end)| DataFileInfo {
                start,
                blocks: end - start,
                path: dir.join(name_of(start)),
            })
            .collect();
        let mut shard = Self {
            index: n,
            dir: dir.to_path_buf(),
            files,
            roots,
            data_shards,
            incomplete: tail.incomplete,
            allocator: survey(&layout, &used),
            source: Source::Dir(file),
            hashes,
        };
        shard.name_deltas();
        Ok(shard)
    }

    /// Tell each delta slot's index which slot it belongs to.
    pub(super) fn name_deltas(&mut self) {
        let hashes = self.hashes.clone();
        let of = |h: u64| hashes.iter().copied().find(|&b| delta_hash(b) == h);
        for index in self.data_shards.iter_mut().flat_map(|d| &mut d.indexes) {
            index.delta_of = of(index.struct_hash);
        }
    }

    /// The slot `slot` is the delta slot of, if a header names its base.
    #[must_use]
    pub fn delta_of(&self, slot: u64) -> Option<u64> {
        self.hashes
            .iter()
            .copied()
            .find(|&base| delta_hash(base) == slot)
    }

    /// Where the bytes are read from.
    #[must_use]
    pub const fn source(&self) -> &Source {
        &self.source
    }

    /// Every page the headers in the files name — live, dead, or above the
    /// newest whole batch — with headers and roots blocks, by address.
    /// Reads every run: a tool's cost.
    #[must_use]
    pub fn pages(&self) -> Vec<PageInfo> {
        list(&self.data_shards, &self.roots, &self.source, &|slot| {
            self.delta_of(slot)
        })
    }

    /// What lies at block `addr`: `blocks` of it, or as many as its own
    /// length says (a page the headers name is read with the blocks they
    /// give when `blocks` is `None`). Any run decodes, a dead one too.
    ///
    /// # Errors
    /// A run past its file, or a read fault. A page that fails its checks
    /// is not an error: its [`SectionView`](super::SectionView) says so.
    pub fn page(
        &self,
        addr: u64,
        blocks: Option<u64>,
    ) -> StorageResult<PageView> {
        let named = self
            .data_shards
            .iter()
            .find_map(|d| d.named_runs().get(&addr))
            .map(|n| n.blocks);
        read(&self.source, addr, blocks.or(named), |slot| {
            self.delta_of(slot).is_some()
        })
    }
}
