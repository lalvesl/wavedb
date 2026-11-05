//! An object store's files as the remote compaction weighs them
//! (`PageStore::remote_space`, RFC 0070 §8): every file at its nominal
//! 8 MiB, live whatever of that a live index page names, the rest free — so
//! the small files an upload interval leaves read as mostly free, which is
//! what they cost in objects.
//!
//! The per-file numbers are that view (headers and roots blocks are not
//! counted live, and there are no holes). The ranges are the objects'
//! contents: what is named (pages, live headers, each file's roots block),
//! `Hole`s between them inside an object (dead pages and headers, which a
//! compaction carries away), and the `FreeTail` from the object's end to the
//! nominal end.

use std::collections::BTreeMap;

use super::alloc_view::{Allocator, FileUsage, Range, RangeState};
use super::data_shard::DataShard;
use super::header_view::HeaderState;
use crate::block::BLOCK_SIZE;
use crate::remote::FILE_BLOCKS;

/// The survey of `files` (`(number, bytes)`) and what `shards` name.
pub(super) fn survey(files: &[(u64, u64)], shards: &[DataShard]) -> Allocator {
    // What is named, by file: `(addr, blocks, data shard)`.
    let mut named: BTreeMap<u64, Vec<(u64, u64, Option<usize>)>> =
        files.iter().map(|&(f, _)| (f, Vec::new())).collect();
    let mut live_pages: BTreeMap<u64, u64> = BTreeMap::new();
    for &(f, _) in files {
        named.entry(f).or_default().push((f * FILE_BLOCKS, 1, None));
    }
    for ds in shards {
        for (&addr, run) in ds.named_runs().iter().filter(|(_, r)| r.live) {
            let f = addr / FILE_BLOCKS;
            *live_pages.entry(f).or_insert(0) += run.blocks;
            named.entry(f).or_default().push((
                addr,
                run.blocks,
                Some(ds.shard),
            ));
        }
        for h in ds.headers.iter().filter(|h| h.state == HeaderState::Live) {
            named.entry(h.addr / FILE_BLOCKS).or_default().push((
                h.addr,
                u64::from(h.blocks),
                Some(ds.shard),
            ));
        }
    }
    let mut usage = Vec::new();
    let mut ranges = Vec::new();
    for &(f, bytes) in files {
        let start = f * FILE_BLOCKS;
        let object = bytes.div_ceil(BLOCK_SIZE as u64);
        let live = live_pages.get(&f).copied().unwrap_or(0);
        let blocks = FILE_BLOCKS.max(object).max(live);
        usage.push(FileUsage {
            start,
            blocks,
            live,
            holes: 0,
            free_tail: blocks - live,
            free: blocks - live,
            deferred: 0,
        });
        let mut runs = named.remove(&f).unwrap_or_default();
        runs.sort_unstable();
        let mut cursor = start;
        for (addr, count, data_shard) in runs {
            if addr > cursor {
                ranges.push(Range {
                    addr: cursor,
                    blocks: addr - cursor,
                    state: RangeState::Hole,
                });
            }
            cursor = cursor.max(addr + count);
            ranges.push(Range {
                addr,
                blocks: count,
                state: RangeState::Live { data_shard },
            });
        }
        let end = start + object.max(live);
        if end > cursor {
            ranges.push(Range {
                addr: cursor,
                blocks: end - cursor,
                state: RangeState::Hole,
            });
        }
        let nominal = start + blocks;
        if nominal > end.max(cursor) {
            ranges.push(Range {
                addr: end.max(cursor),
                blocks: nominal - end.max(cursor),
                state: RangeState::FreeTail,
            });
        }
    }
    ranges.sort_by_key(|r| (r.addr, r.blocks));
    Allocator {
        files: usage,
        ranges,
    }
}
