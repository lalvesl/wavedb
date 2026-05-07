//! The memory probe — what a store holds in RAM beside what the process's
//! heap holds, as one `memory` line (see [`crate::probe`]).
//!
//! The line is written at every bench phase ([`PageStore::probe_mark`]) and
//! after every upload of an object-backed store, to the probe's
//! destination:
//!
//! ```text
//! memory phase=upload heap_KiB=141310 peak_KiB=203112 allocs=1204511 | record_cache KiB=58828 | page_cache KiB=64908 | index KiB=141 remote_index KiB=10 | heat pages=300001 | unuploaded KiB=3515
//! ```
//!
//! `heap` is what the process holds live now, `peak` the most it held since
//! the previous `memory` line and `allocs` the allocations since then: an
//! upload's transient pages show in the peak of the line that ends it, which
//! the live number never sees. The rest is what the store accounts for — its
//! caches, its page indexes (the disk's and the object store's), the stamps
//! of its disk pages' use and the disk pages the object store has not
//! received — so what the heap holds beyond them stands out.
//!
//! The probe build counts every allocation: a `#[global_allocator]` over the
//! system's, with atomic counters. A build without the `probe` feature has
//! none of it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::page_store::PageStore;
use crate::pages::Pages;

/// The system's allocator, counting what passes through it.
struct Counting;

/// Bytes held live, the most held since the last line, and the allocations
/// made since it.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static HEAP: Counting = Counting;

/// Charge `bytes` more to the live count, and the peak when it passes it.
fn grew(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

// SAFETY: every method forwards to `System` with the arguments it was
// given and returns what it returns; the counters are the only addition,
// and they never touch the memory handed out.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        grew(layout.size());
        // SAFETY: `layout` is the caller's, which `System` requires valid.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        // SAFETY: `ptr` and `layout` are the caller's: from `alloc` above.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(
        &self,
        ptr: *mut u8,
        layout: Layout,
        new_size: usize,
    ) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        LIVE.fetch_sub(layout.size(), Relaxed);
        grew(new_size);
        // SAFETY: `ptr` and `layout` are from `alloc` above, `new_size` the
        // caller's, as `System` requires.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

impl PageStore {
    /// Write the `memory` line for the end of `phase` (`upload` after an
    /// upload), and start the next peak and allocation count.
    pub(crate) fn probe_memory(&self, phase: &str) {
        let live = LIVE.load(Relaxed);
        let peak = PEAK.swap(live, Relaxed);
        let allocs = ALLOCS.swap(0, Relaxed);
        let kib = |bytes: usize| bytes >> 10;
        let (mut index, mut remote) = (0, 0);
        for slot in &self.types {
            index += slot
                .directory()
                .borrow()
                .as_ref()
                .map_or(0, Pages::ram_bytes);
            remote += slot
                .remote_directory()
                .borrow()
                .as_ref()
                .map_or(0, Pages::ram_bytes);
        }
        let (stamps, unuploaded) = self.object.as_ref().map_or((0, 0), |o| {
            (o.heat.borrow().len(), o.pending_blocks.get() * 4)
        });
        crate::probe::emit(&format!(
            "memory phase={phase} heap_KiB={} peak_KiB={} allocs={allocs} \
             | record_cache KiB={} | page_cache KiB={} \
             | index KiB={} remote_index KiB={} | heat pages={stamps} \
             | unuploaded KiB={unuploaded}",
            kib(live),
            kib(peak),
            kib(self.cache_bytes()),
            kib(self.file.page_cache().bytes()),
            index >> 10,
            remote >> 10,
        ));
    }
}
