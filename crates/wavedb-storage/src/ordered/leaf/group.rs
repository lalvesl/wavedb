//! A group of a leaf's entries and its shape ([RFC 0082] §4): entries
//! counting their addresses from a base of their own.
//!
//! [RFC 0082]: ../../../../../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-PLANNED.md

use super::entry::Layout;

/// How a group reads the address and size of its entries: the size field's
/// width (the address takes the rest of the layout's field) and the blocks
/// a unit of each counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    size_bits: u8,
    address_factor: u8,
    size_factor: u8,
}

impl Shape {
    /// A disk lane's: 5 size bits — a page of up to 32 blocks to a unit —
    /// leaving 16 address bits, a window of 256 MiB of 4 KiB blocks (12 and
    /// 16 MiB in a list's lane).
    pub const DISK: Self = Self {
        size_bits: 5,
        address_factor: 1,
        size_factor: 1,
    };

    /// The object store's: pages around 128 KiB, so 6 size bits.
    pub const REMOTE: Self = Self {
        size_bits: 6,
        address_factor: 1,
        size_factor: 1,
    };

    /// A shape, if it is one: `size_bits` in `1..=16`, both factors at
    /// least 1.
    #[must_use]
    pub const fn new(
        size_bits: u8,
        address_factor: u8,
        size_factor: u8,
    ) -> Option<Self> {
        if size_bits >= 1
            && size_bits <= 16
            && address_factor >= 1
            && size_factor >= 1
        {
            Some(Self {
                size_bits,
                address_factor,
                size_factor,
            })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn size_bits(self) -> u8 {
        self.size_bits
    }

    #[must_use]
    pub const fn address_factor(self) -> u8 {
        self.address_factor
    }

    #[must_use]
    pub const fn size_factor(self) -> u8 {
        self.size_factor
    }

    /// The bytes a header records the shape as.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 3] {
        [self.size_bits, self.address_factor, self.size_factor]
    }

    /// The shape `bytes` record, if they are one.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 3]) -> Option<Self> {
        Self::new(bytes[0], bytes[1], bytes[2])
    }

    /// The address field's width under `layout`.
    const fn address_bits(self, layout: Layout) -> u32 {
        layout.field_bits() - self.size_bits as u32
    }

    /// The address field's hole marker, all ones.
    const fn hole_unit(self, layout: Layout) -> u32 {
        (1 << self.address_bits(layout)) - 1
    }

    /// Blocks a group can address from its base.
    #[must_use]
    pub const fn window(self, layout: Layout) -> u64 {
        self.hole_unit(layout) as u64 * self.address_factor as u64
    }

    /// The size unit a page of `blocks` takes: one block while the size
    /// field can count it, else the least unit that brings it within.
    #[must_use]
    pub const fn unit_for(self, blocks: u64) -> u64 {
        let need = blocks.div_ceil(1 << self.size_bits);
        if need == 0 { 1 } else { need }
    }

    /// `blocks` rounded up to whole units of [`unit_for`](Self::unit_for):
    /// the blocks a page is given, so an entry names its run exactly.
    #[must_use]
    pub const fn canonical(self, blocks: u64) -> u64 {
        let unit = self.unit_for(blocks);
        blocks.div_ceil(unit) * unit
    }

    /// The same shape with the size unit a page of `blocks` takes, if it
    /// fits in a `u8`.
    #[must_use]
    pub fn sized_for(self, blocks: u64) -> Option<Self> {
        let size_factor = u8::try_from(self.unit_for(blocks)).ok()?;
        Some(Self {
            size_factor,
            ..self
        })
    }
}

/// Entries counting their addresses from a base of their own: from entry
/// `first` of a leaf to the next group's first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    pub first: u16,
    /// Below 2^43.
    pub base_block: u64,
    pub shape: Shape,
}

/// Bytes a group takes in a leaf's block.
pub const GROUP_BYTES: usize = 10;

/// Bits of a group's base.
const BASE_BITS: u32 = 43;

impl Group {
    /// The group `bytes` hold.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Self {
        let first = u16::from_le_bytes([bytes[0], bytes[1]]);
        let mut wide = [0u8; 8];
        wide.copy_from_slice(&bytes[2..GROUP_BYTES]);
        let w = u64::from_le_bytes(wide);
        Self {
            first,
            base_block: w >> 21,
            shape: Shape {
                size_bits: ((w >> 16) & 0x1F) as u8,
                address_factor: (w >> 8) as u8,
                size_factor: w as u8,
            },
        }
    }

    /// It into `out`.
    pub fn write(&self, out: &mut [u8]) {
        out[..2].copy_from_slice(&self.first.to_le_bytes());
        let s = self.shape;
        let w = (self.base_block << 21)
            | (u64::from(s.size_bits & 0x1F) << 16)
            | (u64::from(s.address_factor) << 8)
            | u64::from(s.size_factor);
        out[2..GROUP_BYTES].copy_from_slice(&w.to_le_bytes());
    }

    /// Whether a base block can be held.
    #[must_use]
    pub const fn holds_base(base_block: u64) -> bool {
        base_block < 1 << BASE_BITS
    }

    /// The field for a page at `address` of `blocks`, if this group can
    /// address it — and name its run exactly: `blocks` whole size units.
    #[must_use]
    pub fn encode(
        &self,
        layout: Layout,
        address: u64,
        blocks: u64,
    ) -> Option<u32> {
        let shape = self.shape;
        let offset = address.checked_sub(self.base_block)?;
        let factor = u64::from(shape.address_factor);
        let size = u64::from(shape.size_factor);
        if blocks == 0
            || !offset.is_multiple_of(factor)
            || !blocks.is_multiple_of(size)
        {
            return None;
        }
        let unit = offset / factor;
        let units = blocks / size;
        if unit >= u64::from(shape.hole_unit(layout))
            || units > 1 << shape.size_bits
        {
            return None;
        }
        Some(((unit << shape.size_bits) | (units - 1)) as u32)
    }

    /// The field for a hole.
    #[must_use]
    pub const fn hole(&self, layout: Layout) -> u32 {
        self.shape.hole_unit(layout) << self.shape.size_bits
    }

    /// The page a field names, `(address, blocks)`; `None` for a hole.
    #[must_use]
    pub fn decode(&self, layout: Layout, field: u32) -> Option<(u64, u64)> {
        let shape = self.shape;
        let unit = field >> shape.size_bits;
        if unit == shape.hole_unit(layout) {
            return None;
        }
        let size = field & ((1 << shape.size_bits) - 1);
        let address =
            self.base_block + u64::from(unit) * u64::from(shape.address_factor);
        let blocks = (u64::from(size) + 1) * u64::from(shape.size_factor);
        Some((address, blocks))
    }

    /// A page this group can always address, standing in for one whose
    /// address is not known yet: its base, one size unit.
    #[must_use]
    pub fn stand_in(&self) -> (u64, u64) {
        (self.base_block, u64::from(self.shape.size_factor))
    }
}
