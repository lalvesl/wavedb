//! Planning a lane's round as deltas ([RFC 0087] §3): the records a round
//! settles for an ordered lane, routed by the lane's index — a key an entry
//! has a page for becomes a delta, a key in a hole or past every entry gets
//! a page of its own — the counts the deltas change, kept without reading
//! the page, and the **fold**: an entry that already has `D` deltas takes
//! its deltas and the round's records into its page instead.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

use std::collections::BTreeMap;

use crate::delta::{Stored, set_value, tombstone};
use crate::delta_fold::untouched_marks;
use crate::error::StorageResult;
use crate::ordered::Found;
use crate::page_store::PageStore;
use crate::pages::{EVICTED, Pages, coverage};
use crate::plan::SlotPlan;
use crate::priors::Prior;
use crate::record_cache::Records;
use crate::shape::Shaped;

/// The priors a round took: given back if the round fails.
pub type Taken = Vec<(usize, Vec<u8>, Option<Prior>)>;

/// The most delta pages an entry has when a round writes to it: a round that
/// finds that many folds the entry (RFC 0087, settled 2).
pub const MAX_DELTAS: usize = 4;

/// One entry's records, by key: `None` removes.
type Merged = BTreeMap<Vec<u8>, Option<Vec<u8>>>;

/// A lane round's records, divided by where they go.
#[derive(Default)]
struct Routed {
    /// Into the lane's pages: a hole's or a gap's, and a fold's.
    base: Records,
    /// Into the delta slot: the delta values, and a fold's removals.
    deltas: Records,
    /// What each entry's count changes by, from the deltas written.
    counts: BTreeMap<Vec<u8>, i64>,
    /// The round's records for each entry that is folded, by its key.
    folded: BTreeMap<Vec<u8>, Merged>,
    /// Entries whose count is put right from their page if the fold leaves
    /// it as it is (the cleaner's).
    recount: Vec<Vec<u8>>,
}

impl PageStore {
    /// Whether `records` of slot `idx` are an ordered lane's: the record
    /// cache keeps the keys of a lane in order, and a slot of anchors none.
    fn is_lane(&self, idx: usize, records: &Records) -> bool {
        let cache = self.cache.borrow();
        let first = records.first().map(|(key, _)| key.as_slice());
        cache
            .ordered
            .of(idx)
            .zip(first)
            .is_some_and(|(keys, key)| keys.contains(key))
    }

    /// Every slot's plans for a round's `work`, and the priors they took —
    /// given back here if a plan fails, and by the caller if the round does.
    ///
    /// # Errors
    /// Page read, corruption or compression faults.
    pub(crate) fn plan_work(
        &self,
        work: Vec<(usize, Records)>,
    ) -> StorageResult<(Vec<SlotPlan>, Taken)> {
        let mut plans = Vec::with_capacity(work.len());
        let mut taken = Taken::new();
        for (idx, records) in work {
            match self.plan_round(idx, records, &mut taken) {
                Ok(more) => plans.extend(more),
                Err(e) => {
                    self.restore_priors(taken);
                    return Err(e);
                }
            }
        }
        Ok((plans, taken))
    }

    /// Slot `idx`'s plans for a round of `records`: as deltas where the slot
    /// is an ordered lane with a delta slot, else the one plan of
    /// [`plan_slot`](Self::plan_slot). The priors it takes are pushed on
    /// `taken`.
    ///
    /// # Errors
    /// Page read, corruption or compression faults.
    pub(crate) fn plan_round(
        &self,
        idx: usize,
        records: Records,
        taken: &mut Taken,
    ) -> StorageResult<Vec<SlotPlan>> {
        let Some(didx) = self
            .delta_writes(idx)
            .filter(|_| self.is_lane(idx, &records))
        else {
            return Ok(vec![self.plan_slot(idx, records)?]);
        };
        let index = self.working_index(idx);
        let mut routed = self.route(idx, didx, &index, records, taken)?;
        self.fold(didx, &index, &mut routed);
        self.seal_round(idx, didx, index, routed)
    }

