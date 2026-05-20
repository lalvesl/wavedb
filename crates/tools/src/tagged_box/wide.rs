//! Every other target: the tag a byte of its own beside the box.
//!
//! On AArch64 the top byte is free in principle (TBI), but memory tagging
//! (MTE) and some allocators keep their own tag there; a 32-bit target has
//! no spare byte at all.

use alloc::boxed::Box;

/// A box and its tag.
pub struct Repr<T> {
    boxed: Box<T>,
    tag: u8,
}

impl<T> Repr<T> {
    pub const fn new(boxed: Box<T>, tag: u8) -> Self {
        Self { boxed, tag }
    }

    pub const fn tag(&self) -> u8 {
        self.tag
    }

    pub const fn set_tag(&mut self, tag: u8) {
        self.tag = tag;
    }

    pub fn get(&self) -> &T {
        &self.boxed
    }

    pub fn get_mut(&mut self) -> &mut T {
        &mut self.boxed
    }

    pub fn into_box(self) -> Box<T> {
        self.boxed
    }
}
