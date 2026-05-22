//! A `Box<T>` carrying a `u8` tag: in the pointer's top byte on x86-64 (8
//! bytes, `Option` of it too), a byte of its own elsewhere (see the README).

use alloc::boxed::Box;
use core::fmt;
use core::ops::{Deref, DerefMut};

#[cfg(target_arch = "x86_64")]
mod packed;
#[cfg(any(not(target_arch = "x86_64"), test))]
mod wide;

#[cfg(target_arch = "x86_64")]
use packed::Repr;
#[cfg(not(target_arch = "x86_64"))]
use wide::Repr;

/// A box holding a `T`, and a `u8` beside it at no cost on x86-64: the tag
/// rides the pointer's top byte, which no user-space address uses.
///
/// It owns its value as a `Box<T>` does — dropped with it, `Send`/`Sync`
/// when `T` is — and derefs to it.
pub struct TaggedBox<T>(Repr<T>);

// The wide form could be `const`; the packed one, which reads an address,
// cannot — and the API is one.
#[cfg_attr(not(target_arch = "x86_64"), allow(clippy::missing_const_for_fn))]
impl<T> TaggedBox<T> {
    /// Box `value` with `tag`.
    pub fn new(value: T, tag: u8) -> Self {
        Self::from_box(Box::new(value), tag)
    }

    /// Take `boxed` as it is, with `tag`.
    pub fn from_box(boxed: Box<T>, tag: u8) -> Self {
        Self(Repr::new(boxed, tag))
    }

    /// The tag.
    pub fn tag(&self) -> u8 {
        self.0.tag()
    }

    /// Change the tag; the value stays where it is.
    pub fn set_tag(&mut self, tag: u8) {
        self.0.set_tag(tag);
    }

    /// The box, its tag dropped.
    pub fn into_box(self) -> Box<T> {
        self.0.into_box()
    }

    /// The value, out of its box.
    pub fn into_inner(self) -> T {
        *self.into_box()
    }
}

impl<T> Deref for TaggedBox<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.get()
    }
}

impl<T> DerefMut for TaggedBox<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.get_mut()
    }
}

impl<T> AsRef<T> for TaggedBox<T> {
    fn as_ref(&self) -> &T {
        self
    }
}

impl<T> AsMut<T> for TaggedBox<T> {
    fn as_mut(&mut self) -> &mut T {
        self
    }
}

// A box never pins what it holds; nor does this one.
impl<T> Unpin for TaggedBox<T> {}

impl<T: Clone> Clone for TaggedBox<T> {
    fn clone(&self) -> Self {
        Self::new(T::clone(self), self.tag())
    }
}

impl<T: PartialEq> PartialEq for TaggedBox<T> {
    /// Equal tags and equal values.
    fn eq(&self, other: &Self) -> bool {
        self.tag() == other.tag() && **self == **other
    }
}

impl<T: Eq> Eq for TaggedBox<T> {}

