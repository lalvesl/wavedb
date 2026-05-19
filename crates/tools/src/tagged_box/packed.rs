//! x86-64: the tag in the pointer's top byte.
//!
//! A user-space address fits in 56 bits whatever the paging mode — 47 with
//! four levels, 56 with five (LA57) — so the top byte of a pointer the
//! allocator hands out is zero. Every access masks the tag off first, by
//! `map_addr`, which keeps the pointer's provenance.

use alloc::boxed::Box;
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ptr::NonNull;

/// Where the tag starts.
const SHIFT: u32 = usize::BITS - 8;
/// The bits of the address.
const ADDRESS: usize = (1 << SHIFT) - 1;

/// A box's pointer, its tag in the top byte.
pub struct Repr<T> {
    raw: NonNull<T>,
    /// It owns a `T`, for the drop check.
    owns: PhantomData<T>,
}

impl<T> Repr<T> {
    pub fn new(boxed: Box<T>, tag: u8) -> Self {
        let raw = NonNull::from(Box::leak(boxed));
        debug_assert_eq!(
            raw.addr().get() & !ADDRESS,
            0,
            "a user-space address fits in 56 bits"
        );
        Self {
            raw: raw.map_addr(|a| a | (usize::from(tag) << SHIFT)),
            owns: PhantomData,
        }
    }

    pub fn tag(&self) -> u8 {
        self.raw.addr().get().to_be_bytes()[0]
    }

    pub fn set_tag(&mut self, tag: u8) {
        self.raw = self.address().map_addr(|a| a | (usize::from(tag) << SHIFT));
    }

    pub fn get(&self) -> &T {
        // SAFETY: `address` is the live allocation this value owns, and the
        // shared borrow of `self` bounds the reference.
        unsafe { self.address().as_ref() }
    }

    pub fn get_mut(&mut self) -> &mut T {
        // SAFETY: as in `get`, and the borrow of `self` is exclusive.
        unsafe { self.address().as_mut() }
    }

    pub fn into_box(self) -> Box<T> {
        let me = ManuallyDrop::new(self);
        // SAFETY: the pointer came from `Box::leak` and goes back once: `me`
        // never drops.
        unsafe { Box::from_raw(me.address().as_ptr()) }
    }

    /// The pointer without its tag.
    fn address(&self) -> NonNull<T> {
        let ptr = self.raw.as_ptr().map_addr(|a| a & ADDRESS);
        // SAFETY: the low 56 bits are the box's own address, never null (a
        // zero-sized value's is its alignment).
        unsafe { NonNull::new_unchecked(ptr) }
    }
}

impl<T> Drop for Repr<T> {
    fn drop(&mut self) {
        // SAFETY: the box's own pointer, from `Box::leak`, released once.
        drop(unsafe { Box::from_raw(self.address().as_ptr()) });
    }
}

// SAFETY: it owns its `T` exactly as a `Box<T>` does.
unsafe impl<T: Send> Send for Repr<T> {}
// SAFETY: a shared `Repr` hands out only `&T`, as a shared `Box<T>` does.
unsafe impl<T: Sync> Sync for Repr<T> {}
