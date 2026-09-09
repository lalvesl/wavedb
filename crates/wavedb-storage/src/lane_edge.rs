//! A lane walk over one entry's page and its deltas, a window at a time
//! ([RFC 0087] §3, "Reading"). Split from [`lane_walk`](crate::lane_walk)
//! for the file budget.
//!
//! A walk wanting a few entries — the lane's last key, one page of a list —
//! takes the deltas nearest where it starts, as many as it can use, and the
//! page's records in the window those deltas are complete for: its cost is
//! that of the entries it takes, not of the page and every delta of the
//! entry. A window that did not give it enough is followed by the next.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

use std::cmp::Ordering;

use crate::block::Run;
use crate::delta_walk::Overlay;
use crate::error::StorageResult;
use crate::lane_walk::Walk;
use crate::pages::with_page;

/// The deltas a first window takes at least.
const FIRST_WINDOW: usize = 32;

impl Walk<'_> {
    /// The entries of `[lo, hi)` in the page at `run`, with the entry's
    /// deltas over them and the cache's over those, in the walk's order,
    /// until the walk holds `need`.
    pub(crate) fn edges(
        &mut self,
        run: Run,
        (lo, hi): (&[u8], Option<&[u8]>),
        rev: bool,
        need: usize,
    ) -> StorageResult<()> {
        let store = self.store;
        let hash = store.types[self.idx].struct_hash();
        let (mut lo, mut hi) = (lo.to_vec(), hi.map(<[u8]>::to_vec));
        let mut size = FIRST_WINDOW;
        let cache = store.cache.borrow();
        loop {
            let owed = need.saturating_sub(self.out.len()).saturating_add(
                usize::try_from(self.skip).unwrap_or(usize::MAX),
            );
            let edge = store.delta_edge(
                self.idx,
                (&lo, hi.as_deref()),
                rev,
                owed.max(size),
            )?;
            // The window the deltas are complete for.
            let (from, to) = match (&edge.cut, rev) {
                (Some(cut), true) => (cut.as_slice(), hi.as_deref()),
                (Some(cut), false) => (lo.as_slice(), Some(cut.as_slice())),
                (None, _) => (lo.as_slice(), hi.as_deref()),
            };
            with_page(&store.file, run, hash, |p| {
                let page = p.window(from, to);
                if rev {
                    let both = Overlay::new(
                        page.rev(),
                        edge.deltas.iter(),
                        Ordering::Greater,
                    );
                    self.take(&cache, both, (from, to), rev, need);
                } else {
                    let both =
                        Overlay::new(page, edge.deltas.iter(), Ordering::Less);
                    self.take(&cache, both, (from, to), rev, need);
                }
            })?;
            let Some(cut) = edge.cut else {
                return Ok(());
            };
            if self.skip == 0 && self.out.len() >= need {
                return Ok(());
            }
            if rev {
                hi = Some(cut);
            } else {
                lo = cut;
            }
            size = size.saturating_mul(2);
        }
    }
}
