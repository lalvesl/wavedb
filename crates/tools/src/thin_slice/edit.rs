//! Changing a slice's length: an insert, a removal, a resize — each one
//! reallocation to the exact new size.

use alloc::alloc::{handle_alloc_error, realloc};
use core::ptr::{self, NonNull};

use super::{Header, ThinSlice, layout};

impl<T, H> ThinSlice<T, H> {
    /// Insert `value` at `index`, the items from there on moving one up;
    /// `value` back if `index` is past the end.
    pub fn insert(&mut self, index: usize, value: T) -> Result<(), T> {
        let len = self.len();
        let Some(grown) = len.checked_add(1).filter(|_| index <= len) else {
            return Err(value);
        };
        let tag = self.tag();
        let base = self.reshaped(len, grown);
        let offset = layout::<T, H>(grown).1;
        // SAFETY: the block now has room for `grown` items at `offset`, the
        // first `len` of them as they were.
        unsafe {
            let items = base.as_ptr().cast::<u8>().add(offset).cast::<T>();
            ptr::copy(items.add(index), items.add(index + 1), len - index);
            items.add(index).write(value);
            (*base.as_ptr()).len = grown;
        }
        self.adopt(base, tag);
        Ok(())
    }

    /// Take the item at `index` out, the items past it moving one down;
    /// `None` if there is none.
    pub fn remove(&mut self, index: usize) -> Option<T> {
        let len = self.len();
        if index >= len {
            return None;
        }
        let tag = self.tag();
        let (old, offset) = layout::<T, H>(len);
        let (new, _) = layout::<T, H>(len - 1);
        let base = self.base().cast::<u8>();
        // SAFETY: `index < len`: the item is read out and the ones past it
        // close the gap; the last slot is a stale copy until the shrink.
        let value = unsafe {
            let items = base.as_ptr().add(offset).cast::<T>();
            let value = items.add(index).read();
            ptr::copy(items.add(index + 1), items.add(index), len - index - 1);
            value
        };
        // SAFETY: allocated with `old`, `new` has its alignment and is never
        // zero-sized; the bytes cut are the stale copy.
        let shrunk = unsafe { realloc(base.as_ptr(), old, new.size()) };
        let Some(shrunk) = NonNull::new(shrunk) else {
            // SAFETY: the block is as it was: put the item back, so `self`
            // is whole again before giving up.
            unsafe {
                let items = base.as_ptr().add(offset).cast::<T>();
                ptr::copy(
                    items.add(index),
                    items.add(index + 1),
                    len - index - 1,
                );
                items.add(index).write(value);
            }
            handle_alloc_error(new)
        };
        let shrunk = shrunk.cast::<Header<H>>();
        // SAFETY: the shrunk block holds the header and `len - 1` items.
        unsafe { (*shrunk.as_ptr()).len = len - 1 };
        self.adopt(shrunk, tag);
        Some(value)
    }

    /// Make it `len` items long: the items past `len` cut, or `fill` in
    /// every new place. One reallocation, to the exact size; the items
    /// that stay stay where they are in the slice.
    ///
    /// `T: Copy`, so there is nothing to drop and nothing that can fail
    /// half-way: the block is always whole.
    pub fn resize(&mut self, len: usize, fill: T)
    where
        T: Copy,
    {
        let was = self.len();
        if len == was {
            return;
        }
        let tag = self.tag();
        let base = self.reshaped(was, len);
        let offset = layout::<T, H>(len).1;
        // SAFETY: the block now has room for `len` items at `offset`, the
        // first `min(was, len)` as they were; the new ones are written
        // before the length counts them.
        unsafe {
            let items = base.as_ptr().cast::<u8>().add(offset).cast::<T>();
            for at in was..len {
                items.add(at).write(fill);
            }
            (*base.as_ptr()).len = len;
        }
        self.adopt(base, tag);
    }

    /// The block reallocated from `was` items to room for `len`, its
    /// length not yet changed. On failure the block is as it was, and the
    /// allocator's failure is reported.
    fn reshaped(&self, was: usize, len: usize) -> NonNull<Header<H>> {
        let (old, _) = layout::<T, H>(was);
        let (new, _) = layout::<T, H>(len);
        // SAFETY: the block was allocated with `old`; `new` has its
        // alignment and is never zero-sized. Only shrinking cuts items, and
        // the callers cut only items with nothing to drop.
        let base =
            unsafe { realloc(self.base().as_ptr().cast(), old, new.size()) };
        let Some(base) = NonNull::new(base) else {
            handle_alloc_error(new)
        };
        base.cast()
    }
}
