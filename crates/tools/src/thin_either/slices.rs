//! A `ThinEither` of two slices, read and changed in place: the items
//! borrowed straight from the block, no guard — a borrow of the items
//! cannot resize it, so the pointer never moves under it.

use core::slice;

use super::{Either, ThinEither};
use crate::ThinSlice;

impl<A, HA, B, HB> ThinEither<ThinSlice<A, HA>, ThinSlice<B, HB>> {
    /// The items of the side it holds, for as long as it is borrowed.
    pub fn slices(&self) -> Either<&[A], &[B]> {
        match self.get() {
            // SAFETY: the block's `len` live items; the shared borrow of
            // `self` keeps the block alive and unchanged for the lifetime.
            Either::Left(l) => Either::Left(unsafe {
                slice::from_raw_parts(l.items(), l.len())
            }),
            // SAFETY: as above.
            Either::Right(r) => Either::Right(unsafe {
                slice::from_raw_parts(r.items(), r.len())
            }),
        }
    }

    /// The items of the side it holds, to change in place.
    pub fn slices_mut(&mut self) -> Either<&mut [A], &mut [B]> {
        match self.get() {
            // SAFETY: as in `slices`, and the borrow of `self` is
            // exclusive: nothing else reaches the items meanwhile, and the
            // items alone cannot move the block.
            Either::Left(l) => Either::Left(unsafe {
                slice::from_raw_parts_mut(l.items(), l.len())
            }),
            // SAFETY: as above.
            Either::Right(r) => Either::Right(unsafe {
                slice::from_raw_parts_mut(r.items(), r.len())
            }),
        }
    }
}
