//! [`WaveWire`] for `BTreeMap<K, V>` and its view [`MapRef`] (RFC 0086 §5).
//!
//! A map is a list of `(K, V)` in key order, laid out as any list is (a
//! tuple's stack is `K`'s then `V`'s, its heap `K`'s then `V`'s): the count
//! in the slot, then the region. Its keys are strictly ascending, which a
//! view and a decode both check — out of order or repeated is
//! [`Error::Unordered`] — so a key is found by binary search, each probe O(1).
//!
//! The view check compares the keys' views (`K::Ref`) with `Ord`, as `&str`,
//! `&[u8]`, the numbers and arrays of them are, so it allocates nothing; a
//! key type whose view is not `Ord` (a derived twin, a list) is not a map key.

use core::borrow::Borrow;
use core::cmp::Ordering;
use core::fmt;
use core::ops::{Bound, RangeBounds};
use std::collections::BTreeMap;

use crate::layout::{self as layout, Stack};
use crate::{Cursor, Error, ListRef, Result, WaveWire, Wire};

type Pair<K, V> = (K, V);

impl<K, V> WaveWire for BTreeMap<K, V>
where
    K: WaveWire + Ord,
    for<'k> K::Ref<'k>: Ord,
    V: WaveWire,
{
    const STACK_SIZE: usize = size_of::<u32>(); // entry count
    type Ref<'a> = MapRef<'a, K, V>;
    type SliceRef<'a> = ListRef<'a, Self>;
    fn heap_size(&self) -> usize {
        let stacks = self.len() * <Pair<K, V>>::STACK_SIZE;
        if !<Pair<K, V>>::HEAP {
            return stacks;
        }
        let heaps: usize = self
            .iter()
            .map(|(k, v)| k.heap_size() + v.heap_size())
            .sum();
        stacks + self.len() * size_of::<u32>() + heaps
    }
    fn encode_stack(&self, stack: &mut Vec<u8>) {
        stack.extend_from_slice(&(self.len() as u32).to_le_bytes());
    }
    fn encode_heap(&self, heap: &mut Vec<u8>) {
        layout::encode(
            self.iter(),
            self.len(),
            <Pair<K, V>>::HEAP,
            true,
            |(k, v), out| {
                k.encode_stack(out);
                v.encode_stack(out);
            },
            |(k, v), out| {
                k.encode_heap(out);
                v.encode_heap(out);
            },
            heap,
        );
    }
    fn decode(stack: &mut Cursor<'_>, heap: &mut Cursor<'_>) -> Result<Self> {
        let count = stack.u32()? as usize;
        let len = layout::region_len::<Pair<K, V>>(count, heap.rest())?;
        let pairs = <Pair<K, V>>::decode_slice(count, heap.take(len)?)?;
        if pairs.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err(Error::Unordered);
        }
        Ok(pairs.into_iter().collect())
    }
    fn view<'a>(
        stack: &mut Cursor<'_>,
        heap: &mut Cursor<'a>,
    ) -> Result<MapRef<'a, K, V>> {
        let count = stack.u32()? as usize;
        let len = layout::region_len::<Pair<K, V>>(count, heap.rest())?;
        let list = ListRef::view(count, heap.take(len)?)?;
        let map = MapRef { list };
        // Strictly ascending, the views compared as they are: no key is
        // decoded or allocated.
        let mut before: Option<K::Ref<'a>> = None;
        for i in 0..count {
            let key = map.key(i).ok_or(Error::UnexpectedEof)?;
            if before.is_some_and(|b| b >= key) {
                return Err(Error::Unordered);
            }
            before = Some(key);
        }
        Ok(map)
    }
    fn from_ref(r: MapRef<'_, K, V>) -> Self {
        r.iter()
            .map(|(k, v)| (K::from_ref(k), V::from_ref(v)))
            .collect()
    }
    fn view_slice(count: usize, region: &[u8]) -> Result<ListRef<'_, Self>> {
        ListRef::view(count, region)
    }
    fn from_slice_ref(r: ListRef<'_, Self>) -> Vec<Self> {
        r.to_vec()
    }
}

/// The view of a `BTreeMap<K, V>`: its entries as a list, the keys checked
/// strictly ascending.
pub struct MapRef<'a, K, V> {
    list: ListRef<'a, Pair<K, V>>,
}

