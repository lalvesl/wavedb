//! A list's layout and its view [`ListRef`] (RFC 0086).
//!
//! A `Vec<T>` is `[stacks: n × STACK_SIZE]`, and when `T` has heap bytes
//! (`T::HEAP`) `[ends: n × u32 LE]` then `[heaps]`. Each end is where that
//! element's heap ends, from the start of the heaps, so element `i` is its
//! stack at `i × STACK_SIZE` and its heap between `end(i-1)` and `end(i)`:
//! O(1), and `stackᵢ ++ heapᵢ` is the element's own encoding. The count is
//! in the list's slot in its parent's stack; the region's byte length
//! follows from it (`layout::region_len`).

use core::cmp::Ordering;
use core::fmt;
use core::marker::PhantomData;

use crate::layout::{
    END, Stack, is_unit, le32, length_only, stack_width, too_many_units,
};
use crate::{Cursor, Error, Result, WaveWire, Wire};

/// The view of a `Vec<T>`: its region and its element count, the layout and
/// every element already checked.
///
/// [`get`](Self::get) and each step of [`iter`](Self::iter) are O(1): an
/// element is its stack at a fixed stride and its heap between two ends.
pub struct ListRef<'a, T> {
    region: &'a [u8],
    len: usize,
    _type: PhantomData<fn() -> T>,
}

impl<'a, T: WaveWire> ListRef<'a, T> {
    /// Check the region of `count` elements and each element over exactly
    /// its own heap.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`] when the region is not the size `count`
    /// elements take (short of their stacks and ends, or with bytes beyond
    /// the last heap), an end is below the one before it or past the
    /// region, or an element does not use up its own heap; an element's own
    /// view fault.
    pub fn view(count: usize, region: &'a [u8]) -> Result<Self> {
        let list = Self::layout(count, region)?;
        let walk = if is_unit::<T>() { count.min(1) } else { count };
        for i in 0..walk {
            let (stack, heap) = list.parts(i).ok_or(Error::UnexpectedEof)?;
            let mut heap = Cursor::new(heap);
            T::view(&mut Cursor::new(stack.bytes()), &mut heap)?;
            if heap.remaining() != 0 {
                return Err(Error::UnexpectedEof);
            }
        }
        Ok(list)
    }

    /// A list of fixed-width numbers: any bytes are valid, so nothing is
    /// walked.
    pub(crate) fn fixed(count: usize, region: &'a [u8]) -> Result<Self> {
        if count.checked_mul(T::STACK_SIZE) != Some(region.len()) {
            return Err(Error::UnexpectedEof);
        }
        Ok(Self {
            region,
            len: count,
            _type: PhantomData,
        })
    }

    /// The region's structure alone: its size, and ends that never decrease
    /// and end exactly at the region's end. The elements are not looked at.
    pub(crate) fn layout(count: usize, region: &'a [u8]) -> Result<Self> {
        if too_many_units::<T>(count) {
            return Err(Error::UnexpectedEof);
        }
        let list = Self {
            region,
            len: count,
            _type: PhantomData,
        };
        let width = stack_width::<T>();
        let stacks = count.checked_mul(width);
        if !T::HEAP {
            return if stacks == Some(region.len()) {
                Ok(list)
            } else {
                Err(Error::UnexpectedEof)
            };
        }
        let columns = count.checked_mul(width + END);
        let (Some(stacks), Some(columns)) = (stacks, columns) else {
            return Err(Error::UnexpectedEof);
        };
        let ends = region.get(stacks..columns).ok_or(Error::UnexpectedEof)?;
        let heaps = region.len() - columns;
        let mut before = 0;
        for end in ends
            .as_chunks::<END>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
        {
            // An end below the one before it, or past the region.
            if (end as usize) < before || end as usize > heaps {
                return Err(Error::UnexpectedEof);
            }
            before = end as usize;
        }
        // Bytes after the last heap belong to no element.
        if before != heaps {
            return Err(Error::UnexpectedEof);
        }
        Ok(list)
    }

