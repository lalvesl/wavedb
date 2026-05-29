//! One word holding either of two owning thin pointers, the side in the
//! pointer's low bit and a `u8` tag in its top byte on x86-64 (see the
//! README).

use core::fmt;
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ops::Deref;
use core::ptr::NonNull;

use crate::ThinSlice;
#[cfg(target_arch = "x86_64")]
use crate::top_byte::{tag_of, untagged, with_tag};

mod slices;

/// One of two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Either<L, R> {
    Left(L),
    Right(R),
}

/// An owning pointer one word wide, whose low bit and (on x86-64) top byte
/// are always zero, so a `ThinEither` can keep its side and tag there.
///
/// # Safety
///
/// - `into_raw` gives a pointer whose low bit is zero and, on x86-64, whose
///   top byte is zero; it hands the value's ownership to the pointer.
/// - `from_raw` on that pointer gives the value back, whole.
/// - A copy rebuilt by `from_raw` and borrowed shared (never dropped, the
///   original unused meanwhile) behaves as the original would: no method
///   through `&self` changes the pointer.
pub unsafe trait Thin: Sized {
    /// The pointer, owning the value.
    fn into_raw(self) -> NonNull<u8>;

    /// The value back from its pointer.
    ///
    /// # Safety
    ///
    /// `raw` came from `into_raw` on a value of this type, and is taken
    /// back once (or borrowed by a copy that is never dropped).
    unsafe fn from_raw(raw: NonNull<u8>) -> Self;
}

// SAFETY: the block is aligned to a `usize` (its length is at its head), so
// its low bit is zero; on x86-64 `into_raw` strips the slice's tag; the
// slice's `&self` methods never move its block.
unsafe impl<T, H> Thin for ThinSlice<T, H> {
    fn into_raw(self) -> NonNull<u8> {
        Self::into_block(self)
    }

    unsafe fn from_raw(raw: NonNull<u8>) -> Self {
        // SAFETY: the caller's.
        unsafe { Self::from_block(raw) }
    }
}

/// The side bit.
const RIGHT: usize = 1;

/// Either an `L` or an `R` in one word on x86-64 (`Option` of it too), and
/// a `u8` tag beside them at no cost: the side in the pointer's low bit,
/// the tag in its top byte. Elsewhere the tag is a byte of its own.
///
/// It owns what it holds. A side is read through a guard that derefs to
/// it, and changed through `with_mut`, which puts the pointer back when
/// it returns or unwinds — a block that grew may have moved.
pub struct ThinEither<L: Thin, R: Thin> {
    /// The pointer, the side in its low bit (on x86-64, the tag in its top
    /// byte).
    raw: NonNull<u8>,
    /// Where the pointer has no spare byte, the tag is here.
    #[cfg(not(target_arch = "x86_64"))]
    tag: u8,
    /// It owns an `L` or an `R`, for the drop check.
    owns: PhantomData<(L, R)>,
}

/// A side of a `ThinEither`, borrowed shared: a copy of its pointer that is
/// never dropped, alive while the borrow is.
pub struct Borrowed<'a, X> {
    item: ManuallyDrop<X>,
    life: PhantomData<&'a X>,
}

impl<X> Deref for Borrowed<'_, X> {
    type Target = X;

    fn deref(&self) -> &X {
        &self.item
    }
}

impl<X: fmt::Debug> fmt::Debug for Borrowed<'_, X> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        X::fmt(self, f)
    }
}

/// `raw`, an untagged pointer with a zero low bit, carrying `right` and
/// `tag`.
#[cfg_attr(not(target_arch = "x86_64"), allow(unused_variables))]
fn pack(raw: NonNull<u8>, right: bool, tag: u8) -> NonNull<u8> {
    debug_assert_eq!(raw.addr().get() & RIGHT, 0, "a `Thin` low bit is zero");
    let sided = raw.map_addr(|a| a | usize::from(right));
    #[cfg(target_arch = "x86_64")]
    {
        with_tag(sided, tag)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        sided
    }
}

