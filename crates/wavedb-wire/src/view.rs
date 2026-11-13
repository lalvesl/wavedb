//! Borrowed views over wire bytes (RFC 0076): [`Wire`], the owned buffer
//! every view borrows from. A `Vec`'s view is [`ListRef`](crate::ListRef).
//!
//! A view is built in one walk, the walk [`decode`](WaveWire::decode) makes,
//! and keeps references where the decode would copy. Every check happens in
//! that walk, so reading a view afterwards cannot fail (RFC 0092 section
//! 5: `view` and `value` return a `Result`, whoever hands the bytes over).

use core::fmt;
use core::marker::PhantomData;

use tools::ThinSlice;

use crate::{Cursor, Error, Result, WaveWire};

/// `bytes` read as a `T`: the owned value, copying what a view borrows.
pub fn value_of<T: WaveWire>(bytes: &[u8]) -> Result<T> {
    if bytes.len() < T::STACK_SIZE {
        return Err(Error::UnexpectedEof);
    }
    let (stack, heap) = bytes.split_at(T::STACK_SIZE);
    T::decode(&mut Cursor::new(stack), &mut Cursor::new(heap))
}

/// `bytes` viewed as `T`'s borrowed twin: the same walk and the same
/// checks as [`value_of`], nothing copied.
pub fn view_of<T: WaveWire>(bytes: &[u8]) -> Result<T::Ref<'_>> {
    if bytes.len() < T::STACK_SIZE {
        return Err(Error::UnexpectedEof);
    }
    let (stack, heap) = bytes.split_at(T::STACK_SIZE);
    T::view(&mut Cursor::new(stack), &mut Cursor::new(heap))
}

/// An owned buffer holding a `T`'s plain `[stack][heap]` encoding, which
/// its views borrow from.
///
/// - **One allocation, one drop**, whatever `T` holds: a `String` field is
///   a range of the buffer, not an allocation of its own. The buffer is a
///   [`ThinSlice<u8>`]: one word, sized exactly, never grown.
/// - **`Send` and `Sync` whatever `T` is**: it holds bytes, and claims no `T`.
/// - **[`view`](Self::view) checks the bytes on every call** — a view is
///   only handed out over bytes just checked — so view once and keep the
///   view.
///
/// `start` is where `T`'s encoding begins, past any envelope the buffer
/// carries before it (a stored record's head, say). Out of a value it is
/// made by `encode(&v).wire()`, which exists on a plain chain alone: the
/// buffer holds the plain encoding, no stage's frame.
pub struct Wire<T> {
    bytes: ThinSlice<u8>,
    start: usize,
    _type: PhantomData<fn() -> T>,
}

impl<T: WaveWire> Wire<T> {
    /// Hold `bytes`, `T`'s encoding starting at `start`.
    #[must_use]
    pub const fn new(bytes: ThinSlice<u8>, start: usize) -> Self {
        Self {
            bytes,
            start,
            _type: PhantomData,
        }
    }

    /// The borrowed twin, checked.
    ///
    /// # Errors
    /// Every error a decode of the same bytes raises; `start` past the
    /// buffer's end is [`Error::UnexpectedEof`].
    pub fn view(&self) -> Result<T::Ref<'_>> {
        view_of::<T>(self.body())
    }

    /// The owned value, decoded: every copy a view saves.
    ///
    /// # Errors
    /// As [`view`](Self::view).
    pub fn value(&self) -> Result<T> {
        value_of(self.body())
    }

    /// The whole buffer, envelope included.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The buffer back, and where `T` starts in it.
    #[must_use]
    pub fn into_parts(self) -> (ThinSlice<u8>, usize) {
        (self.bytes, self.start)
    }

    /// `T`'s encoding, past the envelope — unchecked; empty when `start`
    /// is past the end, which any view of it then refuses.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        self.bytes.get(self.start..).unwrap_or_default()
    }

    /// `T`'s encoding in a block of its own, to hand on: the buffer itself
    /// when there is no envelope, a copy of the body otherwise.
    #[must_use]
    pub fn into_body(self) -> ThinSlice<u8> {
        if self.start == 0 {
            return self.bytes;
        }
        ThinSlice::from_slice(self.body())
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
