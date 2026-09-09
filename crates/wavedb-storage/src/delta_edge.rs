//! The deltas at one end of a range ([RFC 0087] §3, "Reading"): what a walk
//! wanting a few entries needs, instead of every delta of the range.
//!
//! A lane's tail takes the appends, so the deltas of its last entry pile up
//! there, and a scan for the lane's last key — one per insert, for the
//! instant floor — would otherwise copy them all to read one.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

use std::cmp::Ordering;

use crate::delta::{Delta, decode};
use crate::error::StorageResult;
use crate::ordered::key::cmp_padded;
use crate::page_store::PageStore;
use crate::pages::{coverage, entries_between, run_of, with_page};

/// The deltas nearest one end of a range, in the walk's order.
#[derive(Debug, Default)]
pub struct Edge {
    /// The deltas, nearest the walk's start first.
    pub deltas: Vec<Delta>,
    /// Where they stop short of the range's other end: every delta between
    /// the walk's start and this key is held, and past it none is — `None`
    /// when the range holds no more. Ascending: a delta at the key is the
    /// next edge's first; back: this key's delta is the last held.
    pub cut: Option<Vec<u8>>,
}

impl PageStore {
    /// Deltas reads copied out of the delta slots since the store opened: a
    /// walk wanting a few entries copies a few, not every delta of the
    /// entry — what a test bounds.
    #[doc(hidden)]
    #[must_use]
    pub const fn deltas_copied(&self) -> u64 {
        self.delta_copies.get()
    }

    /// Pages read from the data files since the store opened — what the
    /// page cache did not hold.
    #[doc(hidden)]
    #[must_use]
    pub const fn page_reads(&self) -> u64 {
        self.file.io().snapshot().0
    }

    /// Up to `limit` of the deltas of slot `idx`'s keys in `[lo, hi)`,
    /// nearest `lo` (ascending) or `hi` (`rev`), in that order.
    ///
    /// # Errors
    /// A page read or decode fault; a delta that does not decode.
    pub(crate) fn delta_edge(
        &self,
        idx: usize,
        (lo, hi): (&[u8], Option<&[u8]>),
        rev: bool,
        limit: usize,
    ) -> StorageResult<Edge> {
        let Some(didx) = self.deltas_of(idx) else {
            return Ok(Edge::default());
        };
        let slot = &self.types[didx];
        let index = slot.directory().borrow();
        let Some(index) = index.as_ref() else {
            return Ok(Edge::default());
        };
        let limit = limit.max(1);
        // One more than asked, to know whether the range holds more.
        let want = limit.saturating_add(1);
        let mut entries = entries_between(index, lo, hi);
        if rev {
            entries.reverse();
        }
        let mut held: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        for (at, page) in entries {
            if held.len() >= want {
                break;
            }
            let (Some(page), Some((elo, ehi))) = (page, coverage(index, at))
            else {
                continue;
            };
            // The part of the range this entry answers for.
            let from = if cmp_padded(&elo, lo) == Ordering::Greater {
                elo.as_slice()
            } else {
                lo
            };
            let to = match (hi, ehi.as_deref()) {
                (Some(a), Some(b)) => {
                    Some(if cmp_padded(a, b) == Ordering::Less {
                        a
                    } else {
                        b
                    })
                }
                (a, None) => a,
                (None, b) => b,
            };
            self.touch(didx, page.address);
            let left = want - held.len();
            with_page(&self.file, run_of(page), slot.struct_hash(), |p| {
                let window = p.window(from, to);
                let copy = |(k, v): (&[u8], &[u8])| (k.to_vec(), v.to_vec());
                if rev {
                    held.extend(window.rev().take(left).map(copy));
                } else {
                    held.extend(window.take(left).map(copy));
                }
            })?;
        }
        self.delta_copies
            .set(self.delta_copies.get() + held.len() as u64);
        let mut deltas = held
            .into_iter()
            .map(|(key, value)| Ok((key, decode(&value)?.map(<[u8]>::to_vec))))
            .collect::<StorageResult<Vec<Delta>>>()?;
        let cut = if deltas.len() > limit {
            let extra = deltas.pop();
            let edge = if rev { deltas.last() } else { extra.as_ref() };
            edge.map(|(key, _)| key.clone())
        } else {
            None
        };
        Ok(Edge { deltas, cut })
    }
}
