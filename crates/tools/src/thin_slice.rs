//! A boxed slice behind one thin pointer: its length — and a header value
//! `H` of the caller's — at the head of its own allocation,
//! `[len, H][T; len]`, so the handle is one word where a `Box<[T]>` is two,
//! and a `u8` tag rides it (see the README).
//!
//! Sized exactly, as a `Box<[T]>` is: an insert, a removal or a resize
//! reallocates the block to its new length, which the allocator may do in
//! place.

use alloc::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use alloc::vec::Vec;
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ptr::{self, NonNull};
use core::slice;

#[cfg(target_arch = "x86_64")]
use crate::top_byte::{tag_of, untagged, with_tag};

mod edit;
mod traits;

/// The head of the block.
#[repr(C)]
struct Header<H> {
    len: usize,
    /// Where the pointer has no spare byte, the tag is here.
    #[cfg(not(target_arch = "x86_64"))]
    tag: u8,
    /// The caller's value beside the length.
    head: H,
}

/// A slice of `T` in one allocation behind a one-word handle.
///
/// A header value `H` sits in the block beside its length (none by
/// default), and a `u8` tag rides along: in the pointer's top byte on
/// x86-64 (read without touching the block), in the block's head
/// elsewhere.
///
/// It owns its items and its head as a `Box<(H, [T])>` would, and derefs to
/// `[T]`. The block is aligned to at least a `usize`.
pub struct ThinSlice<T, H = ()> {
    /// The block's head (on x86-64, the tag in its top byte).
    raw: NonNull<Header<H>>,
    /// It owns its `H` and its `T`s, for the drop check.
    owns: PhantomData<(H, T)>,
}

/// The block of `len` items, and where the items start in it. Past the
/// address space, the allocator's failure (as a `Vec` that grew too far).
fn layout<T, H>(len: usize) -> (Layout, usize) {
    let head = Layout::new::<Header<H>>();
    match Layout::array::<T>(len).and_then(|items| head.extend(items)) {
        Ok((block, offset)) => (block.pad_to_align(), offset),
        Err(_) => handle_alloc_error(head),
    }
}

impl<T> ThinSlice<T> {
    /// The items of `items`, moved into a block of their own.
    pub fn from_vec(items: Vec<T>) -> Self {
        Self::with_head((), items)
    }
}

impl<T, H> ThinSlice<T, H> {
    /// `head` and the items of `items`, moved into a block of their own.
    pub fn with_head(head: H, mut items: Vec<T>) -> Self {
        let len = items.len();
        let (block, offset) = layout::<T, H>(len);
        // SAFETY: `block` holds the header, so it is never zero-sized.
        let base = unsafe { alloc(block) };
        let Some(base) = NonNull::new(base) else {
            handle_alloc_error(block)
        };
        let raw = base.cast::<Header<H>>();
        // SAFETY: a fresh block laid out by `layout`: the header at its
        // start, room for `len` items at `offset`. The items move over
        // bitwise and the vector forgets them, so each is owned once.
        unsafe {
            raw.write(Header {
                len,
                #[cfg(not(target_arch = "x86_64"))]
                tag: 0,
                head,
            });
            let to = base.as_ptr().add(offset).cast::<T>();
            ptr::copy_nonoverlapping(items.as_ptr(), to, len);
            items.set_len(0);
        }
        let mut me = Self {
            raw,
            owns: PhantomData,
        };
        me.adopt(raw, 0);
        me
    }

    /// The head and the items, back out of the block.
    pub fn into_parts(self) -> (H, Vec<T>) {
        let me = ManuallyDrop::new(self);
        let len = me.len();
        let mut out = Vec::with_capacity(len);
        // SAFETY: the items move over bitwise into room for them, and the
        // block is freed with the layout it was allocated with; `me` never
        // drops, so each item is owned once.
        unsafe {
            ptr::copy_nonoverlapping(me.items(), out.as_mut_ptr(), len);
            out.set_len(len);
            dealloc(me.head().as_ptr().cast(), layout::<T>(len).0);
        }
        out
    }

    /// Insert `value` at `index`, the items from there on moving one up;
    /// `value` back if `index` is past the end.
    pub fn insert(&mut self, index: usize, value: T) -> Result<(), T> {
        let len = self.len();
        let Some(grown) = len.checked_add(1).filter(|_| index <= len) else {
            return Err(value);
        };
        let tag = self.tag();
        let (old, _) = layout::<T>(len);
        let (new, offset) = layout::<T>(grown);
        // SAFETY: the block was allocated with `old`; `new` has its
        // alignment and is never zero-sized. On failure the block is as it
        // was, and so is `self`.
        let base =
            unsafe { realloc(self.head().as_ptr().cast(), old, new.size()) };
        let Some(base) = NonNull::new(base) else {
            handle_alloc_error(new)
        };
        // SAFETY: the block now has room for `grown` items at `offset`, the
        // first `len` of them as they were.
        unsafe {
            let items = base.as_ptr().add(offset).cast::<T>();
            ptr::copy(items.add(index), items.add(index + 1), len - index);
            items.add(index).write(value);
            (*base.cast::<Header>().as_ptr()).len = grown;
        }
        self.adopt(base.cast(), tag);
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
        let (old, offset) = layout::<T>(len);
        let (new, _) = layout::<T>(len - 1);
        let base = self.head().cast::<u8>();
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
        // SAFETY: the shrunk block holds the header and `len - 1` items.
        unsafe { (*shrunk.cast::<Header>().as_ptr()).len = len - 1 };
        self.adopt(shrunk.cast(), tag);
        Some(value)
    }

