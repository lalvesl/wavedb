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

    /// `len` copies of `fill`, in one allocation of exactly their size.
    pub fn filled(len: usize, fill: T) -> Self
    where
        T: Copy,
    {
        // SAFETY: every one of the `len` places is written, and `T` is
        // `Copy`: nothing to own twice.
        unsafe {
            Self::build(len, (), |to| {
                for at in 0..len {
                    to.add(at).write(fill);
                }
            })
        }
    }

    /// A copy of `items` in one allocation of exactly their size.
    pub fn from_slice(items: &[T]) -> Self
    where
        T: Copy,
    {
        // SAFETY: the `len` items are copied bitwise, and `T` is `Copy`.
        unsafe {
            Self::build(items.len(), (), |to| {
                ptr::copy_nonoverlapping(items.as_ptr(), to, items.len());
            })
        }
    }
}

impl<T, H> ThinSlice<T, H> {
    /// `head` and the items of `items`, moved into a block of their own.
    pub fn with_head(head: H, mut items: Vec<T>) -> Self {
        let len = items.len();
        // SAFETY: the items move over bitwise and the vector forgets them,
        // so each is owned once.
        unsafe {
            Self::build(len, head, |to| {
                ptr::copy_nonoverlapping(items.as_ptr(), to, len);
                items.set_len(0);
            })
        }
    }

    /// A block of `len` items, `init` writing every one of them.
    ///
    /// # Safety
    ///
    /// `init` writes all `len` items at the pointer it is given, each
    /// owned once from then on.
    unsafe fn build(len: usize, head: H, init: impl FnOnce(*mut T)) -> Self {
        let (block, offset) = layout::<T, H>(len);
        // SAFETY: `block` holds the header, so it is never zero-sized.
        let base = unsafe { alloc(block) };
        let Some(base) = NonNull::new(base) else {
            handle_alloc_error(block)
        };
        let raw = base.cast::<Header<H>>();
        // SAFETY: a fresh block laid out by `layout`: the header at its
        // start, room for `len` items at `offset`, which `init` fills.
        unsafe {
            raw.write(Header {
                len,
                #[cfg(not(target_arch = "x86_64"))]
                tag: 0,
                head,
            });
            init(base.as_ptr().add(offset).cast::<T>());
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
        // SAFETY: the head and the items move out bitwise, the items into
        // room for them, and the block is freed with the layout it was
        // allocated with; `me` never drops, so each is owned once.
        unsafe {
            let head = ptr::read(&raw const (*me.base().as_ptr()).head);
            ptr::copy_nonoverlapping(me.items(), out.as_mut_ptr(), len);
            out.set_len(len);
            dealloc(me.base().as_ptr().cast(), layout::<T, H>(len).0);
            (head, out)
        }
    }

    /// The items, back in a vector; the head is dropped.
    pub fn into_vec(self) -> Vec<T> {
        self.into_parts().1
    }

    /// The header value.
    pub fn head(&self) -> &H {
        // SAFETY: the head of the live block this value owns; the shared
        // borrow of `self` bounds the reference.
        unsafe { &(*self.base().as_ptr()).head }
    }

    /// The header value, to change.
    pub fn head_mut(&mut self) -> &mut H {
        // SAFETY: as in `head`, and the borrow of `self` is exclusive.
        unsafe { &mut (*self.base().as_ptr()).head }
    }

    /// How many items.
    pub fn len(&self) -> usize {
        // SAFETY: the head of the live block this value owns.
        unsafe { self.base().as_ref().len }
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
        unsafe { self.base().as_ref().tag }
    }

    /// Change the tag; the items stay where they are.
    pub fn set_tag(&mut self, tag: u8) {
        self.adopt(self.base(), tag);
    }

    /// The block's pointer, untagged, and the value forgotten: for
    /// `ThinEither`, which keeps the tag itself (the slice's is reset).
    pub(crate) fn into_block(mut self) -> NonNull<u8> {
        self.set_tag(0);
        ManuallyDrop::new(self).base().cast()
    }

    /// The value `into_block` gave, back.
    ///
    /// # Safety
    ///
    /// `raw` came from `into_block` on a `ThinSlice<T, H>`, and is taken back
    /// once (or borrowed by a copy that is never dropped).
    pub(crate) const unsafe fn from_block(raw: NonNull<u8>) -> Self {
        Self {
            raw: raw.cast(),
            owns: PhantomData,
        }
    }

    /// Point at `base`, the block's head, tagged `tag`.
    fn adopt(&mut self, base: NonNull<Header<H>>, tag: u8) {
        #[cfg(target_arch = "x86_64")]
        {
            self.raw = with_tag(base, tag);
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            self.raw = base;
            // SAFETY: the head of the live block this value owns, borrowed
            // exclusively.
            unsafe { (*base.as_ptr()).tag = tag };
        }
    }

    /// The block's head: the pointer to read or free.
    #[cfg_attr(
        not(target_arch = "x86_64"),
        allow(clippy::missing_const_for_fn)
    )]
    fn base(&self) -> NonNull<Header<H>> {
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
    pub(crate) fn items(&self) -> *mut T {
        let offset = layout::<T, H>(0).1; // the same for every length
        // SAFETY: `offset` lies within the block (at its end when empty).
        unsafe { self.base().as_ptr().cast::<u8>().add(offset).cast() }
    }

    /// The items, as a raw slice.
    fn items_raw(&self) -> *mut [T] {
        ptr::slice_from_raw_parts_mut(self.items(), self.len())
    }

    /// The items, shared.
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: the `len` live items this value owns; the shared borrow of
        // `self` bounds the slice.
        unsafe { slice::from_raw_parts(self.items(), self.len()) }
    }

    /// The items, exclusive.
    fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: as in `as_slice`, and the borrow of `self` is exclusive.
        unsafe { slice::from_raw_parts_mut(self.items(), self.len()) }
    }
}

impl<T, H> Drop for ThinSlice<T, H> {
    fn drop(&mut self) {
        /// Drops the head and frees the block once the items are dropped —
        /// even if one of their drops panics.
        struct Free<H>(*mut Header<H>, Layout);
        impl<H> Drop for Free<H> {
            fn drop(&mut self) {
                // SAFETY: the block's live head, dropped once, then the
                // block with the layout it was allocated with.
                unsafe {
                    ptr::drop_in_place(&raw mut (*self.0).head);
                    dealloc(self.0.cast(), self.1);
                }
            }
        }
        let len = self.len();
        let _free = Free(self.base().as_ptr(), layout::<T, H>(len).0);
        // SAFETY: the `len` live items this value owns, dropped once.
        unsafe { ptr::drop_in_place(self.items_raw()) };
    }
}

#[cfg(test)]
mod tests;
