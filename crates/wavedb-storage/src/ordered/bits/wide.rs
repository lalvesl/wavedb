//! A run of a key's bits as a number, and a key's difference from a
//! leaf's residue in quanta ([RFC 0082] §4).
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use std::cmp::Ordering;

use super::{BYTES, DEPTH, first_difference, window};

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
    pub(super) bytes: [u8; BYTES],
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

    /// `(self - other) >> shift`, in quanta: the difference of two numbers
    /// whose last `shift` bits are finer than a quantum.
    #[must_use]
    pub fn diff_shifted(&self, other: &Self, shift: usize) -> Diff {
        if shift == 0 {
            return self.diff(other);
        }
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
        let lead = first_difference(&out, &[]).unwrap_or(DEPTH);
        // The quanta are the bits above the last `shift`: at most 16 of them.
        if DEPTH - lead > shift + 16 {
            return Diff::Past;
        }
        let at = DEPTH.saturating_sub(shift + 16);
        let n = (DEPTH - shift - at) as u32;
        Diff::At(window(&out, at, n) as u16)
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