    /// How many items.
    pub fn len(&self) -> usize {
        // SAFETY: the head of the live block this value owns.
        unsafe { self.head().as_ref().len }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The tag.
    #[cfg(target_arch = "x86_64")]
    pub fn tag(&self) -> u8 {
        tag_of(self.raw)
    }

    /// The tag.
    #[cfg(not(target_arch = "x86_64"))]
    pub fn tag(&self) -> u8 {
        // SAFETY: the head of the live block this value owns.
        unsafe { self.head().as_ref().tag }
    }

    /// Change the tag; the items stay where they are.
    pub fn set_tag(&mut self, tag: u8) {
        self.adopt(self.head(), tag);
    }

    /// Point at `head`, the block's head, tagged `tag`.
    fn adopt(&mut self, head: NonNull<Header>, tag: u8) {
        #[cfg(target_arch = "x86_64")]
        {
            self.raw = with_tag(head, tag);
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            self.raw = head;
            // SAFETY: the head of the live block this value owns, borrowed
            // exclusively.
            unsafe { (*head.as_ptr()).tag = tag };
        }
    }

    /// The block's head: the pointer to read or free.
    #[cfg_attr(
        not(target_arch = "x86_64"),
        allow(clippy::missing_const_for_fn)
    )]
    fn head(&self) -> NonNull<Header> {
        #[cfg(target_arch = "x86_64")]
        {
            untagged(self.raw)
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            self.raw
        }
    }

    /// The first item.
    fn items(&self) -> *mut T {
        let offset = layout::<T>(0).1; // the same for every length
        // SAFETY: `offset` lies within the block (at its end when empty).
        unsafe { self.head().as_ptr().cast::<u8>().add(offset).cast() }
    }
}

impl<T> Drop for ThinSlice<T> {
    fn drop(&mut self) {
        /// Frees the block once the items are dropped — even if one of
        /// their drops panics.
        struct Free(*mut u8, Layout);
        impl Drop for Free {
            fn drop(&mut self) {
                // SAFETY: the block, with the layout it was allocated with.
                unsafe { dealloc(self.0, self.1) };
            }
        }
        let len = self.len();
        let _free = Free(self.head().as_ptr().cast(), layout::<T>(len).0);
        // SAFETY: the `len` live items this value owns, dropped once.
        unsafe {
            ptr::drop_in_place(ptr::slice_from_raw_parts_mut(
                self.items(),
                len,
            ));
        };
    }
}

// SAFETY: it owns its `T`s exactly as a `Box<[T]>` does.
unsafe impl<T: Send> Send for ThinSlice<T> {}
// SAFETY: a shared `ThinSlice` hands out only `&[T]`, as a `Box<[T]>` does.
unsafe impl<T: Sync> Sync for ThinSlice<T> {}

// A box never pins what it holds; nor does this one.
impl<T> Unpin for ThinSlice<T> {}

impl<T> Deref for ThinSlice<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: the `len` live items this value owns; the shared borrow of
        // `self` bounds the slice.
        unsafe { slice::from_raw_parts(self.items(), self.len()) }
    }
}

impl<T> DerefMut for ThinSlice<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as in `deref`, and the borrow of `self` is exclusive.
        unsafe { slice::from_raw_parts_mut(self.items(), self.len()) }
    }
}

impl<T> From<Vec<T>> for ThinSlice<T> {
    fn from(items: Vec<T>) -> Self {
        Self::from_vec(items)
    }
}

impl<T> FromIterator<T> for ThinSlice<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self::from_vec(iter.into_iter().collect())
    }
}

impl<T> Default for ThinSlice<T> {
    fn default() -> Self {
        Self::from_vec(Vec::new())
    }
}

impl<T: Clone> Clone for ThinSlice<T> {
    fn clone(&self) -> Self {
        let mut copy = Self::from_vec(self.to_vec());
        copy.set_tag(self.tag());
        copy
    }
}

impl<T: PartialEq> PartialEq for ThinSlice<T> {
    /// Equal tags and equal items.
    fn eq(&self, other: &Self) -> bool {
        self.tag() == other.tag() && **self == **other
    }
}

impl<T: Eq> Eq for ThinSlice<T> {}

impl<T: fmt::Debug> fmt::Debug for ThinSlice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThinSlice")
            .field("tag", &self.tag())
            .field("items", &&**self)
            .finish()
    }
}

#[cfg(test)]
mod tests;
