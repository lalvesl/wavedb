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

    /// The keys the lane `lane` holds a delta for — sets and tombstones —
    /// whatever pages hold them: what a test asks to see that a fold took
    /// them (RFC 0087 phase 4).
    #[doc(hidden)]
    #[must_use]
    pub fn delta_key_count(&self, lane: u64) -> usize {
        self.slot_index(lane)
            .and_then(|idx| self.deltas_in(idx, &[], None).ok())
            .map_or(0, |deltas| deltas.len())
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
        self.delta_copies
            .set(self.delta_copies.get() + out.len() as u64);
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

    /// The deltas of slot `idx` meeting the range the entries `keys` find in
    /// `index` cover — a run of neighbours — for a pass that rebuilds their
    /// pages from their records, a merge of small runs, to fold in: none for
    /// a slot without any. `None` when the range cannot be placed: not one
    /// to merge blind (RFC 0087 §3, phase 4).
    ///
    /// # Errors
    /// A page read or decode fault.
    pub(crate) fn run_deltas(
        &self,
        idx: usize,
        index: &Pages,
        keys: &[Vec<u8>],
    ) -> StorageResult<Option<Vec<Delta>>> {
        let Some(didx) = self.deltas_of(idx) else {
            return Ok(Some(Vec::new()));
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
            return Ok(None);
        };
        let hi = last.and_then(|(_, hi)| hi);
        self.delta_range(didx, &lo, hi.as_deref()).map(Some)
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

    /// A lane of collections, the last one's keys sharing their first 64
    /// bytes, kept beside a model of what was written.
    mod run_under_deltas {
        use std::collections::BTreeMap;
        use std::path::Path;

        use futures::executor::block_on;
        use wavedb_core::store::{Span, read_span};
        use wavedb_core::{Store, Write};

        use crate::{PageStore, StructStorage};

        const LANE: u64 = 0x0087_0002_C07A_0001;
        static SLOT: StructStorage = StructStorage::new(LANE);
        const COLLIDING: u32 = 60;

        type Model = BTreeMap<Vec<u8>, Vec<u8>>;

        /// The store with every page cut to one block.
        fn open(dir: &Path) -> PageStore {
            let mut store = PageStore::open(dir, &[&SLOT]).unwrap();
            store.target_blocks_per_bucket = 1;
            store
        }

        fn prefix(c: u32) -> Vec<u8> {
            let mut p = u64::from(c)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .to_be_bytes()
                .to_vec();
            p.extend(u64::from(c).to_be_bytes());
            p.push(1);
            p
        }

        fn key(c: u32, at: u64) -> Vec<u8> {
            let mut k = prefix(c);
            if c == COLLIDING {
                k.resize(64, b'x');
            }
            k.extend(at.to_be_bytes());
            k
        }

        /// Bytes that do not compress away: ~2 KiB in the colliding
        /// collection, so its pages are cut, short elsewhere.
        fn set(c: u32, at: u64, v: u8) -> Write {
            let len = if c == COLLIDING { 2_000 } else { 40 };
            let mut x = (u64::from(c) << 32 ^ at ^ u64::from(v) << 56)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                | 1;
            let value = (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    x.to_le_bytes()[0]
                })
                .collect();
            Write::Set(LANE, key(c, at), value)
        }

        /// Apply and settle `writes`, the model alike.
        fn write(store: &PageStore, model: &mut Model, writes: &[Write]) {
            for w in writes {
                match w {
                    Write::Set(_, k, v) => {
                        model.insert(k.clone(), v.clone());
                    }
                    Write::Unset(_, k) => {
                        model.remove(k);
                    }
                    _ => {}
                }
            }
            block_on(store.apply(writes)).unwrap();
            block_on(store.apply_durable(&[])).unwrap();
        }

        fn agrees(store: &PageStore, model: &Model) {
            for c in (0..=COLLIDING).step_by(6).chain([COLLIDING]) {
                let span = Span::prefix(&prefix(c), usize::MAX);
                let got = block_on(store.scan(LANE, &span)).unwrap();
                assert_eq!(got, read_span(model, &span), "collection {c}");
            }
        }

        /// The page index under deltas, its pages cut to one block: the
        /// lane written, reopened — the index rebuilt from its headers —
        /// then removed from, written between and rewritten, as deltas
        /// whose pages are cut again and again, and reopened. Every key
        /// reads back each time: a leaf's reach is measured to the end of
        /// its last quantum, and a cut between two colliding keys past a
        /// leaf's quanta parts them into a run.
        #[test]
        fn a_run_under_deltas_cut_to_single_blocks_reads_back() {
            let dir = tempfile::tempdir().unwrap();
            let mut model = Model::new();
            let first: Vec<Write> = (0..=COLLIDING)
                .flat_map(|c| (0..200).map(move |at| set(c, at, 1)))
                .collect();
            write(&open(dir.path()), &mut model, &first);
            let store = open(dir.path());
            agrees(&store, &model);
            let mut second = Vec::new();
            for c in (0..=COLLIDING).step_by(3) {
                for at in (0..200).step_by(5) {
                    second.push(Write::Unset(LANE, key(c, at)));
                    second.push(set(c, at + 1_000, 2));
                }
            }
            second.extend((0..200).step_by(2).map(|at| set(COLLIDING, at, 3)));
            write(&store, &mut model, &second);
            agrees(&store, &model);
            drop(store);
            agrees(&open(dir.path()), &model);
        }
    }
}
