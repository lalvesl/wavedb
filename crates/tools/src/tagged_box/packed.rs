//! x86-64: the tag in the pointer's top byte (`crate::top_byte`).

use alloc::boxed::Box;
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ptr::NonNull;

use crate::top_byte::{tag_of, untagged, with_tag};

/// A box's pointer, its tag in the top byte.
pub struct Repr<T> {
    raw: NonNull<T>,
    /// It owns a `T`, for the drop check.
    owns: PhantomData<T>,
}

impl<T> Repr<T> {
    pub fn new(boxed: Box<T>, tag: u8) -> Self {
        Self {
            raw: with_tag(NonNull::from(Box::leak(boxed)), tag),
            owns: PhantomData,
        }
    }

    pub fn tag(&self) -> u8 {
        tag_of(self.raw)
    }

    pub fn set_tag(&mut self, tag: u8) {
        self.raw = with_tag(untagged(self.raw), tag);
    }

    pub fn get(&self) -> &T {
        // SAFETY: the untagged pointer is the live allocation this value
        // owns, and the shared borrow of `self` bounds the reference.
        unsafe { untagged(self.raw).as_ref() }
    }

    pub fn get_mut(&mut self) -> &mut T {
        // SAFETY: as in `get`, and the borrow of `self` is exclusive.
        unsafe { untagged(self.raw).as_mut() }
    }

    pub fn into_box(self) -> Box<T> {
        let me = ManuallyDrop::new(self);
        // SAFETY: the pointer came from `Box::leak` and goes back once: `me`
        // never drops.
        unsafe { Box::from_raw(untagged(me.raw).as_ptr()) }
    }
}

impl<T> Drop for Repr<T> {
    fn drop(&mut self) {
        // SAFETY: the box's own pointer, from `Box::leak`, released once.
        drop(unsafe { Box::from_raw(untagged(self.raw).as_ptr()) });
    }
}

// SAFETY: it owns its `T` exactly as a `Box<T>` does.
unsafe impl<T: Send> Send for Repr<T> {}
// SAFETY: a shared `Repr` hands out only `&T`, as a shared `Box<T>` does.
unsafe impl<T: Sync> Sync for Repr<T> {}
