//! One data shard of an object store's snapshot: the header chain a recovery
//! walks (`crate::recover`), from the newest cut, the remote page indexes it
//! rebuilds, and every run the headers name.

use std::collections::{BTreeMap, BTreeSet};

use futures::executor::block_on;

use super::data_shard::DataShard;
use super::header_view::{HeaderState, Link};
use crate::error::StorageResult;
use crate::header::{Header, HeaderLink};
use crate::ordered::Shape;
use crate::pages::run_of;
use crate::recover::newest_cut;
use crate::recover_headers::Headers;
use crate::roots::Roots;
use crate::walk::{Lane, walk};

/// What a recovery roots a data shard in: its roots block, the header
/// ending its newest whole batch, and the link to it.
pub type Cut = (Roots, Header, HeaderLink);

/// Every type the headers from `top` down to its horizon name: what a
/// registry holds at open, for a walk that stops where a recovery's would.
async fn registered_of(
    headers: &mut Headers<'_>,
    top: &Header,
    link: HeaderLink,
) -> Vec<u64> {
    let mut hashes: BTreeSet<u64> =
        top.types.iter().map(|t| t.struct_hash).collect();
    let (mut at, mut prev) = (link.at, top.prev);
    while prev.is_some() && prev.at < at && prev.at >= top.horizon {
        let Ok(Some(h)) = headers.get(prev).await else {
            break;
        };
        if h.shard != top.shard {
            break;
        }
        hashes.extend(h.types.iter().map(|t| t.struct_hash));
        (at, prev) = (h.at, h.prev);
    }
    hashes.into_iter().collect()
}

impl DataShard {
    /// Data shard `shard` (position `position` of its storage shard) of an
    /// object store, rooted in `cut`; `above` are its headers found in the
    /// files above the cut.
    pub(super) fn open_remote(
        headers: &mut Headers<'_>,
        (shard, position): (usize, usize),
        cut: Option<&Cut>,
        mut above: Vec<Header>,
    ) -> Self {
        let mut me = Self {
            shard,
            position,
            root: cut.and_then(|(_, _, link)| Link::of(*link)),
            headers: Vec::new(),
            indexes: Vec::new(),
            slots: Vec::new(),
            error: None,
            named: BTreeMap::new(),
            used: Vec::new(),
        };
        above.sort_by_key(|h| std::cmp::Reverse(h.at));
        for h in &above {
            me.take(h, HeaderState::Incomplete);
        }
        if let Some((_, top, link)) = cut
            && let Err(e) = block_on(me.walk_remote(headers, top, *link))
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
    async fn walk_remote(
        &mut self,
        headers: &mut Headers<'_>,
        top: &Header,
        link: HeaderLink,
    ) -> StorageResult<()> {
        let registered = registered_of(headers, top, link).await;
        let walked = walk(
            headers,
            (top, link),
            &registered,
            Lane::Types,
            Shape::REMOTE,
        )
        .await?;
        let live: BTreeSet<u64> = headers
            .read_so_far()
            .into_iter()
            .filter(|(at, h)| *at <= top.at && h.shard == top.shard)
            .map(|(at, _)| at)
            .collect();
        let mut chain = vec![(link, top.clone())];
        let (mut at, mut prev) = (link.at, top.prev);
        while prev.is_some() && prev.at < at {
            let Some(h) = headers.get(prev).await? else {
                break;
            };
            if h.shard != top.shard {
                break;
            }
            (at, prev) = (h.at, h.prev);
            chain.push((HeaderLink::new(h.at, h.blocks), h));
        }
        self.take_chain(&chain, &live);
        self.adopt(walked, |index| {
            index.pages().map(|(_, p)| run_of(p)).collect()
        });
        Ok(())
    }
}

/// The newest cut of the data shard at `position`, found as a recovery
/// finds it, from the newest listed file down.
///
/// # Errors
/// Object-store faults.
pub(super) fn cut_of(
    headers: &mut Headers<'_>,
    newest: u64,
    position: usize,
) -> StorageResult<Option<Cut>> {
    block_on(newest_cut(headers, newest, position as u32))
}
