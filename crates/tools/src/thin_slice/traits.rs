//! The standard traits a `ThinSlice` has, as a `Box<[T]>` has them.

use alloc::vec::Vec;
use core::fmt;
use core::ops::{Deref, DerefMut};

use super::ThinSlice;

// SAFETY: it owns its `H` and its `T`s exactly as a `Box<(H, [T])>` would.
unsafe impl<T: Send, H: Send> Send for ThinSlice<T, H> {}
// SAFETY: a shared `ThinSlice` hands out only `&[T]` and `&H`, as a shared
// `Box<(H, [T])>` would.
unsafe impl<T: Sync, H: Sync> Sync for ThinSlice<T, H> {}

// A box never pins what it holds; nor does this one.
impl<T, H> Unpin for ThinSlice<T, H> {}

impl<T, H> Deref for ThinSlice<T, H> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T, H> DerefMut for ThinSlice<T, H> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}

impl<T, H: Default> From<Vec<T>> for ThinSlice<T, H> {
    fn from(items: Vec<T>) -> Self {
        Self::with_head(H::default(), items)
    }
}

impl<T, H: Default> FromIterator<T> for ThinSlice<T, H> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self::with_head(H::default(), iter.into_iter().collect())
    }
}

impl<T, H: Default> Default for ThinSlice<T, H> {
    fn default() -> Self {
        Self::with_head(H::default(), Vec::new())
    }
}

impl<T: Clone, H: Clone> Clone for ThinSlice<T, H> {
    fn clone(&self) -> Self {
        let mut copy = Self::with_head(self.head().clone(), self.to_vec());
        copy.set_tag(self.tag());
        copy
    }
}

impl<T: PartialEq, H: PartialEq> PartialEq for ThinSlice<T, H> {
    /// Equal tags, equal heads and equal items.
    fn eq(&self, other: &Self) -> bool {
        self.tag() == other.tag()
            && self.head() == other.head()
            && **self == **other
    }
}

impl<T: Eq, H: Eq> Eq for ThinSlice<T, H> {}

impl<T: fmt::Debug, H: fmt::Debug> fmt::Debug for ThinSlice<T, H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThinSlice")
            .field("tag", &self.tag())
            .field("head", self.head())
            .field("items", &&**self)
            .finish()
    }
}

/// Items against items of another container, as a `Vec` compares to an array
/// or a slice: the tag is not compared, and the head is `()`.
macro_rules! eq_items {
    ($($other:ty => [$($gen:tt)*]),+ $(,)?) => {$(
        impl<T: PartialEq<U>, U, $($gen)*> PartialEq<$other> for ThinSlice<T> {
            fn eq(&self, other: &$other) -> bool {
                **self == other[..]
            }
        }
    )+};
}

eq_items! {
    Vec<U> => [],
    [U] => [],
    &[U] => [],
    [U; N] => [const N: usize],
    &[U; N] => [const N: usize],
}

/// The same, the other way round: `bytes == thin` reads as well as
/// `thin == bytes`.
macro_rules! items_eq {
    ($($other:ty => [$($gen:tt)*]),+ $(,)?) => {$(
        impl<T: PartialEq<U>, U, $($gen)*> PartialEq<ThinSlice<U>> for $other {
            fn eq(&self, other: &ThinSlice<U>) -> bool {
                self[..] == **other
            }
        }
    )+};
}

items_eq! {
    Vec<T> => [],
    &[T] => [],
    [T; N] => [const N: usize],
}

impl<T, H> AsRef<[T]> for ThinSlice<T, H> {
    fn as_ref(&self) -> &[T] {
        self
    }
}