impl<T: fmt::Debug> fmt::Debug for TaggedBox<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaggedBox")
            .field("tag", &self.tag())
            .field("value", &**self)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::string::String;
    use std::vec::Vec;

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn it_is_one_word_and_so_is_its_option() {
        use core::mem::size_of;
        assert_eq!(size_of::<TaggedBox<u64>>(), size_of::<usize>());
        assert_eq!(size_of::<Option<TaggedBox<u64>>>(), size_of::<usize>());
    }

    #[test]
    fn every_tag_lives_beside_the_option_s_none() {
        for tag in 0..=u8::MAX {
            let mut slot = Some(TaggedBox::new(u32::from(tag), tag));
            assert!(slot.is_some(), "tag {tag} is no None");
            assert_eq!(
                slot.as_ref().map(|b| (b.tag(), **b)),
                Some((tag, u32::from(tag)))
            );
            let taken = slot.take();
            assert!(slot.is_none());
            assert_eq!(
                taken.map(|b| (b.tag(), b.into_inner())),
                Some((tag, u32::from(tag)))
            );
        }
        let none: Option<TaggedBox<u32>> = None;
        assert!(none.is_none());
    }

    #[test]
    fn every_tag_reads_back_beside_its_value() {
        for tag in 0..=u8::MAX {
            let b = TaggedBox::new(u64::from(tag) * 1_000_003, tag);
            assert_eq!(b.tag(), tag);
            assert_eq!(*b, u64::from(tag) * 1_000_003);
        }
    }

    #[test]
    fn a_new_tag_leaves_the_value_where_it_is() {
        let mut b = TaggedBox::new(String::from("page"), 0xA5);
        let at: *const String = &raw const *b;
        for tag in [0, 1, 0x7F, 0x80, 0xFF] {
            b.set_tag(tag);
            assert_eq!(b.tag(), tag);
            assert_eq!(&raw const *b, at);
            assert_eq!(*b, "page");
        }
    }

    #[test]
    fn the_value_changes_through_it_and_keeps_the_tag() {
        let mut b = TaggedBox::new(Vec::from([1, 2]), 0xFF);
        b.push(3);
        b.as_mut().push(4);
        assert_eq!(b.as_ref(), &[1, 2, 3, 4]);
        assert_eq!(b.tag(), 0xFF);
    }

    /// Counts its drops.
    struct Drops(Rc<Cell<u32>>);

    impl Drop for Drops {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn the_value_is_dropped_once_whichever_way_it_goes() {
        let count = Rc::new(Cell::new(0));
        drop(TaggedBox::new(Drops(Rc::clone(&count)), 0xFF));
        assert_eq!(count.get(), 1);

        let boxed = TaggedBox::new(Drops(Rc::clone(&count)), 7).into_box();
        assert_eq!(count.get(), 1, "into_box hands it over, undropped");
        drop(boxed);
        assert_eq!(count.get(), 2);

        let value = TaggedBox::new(Drops(Rc::clone(&count)), 9).into_inner();
        assert_eq!(count.get(), 2);
        drop(value);
        assert_eq!(count.get(), 3);
    }

    #[test]
    fn a_zero_sized_value_is_tagged_too() {
        let b = TaggedBox::new((), 0xC3);
        assert_eq!(b.tag(), 0xC3);
        assert_eq!(b.into_inner(), ());
    }

    #[repr(align(4096))]
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Block([u8; 4096]);

    #[test]
    fn a_page_aligned_value_keeps_its_alignment() {
        let mut b = TaggedBox::new(Block([3; 4096]), 0xFE);
        b.as_mut().0[4095] = 9;
        assert!((&raw const *b).addr().is_multiple_of(4096));
        assert_eq!(
            (b.as_ref().0[0], b.as_ref().0[4095], b.tag()),
            (3, 9, 0xFE)
        );
    }

    #[test]
    fn a_clone_is_its_own_box_with_the_same_tag() {
        let a = TaggedBox::new(String::from("x"), 42);
        let mut b = a.clone();
        assert_eq!(a, b);
        b.push('y');
        assert_ne!(a, b);
        assert_eq!((a.as_str(), b.as_str(), b.tag()), ("x", "xy", 42));
        b.set_tag(43);
        b.truncate(1);
        assert_ne!(a, b, "the tag takes part in equality");
    }

    #[test]
    fn the_box_comes_back_whole() {
        let b: Box<u32> = TaggedBox::from_box(Box::new(5), 1).into_box();
        assert_eq!(*b, 5);
    }

    #[test]
    fn the_wide_form_keeps_tag_and_value_too() {
        let mut r = wide::Repr::new(Box::new(String::from("w")), 0x80);
        r.get_mut().push('!');
        r.set_tag(0x81);
        assert_eq!((r.get().as_str(), r.tag()), ("w!", 0x81));
        assert_eq!(*r.into_box(), "w!");
    }
}
