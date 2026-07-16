//! Borrowed views over wire bytes (RFC 0076): [`view_wire`], and [`Wire`], the
//! owned buffer every view borrows from. A `Vec`'s view is [`ListRef`](crate::ListRef).
//!
//! A view is built in one walk, the walk [`decode`](WaveWire::decode) makes,
//! and keeps references where the decode would copy. Every check happens in
//! that walk, so reading a view afterwards cannot fail.

use core::fmt;
use core::marker::PhantomData;

use crate::{Cursor, Error, Result, WaveWire, from_wire};

/// View a `[stack][heap]` buffer as `T`'s borrowed twin, the counterpart of
/// [`from_wire`]: the same walk and the same checks, nothing copied.
///
/// # Errors
/// Every error [`from_wire`] raises on the same bytes.
pub fn view_wire<T: WaveWire>(bytes: &[u8]) -> Result<T::Ref<'_>> {
    if bytes.len() < T::STACK_SIZE {
        return Err(Error::UnexpectedEof);
    }
    let (stack, heap) = bytes.split_at(T::STACK_SIZE);
    T::view(&mut Cursor::new(stack), &mut Cursor::new(heap))
}

/// An owned buffer holding a `T`'s encoding, which its views borrow from.
///
/// - **One allocation, one drop**, whatever `T` holds: a `String` field is
///   a range of the buffer, not an allocation of its own.
/// - **`Send` and `Sync` whatever `T` is**: it holds bytes, and claims no `T`.
/// - **[`view`](Self::view) checks the bytes on every call** — a view is
///   only handed out over bytes just checked — so view once and keep the
///   view.
///
/// `start` is where `T`'s encoding begins, past any envelope the buffer
/// carries before it (a stored record's head, say).
pub struct Wire<T> {
    bytes: Box<[u8]>,
    start: usize,
    _type: PhantomData<fn() -> T>,
}

impl<T: WaveWire> Wire<T> {
    /// Hold `bytes`, `T`'s encoding starting at `start`.
    #[must_use]
    pub const fn new(bytes: Box<[u8]>, start: usize) -> Self {
        Self {
            bytes,
            start,
            _type: PhantomData,
        }
    }

    /// Encode `value` into a buffer of its own.
    #[must_use]
    pub fn encode(value: &T) -> Self {
        Self::new(crate::to_wire(value).into_boxed_slice(), 0)
    }

    /// The borrowed twin, checked.
    ///
    /// # Errors
    /// Every error [`from_wire`] raises on the same bytes; `start` past the
    /// buffer's end is [`Error::UnexpectedEof`].
    pub fn view(&self) -> Result<T::Ref<'_>> {
        view_wire::<T>(self.body())
    }

    /// The owned value, decoded: every copy a view saves.
    ///
    /// # Errors
    /// As [`view`](Self::view).
    pub fn decode(&self) -> Result<T> {
        from_wire(self.body())
    }

    /// The whole buffer, envelope included.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The buffer back, and where `T` starts in it.
    #[must_use]
    pub fn into_parts(self) -> (Box<[u8]>, usize) {
        (self.bytes, self.start)
    }

    /// `T`'s encoding, past the envelope — unchecked; empty when `start`
    /// is past the end, which any view of it then refuses.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        self.bytes.get(self.start..).unwrap_or_default()
    }

    /// `T`'s encoding as a `Vec`, to hand on: the buffer itself when there
    /// is no envelope, a copy of the body otherwise.
    #[must_use]
    pub fn into_body(self) -> Vec<u8> {
        if self.start == 0 {
            return self.bytes.into_vec();
        }
        self.body().to_vec()
    }
}

impl<T> Clone for Wire<T> {
    fn clone(&self) -> Self {
        Self {
            bytes: self.bytes.clone(),
            start: self.start,
            _type: PhantomData,
        }
    }
}

impl<T> fmt::Debug for Wire<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Wire")
            .field("len", &self.bytes.len())
            .field("start", &self.start)
            .finish()
    }
}
