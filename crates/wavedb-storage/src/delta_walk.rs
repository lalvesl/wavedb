//! A lane walk over deltas ([RFC 0087] §3, "Reading", "Healing"): an
//! entry's page with the deltas of its range merged over it, and the count
//! a whole read of an entry puts right.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

use std::cmp::Ordering;

use crate::delta::Delta;
use crate::lane_walk::{Walk, below, bounds};
use crate::ordered::{Found, Slot};
use crate::page_store::PageStore;

/// `page`'s entries with `deltas` over them, both in key order: a set
/// replaces or adds, a tombstone drops — the delta wins.
pub fn overlay<'a>(
    page: Vec<(&'a [u8], &'a [u8])>,
    deltas: &'a [Delta],
) -> Vec<(&'a [u8], &'a [u8])> {
    if deltas.is_empty() {
        return page;
    }
    let mut out = Vec::with_capacity(page.len() + deltas.len());
    let (mut page, mut deltas) =
        (page.into_iter().peekable(), deltas.iter().peekable());
    loop {
        let order = match (page.peek(), deltas.peek()) {
            (Some(&(p, _)), Some(&(d, _))) => p.cmp(d.as_slice()),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => break,
        };
        match order {
            Ordering::Less => out.extend(page.next()),
            Ordering::Equal | Ordering::Greater => {
                if order == Ordering::Equal {
                    page.next();
                }
                if let Some((key, Some(value))) = deltas.next() {
                    out.push((key.as_slice(), value.as_slice()));
                }
            }
        }
    }
    out
}

impl Walk<'_> {
    /// An entry read whole — its page and deltas merged into `entries`, the
    /// range `[lo, hi)` its coverage: count its keys, and note the entry for
    /// healing when its count says otherwise and the cache holds nothing of
    /// the range unsettled.
    pub(crate) fn recount(
        &mut self,
        at: Slot,
        (lo, hi): (&[u8], Option<&[u8]>),
        entries: &[(&[u8], &[u8])],
    ) {
        let Some(index) = self.index else {
            return;
        };
        // Not counted, or saturated: there is no count to be wrong.
        let Some(count) = index.count_at(at) else {
            return;
        };
        let held = entries
            .iter()
            .filter(|(k, _)| !below(k, Some(lo)) && below(k, hi))
            .count();
        if held as u64 == count
            || !self
                .store
                .cache
                .borrow()
                .settled_in(self.idx, bounds(lo, hi))
        {
            return;
        }
        if let Some(key) = index.key_of(at) {
            self.heals.push((key, held));
        }
    }
}

impl PageStore {
    /// Put right the counts a walk found wrong: `(key, keys held)` of the
    /// entries of slot `idx` whose whole coverage it read, and whose count
    /// was something else — a release build's wrong assertion, say. Best
    /// effort: a round that planned from the index before this replaces it,
    /// and the next walk finds the entry again.
    pub(crate) fn apply_heals(&self, idx: usize, heals: Vec<(Vec<u8>, usize)>) {
        if heals.is_empty() {
            return;
        }
        let mut directory = self.types[idx].directory().borrow_mut();
        let Some(index) = directory.as_mut() else {
            return;
        };
        for (key, held) in heals {
            if let Found::Page { at, .. } = index.find(&key) {
                index.set_count(at, held);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::overlay;
    use crate::delta::Delta;

    fn page() -> Vec<(&'static [u8], &'static [u8])> {
        vec![(b"a", b"1"), (b"b", b"1"), (b"d", b"1")]
    }

    #[test]
    fn deltas_replace_add_and_remove_over_a_page() {
        let deltas: Vec<Delta> = vec![
            (b"a".to_vec(), None),
            (b"b".to_vec(), Some(b"2".to_vec())),
            (b"c".to_vec(), Some(b"2".to_vec())),
            (b"e".to_vec(), Some(b"2".to_vec())),
            (b"f".to_vec(), None),
        ];
        let merged = overlay(page(), &deltas);
        assert_eq!(
            merged,
            vec![
                (&b"b"[..], &b"2"[..]),
                (&b"c"[..], &b"2"[..]),
                (&b"d"[..], &b"1"[..]),
                (&b"e"[..], &b"2"[..]),
            ]
        );
    }

    #[test]
    fn no_deltas_leave_the_page_as_it_is() {
        assert_eq!(overlay(page(), &[]), page());
    }
}