impl<'a, K: WaveWire, V: WaveWire> MapRef<'a, K, V> {
    /// How many entries the map holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.list.len()
    }

    /// Whether the map holds none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Entry `i`'s key stack, its value stack, and a cursor on its heap,
    /// the key's view already taken off the front — what is left is the
    /// value's.
    fn entry_parts(
        &self,
        i: usize,
    ) -> Option<(K::Ref<'a>, &'a [u8], Cursor<'a>)> {
        let (Stack::Region(stack), heap) = self.list.parts(i)? else {
            return None;
        };
        let (key, value) = stack.split_at_checked(K::STACK_SIZE)?;
        let mut heap = Cursor::new(heap);
        let key = K::view(&mut Cursor::new(key), &mut heap).ok()?;
        Some((key, value, heap))
    }

    /// Entry `i`'s key alone, O(1).
    #[must_use]
    pub fn key(&self, i: usize) -> Option<K::Ref<'a>> {
        self.entry_parts(i).map(|(key, ..)| key)
    }

    /// Entry `i`'s value alone, O(1).
    #[must_use]
    pub fn value(&self, i: usize) -> Option<V::Ref<'a>> {
        let (_, stack, mut heap) = self.entry_parts(i)?;
        V::view(&mut Cursor::new(stack), &mut heap).ok()
    }

    /// Entry `i`, O(1).
    #[must_use]
    pub fn entry(&self, i: usize) -> Option<(K::Ref<'a>, V::Ref<'a>)> {
        self.list.get(i)
    }

    /// Entry `i`'s value alone, as a buffer of its own: its stack then its
    /// heap, one allocation — what `to_wire(&value)` gives.
    #[must_use]
    pub fn wire(&self, i: usize) -> Option<Wire<V>> {
        let (_, stack, heap) = self.entry_parts(i)?;
        let mut bytes = Vec::with_capacity(stack.len() + heap.remaining());
        bytes.extend_from_slice(stack);
        bytes.extend_from_slice(heap.rest());
        Some(Wire::new(bytes.into_boxed_slice(), 0))
    }

    /// Search the keys, which `probe` orders against the target as a
    /// slice's `binary_search_by` does. Each probe is O(1).
    ///
    /// # Errors
    /// `Err(i)` when no key matches, `i` being where one would go.
    pub fn search_by(
        &self,
        mut probe: impl FnMut(K::Ref<'a>) -> Ordering,
    ) -> core::result::Result<usize, usize> {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let mid = low + (high - low) / 2;
            match self.key(mid).map(&mut probe) {
                Some(Ordering::Less) => low = mid + 1,
                Some(Ordering::Equal) => return Ok(mid),
                Some(Ordering::Greater) | None => high = mid,
            }
        }
        Err(low)
    }

    /// The value whose key `probe` finds, O(log n).
    #[must_use]
    pub fn get_by(
        &self,
        probe: impl FnMut(K::Ref<'a>) -> Ordering,
    ) -> Option<V::Ref<'a>> {
        self.value(self.search_by(probe).ok()?)
    }

    /// The value at `key`, for a key whose view orders as the key does
    /// (`&str` for a `String`, a number, a byte array).
    #[must_use]
    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<V::Ref<'a>>
    where
        K::Ref<'a>: Borrow<Q>,
    {
        self.get_by(|k| k.borrow().cmp(key))
    }

    /// How many keys sort before the bound, so where a range begins or ends.
    fn position<Q: Ord + ?Sized>(&self, bound: Bound<&Q>, start: bool) -> usize
    where
        K::Ref<'a>: Borrow<Q>,
    {
        let (key, ties_before) = match (bound, start) {
            (Bound::Unbounded, true) => return 0,
            (Bound::Unbounded, false) => return self.len(),
            (Bound::Included(k), true) | (Bound::Excluded(k), false) => {
                (k, false)
            }
            (Bound::Excluded(k), true) | (Bound::Included(k), false) => {
                (k, true)
            }
        };
        // The first key past `key`, or at it when ties come after.
        self.search_by(|k| match k.borrow().cmp(key) {
            Ordering::Equal if ties_before => Ordering::Less,
            Ordering::Equal => Ordering::Greater,
            other => other,
        })
        .unwrap_or_else(|at| at)
    }

    /// The entries in key order, each step O(1).
    #[must_use]
    pub const fn iter(&self) -> MapIter<'a, K, V> {
        MapIter {
            map: *self,
            next: 0,
            end: self.len(),
        }
    }

    /// The entries whose keys lie in `range`, in key order: two binary
    /// searches, then each step O(1).
    #[must_use]
    pub fn range<Q: Ord + ?Sized>(
        &self,
        range: impl RangeBounds<Q>,
    ) -> MapIter<'a, K, V>
    where
        K::Ref<'a>: Borrow<Q>,
    {
        let next = self.position(range.start_bound(), true);
        let end = self.position(range.end_bound(), false);
        MapIter {
            map: *self,
            next,
            end,
        }
    }
}

// By hand, not derived: a derive would ask `K` and `V` to be `Copy`.
impl<K, V> Clone for MapRef<'_, K, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, V> Copy for MapRef<'_, K, V> {}

impl<K: WaveWire, V: WaveWire> fmt::Debug for MapRef<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<'a, K: WaveWire, V: WaveWire> IntoIterator for &MapRef<'a, K, V> {
    type Item = (K::Ref<'a>, V::Ref<'a>);
    type IntoIter = MapIter<'a, K, V>;
    fn into_iter(self) -> MapIter<'a, K, V> {
        self.iter()
    }
}

impl<'a, K: WaveWire, V: WaveWire> IntoIterator for MapRef<'a, K, V> {
    type Item = (K::Ref<'a>, V::Ref<'a>);
    type IntoIter = MapIter<'a, K, V>;
    fn into_iter(self) -> MapIter<'a, K, V> {
        self.iter()
    }
}

/// The entries of a [`MapRef`], in key order.
pub struct MapIter<'a, K, V> {
    map: MapRef<'a, K, V>,
    next: usize,
    end: usize,
}

impl<'a, K: WaveWire, V: WaveWire> Iterator for MapIter<'a, K, V> {
    type Item = (K::Ref<'a>, V::Ref<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.end {
            return None;
        }
        let entry = self.map.entry(self.next)?;
        self.next += 1;
        Some(entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.end.saturating_sub(self.next);
        (left, Some(left))
    }
}

impl<K: WaveWire, V: WaveWire> ExactSizeIterator for MapIter<'_, K, V> {}
