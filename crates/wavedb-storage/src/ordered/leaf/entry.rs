//! An entry and its group ([RFC 0082] §4).
//!
//! An entry is one word, 40 bits in a plain lane and 48 in a list's:
//!
//! | lane | layout |
//! |---|---|
//! | plain | `q` 16 · flags 3 · address and size 21 |
//! | a list's | `q` 16 · flags 3 · count 12 · address and size 17 |
//!
//! The quantum is in the high bits, so entries order by their words. The
//! address and size are read through the entry's **group**: its base block
//! and its [`Shape`](super::Shape), `address << size_bits | size - 1`, the all-ones
//! address marking a **hole** — quanta no page covers.
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-PLANNED.md

/// A page the object store has not received, or an emptied page's hole.
pub const PENDING: u8 = 1;
/// A page gone from disk: the object store holds it.
pub const EVICTED: u8 = 2;
/// An entry of a quantum's run past its first: its page's first key is
/// kept beside the entries (RFC 0082 §6).
pub const RUN: u8 = 4;
/// The flags a caller sets; [`RUN`] is the index's.
pub const CALLER_FLAGS: u8 = PENDING | EVICTED;

/// A page's count from here up says only "this many or more": its entries
/// are counted by reading it.
pub const COUNT_SATURATED: u16 = (1 << 12) - 1;

/// How an index's entries are laid out: counted (a list's lane) or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    counted: bool,
}

impl Layout {
    pub const PLAIN: Self = Self { counted: false };
    pub const COUNTED: Self = Self { counted: true };

    #[must_use]
    pub const fn counted(self) -> bool {
        self.counted
    }

    /// Bytes an entry takes.
    #[must_use]
    pub const fn bytes(self) -> usize {
        if self.counted { 6 } else { 5 }
    }

    const fn bits(self) -> u32 {
        8 * self.bytes() as u32
    }

    /// Bits of the address and size together.
    #[must_use]
    pub const fn field_bits(self) -> u32 {
        if self.counted { 17 } else { 21 }
    }

    #[must_use]
    pub const fn q(self, word: u64) -> u16 {
        (word >> (self.bits() - 16)) as u16
    }

    #[must_use]
    pub const fn flags(self, word: u64) -> u8 {
        ((word >> (self.bits() - 19)) & 7) as u8
    }

    /// The page's count; zero in a plain lane.
    #[must_use]
    pub const fn count(self, word: u64) -> u16 {
        if self.counted {
            ((word >> 17) & COUNT_SATURATED as u64) as u16
        } else {
            0
        }
    }

    #[must_use]
    pub const fn field(self, word: u64) -> u32 {
        (word & ((1 << self.field_bits()) - 1)) as u32
    }

    /// The word of quantum `q`, `flags`, `count` (dropped in a plain lane,
    /// saturated past [`COUNT_SATURATED`]) and `field`.
    #[must_use]
    pub fn word(self, q: u16, flags: u8, count: u16, field: u32) -> u64 {
        let top = (u64::from(q) << 3) | u64::from(flags & 7);
        let field = u64::from(field) & ((1 << self.field_bits()) - 1);
        if self.counted {
            let count = u64::from(count.min(COUNT_SATURATED));
            (top << 29) | (count << 17) | field
        } else {
            (top << 21) | field
        }
    }

    #[must_use]
    pub fn with_q(self, word: u64, q: u16) -> u64 {
        let low = word & ((1 << (self.bits() - 16)) - 1);
        (u64::from(q) << (self.bits() - 16)) | low
    }

    #[must_use]
    pub fn with_flags(self, word: u64, flags: u8) -> u64 {
        let at = self.bits() - 19;
        (word & !(7 << at)) | (u64::from(flags & 7) << at)
    }

    #[must_use]
    pub fn with_count(self, word: u64, count: u16) -> u64 {
        if !self.counted {
            return word;
        }
        let count = u64::from(count.min(COUNT_SATURATED));
        (word & !(u64::from(COUNT_SATURATED) << 17)) | (count << 17)
    }

    #[must_use]
    pub fn with_field(self, word: u64, field: u32) -> u64 {
        let mask = (1 << self.field_bits()) - 1;
        (word & !mask) | (u64::from(field) & mask)
    }

    /// The word held in `bytes`, little-endian.
    #[must_use]
    pub fn read(self, bytes: &[u8]) -> u64 {
        let mut wide = [0u8; 8];
        wide[..self.bytes()].copy_from_slice(&bytes[..self.bytes()]);
        u64::from_le_bytes(wide)
    }

    /// `word` into `out`, little-endian.
    pub fn write(self, word: u64, out: &mut [u8]) {
        out[..self.bytes()]
            .copy_from_slice(&word.to_le_bytes()[..self.bytes()]);
    }
}

#[cfg(test)]
mod tests;