impl<L: Thin, R: Thin> ThinEither<L, R> {
    /// Hold `left`, tagged `tag`.
    pub fn new_left(left: L, tag: u8) -> Self {
        Self::packed(left.into_raw(), false, tag)
    }

    /// Hold `right`, tagged `tag`.
    pub fn new_right(right: R, tag: u8) -> Self {
        Self::packed(right.into_raw(), true, tag)
    }

    /// Hold `item`, tagged `tag`.
    pub fn new(item: Either<L, R>, tag: u8) -> Self {
        match item {
            Either::Left(left) => Self::new_left(left, tag),
            Either::Right(right) => Self::new_right(right, tag),
        }
    }

    fn packed(raw: NonNull<u8>, right: bool, tag: u8) -> Self {
        Self {
            raw: pack(raw, right, tag),
            #[cfg(not(target_arch = "x86_64"))]
            tag,
            owns: PhantomData,
        }
    }

    /// Whether it holds an `L`.
    pub fn is_left(&self) -> bool {
        self.raw.addr().get() & RIGHT == 0
    }

    /// The tag.
    #[cfg(target_arch = "x86_64")]
    pub fn tag(&self) -> u8 {
        tag_of(self.raw)
    }

    /// The tag.
    #[cfg(not(target_arch = "x86_64"))]
    pub const fn tag(&self) -> u8 {
        self.tag
    }

    /// Change the tag; what it holds stays where it is.
    pub fn set_tag(&mut self, tag: u8) {
        self.raw = pack(self.bare(), !self.is_left(), tag);
        #[cfg(not(target_arch = "x86_64"))]
        {
            self.tag = tag;
        }
    }

    /// The side it holds, borrowed.
    pub fn get(&self) -> Either<Borrowed<'_, L>, Borrowed<'_, R>> {
        let raw = self.bare();
        // SAFETY: the pointer `into_raw` gave for the side its bit names,
        // rebuilt as a copy that is never dropped and lives no longer than
        // the shared borrow of `self`, which keeps the original unused.
        unsafe {
            if self.is_left() {
                Either::Left(Borrowed {
                    item: ManuallyDrop::new(L::from_raw(raw)),
                    life: PhantomData,
                })
            } else {
                Either::Right(Borrowed {
                    item: ManuallyDrop::new(R::from_raw(raw)),
                    life: PhantomData,
                })
            }
        }
    }

