//! Keys as strings of bits, as the page index's tree reads them
//! ([RFC 0082] §1): a window of up to 64 bits at any offset, and the
//! difference between a key and a leaf's residue.
//!
//! Bit 0 is the first byte's highest; a key is padded with zeros past its
//! end, the order [`cmp_padded`](super::key::cmp_padded) gives. The index
//! resolves keys to [`DEPTH`] bits: a leaf's start is a key's first bits,
//! held as a [`Bits`], and its residue a number of up to that many bits,
//! held big-endian in its bytes.
//!
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-PLANNED.md

use std::cmp::Ordering;

/// Bits the index resolves a key to: 64 bytes. Keys that share them
/// collide, and their pages are a run (RFC 0082 §6).
pub const DEPTH: usize = 512;

/// Bytes of [`DEPTH`].
const BYTES: usize = DEPTH / 8;

/// Byte `i` of `key`, zero past its end.
fn byte(key: &[u8], i: usize) -> u8 {
    key.get(i).copied().unwrap_or(0)
}

/// The `n` bits of `key` from bit `at` (`n` at most 64), as a number: the
/// last of them its lowest bit.
#[must_use]
pub fn window(key: &[u8], at: usize, n: u32) -> u64 {
    debug_assert!(n <= 64, "a window is at most 64 bits");
    if n == 0 {
        return 0;
    }
    let (first, skew) = (at / 8, (at % 8) as u32);
    // The window lies in the 9 bytes from `first`: `skew + n <= 71`.
    let mut wide = [0u8; 16];
    for (k, b) in wide.iter_mut().take(9).enumerate() {
        *b = byte(key, first + k);
    }
    let bits = u128::from_be_bytes(wide);
    ((bits << skew) >> (128 - n)) as u64
}

/// The first bit at which `a` and `b` differ, both padded; `None` when
/// they are one key.
#[must_use]
pub fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let longest = a.len().max(b.len());
    (0..longest).find_map(|i| {
        let x = byte(a, i) ^ byte(b, i);
        (x != 0).then(|| 8 * i + x.leading_zeros() as usize)
    })
}

/// Where a key lies against a leaf's start, in quanta: the difference of
/// their bits down to the leaf's resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Diff {
    /// Before the start.
    Before,
    /// This many quanta past it.
    At(u16),
    /// Past the leaf's 65 536 quanta.
    Past,
}

impl Diff {
    /// The difference `d` of two numbers.
    #[must_use]
    pub fn of(d: i128) -> Self {
        match u16::try_from(d) {
            Ok(q) => Self::At(q),
            Err(_) if d < 0 => Self::Before,
            Err(_) => Self::Past,
        }
    }
}

/// A number of up to [`DEPTH`] bits, big-endian in the last of its
/// bytes: a leaf's residue, or the bits of a key it is compared with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Wide {
    bytes: [u8; BYTES],
    /// Its width in bits.
    width: usize,
}

impl Wide {
    /// The `width` bits of `key` from bit `at`.
    #[must_use]
    pub fn of(key: &[u8], at: usize, width: usize) -> Self {
        debug_assert!(width <= DEPTH);
        let mut bytes = [0u8; BYTES];
        // A byte at a time from the lowest bits up; the highest may be
        // short.
        for (k, out) in bytes.iter_mut().rev().enumerate() {
            let below = 8 * k;
            if below >= width {
                break;
            }
            let n = (width - below).min(8);
            *out = window(key, at + width - below - n, n as u32) as u8;
        }
        Self { bytes, width }
    }

    /// The number `value`, `width` bits wide (at most 64).
    #[must_use]
    pub fn small(value: u64, width: usize) -> Self {
        let mut bytes = [0u8; BYTES];
        bytes[BYTES - 8..].copy_from_slice(&value.to_be_bytes());
        Self { bytes, width }
    }

