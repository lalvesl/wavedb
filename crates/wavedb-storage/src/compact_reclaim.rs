//! The last step of a compaction ([`crate::compact`]): cutting the emptied
//! tails off the data files.

use crate::error::StorageResult;
use crate::page_store::PageStore;

impl PageStore {
    /// Cut the free tail off every data file but the active one, and delete
    /// the files left empty, returning the blocks reclaimed. Only holes are
    /// in a tail — a run the newest durable batch names is a deferred free,
    /// not a hole — so no reopen can need them.
    ///
    /// # Errors
    /// [`StorageError::Io`](crate::StorageError::Io) if a resize or an unlink
    /// fails; the file is then merely longer than the allocator says, which
    /// a reopen reads as free tail.
    pub fn reclaim(&self) -> StorageResult<u64> {
        // A storage thread reclaims after every durable write.
        let Some(alloc) = self.own() else {
            return Ok(0);
        };
        let cuts = alloc.borrow_mut().reclaim(false);
        let mut blocks = 0;
        for cut in cuts {
            self.file.cut(cut.file, cut.end)?;
            blocks += cut.was - cut.end;
            self.reclaimed.set(self.reclaimed.get() + cut.was - cut.end);
        }
        Ok(blocks)
    }
}