    /// The `L`, if it holds one.
    pub fn left(&self) -> Option<Borrowed<'_, L>> {
        match self.get() {
            Either::Left(left) => Some(left),
            Either::Right(_) => None,
        }
    }

    /// The `R`, if it holds one.
    pub fn right(&self) -> Option<Borrowed<'_, R>> {
        match self.get() {
            Either::Left(_) => None,
            Either::Right(right) => Some(right),
        }
    }

    /// Run `f` on the side it holds, mutably; whatever is there when `f`
    /// returns — or unwinds — is what it holds after, on the same side
    /// with the same tag.
    pub fn with_mut<T>(
        &mut self,
        f: impl FnOnce(Either<&mut L, &mut R>) -> T,
    ) -> T {
        /// Puts the pointer back when dropped. It lives on this stack
        /// frame alone, so nothing can forget it.
        struct Back<'a, L: Thin, R: Thin> {
            either: &'a mut ThinEither<L, R>,
            item: ManuallyDrop<Either<L, R>>,
        }
        impl<L: Thin, R: Thin> Drop for Back<'_, L, R> {
            fn drop(&mut self) {
                let tag = self.either.tag();
                // SAFETY: taken once, here; `item` is never used after.
                let item = unsafe { ManuallyDrop::take(&mut self.item) };
                let (raw, right) = match item {
                    Either::Left(left) => (left.into_raw(), false),
                    Either::Right(right) => (right.into_raw(), true),
                };
                // The old pointer was the item's, taken over above: written
                // over, not dropped.
                self.either.raw = pack(raw, right, tag);
            }
        }
        // SAFETY: the pointer of the side its bit names, taken as the
        // value; `Back` owns it until it hands it back to `self`, which is
        // borrowed exclusively meanwhile and so never reads the old one.
        let item = unsafe { self.take() };
        let mut back = Back {
            either: self,
            item: ManuallyDrop::new(item),
        };
        f(match &mut *back.item {
            Either::Left(left) => Either::Left(left),
            Either::Right(right) => Either::Right(right),
        })
    }

    /// What it holds, out of it.
    pub fn into_inner(self) -> Either<L, R> {
        let mut me = ManuallyDrop::new(self);
        // SAFETY: taken once: `me` never drops.
        unsafe { me.take() }
    }

    /// The value its pointer owns, rebuilt.
    ///
    /// # Safety
    ///
    /// Once per value: after this the pointer is the caller's to put back
    /// or forget.
    unsafe fn take(&mut self) -> Either<L, R> {
        let raw = self.bare();
        // SAFETY: the pointer `into_raw` gave for the side its bit names;
        // the caller takes it once.
        unsafe {
            if self.is_left() {
                Either::Left(L::from_raw(raw))
            } else {
                Either::Right(R::from_raw(raw))
            }
        }
    }

    /// The pointer as `into_raw` gave it: no side, no tag.
    fn bare(&self) -> NonNull<u8> {
        #[cfg(target_arch = "x86_64")]
        let raw = untagged(self.raw);
        #[cfg(not(target_arch = "x86_64"))]
        let raw = self.raw;
        let bare = raw.as_ptr().map_addr(|a| a & !RIGHT);
        // SAFETY: a `Thin` pointer is non-null with a zero low bit, so
        // clearing the bit leaves it non-null.
        unsafe { NonNull::new_unchecked(bare) }
    }
}

impl<L: Thin, R: Thin> Drop for ThinEither<L, R> {
    fn drop(&mut self) {
        // SAFETY: the value is dropped once, here.
        drop(unsafe { self.take() });
    }
}

// SAFETY: it owns an `L` or an `R` exactly as an `Either<L, R>` does.
unsafe impl<L: Thin + Send, R: Thin + Send> Send for ThinEither<L, R> {}
// SAFETY: a shared `ThinEither` hands out only shared borrows of its side.
unsafe impl<L: Thin + Sync, R: Thin + Sync> Sync for ThinEither<L, R> {}

impl<L: Thin, R: Thin> Unpin for ThinEither<L, R> {}

impl<L: Thin + Clone, R: Thin + Clone> Clone for ThinEither<L, R> {
    fn clone(&self) -> Self {
        let item = match self.get() {
            Either::Left(left) => Either::Left(L::clone(&left)),
            Either::Right(right) => Either::Right(R::clone(&right)),
        };
        Self::new(item, self.tag())
    }
}

impl<L: Thin + PartialEq, R: Thin + PartialEq> PartialEq for ThinEither<L, R> {
    /// Equal tags, the same side, equal values.
    fn eq(&self, other: &Self) -> bool {
        self.tag() == other.tag()
            && match (self.get(), other.get()) {
                (Either::Left(a), Either::Left(b)) => *a == *b,
                (Either::Right(a), Either::Right(b)) => *a == *b,
                _ => false,
            }
    }
}

impl<L: Thin + Eq, R: Thin + Eq> Eq for ThinEither<L, R> {}

impl<L: Thin + fmt::Debug, R: Thin + fmt::Debug> fmt::Debug
    for ThinEither<L, R>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("ThinEither");
        out.field("tag", &self.tag());
        match self.get() {
            Either::Left(left) => out.field("left", &*left),
            Either::Right(right) => out.field("right", &*right),
        };
        out.finish()
    }
}

#[cfg(test)]
mod tests;
