//! [`Out`], where an encoding is written: a block of its exact length
//! (RFC 0092 section 3), so the bytes land in the [`ThinSlice`] a caller
//! keeps, with no `Vec` in between.
//!
//! The length is known before the first byte: `STACK_SIZE` plus
//! [`heap_size`](crate::WaveWire::heap_size). A hand-written type whose
//! `heap_size` is short is still encoded right: the block grows to hold
//! what was written (a reallocation, the one a `Vec` would have made), and
//! one that is long is cut to what was written by [`finish`](Out::finish).

use tools::ThinSlice;

use crate::WaveWire;

/// A write cursor over a block of bytes: what
/// [`encode_stack`](crate::WaveWire::encode_stack) and
/// [`encode_heap`](crate::WaveWire::encode_heap) append to.
#[derive(Debug)]
pub struct Out {
    /// The block: zeros past `at`, so room made for a column reads as zero.
    buf: ThinSlice<u8>,
    /// Bytes written.
    at: usize,
}

impl Out {
    /// A writer over a block of `len` bytes, the length the encoding is
    /// expected to have.
    #[must_use]
    pub fn with_len(len: usize) -> Self {
        Self {
            buf: ThinSlice::filled(len, 0),
            at: 0,
        }
    }

    /// Bytes written so far.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.at
    }

    /// Whether nothing is written yet.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.at == 0
    }

    /// The bytes written so far.
    #[must_use]
    pub fn written(&self) -> &[u8] {
        self.buf.get(..self.at).unwrap_or_default()
    }

    /// Room for `extra` more bytes: the block grows only when the length
    /// it was given was short.
    fn room(&mut self, extra: usize) {
        let need = self.at.saturating_add(extra);
        if need > self.buf.len() {
            let grown = need.max(self.buf.len().saturating_mul(2));
            self.buf.resize(grown, 0);
        }
    }

    /// Append `bytes`.
    pub fn extend_from_slice(&mut self, bytes: &[u8]) {
        self.room(bytes.len());
        let end = self.at + bytes.len();
        if let Some(to) = self.buf.get_mut(self.at..end) {
            to.copy_from_slice(bytes);
        }
        self.at = end;
    }

    /// Append one byte.
    pub fn push(&mut self, byte: u8) {
        self.extend_from_slice(&[byte]);
    }

    /// Append `len - self.len()` bytes of `fill`: the room for a column
    /// written in place afterwards ([`patch`](Self::patch)).
    pub fn resize(&mut self, len: usize, fill: u8) {
        if len < self.at {
            self.at = len;
            return;
        }
        self.room(len - self.at);
        if let Some(to) = self.buf.get_mut(self.at..len) {
            to.fill(fill);
        }
        self.at = len;
    }

    /// Overwrite the bytes already written at `at` with `bytes`. A range
    /// not yet written is left alone (an encoder only patches what it
    /// made room for).
    pub fn patch(&mut self, at: usize, bytes: &[u8]) {
        let end = at.saturating_add(bytes.len());
        if end > self.at {
            debug_assert!(false, "patch past what was written");
            return;
        }
        if let Some(to) = self.buf.get_mut(at..end) {
            to.copy_from_slice(bytes);
        }
    }

    /// The block, exactly as long as what was written.
    #[must_use]
    pub fn finish(mut self) -> ThinSlice<u8> {
        if self.buf.len() != self.at {
            self.buf.resize(self.at, 0);
        }
        self.buf
    }
}

/// `value`'s plain `[stack][heap]` encoding, written once into a block of
/// exactly its length: `STACK_SIZE` plus `heap_size()`.
pub fn plain<T: WaveWire>(value: &T) -> ThinSlice<u8> {
    let mut out = Out::with_len(T::STACK_SIZE + value.heap_size());
    value.encode_stack(&mut out);
    value.encode_heap(&mut out);
    out.finish()
}

/// The plain encoding of the tuple `(a, b)` — byte for byte what
/// `encode(&(a.clone(), b.clone()))` writes — with both held **by
/// reference**, in one block of exactly its length.
///
/// A tuple of owned members would need a copy of each, and a borrowed
/// value cannot be a [`WaveWire`] (it has no decode): this is the
/// encode-only seam a caller with its parts at hand needs. A member that is
/// itself a [`Wire`](crate::Wire) writes its bytes as they are.
pub fn plain_pair<A: WaveWire, B: WaveWire>(a: &A, b: &B) -> ThinSlice<u8> {
    let stack = A::STACK_SIZE + B::STACK_SIZE;
    let mut out = Out::with_len(stack + a.heap_size() + b.heap_size());
    a.encode_stack(&mut out);
    b.encode_stack(&mut out);
    a.encode_heap(&mut out);
    b.encode_heap(&mut out);
    out.finish()
}

/// [`plain_pair`] for three members, as `encode(&(a, b, c))` writes them.
pub fn plain_triple<A: WaveWire, B: WaveWire, C: WaveWire>(
    a: &A,
    b: &B,
    c: &C,
) -> ThinSlice<u8> {
    let stack = A::STACK_SIZE + B::STACK_SIZE + C::STACK_SIZE;
    let heap = a.heap_size() + b.heap_size() + c.heap_size();
    let mut out = Out::with_len(stack + heap);
    a.encode_stack(&mut out);
    b.encode_stack(&mut out);
    c.encode_stack(&mut out);
    a.encode_heap(&mut out);
    b.encode_heap(&mut out);
    c.encode_heap(&mut out);
    out.finish()
}

#[cfg(test)]
mod tests {
    use super::{Out, plain_pair, plain_triple};
    use crate::encode;

    #[test]
    fn a_pair_by_reference_is_the_tuple_byte_for_byte() {
        let (id, name, tags) = (7u64, "wave".to_string(), vec![1u32, 2, 3]);
        assert_eq!(
            *plain_pair(&id, &name),
            *encode(&(id, name.clone())).to_bytes()
        );
        assert_eq!(
            *plain_pair(&name, &tags),
            *encode(&(name.clone(), tags.clone())).to_bytes()
        );
        assert_eq!(
            *plain_triple(&id, &name, &tags),
            *encode(&(id, name, tags)).to_bytes()
        );
    }

    #[test]
    fn a_wire_member_writes_the_bytes_it_holds() {
        let body = (String::from("heap"), 9u16);
        let owned = encode(&(5u64, encode(&body).wire())).to_bytes();
        assert_eq!(*plain_pair(&5u64, &body), *owned);
        let owned = encode(&(5u64, 6u8, encode(&body).wire())).to_bytes();
        assert_eq!(*plain_triple(&5u64, &6u8, &body), *owned);
    }

    #[test]
    fn an_exact_length_is_written_in_place() {
        let mut out = Out::with_len(6);
        out.extend_from_slice(&[1, 2]);
        out.push(3);
        out.resize(5, 0);
        out.patch(3, &[9, 9]);
        out.push(7);
        assert_eq!(out.written(), [1, 2, 3, 9, 9, 7]);
        assert_eq!(&*out.finish(), [1, 2, 3, 9, 9, 7]);
    }

    #[test]
    fn a_short_length_grows_and_a_long_one_is_cut() {
        let mut short = Out::with_len(1);
        short.extend_from_slice(&[4; 10]);
        assert_eq!(&*short.finish(), [4; 10]);
        let mut long = Out::with_len(100);
        long.extend_from_slice(&[5; 3]);
        assert_eq!(long.len(), 3);
        assert_eq!(&*long.finish(), [5; 3]);
    }
}
