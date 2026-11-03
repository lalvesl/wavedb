//! Every page the headers in the files name: one row each, with what the
//! page holds, and whether an index of the snapshot still names it.

use super::data_shard::DataShard;
use super::header_view::HeaderState;
use super::page_view::{
    SectionView, kind_of, pack_sections, section as read_section,
};
use super::shard::RootsBlock;
use super::source::Source;
use crate::block::Run;

/// What a run of blocks holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageKind {
    /// A lane's page.
    Page,
    /// Several slots' small pages in one run, a section each.
    Pack,
    /// A page of a delta slot (RFC 0087): the writes over a lane's pages.
    Delta,
    Header,
    Roots,
}

/// Whether the snapshot's indexes (a reopen's) name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageState {
    Live,
    /// Named by a header still in the files, by no index.
    Dead,
    /// Named only by the part above the newest whole batch.
    Incomplete,
}

/// One slot's page inside a pack, or the page itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionInfo {
    pub slot: Option<u64>,
    /// The slot it is the delta slot of.
    pub delta_of: Option<u64>,
    pub records: u64,
    pub first_key: Option<Vec<u8>>,
    pub last_key: Option<Vec<u8>>,
    pub error: Option<String>,
}

/// A page, a pack, a header or a roots block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageInfo {
    pub addr: u64,
    pub blocks: u64,
    pub kind: PageKind,
    pub state: PageState,
    /// The data shard whose headers name it (`None`: a roots block).
    pub data_shard: Option<usize>,
    /// The slot, for a page or a delta page.
    pub slot: Option<u64>,
    /// The slot a delta page is of.
    pub delta_of: Option<u64>,
    /// Every slot the headers name it for (a pack's several).
    pub slots: Vec<u64>,
    /// Records, first and last key: a page's own; none for a pack (its
    /// `sections` hold them), a header or a roots block.
    pub records: Option<u64>,
    pub first_key: Option<Vec<u8>>,
    pub last_key: Option<Vec<u8>>,
    pub sections: Vec<SectionInfo>,
    /// Why the run could not be read, or failed its checks.
    pub error: Option<String>,
}

fn info(
    s: &SectionView,
    delta_of: &impl Fn(u64) -> Option<u64>,
) -> SectionInfo {
    SectionInfo {
        slot: s.slot,
        delta_of: s.slot.and_then(delta_of),
        records: s.records.len() as u64,
        first_key: s.records.first().map(|r| r.key.clone()),
        last_key: s.records.last().map(|r| r.key.clone()),
        error: s.error.clone(),
    }
}

const fn row(
    addr: u64,
    blocks: u64,
    kind: PageKind,
    state: PageState,
) -> PageInfo {
    PageInfo {
        addr,
        blocks,
        kind,
        state,
        data_shard: None,
        slot: None,
        delta_of: None,
        slots: Vec::new(),
        records: None,
        first_key: None,
        last_key: None,
        sections: Vec::new(),
        error: None,
    }
}

/// The rows for the runs `shard`'s headers name.
fn runs(
    shard: &DataShard,
    source: &Source,
    delta_of: &impl Fn(u64) -> Option<u64>,
    out: &mut Vec<PageInfo>,
) {
    for (&addr, named) in shard.named_runs() {
        let state = if named.live {
            PageState::Live
        } else if named.incomplete {
            PageState::Incomplete
        } else {
            PageState::Dead
        };
        let mut r = row(addr, named.blocks, PageKind::Page, state);
        r.data_shard = Some(shard.shard);
        r.slots = named.slots.iter().copied().collect();
        match source.read_run(Run::new(addr, named.blocks)) {
            Err(e) => {
                r.slot = r.slots.first().copied();
                r.error = Some(e.to_string());
            }
            Ok(bytes) => {
                let is_delta = |h: u64| delta_of(h).is_some();
                r.kind = kind_of(&bytes, addr, is_delta);
                if r.kind == PageKind::Pack {
                    let sections = pack_sections(&bytes);
                    r.sections =
                        sections.iter().map(|s| info(s, delta_of)).collect();
                } else {
                    let s = read_section(&bytes);
                    let one = info(&s, delta_of);
                    r.slot = one.slot.or_else(|| r.slots.first().copied());
                    r.delta_of = one.delta_of;
                    r.records = Some(one.records);
                    r.first_key = one.first_key;
                    r.last_key = one.last_key;
                    r.error = one.error;
                }
            }
        }
        out.push(r);
    }
}

/// Every row of a storage shard: its data shards' pages, their headers,
/// and the roots blocks.
pub(super) fn list(
    shards: &[DataShard],
    roots: &[RootsBlock],
    source: &Source,
    delta_of: &impl Fn(u64) -> Option<u64>,
) -> Vec<PageInfo> {
    let mut out = Vec::new();
    for shard in shards {
        runs(shard, source, delta_of, &mut out);
        for h in &shard.headers {
            let state = match h.state {
                HeaderState::Live => PageState::Live,
                HeaderState::Dead => PageState::Dead,
                HeaderState::Incomplete => PageState::Incomplete,
            };
            let mut r =
                row(h.addr, u64::from(h.blocks), PageKind::Header, state);
            r.data_shard = Some(shard.shard);
            out.push(r);
        }
    }
    for block in roots {
        let state = if block.incomplete {
            PageState::Incomplete
        } else if block.live {
            PageState::Live
        } else {
            PageState::Dead
        };
        out.push(row(block.addr, 1, PageKind::Roots, state));
    }
    out.sort_by_key(|r| (r.addr, r.data_shard));
    out
}
