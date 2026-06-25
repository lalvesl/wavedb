//! A run of a key's bits as a number, and a key's difference from a
//! leaf's residue in quanta ([RFC 0082] §4).
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md

use std::cmp::Ordering;

use super::{BYTES, DEPTH, window};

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

/// Bits of a number in `be`, big-endian bytes: its last `width` bits, read
/// `n` (at most 64) at a time from bit `at` of the number.
fn bits_of(be: &[u8], width: usize, at: usize, n: usize) -> u64 {
    window(be, 8 * be.len() - width + at, n as u32)
}

/// `key`'s `width` bits from bit `at` against the number in the last
/// `width` bits of `be` (a leaf's residue): 64 bits at a time from the
/// highest, as far as they are equal.
#[must_use]
pub fn cmp_bits(key: &[u8], at: usize, be: &[u8], width: usize) -> Ordering {
    let mut k = 0;
    while k < width {
        let n = (width - k).min(64);
        let order =
            window(key, at + k, n as u32).cmp(&bits_of(be, width, k, n));
        if order != Ordering::Equal {
            return order;
        }
        k += 64;
    }
    Ordering::Equal
}

/// Limbs of 64 bits a number of [`DEPTH`] bits takes.
const LIMBS: usize = DEPTH / 64;

/// `(key - residue) >> shift` in quanta.
///
/// `key` is the `width` bits from bit `at` of a key, `residue` the number
/// in the last `width` bits of `be`: two numbers whose last `shift` bits
/// are finer than a quantum. A limb of 64 bits at a time, the lowest first.
#[must_use]
pub fn quanta_of(
    key: &[u8],
    at: usize,
    be: &[u8],
    width: usize,
    shift: usize,
) -> Diff {
    let mut limbs = [0u64; LIMBS];
    let mut borrow = false;
    let mut top = None;
    for (i, limb) in limbs.iter_mut().enumerate().take(width.div_ceil(64)) {
        let high = width - 64 * i;
        let len = high.min(64);
        let (ours, theirs) = (
            window(key, at + high - len, len as u32),
            bits_of(be, width, high - len, len),
        );
        let (diff, under) = ours.overflowing_sub(theirs);
        let (diff, under_too) = diff.overflowing_sub(u64::from(borrow));
        borrow = under || under_too;
        *limb = diff;
        if diff != 0 {
            top = Some(64 * i + 63 - diff.leading_zeros() as usize);
        }
    }
    if borrow {
        return Diff::Before;
    }
    match top {
        None => Diff::At(0),
        Some(t) if t >= shift + 16 => Diff::Past,
        Some(_) => {
            let (at_limb, bit) = (shift / 64, shift % 64);
            let low = limbs.get(at_limb).map_or(0, |&limb| limb >> bit);
            let high = match limbs.get(at_limb + 1) {
                Some(&next) if bit != 0 => next << (64 - bit),
                _ => 0,
            };
            Diff::At((low | high) as u16)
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
        // 64 bits at a time from the lowest up; the highest may be short.
        for (k, out) in bytes.rchunks_exact_mut(8).enumerate() {
            let below = 64 * k;
            if below >= width {
                break;
            }
            let n = (width - below).min(64);
            let value = window(key, at + width - below - n, n as u32);
            out.copy_from_slice(&value.to_be_bytes());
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