    /// The number held in `be`, the last `width.div_ceil(8)` bytes of it.
    #[must_use]
    pub fn from_be(be: &[u8], width: usize) -> Self {
        let mut bytes = [0u8; BYTES];
        bytes[BYTES - be.len()..].copy_from_slice(be);
        Self { bytes, width }
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Its bytes, `width.div_ceil(8)` of them, big-endian.
    #[must_use]
    pub fn be(&self) -> &[u8] {
        &self.bytes[BYTES - self.width.div_ceil(8)..]
    }

    /// It as a `u64`, if it fits.
    #[must_use]
    pub fn to_u64(&self) -> Option<u64> {
        let (high, low) = self.bytes.split_at(BYTES - 8);
        high.iter()
            .all(|&b| b == 0)
            .then(|| u64::from_be_bytes(low.try_into().unwrap_or([0; 8])))
    }

    /// `self - other`, in quanta.
    #[must_use]
    pub fn diff(&self, other: &Self) -> Diff {
        if self.bytes < other.bytes {
            return Diff::Before;
        }
        let mut out = [0u8; BYTES];
        let mut borrow = 0i16;
        for i in (0..BYTES).rev() {
            let d =
                i16::from(self.bytes[i]) - i16::from(other.bytes[i]) - borrow;
            borrow = i16::from(d < 0);
            out[i] = (d + 256 * borrow) as u8;
        }
        let (high, low) = out.split_at(BYTES - 2);
        if high.iter().all(|&b| b == 0) {
            Diff::At(u16::from_be_bytes([low[0], low[1]]))
        } else {
            Diff::Past
        }
    }

    /// `self + q`, if it stays within its width.
    #[must_use]
    pub fn plus(&self, q: u32) -> Option<Self> {
        let mut out = *self;
        let mut carry = u64::from(q);
        for b in out.bytes.iter_mut().rev() {
            if carry == 0 {
                break;
            }
            let sum = u64::from(*b) + (carry & 0xFF);
            *b = sum as u8;
            carry = (carry >> 8) + (sum >> 8);
        }
        (carry == 0 && out.fits()).then_some(out)
    }

    /// Whether no bit is set at or above its width.
    fn fits(&self) -> bool {
        let used = self.width.div_ceil(8);
        let (high, low) = self.bytes.split_at(BYTES - used);
        let spare = (8 * used - self.width) as u32;
        high.iter().all(|&b| b == 0)
            && low
                .first()
                .is_none_or(|&b| spare == 0 || b >> (8 - spare) == 0)
    }
}

impl Ord for Wide {
    fn cmp(&self, other: &Self) -> Ordering {
        self.bytes.cmp(&other.bytes)
    }
}

impl PartialOrd for Wide {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Debug for Wide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Wide({}b ", self.width)?;
        for b in self.be() {
            write!(f, "{b:02x}")?;
        }
        write!(f, ")")
    }
}

/// A key's first [`DEPTH`] bits, those past a resolution zero: a leaf's
/// start. Ordered as the keys are.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bits([u8; BYTES]);

impl Bits {
    /// `key`'s first `bits` bits (at most [`DEPTH`]), the rest zero.
    #[must_use]
    pub fn of(key: &[u8], bits: usize) -> Self {
        let mut out = [0u8; BYTES];
        let whole = bits.min(DEPTH) / 8;
        for (i, b) in out.iter_mut().enumerate().take(whole) {
            *b = byte(key, i);
        }
        let rest = bits.min(DEPTH) % 8;
        if rest != 0 {
            out[whole] = byte(key, whole) & !(0xFF >> rest);
        }
        Self(out)
    }

    /// The bytes, padded to [`DEPTH`].
    #[must_use]
    pub const fn bytes(&self) -> &[u8; BYTES] {
        &self.0
    }

    /// The bytes, trailing zero bytes trimmed: the start as a record names
    /// it.
    #[must_use]
    pub fn trimmed(&self) -> Vec<u8> {
        let len = self.0.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        self.0[..len].to_vec()
    }

    /// The `n` bits from bit `at` (`n` at most 64).
    #[must_use]
    pub fn window(&self, at: usize, n: u32) -> u64 {
        window(&self.0, at, n)
    }

    /// The `width` bits from bit `at`, as a number.
    #[must_use]
    pub fn wide(&self, at: usize, width: usize) -> Wide {
        Wide::of(&self.0, at, width)
    }

    /// Set the bits from `at` to `value`, the number's width long; the
    /// bits there must be zero.
    pub fn put(&mut self, at: usize, value: &Wide) {
        let width = value.width();
        for k in 0..width {
            let from_low = width - 1 - k;
            let set = value.bytes[BYTES - 1 - from_low / 8] >> (from_low % 8)
                & 1
                != 0;
            let bit = at + k;
            if set && bit < DEPTH {
                self.0[bit / 8] |= 0x80 >> (bit % 8);
            }
        }
    }

    /// The start `q` quanta past this one at resolution `bits`, if it
    /// stays within those bits.
    #[must_use]
    pub fn plus(&self, bits: usize, q: u32) -> Option<Self> {
        let moved = self.wide(0, bits).plus(q)?;
        let mut out = Self([0; BYTES]);
        out.put(0, &moved);
        Some(out)
    }

    /// The first bit at which it and `other` differ; `None` when equal.
    #[must_use]
    pub fn first_difference(&self, other: &Self) -> Option<usize> {
        first_difference(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Bits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bits(")?;
        for b in self.trimmed() {
            write!(f, "{b:02x}")?;
        }
        write!(f, ")")
    }
}

#[cfg(test)]
mod tests;
