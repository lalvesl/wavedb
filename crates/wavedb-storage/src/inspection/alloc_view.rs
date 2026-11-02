//! A storage shard's allocator as an open would survey it: the data files'
//! layout and every run the data shards name, the rest holes, the free
//! tails the open would cut.

use std::collections::BTreeSet;

use crate::alloc::{BlockAllocator, DEFAULT_FILE_BYTES};
use crate::block::Run;

/// One data file's blocks, by use. `live + holes + free_tail == blocks`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileUsage {
    /// Its first block: its name.
    pub start: u64,
    /// Whole blocks it holds.
    pub blocks: u64,
    /// Blocks some run names: a page, a header, a roots block.
    pub live: u64,
    /// Free blocks inside, below a live one: what compaction reclaims.
    pub holes: u64,
    /// Free blocks at its end: what an open cuts off (a cut window
    /// included).
    pub free_tail: u64,
    /// `holes + free_tail`.
    pub free: u64,
    /// Blocks freed but held for the next durable batch. Always 0 in a
    /// snapshot: a reopen holds nothing back.
    pub deferred: u64,
}

/// What a range of blocks is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeState {
    /// Named by a run of a data shard (`None`: a roots block).
    Live { data_shard: Option<usize> },
    /// Free, below a live block.
    Hole,
    /// Free, at the end of its file.
    FreeTail,
    /// Freed, waiting for a durable batch (never in a snapshot).
    Deferred,
}

/// A range of blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub addr: u64,
    pub blocks: u64,
    pub state: RangeState,
}

/// A storage shard's allocator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allocator {
    pub files: Vec<FileUsage>,
    /// By address. A header sharing its block with a page is a live range
    /// of its own beside the page's, so live ranges may overlap there; the
    /// blocks are counted once in `files`.
    pub ranges: Vec<Range>,
}

/// The survey of files `layout` and the `used` runs, each with its data
/// shard (`None`: the roots block).
pub(super) fn survey(
    layout: &[(u64, u64)],
    used: &[(Run, Option<usize>)],
) -> Allocator {
    let runs: Vec<Run> = used.iter().map(|&(r, _)| r).collect();
    let mut alloc =
        BlockAllocator::from_layout(layout, &runs, DEFAULT_FILE_BYTES);
    let cuts = alloc.reclaim(true);
    let holes = alloc.holes();
    let files = layout
        .iter()
        .map(|&(start, end)| {
            let blocks = end - start;
            let free_tail = cuts
                .iter()
                .find(|c| c.file == start)
                .map_or(0, |c| c.was - c.end);
            let holes: u64 = holes
                .iter()
                .filter(|h| h.start >= start && h.start < end)
                .map(|h| h.count)
                .sum();
            FileUsage {
                start,
                blocks,
                live: blocks - holes - free_tail,
                holes,
                free_tail,
                free: holes + free_tail,
                deferred: 0,
            }
        })
        .collect();
    let named: BTreeSet<(u64, u64, Option<usize>)> = used
        .iter()
        .filter(|(r, _)| r.count > 0)
        .map(|&(r, s)| (r.start, r.count, s))
        .collect();
    let mut ranges: Vec<Range> = named
        .into_iter()
        .map(|(addr, blocks, data_shard)| Range {
            addr,
            blocks,
            state: RangeState::Live { data_shard },
        })
        .collect();
    ranges.extend(holes.iter().map(|h| Range {
        addr: h.start,
        blocks: h.count,
        state: RangeState::Hole,
    }));
    ranges.extend(cuts.iter().map(|c| Range {
        addr: c.end,
        blocks: c.was - c.end,
        state: RangeState::FreeTail,
    }));
    ranges.sort_by_key(|r| (r.addr, r.blocks));
    Allocator { files, ranges }
}
