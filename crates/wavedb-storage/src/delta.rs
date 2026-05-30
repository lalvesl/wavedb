//! Deltas ([RFC 0087] §3): what the settle writes for a lane's keys that an
//! entry already has a page for, instead of loading and rewriting the page —
//! and the reads of them.
//!
//! A delta is a record of the **delta slot** beside the lane's slot
//! (`crate::struct_storage::delta_hash`): the lane's own key, and a value
//! `[tag][bytes]` — tag `1`, a set, the value after it; tag `0`, a
//! tombstone. The delta slot is a slot like any other, so its pages are
//! written, recovered, packed and cleaned as every page is; what is special
//! is only how the lane's reads meet it: a key is looked up in the cache,
//! then the deltas, then the page, and a scan merges the three.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

use crate::error::{StorageError, StorageResult};
use crate::ordered::Found;
use crate::page_store::PageStore;
use crate::pages::{
    Pages, coverage, entries_between, run_of, with_page, within,
};
use crate::read_through::Settled;

/// The tag of a delta value that sets its key.
const SET: u8 = 1;
/// The tag of a delta value that removes its key.
const TOMBSTONE: u8 = 0;

/// A delta's value: the lane's `bytes` set.
#[must_use]
pub fn set_value(bytes: &[u8]) -> Vec<u8> {
    let mut value = Vec::with_capacity(bytes.len() + 1);
    value.push(SET);
    value.extend_from_slice(bytes);
    value
}

/// A delta's value: the lane's key removed.
#[must_use]
pub fn tombstone() -> Vec<u8> {
    vec![TOMBSTONE]
}

/// What a delta's value says of its key: `Some(bytes)` to set it, `None` to
/// remove it.
///
/// # Errors
/// [`StorageError::Corrupt`] for a value with no tag, or one it does not know.
pub const fn decode(value: &[u8]) -> StorageResult<Option<&[u8]>> {
    match value.split_first() {
        Some((&SET, bytes)) => Ok(Some(bytes)),
        Some((&TOMBSTONE, [])) => Ok(None),
        _ => Err(StorageError::Corrupt("a delta without a tag")),
    }
}

/// One key's delta: `None` for a set, a removal.
pub type Delta = (Vec<u8>, Option<Vec<u8>>);

/// What the delta slot holds for one key.
#[derive(Debug, PartialEq, Eq)]
pub enum Stored {
    /// The key is set to these bytes.
    Set(Vec<u8>),
    /// The key is removed.
    Removed,
}

impl PageStore {
    /// Slot `idx`'s delta slot, when the store writes deltas for it: one with
    /// a disk of its own files — an object-backed store folds them before an
    /// upload, which is not built for the object store's own pages yet.
    pub(crate) fn deltas_of(&self, idx: usize) -> Option<usize> {
        let slot = self.types.get(idx)?;
        slot.delta()
            .filter(|_| self.has_disk() && self.object.is_none())
    }

    /// [`deltas_of`](Self::deltas_of), when a settle writes them
    /// ([`StoreOptions::deltas`](crate::StoreOptions::deltas)): reads merge
    /// what a database holds whatever the option says.
    pub(crate) fn delta_writes(&self, idx: usize) -> Option<usize> {
        self.deltas_of(idx).filter(|_| self.write_deltas)
    }

    /// `key`'s delta in the delta slot `didx`: `None` when it has none, else
    /// what it says.
    ///
    /// # Errors
    /// A page read or decode fault; a delta that does not decode.
    pub(crate) fn delta_get(
        &self,
        didx: usize,
        key: &[u8],
    ) -> StorageResult<Option<Stored>> {
        match self.read_from_pages(didx, key)? {
            Settled::Found(Some(value)) => Ok(Some(
                decode(&value)?
                    .map_or(Stored::Removed, |b| Stored::Set(b.to_vec())),
            )),
            Settled::Found(None) => Ok(None),
            Settled::Evicted { .. } => {
                Err(StorageError::Corrupt("a delta page was evicted"))
            }
        }
    }