    /// The cleaner's fold ([RFC 0087] phase 4): the entries of slot `idx`
    /// that `entries` find, each taking its deltas into its page, the deltas
    /// leaving the delta slot in the same round, and a counted entry's count
    /// put right from its page — a tombstone that found no key under it
    /// changes no page, and is dropped with the rest.
    ///
    /// [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md
    ///
    /// # Errors
    /// Page read, corruption or compression faults.
    pub(crate) fn plan_fold(
        &self,
        idx: usize,
        entries: &[Vec<u8>],
    ) -> StorageResult<Vec<SlotPlan>> {
        let Some(didx) = self.deltas_of(idx) else {
            return Ok(Vec::new());
        };
        let index = self.working_index(idx);
        let mut routed = Routed::default();
        for entry in entries {
            let Found::Page { at, page } = index.find(entry) else {
                continue;
            };
            if page.flags & EVICTED != 0 {
                continue;
            }
            if let Some(key) = index.key_of(at) {
                routed.folded.entry(key).or_default();
            }
        }
        routed.recount = routed.folded.keys().cloned().collect();
        self.fold(didx, &index, &mut routed);
        self.seal_round(idx, didx, index, routed)
    }

    /// The plans of a routed round: its pages shaped into `index`, its counts
    /// applied, the delta slot's records planned beside.
    fn seal_round(
        &self,
        idx: usize,
        didx: usize,
        mut index: Pages,
        mut routed: Routed,
    ) -> StorageResult<Vec<SlotPlan>> {
        let before = untouched_marks(&index, &routed.recount);
        let built = !routed.base.is_empty();
        let shaped = if built {
            let base = std::mem::take(&mut routed.base);
            self.shape_slot(idx, &mut index, base)?
        } else {
            Shaped::default()
        };
        let mut moved = apply_counts(&mut index, &routed.counts);
        moved |= self.heal_counts(idx, &mut index, &before)?;
        let mut plans = Vec::with_capacity(2);
        // A plan of the base even with no page in it: the counts it moved
        // are in its index, which the header names.
        if built || moved {
            plans.push(SlotPlan::shaped(idx, index, shaped));
        }
        if !routed.deltas.is_empty() {
            plans.push(self.plan_slot(didx, routed.deltas)?);
        }
        Ok(plans)
    }

    /// Divide `records` by `index`: a key in an entry with a page is a delta
    /// — or, in an entry already at [`MAX_DELTAS`], a record of its fold —
    /// and any other goes to the pages.
    fn route(
        &self,
        idx: usize,
        didx: usize,
        index: &Pages,
        records: Records,
        taken: &mut Taken,
    ) -> StorageResult<Routed> {
        let counted = self.types[idx].is_counted();
        let mut routed = Routed::default();
        let mut full: BTreeMap<Vec<u8>, bool> = BTreeMap::new();
        for (key, bytes) in records {
            let page = match index.find(&key) {
                Found::Page { at, .. } => {
                    index.key_of(at).map(|entry| (at, entry))
                }
                _ => None,
            };
            let Some((at, entry)) = page else {
                // Into the pages: the key is settled with them, so its prior
                // is spent.
                if counted {
                    self.drop_prior(idx, &key, taken);
                }
                routed.base.push((key, bytes));
                continue;
            };
            let folds = *full.entry(entry.clone()).or_insert_with(|| {
                coverage(index, at).is_some_and(|(lo, hi)| {
                    self.delta_pages(didx, &lo, hi.as_deref()) >= MAX_DELTAS
                })
            });
            // A counted lane's keys give their priors up either way: the
            // round settles them.
            let held = if counted && !folds {
                Some(self.held_before(idx, didx, &key, taken)?)
            } else {
                if counted {
                    self.drop_prior(idx, &key, taken);
                }
                None
            };
            if folds {
                routed.folded.entry(entry).or_default().insert(key, bytes);
                continue;
            }
            if let Some(held) = held {
                let now = bytes.is_some();
                *routed.counts.entry(entry).or_default() +=
                    i64::from(now) - i64::from(held);
                // Absent before and after: nothing to say, whatever sits
                // under the key in the page or the deltas is already gone.
                if !held && !now {
                    continue;
                }
            }
            let value = bytes.map_or_else(tombstone, |b| set_value(&b));
            routed.deltas.push((key, Some(value)));
        }
        Ok(routed)
    }

