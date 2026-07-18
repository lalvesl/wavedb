//! [`WaveWire`] for `Option<T>` (RFC 0086 §4), in one of three shapes the
//! type `T` picks:
//!
//! - **`T` has heap bytes:** a flag byte in the stack; `T`'s whole encoding
//!   (stack, then heap) in the heap when `Some`. `STACK_SIZE` is 1.
//! - **`T` has none:** the flag byte, then `T`'s stack, raw — zeros after
//!   the flag when `None`. Fixed width (`1 + T::STACK_SIZE`), no heap, so a
//!   `Vec<Option<T>>` is at a fixed stride.
//! - **`T::NICHE`** (an all-zero stack is no value of `T`): `T`'s stack
//!   alone, zeros for `None`.

use crate::{Cursor, Error, ListRef, Result, WaveWire};

/// Which of the three layouts `Option<T>` takes.
const fn shape<T: WaveWire>() -> Shape {
    if T::HEAP {
        Shape::Boxed
    } else if T::NICHE {
        Shape::Niche
    } else {
        Shape::Flagged
    }
}

#[derive(PartialEq, Eq)]
enum Shape {
    /// A flag in the stack, `T` in the heap.
    Boxed,
    /// A flag then `T`'s stack, both in the stack.
    Flagged,
    /// `T`'s stack, all zeros for `None`.
    Niche,
}

/// Read the flag byte: `None` for `0`, `Some` for `1`.
fn flag(stack: &mut Cursor<'_>) -> Result<bool> {
    match stack.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(Error::InvalidBool(other)),
    }
}

/// Read `T` from the front of `stack` unless it is a `None`: the flag says
/// so (`Flagged`, with its stack bytes skipped), or the stack bytes are all
/// zeros (`Niche`).
fn read<'a, T: WaveWire, R>(
    stack: &mut Cursor<'a>,
    heap: &mut Cursor<'a>,
    read_t: impl FnOnce(&mut Cursor<'a>, &mut Cursor<'a>) -> Result<R>,
) -> Result<Option<R>> {
    match shape::<T>() {
        Shape::Boxed => {
            if !flag(stack)? {
                return Ok(None);
            }
            let mut inner = Cursor::new(heap.take(T::STACK_SIZE)?);
            read_t(&mut inner, heap).map(Some)
        }
        Shape::Flagged => {
            let some = flag(stack)?;
            let mut inner = Cursor::new(stack.take(T::STACK_SIZE)?);
            if some {
                read_t(&mut inner, heap).map(Some)
            } else {
                Ok(None)
            }
        }
        Shape::Niche => {
            let bytes = stack.take(T::STACK_SIZE)?;
            if bytes.iter().all(|b| *b == 0) {
                return Ok(None);
            }
            read_t(&mut Cursor::new(bytes), heap).map(Some)
        }
    }
}

impl<T: WaveWire> WaveWire for Option<T> {
    const STACK_SIZE: usize = match shape::<T>() {
        Shape::Boxed => 1,
        Shape::Flagged => 1 + T::STACK_SIZE,
        Shape::Niche => T::STACK_SIZE,
    };
    const HEAP: bool = T::HEAP;
    type Ref<'a> = Option<T::Ref<'a>>;
    type SliceRef<'a> = ListRef<'a, Self>;
    fn heap_size(&self) -> usize {
        match (shape::<T>(), self) {
            (Shape::Boxed, Some(v)) => T::STACK_SIZE + v.heap_size(),
            _ => 0,
        }
    }
    fn encode_stack(&self, stack: &mut Vec<u8>) {
        let shape = shape::<T>();
        if shape != Shape::Niche {
            stack.push(u8::from(self.is_some()));
        }
        // `T`'s stack goes in here unless it goes in the heap; a `None`
        // takes zeros in its place.
        match (shape, self) {
            (Shape::Boxed, _) => {}
            (_, Some(v)) => v.encode_stack(stack),
            (_, None) => stack.resize(stack.len() + T::STACK_SIZE, 0),
        }
    }
    fn encode_heap(&self, heap: &mut Vec<u8>) {
        if let (Shape::Boxed, Some(v)) = (shape::<T>(), self) {
            v.encode_stack(heap); // T's stack bytes land in the parent's heap
            v.encode_heap(heap);
        }
    }
    fn decode<'a>(
        stack: &mut Cursor<'a>,
        heap: &mut Cursor<'a>,
    ) -> Result<Self> {
        read::<T, T>(stack, heap, |s, h| T::decode(s, h))
    }
    fn view<'a>(
        stack: &mut Cursor<'a>,
        heap: &mut Cursor<'a>,
    ) -> Result<Option<T::Ref<'a>>> {
        read::<T, T::Ref<'a>>(stack, heap, |s, h| T::view(s, h))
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
