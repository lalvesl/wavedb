//! The check behind the asserting lane writes (`Write::SetNew`,
//! `Write::UnsetPresent`; RFC 0087 §4), **in a debug build only**.
//!
//! The commit path is memory work and reads no page (RFC 0063): a blind
//! `Set` or `Unset` is appended to the record cache and the settle merges it
//! into the page later. An assertion says what the caller already knows of a
//! key — it is new, it is held — so that the page engine need not look. In a
//! debug build this looks anyway, once per asserting write, through the same
//! read an `Expect` guard makes (the record cache, then the page): a claim
//! the state contradicts is a fault of the caller's plan, refused before the
//! batch commits. That puts every asserting call site of the collection
//! layer under the whole test suite, against real state, and costs a release
//! build nothing.

use wavedb_core::Write;
use wavedb_core::store::Presence;

use crate::error::{StorageError, StorageResult};
use crate::page_store::PageStore;

impl PageStore {
    /// Refuse `batch` when an asserting write finds its key in the other
    /// state — the stored one with the batch's own earlier writes over it.
    ///
    /// Every page the batch writes to is on disk by now (an evicted bucket
    /// is restored before the commit), so the reads are synchronous.
    ///
    /// # Errors
    /// [`wavedb_core::Error::PresenceMismatch`], through
    /// [`StorageError::Core`]; a page read or decode fault.
    pub(crate) fn check_presence(&self, batch: &[Write]) -> StorageResult<()> {
        if !self.presence_checks.get() {
            return Ok(());
        }
        let mut presence = Presence::new();
        for write in batch {
            presence.step::<StorageError>(write, |lane, key| {
                Ok(self.read_of(lane, key)?.is_some())
            })?;
        }
        Ok(())
    }
}