    /// Fold each entry `routed` marked: its deltas, with the round's records
    /// over them, become records of the lane's pages, and the deltas leave
    /// the delta slot in the same round. The entry's page is the one read a
    /// write makes (when `shape` loads it, `crate::shape`).
    fn fold(&self, didx: usize, index: &Pages, routed: &mut Routed) {
        for (entry, round) in std::mem::take(&mut routed.folded) {
            let Found::Page { at, .. } = index.find(&entry) else {
                continue;
            };
            let Some((lo, hi)) = coverage(index, at) else {
                continue;
            };
            let mut merged = Merged::new();
            // A delta that cannot be read is left where it is, and its
            // entry's round with it: the fold is an optimisation, and the
            // round's records are written as deltas instead.
            let Ok(held) = self.delta_range(didx, &lo, hi.as_deref()) else {
                routed.deltas.extend(round.into_iter().map(|(k, v)| {
                    (k, Some(v.map_or_else(tombstone, |b| set_value(&b))))
                }));
                continue;
            };
            for (key, value) in held {
                routed.deltas.push((key.clone(), None));
                merged.insert(key, value);
            }
            merged.extend(round);
            routed.base.extend(merged);
        }
    }

    /// Whether the merged view — deltas over the page — held `key` before
    /// the round: what its prior says, or, with none, a read.
    fn held_before(
        &self,
        idx: usize,
        didx: usize,
        key: &[u8],
        taken: &mut Taken,
    ) -> StorageResult<bool> {
        let prior = self.priors.borrow_mut().take(idx, key);
        taken.push((idx, key.to_vec(), prior));
        match prior {
            Some(Prior::Absent) => Ok(false),
            Some(Prior::Present) => Ok(true),
            Some(Prior::Unknown) | None => {
                Ok(match self.delta_get(didx, key)? {
                    Some(stored) => stored != Stored::Removed,
                    None => self.page_holds(idx, key)?,
                })
            }
        }
    }

    /// Take `key`'s prior without using it.
    fn drop_prior(&self, idx: usize, key: &[u8], taken: &mut Taken) {
        let prior = self.priors.borrow_mut().take(idx, key);
        taken.push((idx, key.to_vec(), prior));
    }

    /// Whether the settled page of slot `idx` holds `key`.
    fn page_holds(&self, idx: usize, key: &[u8]) -> StorageResult<bool> {
        Ok(match self.read_from_pages(idx, key)? {
            crate::read_through::Settled::Found(found) => found.is_some(),
            crate::read_through::Settled::Evicted { .. } => {
                return Err(crate::StorageError::Corrupt(
                    "a round read an evicted page",
                ));
            }
        })
    }

    /// Give back the priors a failed round took.
    pub(crate) fn restore_priors(&self, taken: Taken) {
        let mut priors = self.priors.borrow_mut();
        for (slot, key, prior) in taken {
            priors.restore(slot, key, prior);
        }
    }
}

/// Add each entry's change to its count — the entries a delta landed in —
/// and whether any count moved. A count that is not held (saturated) stays.
fn apply_counts(index: &mut Pages, counts: &BTreeMap<Vec<u8>, i64>) -> bool {
    let mut moved = false;
    for (entry, change) in counts.iter().filter(|(_, c)| **c != 0) {
        let Found::Page { at, .. } = index.find(entry) else {
            continue;
        };
        let Some(held) = index.count_at(at) else {
            continue;
        };
        let now = (i64::try_from(held).unwrap_or(i64::MAX) + change).max(0);
        moved |= index
            .set_count(at, usize::try_from(now).unwrap_or(usize::MAX))
            .is_some();
    }
    moved
}
