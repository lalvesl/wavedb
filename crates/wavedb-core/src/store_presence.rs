//! [`Presence`] — the check behind the asserting lane writes
//! ([`Write::SetNew`], [`Write::UnsetPresent`]), shared by every store that
//! makes it.
//!
//! An assertion is the caller's claim about a key's state **before** the
//! write; a batch is applied in order, so the state a write meets is the
//! stored one with the batch's own earlier writes over it. A store feeds the
//! batch through [`Presence::step`], one write at a time, and answers the
//! stored state of a key only when the batch has not written it yet.

use std::collections::HashMap;

use crate::error::Error;
use crate::store::Write;

/// What a batch has done to the lane keys it wrote so far: `true` for a key
/// it set, `false` for one it unset.
#[derive(Debug, Default)]
pub struct Presence<'a> {
    written: HashMap<(u64, &'a [u8]), bool>,
}

impl<'a> Presence<'a> {
    /// A batch that has written nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Take `write` into the batch's state, checking what it asserts: a
    /// [`Write::SetNew`] of a key that is held, or a [`Write::UnsetPresent`]
    /// of one that is not, is refused. Any other write only moves the state
    /// on.
    ///
    /// `stored` answers whether the store holds `(lane, key)` before the
    /// batch; it is asked only for an assertion on a key the batch has not
    /// written yet.
    ///
    /// # Errors
    /// [`Error::PresenceMismatch`] for a violated assertion, or `stored`'s.
    pub fn step<E: From<Error>>(
        &mut self,
        write: &'a Write,
        stored: impl FnOnce(u64, &[u8]) -> Result<bool, E>,
    ) -> Result<(), E> {
        let (lane, key, now, asserts) = match write {
            Write::Set(lane, key, _) => (*lane, key, true, None),
            Write::SetNew(lane, key, _) => (*lane, key, true, Some(false)),
            Write::Unset(lane, key) => (*lane, key, false, None),
            Write::UnsetPresent(lane, key) => (*lane, key, false, Some(true)),
            Write::Put(..) | Write::Remove(..) | Write::Expect(..) => {
                return Ok(());
            }
        };
        let at = (lane, key.as_slice());
        if let Some(expected_present) = asserts {
            let held = match self.written.get(&at) {
                Some(held) => *held,
                None => stored(lane, key)?,
            };
            if held != expected_present {
                return Err(Error::PresenceMismatch {
                    lane,
                    key: key.clone(),
                    expected_present,
                }
                .into());
            }
        }
        self.written.insert(at, now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use crate::error::Error;
    use crate::index::mem_store::MemStore;
    use crate::store::{Span, Store, Write};

    const LANE: u64 = 0x1A4E;

    fn key(n: u8) -> Vec<u8> {
        vec![n; 4]
    }

    async fn held(store: &MemStore, n: u8) -> bool {
        let span = Span::prefix(&key(n), 1);
        !store.scan(LANE, &span).await.unwrap().is_empty()
    }

    #[test]
    fn a_new_key_that_is_held_is_refused_and_nothing_is_written() {
        block_on(async {
            let store = MemStore::default();
            store
                .apply(&[Write::Set(LANE, key(1), vec![1])])
                .await
                .unwrap();
            let refused = store
                .apply(&[
                    Write::SetNew(LANE, key(2), vec![2]),
                    Write::SetNew(LANE, key(1), vec![9]),
                ])
                .await;
            assert_eq!(
                refused,
                Err(Error::PresenceMismatch {
                    lane: LANE,
                    key: key(1),
                    expected_present: false,
                })
            );
            assert!(!held(&store, 2).await, "the batch is all or nothing");
        });
    }

    #[test]
    fn a_present_key_that_is_absent_is_refused() {
        block_on(async {
            let store = MemStore::default();
            let refused =
                store.apply(&[Write::UnsetPresent(LANE, key(1))]).await;
            assert_eq!(
                refused,
                Err(Error::PresenceMismatch {
                    lane: LANE,
                    key: key(1),
                    expected_present: true,
                })
            );
        });
    }

    #[test]
    fn asserting_writes_hold_when_the_claims_are_true() {
        block_on(async {
            let store = MemStore::default();
            store
                .apply(&[Write::SetNew(LANE, key(1), vec![1])])
                .await
                .unwrap();
            store
                .apply(&[Write::UnsetPresent(LANE, key(1))])
                .await
                .unwrap();
            assert!(!held(&store, 1).await);
        });
    }

    #[test]
    fn a_batch_is_checked_in_order_against_its_own_writes() {
        block_on(async {
            let store = MemStore::default();
            store
                .apply(&[Write::Set(LANE, key(1), vec![1])])
                .await
                .unwrap();
            // Out and back in: the unset leaves the key absent for the set.
            store
                .apply(&[
                    Write::UnsetPresent(LANE, key(1)),
                    Write::SetNew(LANE, key(1), vec![2]),
                ])
                .await
                .unwrap();
            assert!(held(&store, 1).await);
            // The same key made new twice in one batch is a violation.
            let refused = store
                .apply(&[
                    Write::SetNew(LANE, key(3), vec![1]),
                    Write::SetNew(LANE, key(3), vec![2]),
                ])
                .await;
            assert!(matches!(
                refused,
                Err(Error::PresenceMismatch {
                    expected_present: false,
                    ..
                })
            ));
        });
    }

    #[test]
    fn the_blind_writes_assert_nothing() {
        block_on(async {
            let store = MemStore::default();
            store
                .apply(&[
                    Write::Unset(LANE, key(1)),
                    Write::Set(LANE, key(1), vec![1]),
                    Write::Set(LANE, key(1), vec![2]),
                ])
                .await
                .unwrap();
        });
    }
}
