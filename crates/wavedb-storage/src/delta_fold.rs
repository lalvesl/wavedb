//! The cleaner folds deltas ([RFC 0087] phase 4): a compaction step that
//! takes the entries which hold deltas — **oldest first** — and folds each
//! into its page (`PageStore::plan_fold`), and the count put right for an
//! entry the fold left as it was.
//!
//! - **Which entries.** Every entry of a lane with at least one delta page
//!   meeting it, not only those in a victim file: a store written without
//!   pause that never touches an entry again would otherwise keep its
//!   deltas — a second read per entry, and a delta slot that only grows —
//!   for ever. The entries are queued by the address of the oldest delta
//!   that names them (an address is an age), so what lies in the oldest
//!   files, the victims', is folded — and freed — before it is moved.
//! - **How much.** The queue is walked in passes bounded by the compaction's
//!   block budget, a round of at most [`ROUND_FOLDS`] entries of one slot
//!   at a time; an entry a pass does not reach waits for the next step.
//!   Nothing else is held for it.
//! - **Atomic.** A fold round is two plans of one window — the lane's pages
//!   and the delta slot's removals — so a cut batch loses neither; the
//!   delta pages it consumed are superseded pages, holes once the batch is
//!   durable.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

use std::collections::{BTreeSet, VecDeque};

use crate::error::StorageResult;
use crate::ordered::{Found, Placed};
use crate::page_store::PageStore;
use crate::pages::{
    EVICTED, Pages, clip, coverage, read_page, run_of, with_page, within,
};
use crate::plan::blocks_for;

/// Entries one fold round takes at most.
const ROUND_FOLDS: usize = 64;

impl PageStore {
    /// Queue every entry that holds deltas, the oldest delta first, for
    /// [`fold_pass`](Self::fold_pass).
    pub(crate) fn plan_folds(&self) {
        let mut queue = self.regroup.borrow_mut();
        queue.clear();
        if !self.has_disk() {
            return;
        }
        let mut found: Vec<(u64, usize, Vec<u8>)> = Vec::new();
        for idx in 0..self.types.len() {
            let Some(didx) = self.deltas_of(idx) else {
                continue;
            };
            found.extend(self.oldest_deltas(idx, didx));
        }
        found.sort_by_key(|f| f.0);
        queue.extend(found.into_iter().map(|(_, idx, key)| (idx, vec![key])));
    }

    /// Slot `idx`'s entries with deltas in the delta slot `didx`: the key
    /// of each, and the address of the oldest delta page meeting it.
    fn oldest_deltas(
        &self,
        idx: usize,
        didx: usize,
    ) -> Vec<(u64, usize, Vec<u8>)> {
        let dslot = &self.types[didx];
        let (dindex, base) = (
            dslot.directory().borrow(),
            self.types[idx].directory().borrow(),
        );
        let (Some(dindex), Some(base)) = (dindex.as_ref(), base.as_ref())
        else {
            return Vec::new();
        };
        let mut pages: Vec<_> = dindex
            .entries_all()
            .filter_map(|(at, page)| Some((page?, coverage(dindex, at)?)))
            .collect();
        pages.sort_by_key(|(page, _)| page.address);
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for (page, (lo, hi)) in pages {
            let read =
                with_page(&self.file, run_of(page), dslot.struct_hash(), |p| {
                    p.iter()
                        .filter(|(k, _)| within(k, &lo, hi.as_deref()))
                        .filter_map(|(k, _)| entry_of(base, k))
                        .collect::<Vec<_>>()
                });
            // A delta page that cannot be read is left for a read to meet.
            for entry in read.unwrap_or_default() {
                if seen.insert(entry.clone()) {
                    out.push((page.address, idx, entry));
                }
            }
        }
        out
    }

    /// One pass: queued folds, a round per slot's batch of them, until about
    /// `budget` blocks are written. `finished` once the queue is empty.
    pub(crate) async fn fold_pass(
        &self,
        budget: u64,
    ) -> StorageResult<(usize, u64, bool)> {
        let (mut images, mut blocks) = (0, 0);
        loop {
            // As a settle round: nothing else plans over the index meanwhile.
            let _through = self.gate.enter().await;
            let batch = {
                let mut queue = self.regroup.borrow_mut();
                let Some(&(slot, _)) = queue.front() else {
                    return Ok((images, blocks, true));
                };
                let mut entries = Vec::new();
                let mut rest = VecDeque::with_capacity(queue.len());
                for (s, keys) in queue.drain(..) {
                    if s == slot && entries.len() < ROUND_FOLDS {
                        entries.extend(keys);
                    } else {
                        rest.push_back((s, keys));
                    }
                }
                *queue = rest;
                (slot, entries)
            };
            let plans = self.plan_fold(batch.0, &batch.1)?;
            let written = plans.iter().flat_map(|p| &p.pages);
            images += written.clone().count();
            blocks += written.map(|p| blocks_for(p.image.len())).sum::<u64>();
            if plans.is_empty() {
                continue;
            }
            self.place_plans(plans).await?;
            if blocks >= budget {
                return Ok((images, blocks, false));
            }
        }
    }

    /// Put right the count of each entry in `before` whose page the round
    /// left as it was — a tombstone found no key to take out — from the
    /// page itself: what its coverage holds. Whether any moved.
    ///
    /// # Errors
    /// A page read or decode fault.
    pub(crate) fn heal_counts(
        &self,
        idx: usize,
        index: &mut Pages,
        before: &[(Vec<u8>, Placed)],
    ) -> StorageResult<bool> {
        let hash = self.types[idx].struct_hash();
        let mut moved = false;
        for (key, was) in before {
            let Found::Page { at, page } = index.find(key) else {
                continue;
            };
            let same = page.address == was.address
                && page.blocks == was.blocks
                && page.flags & EVICTED == 0;
            // Saturated or uncounted: nothing is kept to be wrong.
            let Some(held) = index.count_at(at).filter(|_| same) else {
                continue;
            };
            let read =
                clip(read_page(&self.file, run_of(page), hash)?, index, at)?;
            let truth = read.iter().count();
            if truth as u64 != held {
                moved |= index.set_count(at, truth).is_some();
            }
        }
        Ok(moved)
    }
}

/// The entries of `index` named by `entries`, as they stand now: a key and
/// the page it finds, to tell after a round whether the page was rewritten.
pub fn untouched_marks(
    index: &Pages,
    entries: &[Vec<u8>],
) -> Vec<(Vec<u8>, Placed)> {
    entries
        .iter()
        .filter_map(|key| match index.find(key) {
            Found::Page { page, .. } => Some((key.clone(), page)),
            _ => None,
        })
        .collect()
}

/// The key of the entry of `index` that holds `key` in a page.
fn entry_of(index: &Pages, key: &[u8]) -> Option<Vec<u8>> {
    match index.find(key) {
        Found::Page { at, page } if page.flags & EVICTED == 0 => {
            index.key_of(at)
        }
        _ => None,
    }
}
