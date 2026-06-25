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
//! [RFC 0082]: ../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

mod wide;

pub use wide::{Diff, Wide, cmp_bits, quanta_of};

/// Bits the index resolves a key to: 64 bytes. Keys that share them
/// collide, and their pages are a run (RFC 0082 §6).
pub const DEPTH: usize = 512;

/// Bytes of [`DEPTH`].
const BYTES: usize = DEPTH / 8;

/// Byte `i` of `key`, zero past its end.
fn byte(key: &[u8], i: usize) -> u8 {
    key.get(i).copied().unwrap_or(0)
}

/// The 8 bytes of `key` from byte `i`, big-endian, zero past its end.
fn word(key: &[u8], i: usize) -> u64 {
    let mut out = [0u8; 8];
    let held = key.get(i..).unwrap_or_default();
    let n = held.len().min(8);
    out[..n].copy_from_slice(&held[..n]);
    u64::from_be_bytes(out)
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
    // The window lies in the 9 bytes from `first` (`skew + n <= 71`): the
    // 16 there, as many as the key holds, zeros past its end.
    let mut wide = [0u8; 16];
    let held = key.get(first..).unwrap_or_default();
    let n_held = held.len().min(16);
    wide[..n_held].copy_from_slice(&held[..n_held]);
    let bits = u128::from_be_bytes(wide);
    ((bits << skew) >> (128 - n)) as u64
}

/// The first bit at which `a` and `b` differ, both padded; `None` when
/// they are one key.
#[must_use]
pub fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let longest = a.len().max(b.len());
    (0..longest).step_by(8).find_map(|i| {
        let x = word(a, i) ^ word(b, i);
        (x != 0).then(|| 8 * i + x.leading_zeros() as usize)
    })
}

/// Where `to - from` begins: its first set bit, both padded to [`DEPTH`].
///
/// A carry between them does not move it up as their first differing bit
/// can. `None` unless `to` is past `from`.
#[must_use]
pub fn difference_bit(from: &[u8], to: &[u8]) -> Option<usize> {
    // 64 bits at a time from the lowest; a borrow out of the highest is
    // `to` before `from`.
    let (mut borrow, mut lead) = (false, None);
    for at in (0..BYTES).step_by(8).rev() {
        let (d, under) = word(to, at).overflowing_sub(word(from, at));
        let (d, under_too) = d.overflowing_sub(u64::from(borrow));
        borrow = under || under_too;
        if d != 0 {
            lead = Some(8 * at + d.leading_zeros() as usize);
        }
    }
    lead.filter(|_| !borrow)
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
        let held = whole.min(key.len());
        out[..held].copy_from_slice(&key[..held]);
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
        let (be, width) = (value.be(), value.width());
        let pad = 8 * be.len() - width;
        // 64 bits at a time, each laid at its byte and skew.
        for k in (0..width).step_by(64) {
            let n = (width - k).min(64);
            let chunk = u128::from(window(be, pad + k, n as u32));
            let (first, skew) = ((at + k) / 8, (at + k) % 8);
            let laid = (chunk << (128 - n - skew)).to_be_bytes();
            for (b, l) in self.0.iter_mut().skip(first).zip(laid) {
                *b |= l;
            }
        }
    }

    /// The start `q` quanta past this one at resolution `bits` — a quantum
    /// one unit of bit `bits - 1` — its finer bits kept; `None` past the
    /// last key.
    #[must_use]
    pub fn plus(&self, bits: usize, q: u32) -> Option<Self> {
        let mut out = *self;
        // `q` lands with its lowest bit at bit `bits - 1`.
        let low = bits.checked_sub(1)?;
        let mut carry = u64::from(q);
        let mut bit = low;
        // Add byte-aligned from the byte holding bit `low`.
        let skew = 7 - (bit % 8);
        carry <<= skew;
        bit /= 8;
        loop {
            let sum = u64::from(out.0[bit]) + (carry & 0xFF);
            out.0[bit] = sum as u8;
            carry = (carry >> 8) + (sum >> 8);
            if carry == 0 {
                return Some(out);
            }
            bit = bit.checked_sub(1)?;
        }
    }

    /// Bits up to its last set one: the precision of the start it is.
    #[must_use]
    pub fn precision(&self) -> usize {
        self.0
            .iter()
            .rposition(|&b| b != 0)
            .map_or(0, |i| 8 * i + 8 - self.0[i].trailing_zeros() as usize)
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