    /// Element `i`'s stack and heap, as bytes.
    pub(crate) fn parts(&self, i: usize) -> Option<(Stack<'a>, &'a [u8])> {
        if i >= self.len {
            return None;
        }
        let width = stack_width::<T>();
        if !T::HEAP {
            let stack = self.region.get(i * width..(i + 1) * width)?;
            return Some((Stack::Region(stack), &[]));
        }
        let end = |j: usize| {
            let at = self.len * width + j * END;
            self.region.get(at..).and_then(le32).map(|e| e as usize)
        };
        let start = if i == 0 { 0 } else { end(i - 1)? };
        let heaps = self.len * (width + END);
        let heap = self.region.get(heaps + start..heaps + end(i)?)?;
        if length_only::<T>() {
            // The stack is the heap's length, in the unit it counts.
            let units = heap.len().checked_div(T::LENGTH_UNIT)?;
            if units * T::LENGTH_UNIT != heap.len() {
                return None;
            }
            let units = u32::try_from(units).ok()?;
            return Some((Stack::Length(units.to_le_bytes()), heap));
        }
        let stack = self.region.get(i * width..(i + 1) * width)?;
        Some((Stack::Region(stack), heap))
    }

    /// How many elements the list holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether the list holds none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The list's region: the stacks, the ends if the elements have heap
    /// bytes, then the heaps.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.region
    }

    /// The element at `i`, or `None` past the end. O(1).
    #[must_use]
    pub fn get(&self, i: usize) -> Option<T::Ref<'a>> {
        let (stack, heap) = self.parts(i)?;
        T::view(&mut Cursor::new(stack.bytes()), &mut Cursor::new(heap)).ok()
    }

    /// The elements in order, each step O(1).
    #[must_use]
    pub const fn iter(&self) -> ListIter<'a, T> {
        ListIter {
            list: *self,
            next: 0,
        }
    }

    /// Search a list sorted by what `probe` compares, as a slice's
    /// `binary_search_by` does: `probe` says how the element it is given
    /// orders against the target. Each probe is O(1).
    ///
    /// # Errors
    /// `Err(i)` when no element matches, `i` being where one would go.
    pub fn binary_search_by(
        &self,
        mut probe: impl FnMut(T::Ref<'a>) -> Ordering,
    ) -> core::result::Result<usize, usize> {
        let (mut low, mut high) = (0, self.len);
        while low < high {
            let mid = low + (high - low) / 2;
            // Checked when viewed, so a miss cannot happen; were it to, the
            // search goes left rather than panics.
            match self.get(mid).map(&mut probe) {
                Some(Ordering::Less) => low = mid + 1,
                Some(Ordering::Equal) => return Ok(mid),
                Some(Ordering::Greater) | None => high = mid,
            }
        }
        Err(low)
    }

    /// Element `i` alone, as a buffer of its own: `stackᵢ` then `heapᵢ`,
    /// one allocation — `T`'s encoding, whatever lists nest inside it.
    #[must_use]
    pub fn wire(&self, i: usize) -> Option<Wire<T>> {
        let (stack, heap) = self.parts(i)?;
        let mut bytes = Vec::with_capacity(T::STACK_SIZE + heap.len());
        bytes.extend_from_slice(stack.bytes());
        bytes.extend_from_slice(heap);
        Some(Wire::new(bytes.into_boxed_slice(), 0))
    }

    /// The owned elements back: one allocation for the `Vec`, and whatever
    /// each element owns.
    #[must_use]
    pub fn to_vec(&self) -> Vec<T> {
        self.iter().map(T::from_ref).collect()
    }
}

// By hand, not derived: a derive would ask `T: Copy`, and the list holds no `T`.
impl<T> Clone for ListRef<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for ListRef<'_, T> {}

impl<T: WaveWire> fmt::Debug for ListRef<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a, T: WaveWire> IntoIterator for ListRef<'a, T> {
    type Item = T::Ref<'a>;
    type IntoIter = ListIter<'a, T>;
    fn into_iter(self) -> ListIter<'a, T> {
        self.iter()
    }
}

impl<'a, T: WaveWire> IntoIterator for &ListRef<'a, T> {
    type Item = T::Ref<'a>;
    type IntoIter = ListIter<'a, T>;
    fn into_iter(self) -> ListIter<'a, T> {
        self.iter()
    }
}

/// The elements of a [`ListRef`], in order.
pub struct ListIter<'a, T> {
    list: ListRef<'a, T>,
    next: usize,
}

impl<'a, T: WaveWire> Iterator for ListIter<'a, T> {
    type Item = T::Ref<'a>;

    fn next(&mut self) -> Option<T::Ref<'a>> {
        let item = self.list.get(self.next)?;
        self.next += 1;
        Some(item)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.list.len - self.next.min(self.list.len);
        (left, Some(left))
    }
}

impl<T: WaveWire> ExactSizeIterator for ListIter<'_, T> {}
