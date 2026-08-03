//! [`WaveWire`] for [`tools::ThinSlice`] (RFC 0086 §6): the same bytes as a
//! `Vec<T>` — the element count in the slot, the region in the heap — held
//! in one word where a `Vec` takes three. A decode reads the count and
//! allocates at it; it views as the `Vec` does.

use tools::ThinSlice;

use crate::{Cursor, ListRef, Result, WaveWire};

impl<T: WaveWire> WaveWire for ThinSlice<T> {
    const STACK_SIZE: usize = size_of::<u32>(); // element count
    const LENGTH_ONLY: bool = !T::HEAP && T::STACK_SIZE > 0;
    const LENGTH_UNIT: usize =
        if T::STACK_SIZE > 0 { T::STACK_SIZE } else { 1 };
    type Ref<'a> = T::SliceRef<'a>;
    type SliceRef<'a> = ListRef<'a, Self>;
    fn heap_size(&self) -> usize {
        T::slice_heap_size(self)
    }
    fn encode_stack(&self, stack: &mut Vec<u8>) {
        stack.extend_from_slice(&(self.len() as u32).to_le_bytes());
    }
    fn encode_heap(&self, heap: &mut Vec<u8>) {
        T::encode_slice(self, heap);
    }
    fn decode(stack: &mut Cursor<'_>, heap: &mut Cursor<'_>) -> Result<Self> {
        let count = stack.u32()? as usize;
        let len = crate::layout::region_len::<T>(count, heap.rest())?;
        T::decode_slice(count, heap.take(len)?).map(Self::from_vec)
    }
    fn view<'a>(
        stack: &mut Cursor<'_>,
        heap: &mut Cursor<'a>,
    ) -> Result<T::SliceRef<'a>> {
        let count = stack.u32()? as usize;
        let len = crate::layout::region_len::<T>(count, heap.rest())?;
        T::view_slice(count, heap.take(len)?)
    }
    fn from_ref(r: T::SliceRef<'_>) -> Self {
        Self::from_vec(T::from_slice_ref(r))
    }
    fn view_slice(count: usize, region: &[u8]) -> Result<ListRef<'_, Self>> {
        ListRef::view(count, region)
    }
    fn from_slice_ref(r: ListRef<'_, Self>) -> Vec<Self> {
        r.to_vec()
    }
}