    /// The deltas of slot `idx`'s keys in `[lo, hi)`, in key order: none for
    /// a slot with no delta slot.
    ///
    /// # Errors
    /// A page read or decode fault.
    pub(crate) fn deltas_in(
        &self,
        idx: usize,
        lo: &[u8],
        hi: Option<&[u8]>,
    ) -> StorageResult<Vec<Delta>> {
        self.deltas_of(idx).map_or_else(
            || Ok(Vec::new()),
            |didx| self.delta_range(didx, lo, hi),
        )
    }

    /// The deltas of the delta slot `didx` for keys in `[lo, hi)`, in key
    /// order.
    ///
    /// # Errors
    /// A page read or decode fault.
    pub(crate) fn delta_range(
        &self,
        didx: usize,
        lo: &[u8],
        hi: Option<&[u8]>,
    ) -> StorageResult<Vec<Delta>> {
        let slot = &self.types[didx];
        let index = slot.directory().borrow();
        let Some(index) = index.as_ref() else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for (at, page) in entries_between(index, lo, hi) {
            let (Some(page), Some((elo, ehi))) = (page, coverage(index, at))
            else {
                continue;
            };
            self.touch(didx, page.address);
            with_page(&self.file, run_of(page), slot.struct_hash(), |p| {
                for (key, value) in p.iter() {
                    if within(key, &elo, ehi.as_deref()) && within(key, lo, hi)
                    {
                        out.push((key.to_vec(), value.to_vec()));
                    }
                }
            })?;
        }
        out.into_iter()
            .map(|(key, value)| Ok((key, decode(&value)?.map(<[u8]>::to_vec))))
            .collect()
    }

    /// The delta pages the lane `lane` has, whatever entries they overlay:
    /// what a test asks to see that a write became a delta (RFC 0087 §3).
    #[doc(hidden)]
    #[must_use]
    pub fn delta_page_count(&self, lane: u64) -> usize {
        self.slot_index(lane)
            .and_then(|idx| self.deltas_of(idx))
            .map_or(0, |didx| self.delta_pages(didx, &[], None))
    }

    /// Whether the entries `keys` find in `index`, slot `idx`'s, have deltas:
    /// a pass that rebuilds their pages from their records — a merge of small
    /// runs — would count them without the deltas, so it leaves them to a
    /// fold (RFC 0087 §3).
    pub(crate) fn meets_deltas(
        &self,
        idx: usize,
        index: &Pages,
        keys: &[Vec<u8>],
    ) -> bool {
        let Some(didx) = self.deltas_of(idx) else {
            return false;
        };
        let edge = |key: Option<&Vec<u8>>| {
            let at = match index.find(key?) {
                Found::Page { at, .. } | Found::Hole(at) => at,
                Found::Uncovered => return None,
            };
            coverage(index, at)
        };
        let (first, last) = (edge(keys.first()), edge(keys.last()));
        let Some((lo, _)) = first else {
            return true; // a range it cannot place: not one to merge blind
        };
        let hi = last.and_then(|(_, hi)| hi);
        self.delta_pages(didx, &lo, hi.as_deref()) > 0
    }

    /// How many delta pages of `didx` meet `[lo, hi)`: the deltas an entry of
    /// that coverage has (`D`, RFC 0087 §3).
    pub(crate) fn delta_pages(
        &self,
        didx: usize,
        lo: &[u8],
        hi: Option<&[u8]>,
    ) -> usize {
        let index = self.types[didx].directory().borrow();
        index.as_ref().map_or(0, |index| {
            entries_between(index, lo, hi)
                .into_iter()
                .filter(|(_, page)| page.is_some())
                .count()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, set_value, tombstone};
    use crate::error::StorageError;

    #[test]
    fn a_delta_value_says_set_or_remove() {
        assert_eq!(decode(&set_value(b"ab")).unwrap(), Some(&b"ab"[..]));
        assert_eq!(decode(&set_value(b"")).unwrap(), Some(&b""[..]));
        assert_eq!(decode(&tombstone()).unwrap(), None);
    }

    #[test]
    fn a_value_without_a_known_tag_is_corrupt() {
        for bad in [&b""[..], &[9, 1][..], &[0, 1][..]] {
            assert!(matches!(decode(bad), Err(StorageError::Corrupt(_))));
        }
    }
}
