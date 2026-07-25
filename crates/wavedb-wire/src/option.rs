//! [`WaveWire`] for `Option<T>`: a flag byte in the stack (`0` or `1`), and
//! when `Some`, `T`'s whole encoding (its stack, then its heap) in the heap.
//! `None` costs exactly the flag. Whatever `T` is, the option has heap bytes
//! (`HEAP` is `true`), so a list of options keeps its ends column and reads
//! in O(1) like any list of heap-bearing elements.

use crate::{Cursor, Error, ListRef, Result, WaveWire};

/// Read the flag byte: `None` for `0`, `Some` for `1`.
fn flag(stack: &mut Cursor<'_>) -> Result<bool> {
    match stack.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(Error::InvalidBool(other)),
    }
}

impl<T: WaveWire> WaveWire for Option<T> {
    const STACK_SIZE: usize = 1;
    const HEAP: bool = true;
    type Ref<'a> = Option<T::Ref<'a>>;
    type SliceRef<'a> = ListRef<'a, Self>;
    fn heap_size(&self) -> usize {
        self.as_ref().map_or(0, |v| T::STACK_SIZE + v.heap_size())
    }
    fn encode_stack(&self, stack: &mut Vec<u8>) {
        stack.push(u8::from(self.is_some()));
    }
    fn encode_heap(&self, heap: &mut Vec<u8>) {
        if let Some(v) = self {
            v.encode_stack(heap); // T's stack bytes land in the parent's heap
            v.encode_heap(heap);
        }
    }
    fn decode<'a>(
        stack: &mut Cursor<'a>,
        heap: &mut Cursor<'a>,
    ) -> Result<Self> {
        if !flag(stack)? {
            return Ok(None);
        }
        let mut inner = Cursor::new(heap.take(T::STACK_SIZE)?);
        Ok(Some(T::decode(&mut inner, heap)?))
    }
    fn view<'a>(
        stack: &mut Cursor<'a>,
        heap: &mut Cursor<'a>,
    ) -> Result<Option<T::Ref<'a>>> {
        if !flag(stack)? {
            return Ok(None);
        }
        let mut inner = Cursor::new(heap.take(T::STACK_SIZE)?);
        Ok(Some(T::view(&mut inner, heap)?))
    }
    fn from_ref(r: Option<T::Ref<'_>>) -> Self {
        r.map(T::from_ref)
    }
    fn view_slice(count: usize, region: &[u8]) -> Result<ListRef<'_, Self>> {
        ListRef::view(count, region)
    }
    fn from_slice_ref(r: ListRef<'_, Self>) -> Vec<Self> {
        r.to_vec()
    }
}
