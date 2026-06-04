//! What a counted lane's keys were before their unsettled writes
//! ([RFC 0087] §3, "Counts").
//!
//! A delta changes its entry's count by the keys it adds and the tombstones
//! it holds, and it does so without reading the page — which it can only do
//! if it knows each key's state before the round. Core says so in the write
//! (`SetNew` → the key was absent, `UnsetPresent` → it was held), but the
//! record cache keeps the newest bytes of a key and no history, so the claim
//! is kept here, beside it: **a prior** per key of a counted lane, set by the
//! first write to the key since it was last settled, taken by the round that
//! settles it.
//!
//! A key with no prior is *unknown* — a plain `Set` or `Unset` came first,
//! or the write raced a round — and the round resolves it by reading.
//! Nothing here can make a count wrong that a read would not: it only saves
//! the read.
//!
//! [RFC 0087]: ../../../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md

use std::collections::BTreeMap;

use wavedb_core::Write;

impl crate::page_store::PageStore {
    /// Keep what a lane write claims of its key if the lane is counted and
    /// deltas apply to it: the round that settles the key needs it.
    pub(crate) fn note_prior(&self, idx: usize, write: &Write) {
        if self.types[idx].is_counted() && self.delta_writes(idx).is_some() {
            self.priors.borrow_mut().note(idx, write);
        }
    }

    /// Stop checking the asserting lane writes — a debug build's default,
    /// which a release build never does — so a test can call the store as a
    /// release build is called, with a claim that is wrong.
    #[doc(hidden)]
    pub fn without_presence_checks(&self) {
        #[cfg(debug_assertions)]
        self.presence_checks.set(false);
    }
}

/// A key's state before the writes a round settles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prior {
    /// The write that came first said the key was new.
    Absent,
    /// It said the key was held.
    Present,
    /// A plain `Set` or `Unset` came first: a later asserting write must not
    /// claim to know what the settled state was.
    Unknown,
}

/// The priors of every counted lane's slot, by slot and key.
#[derive(Debug, Default)]
pub struct Priors {
    slots: BTreeMap<usize, BTreeMap<Vec<u8>, Prior>>,
}

impl Priors {
    /// Take `write`, a write to slot `slot`, into account: the first write to
    /// a key since it was last settled sets its prior; later ones describe the
    /// state the earlier ones left, not the settled one.
    pub fn note(&mut self, slot: usize, write: &Write) {
        let (key, prior) = match write {
            Write::SetNew(_, key, _) => (key, Prior::Absent),
            Write::UnsetPresent(_, key) => (key, Prior::Present),
            Write::Set(_, key, _) | Write::Unset(_, key) => {
                (key, Prior::Unknown)
            }
            Write::Put(..) | Write::Remove(..) | Write::Expect(..) => return,
        };
        self.slots
            .entry(slot)
            .or_default()
            .entry(key.clone())
            .or_insert(prior);
    }

    /// The prior of `key` in `slot`, taken: the round that settles the key
    /// owns it now, and gives it back if it fails
    /// ([`restore`](Self::restore)). `None`: none was held.
    pub fn take(&mut self, slot: usize, key: &[u8]) -> Option<Prior> {
        self.slots.get_mut(&slot)?.remove(key)
    }

    /// Put back what a failed round took, over whatever a write has set
    /// since: the round's is relative to the settled state, the newer one to
    /// the state the round was to leave.
    pub fn restore(&mut self, slot: usize, key: Vec<u8>, prior: Option<Prior>) {
        let keys = self.slots.entry(slot).or_default();
        match prior {
            Some(prior) => {
                keys.insert(key, prior);
            }
            None => {
                keys.remove(&key);
            }
        }
    }

    /// Keys held, over every slot.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.slots.values().map(BTreeMap::len).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::{Prior, Priors};
    use wavedb_core::Write;

    const LANE: u64 = 1;

    fn new(k: u8) -> Write {
        Write::SetNew(LANE, vec![k], vec![])
    }

    fn held(k: u8) -> Write {
        Write::UnsetPresent(LANE, vec![k])
    }

    #[test]
    fn the_first_write_since_a_settle_rules() {
        let mut priors = Priors::default();
        priors.note(0, &new(1));
        priors.note(0, &held(1));
        priors.note(0, &held(2));
        priors.note(0, &new(2));
        assert_eq!(priors.take(0, &[1]), Some(Prior::Absent));
        assert_eq!(priors.take(0, &[2]), Some(Prior::Present));
        assert_eq!(priors.take(0, &[1]), None, "taken once");
        assert_eq!(priors.len(), 0);
    }

    #[test]
    fn a_blind_first_write_leaves_the_key_unknown() {
        let mut priors = Priors::default();
        priors.note(0, &Write::Set(LANE, vec![1], vec![]));
        priors.note(0, &held(1));
        assert_eq!(priors.take(0, &[1]), Some(Prior::Unknown));
    }

    #[test]
    fn a_failed_round_gives_its_priors_back_over_newer_ones() {
        let mut priors = Priors::default();
        priors.note(0, &new(1));
        let taken = priors.take(0, &[1]);
        priors.note(0, &held(1)); // a write that raced the round
        priors.restore(0, vec![1], taken);
        assert_eq!(priors.take(0, &[1]), Some(Prior::Absent));
        // A key the round held none for loses the raced write's too.
        priors.note(0, &held(2));
        priors.restore(0, vec![2], None);
        assert_eq!(priors.take(0, &[2]), None);
    }
}
