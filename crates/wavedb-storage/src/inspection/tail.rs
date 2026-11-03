//! What lies in the data files above the newest whole batch: a window cut
//! mid-write — a crash, or a live database writing — which a reopen cuts
//! off, and a snapshot only reports.

use super::header_view::Link;
use crate::block::{BLOCK_SIZE, Run};
use crate::block_file::BlockFile;
use crate::header::{Header, HeaderLink};
use crate::roots::Mark;
use crate::trailer;

/// The most blocks above the root a snapshot reads looking for headers
/// (64 MiB); past it the range is reported, not searched.
const SCAN_BLOCKS: u64 = 16 << 10;

/// The part of the files above what a reopen roots in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incomplete {
    /// The first block above the newest whole batch.
    pub addr: u64,
    /// Blocks from there to the files' end.
    pub blocks: u64,
    /// A header that was being written: the last block of the files says
    /// (by its trailer) a header of that length ends there, and it does not
    /// read whole.
    pub torn_header: Option<Link>,
    /// Headers above the root that do read whole (a batch not ended).
    pub headers: Vec<Link>,
    /// Roots blocks above the newest whole write.
    pub roots: Vec<u64>,
}

/// Everything above block `from`.
pub(super) struct Tail {
    pub headers: Vec<Header>,
    pub incomplete: Option<Incomplete>,
}

/// Look above block `from` — the end of the newest whole batch, or the
/// first block when none — to the files' ends.
pub(super) fn scan(file: &BlockFile, from: u64) -> Tail {
    let regions: Vec<Run> = file
        .layout()
        .into_iter()
        .filter_map(|(start, end)| {
            let lo = start.max(from);
            (lo < end).then(|| Run::new(lo, end - lo))
        })
        .collect();
    let (Some(first), Some(last)) = (regions.first(), regions.last()) else {
        return Tail {
            headers: Vec::new(),
            incomplete: None,
        };
    };
    let mut headers = Vec::new();
    let mut roots = Vec::new();
    let mut budget = SCAN_BLOCKS;
    for region in &regions {
        if region.count > budget {
            break;
        }
        budget -= region.count;
        let Ok(bytes) = file.read_run(*region) else {
            continue;
        };
        for at in region.start..region.end() {
            let offset = ((at - region.start) as usize) * BLOCK_SIZE;
            match bytes.get(offset..).and_then(|b| Mark::at(b, at)) {
                Some(Mark::Header(h)) => headers.push(h),
                Some(Mark::Roots(r)) => roots.push(r.at),
                None => {}
            }
        }
    }
    let torn_header = file
        .read_run(Run::new(last.end() - 1, 1))
        .ok()
        .and_then(|block| trailer::blocks_of(&block))
        .and_then(|blocks| {
            let at = last.end().checked_sub(u64::from(blocks))?;
            (at >= last.start && !headers.iter().any(|h| h.at == at))
                .then_some(Link { addr: at, blocks })
        });
    let incomplete = Incomplete {
        addr: first.start,
        blocks: regions.iter().map(|r| r.count).sum(),
        torn_header,
        headers: headers
            .iter()
            .map(|h| Link {
                addr: h.at,
                blocks: h.blocks,
            })
            .collect(),
        roots,
    };
    headers.sort_by_key(|h| std::cmp::Reverse(h.at));
    Tail {
        headers,
        incomplete: Some(incomplete),
    }
}

/// The end of the batch a root header ends.
pub(super) const fn end_of(root: HeaderLink) -> u64 {
    root.run().end()
}
