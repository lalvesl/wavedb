//! The windows a compaction, a merge and a restore write: each a round of
//! `place_in` over plans already made.

use crate::checkpoint::Placement;
use crate::error::StorageResult;
use crate::page_store::PageStore;
use crate::plan::SlotPlan;

impl PageStore {
    /// Write already-serialised images at the end of the active file, and
    /// repoint them — compaction's move (RFC 0071 §7).
    ///
    /// # Errors
    /// Propagates the window write fault; nothing is repointed if it fails.
    pub(crate) async fn relocate(
        &self,
        plans: Vec<SlotPlan>,
    ) -> StorageResult<()> {
        self.place_in(plans, Placement::Move, false)
            .await
            .map(|_| ())
    }

    /// Write already-planned images (a merge's, a fold's) as one ordinary
    /// window.
    ///
    /// # Errors
    /// Propagates the window write fault.
    pub(crate) async fn place_plans(
        &self,
        plans: Vec<SlotPlan>,
    ) -> StorageResult<()> {
        self.place_in(plans, Placement::Settle, false)
            .await
            .map(|_| ())
    }

    /// Write a page restored from the object store.
    ///
    /// # Errors
    /// Propagates the window write fault.
    pub(crate) async fn place_restored(
        &self,
        plan: SlotPlan,
    ) -> StorageResult<()> {
        self.place_in(vec![plan], Placement::Restore, false)
            .await
            .map(|_| ())
    }
}
