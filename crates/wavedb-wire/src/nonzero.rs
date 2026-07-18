//! [`WaveWire`] for the `NonZero` unsigned numbers (RFC 0086 §4): the
//! number's own little-endian bytes, and [`NICHE`](WaveWire::NICHE) — an
//! all-zero stack is no value of them — so an `Option` of one is the same
//! bytes with zeros for `None`. Zero outside an `Option` is
//! [`Error::Zero`].

use core::num::{NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128};

use crate::{Cursor, Error, ListRef, Result, WaveWire};

macro_rules! wire_nonzero {
    ($($nz:ty => $int:ty),* $(,)?) => {$(
        impl WaveWire for $nz {
            const STACK_SIZE: usize = size_of::<$int>();
            const HEAP: bool = false;
            const NICHE: bool = true;
            type Ref<'a> = Self;
            type SliceRef<'a> = ListRef<'a, Self>;
            fn heap_size(&self) -> usize { 0 }
            fn encode_stack(&self, stack: &mut Vec<u8>) {
                stack.extend_from_slice(&self.get().to_le_bytes());
            }
            fn encode_heap(&self, _heap: &mut Vec<u8>) {}
            fn decode<'a>(
                stack: &mut Cursor<'a>,
                heap: &mut Cursor<'a>,
            ) -> Result<Self> {
                let number = <$int as WaveWire>::decode(stack, heap)?;
                Self::new(number).ok_or(Error::Zero)
            }
            fn view<'a>(
                stack: &mut Cursor<'a>,
                heap: &mut Cursor<'a>,
            ) -> Result<Self> {
                Self::decode(stack, heap)
            }
            fn from_ref(r: Self) -> Self { r }
            fn view_slice(
                count: usize,
                region: &[u8],
            ) -> Result<ListRef<'_, Self>> {
                ListRef::view(count, region)
            }
            fn from_slice_ref(r: ListRef<'_, Self>) -> Vec<Self> {
                r.to_vec()
            }
        }
    )*};
}

wire_nonzero! {
    NonZeroU8 => u8,
    NonZeroU16 => u16,
    NonZeroU32 => u32,
    NonZeroU64 => u64,
    NonZeroU128 => u128,
}
