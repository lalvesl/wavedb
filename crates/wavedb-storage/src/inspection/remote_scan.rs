//! What the files of an object store's storage shard show beside the cuts:
//! each file's roots block, and the files above the newest cut — batches
//! not ended — with the headers they open with.

use futures::executor::block_on;

use super::header_view::Link;
use super::remote_data::Cut;
use super::shard::RootsBlock;
use super::tail::Incomplete;
use crate::block::BLOCK_SIZE;
use crate::error::StorageResult;
use crate::header::Header;
use crate::recover_headers::Headers;
use crate::remote::{FILE_BLOCKS, Remote};
use crate::upload_file::SECTION;

/// The header a file opens its section with, read from its first blocks —
/// for a file no roots block names, whose header's length nothing says.
async fn header_in(
    remote: &Remote,
    file: u64,
) -> StorageResult<Option<Header>> {
    let key = remote.file_key(file);
    let from = SECTION * BLOCK_SIZE as u64;
    let Some(first) = remote
        .bucket()
        .get(&key, Some(from..from + BLOCK_SIZE as u64))
        .await?
    else {
        return Ok(None);
    };
    let len = first
        .get(..4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map_or(0, u32::from_le_bytes);
    let whole = 4 + u64::from(len);
    let bytes = if whole <= BLOCK_SIZE as u64 {
        first
    } else {
        remote
            .bucket()
            .get(&key, Some(from..from + whole))
            .await?
            .unwrap_or_default()
    };
    Ok(Header::decode(&bytes)
        .ok()
        .filter(|h| h.at == file * FILE_BLOCKS + SECTION))
}

/// The file the data shard at `position` roots in.
fn cut_file(cuts: &[Option<Cut>], position: usize) -> Option<u64> {
    cuts.get(position)
        .and_then(Option::as_ref)
        .map(|(roots, _, _)| roots.at / FILE_BLOCKS)
}

/// The roots blocks, the headers above each data shard's cut, and what lies
/// above them all.
pub(super) struct Scan {
    /// Newest first.
    pub roots: Vec<RootsBlock>,
    /// Per data shard: the headers in files above its cut.
    pub above: Vec<Vec<Header>>,
    pub incomplete: Option<Incomplete>,
}

/// Read each of `files` (`(number, bytes)`, oldest first) for its roots
/// block, and those above the cuts for their headers.
///
/// # Errors
/// Object-store faults.
pub(super) fn scan(
    remote: &Remote,
    headers: &Headers<'_>,
    files: &[(u64, u64)],
    cuts: &[Option<Cut>],
) -> StorageResult<Scan> {
    let per = cuts.len();
    // The newest cut any data shard roots in: its roots block is the one a
    // recovery of the storage shard reads.
    let live_file = (0..per).filter_map(|p| cut_file(cuts, p)).max();
    // Files above every cut are batches not ended.
    let lowest = (0..per).map(|p| cut_file(cuts, p)).min().flatten();
    let mut out = Scan {
        roots: Vec::new(),
        above: vec![Vec::new(); per],
        incomplete: None,
    };
    let mut tail: Vec<(u64, u64)> = Vec::new();
    let (mut tail_headers, mut tail_roots) = (Vec::new(), Vec::new());
    for &(f, bytes) in files.iter().rev() {
        let mine = block_on(headers.roots(f))?;
        if let Some(r) = &mine {
            let incomplete = live_file.is_none_or(|l| f > l);
            out.roots
                .push(RootsBlock::of(r, live_file == Some(f), incomplete));
        }
        if lowest.is_some_and(|l| f <= l) {
            continue;
        }
        tail.push((f, bytes));
        tail_roots.extend(mine.map(|r| r.at));
        if let Some(h) = block_on(header_in(remote, f))? {
            tail_headers.push(Link {
                addr: h.at,
                blocks: h.blocks,
            });
            if cut_file(cuts, h.shard as usize).is_none_or(|c| f > c)
                && let Some(mine) = out.above.get_mut(h.shard as usize)
            {
                mine.push(h);
            }
        }
    }
    out.incomplete = (!tail.is_empty()).then(|| Incomplete {
        addr: tail
            .iter()
            .map(|&(f, _)| f * FILE_BLOCKS)
            .min()
            .unwrap_or(0),
        blocks: tail
            .iter()
            .map(|&(_, bytes)| bytes.div_ceil(BLOCK_SIZE as u64))
            .sum(),
        torn_header: None,
        headers: tail_headers,
        roots: tail_roots,
    });
    Ok(out)
}
