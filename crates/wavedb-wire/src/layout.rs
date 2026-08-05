//! What a list region takes and how it is written (RFC 0086): its length from
//! its count, the bytes a slice needs in a heap, and encode and decode of a
//! whole region. The view over one is [`ListRef`](crate::ListRef).

use crate::{Cursor, Error, ListRef, Result, WaveWire};

/// The width of one end in a list's ends column: what a list of elements
/// with heap bytes adds for each (RFC 0086), for a budget that counts bytes.
pub const END_BYTES: usize = size_of::<u32>();
pub const END: usize = END_BYTES;

/// The `u32` at the start of `bytes`.
pub fn le32(bytes: &[u8]) -> Option<u32> {
    bytes.first_chunk::<END>().map(|c| u32::from_le_bytes(*c))
}

/// Elements of no bytes at all: they carry nothing, so one is as good as
/// all of them and a walk over `count` of them would be wasted.
pub const fn is_unit<T: WaveWire>() -> bool {
    T::STACK_SIZE == 0 && !T::HEAP
}

/// Whether a list of `T` keeps no stacks: `T`'s stack is only its heap's
/// length (a string, a list of fixed elements), so the ends say it.
pub const fn length_only<T: WaveWire>() -> bool {
    T::LENGTH_ONLY && T::HEAP
}

/// The width of one element's stack in a list's region.
pub const fn stack_width<T: WaveWire>() -> usize {
    if length_only::<T>() { 0 } else { T::STACK_SIZE }
}

/// An element's stack: its bytes in the region, or, for a length-only
/// element, the one `u32` rebuilt from its heap's length.
pub enum Stack<'a> {
    Region(&'a [u8]),
    Length([u8; END]),
}

impl Stack<'_> {
    /// The stack's bytes.
    pub const fn bytes(&self) -> &[u8] {
        match self {
            Self::Region(bytes) => bytes,
            Self::Length(bytes) => bytes,
        }
    }
}

/// The most elements a list of units may count: they take no bytes, so a
/// forged count would otherwise be a loop of up to `u32::MAX` steps.
pub const MAX_UNITS: usize = 65_536;

/// Whether `count` is more units than a list of `T` may hold.
pub const fn too_many_units<T: WaveWire>(count: usize) -> bool {
    is_unit::<T>() && count > MAX_UNITS
}

/// How long the region of `count` elements is, read from `from`, the bytes
/// that start at it: `count` stacks (none for a length-only `T`), and for a
/// `T` with heap bytes the ends column and the last end more.
pub fn region_len<T: WaveWire>(count: usize, from: &[u8]) -> Result<usize> {
    if too_many_units::<T>(count) {
        return Err(Error::UnexpectedEof);
    }
    let width = stack_width::<T>();
    let stacks = count.checked_mul(width).ok_or(Error::UnexpectedEof)?;
    if !T::HEAP || count == 0 {
        return Ok(stacks);
    }
    let columns = count.checked_mul(width + END).ok_or(Error::UnexpectedEof)?;
    // The last end is the column's last word: `count × (width + 4) − 4`.
    let last = from.get(columns - END..).and_then(le32);
    let heaps = last.ok_or(Error::UnexpectedEof)?;
    columns
        .checked_add(heaps as usize)
        .ok_or(Error::UnexpectedEof)
}

/// Bytes a slice takes in a heap: see [`WaveWire::slice_heap_size`].
pub fn heap_size<T: WaveWire>(items: &[T]) -> usize {
    heap_size_of(items.iter(), items.len())
}

/// [`heap_size`] over `count` items an iterator yields (a map's keys, say).
pub fn heap_size_of<'a, T: WaveWire + 'a>(
    items: impl Iterator<Item = &'a T>,
    count: usize,
) -> usize {
    let stacks = count * stack_width::<T>();
    if !T::HEAP {
        return stacks;
    }
    let heaps: usize = items.map(WaveWire::heap_size).sum();
    stacks + count * END + heaps
}

/// Append a list's region: every element's stack (`has_stacks`; a length-only
/// element has none), then (`has_heap`) the ends column, then the heaps. `stack` and `body` write one item's stack
/// and heap; the ends are written in place once each heap has landed, so
/// nothing is moved.
pub fn encode<I: Iterator + Clone>(
    items: I,
    count: usize,
    has_heap: bool,
    has_stacks: bool,
    stack: impl Fn(I::Item, &mut Vec<u8>),
    body: impl Fn(I::Item, &mut Vec<u8>),
    out: &mut Vec<u8>,
) {
    if has_stacks {
        for item in items.clone() {
            stack(item, out);
        }
    }
    if !has_heap {
        return;
    }
    let ends_at = out.len();
    out.resize(ends_at + count * END, 0);
    let heaps_at = out.len();
    for (i, item) in items.enumerate() {
        body(item, out);
        let end = (out.len() - heaps_at) as u32;
        let at = ends_at + i * END;
        out[at..at + END].copy_from_slice(&end.to_le_bytes());
    }
}

/// [`encode`] over a slice of `T`.
pub fn encode_slice<T: WaveWire>(items: &[T], out: &mut Vec<u8>) {
    encode(
        items.iter(),
        items.len(),
        T::HEAP,
        !length_only::<T>(),
        T::encode_stack,
        T::encode_heap,
        out,
    );
}

/// Decode `count` elements of `region`, each over exactly its own heap.
pub fn decode_slice<T: WaveWire>(
    count: usize,
    region: &[u8],
) -> Result<Vec<T>> {
    let list = ListRef::<T>::layout(count, region)?;
    let mut out = Vec::with_capacity(if is_unit::<T>() { 0 } else { count });
    for i in 0..count {
        let (stack, heap) = list.parts(i).ok_or(Error::UnexpectedEof)?;
        let mut heap = Cursor::new(heap);
        out.push(T::decode(&mut Cursor::new(stack.bytes()), &mut heap)?);
        if heap.remaining() != 0 {
            return Err(Error::UnexpectedEof);
        }
    }
    Ok(out)
}
