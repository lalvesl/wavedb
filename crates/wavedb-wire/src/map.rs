//! [`WaveWire`] for `BTreeMap<K, V>` and its view [`MapRef`] (RFC 0086 §5).
//!
//! A map is two columns, not a list of pairs: its slot is the entry count,
//! and its heap is the keys' list region, in key order, then the values'
//! list region, each laid out as any list is for its type (a fixed key at a
//! fixed stride, a string or byte-string key or value as ends and bytes).
//! Its keys are strictly ascending, which a view and a decode both check —
//! out of order or repeated is [`Error::Unordered`] — so a key is found by
//! binary search over the keys' column, each probe O(1), and its value is at
//! the same index of the values' column.
//!
//! The view check compares the keys' views (`K::Ref`) with `Ord`, as `&str`,
//! `&[u8]`, the numbers and arrays of them are, so it allocates nothing; a
//! key type whose view is not `Ord` (a derived twin, a list) is not a map key.

use core::borrow::Borrow;
use core::cmp::Ordering;
use core::fmt;
use core::ops::{Bound, RangeBounds};
use std::collections::BTreeMap;

use crate::layout;
use crate::{Cursor, Error, ListRef, Out, Result, WaveWire, Wire};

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
        layout::heap_size_of(self.keys(), self.len())
            + layout::heap_size_of(self.values(), self.len())
    }
    fn encode_stack(&self, stack: &mut Out) {
        stack.extend_from_slice(&(self.len() as u32).to_le_bytes());
    }
    fn encode_heap(&self, heap: &mut Out) {
        layout::encode(
            self.keys(),
            self.len(),
            K::HEAP,
            !layout::length_only::<K>(),
            K::encode_stack,
            K::encode_heap,
            heap,
        );
        layout::encode(
            self.values(),
            self.len(),
            V::HEAP,
            !layout::length_only::<V>(),
            V::encode_stack,
            V::encode_heap,
            heap,
        );
    }
    fn decode(stack: &mut Cursor<'_>, heap: &mut Cursor<'_>) -> Result<Self> {
        let count = stack.u32()? as usize;
        let keys_len = layout::region_len::<K>(count, heap.rest())?;
        let keys = K::decode_slice(count, heap.take(keys_len)?)?;
        let values_len = layout::region_len::<V>(count, heap.rest())?;
        let values = V::decode_slice(count, heap.take(values_len)?)?;
        if keys.windows(2).any(|w| w[0] >= w[1]) {
            return Err(Error::Unordered);
        }
        Ok(keys.into_iter().zip(values).collect())
    }
    fn view<'a>(
        stack: &mut Cursor<'_>,
        heap: &mut Cursor<'a>,
    ) -> Result<MapRef<'a, K, V>> {
        let count = stack.u32()? as usize;
        let keys_len = layout::region_len::<K>(count, heap.rest())?;
        let keys = ListRef::<K>::view(count, heap.take(keys_len)?)?;
        let values_len = layout::region_len::<V>(count, heap.rest())?;
        let values = ListRef::<V>::view(count, heap.take(values_len)?)?;
        // Strictly ascending, the views compared as they are: no key is
        // decoded or allocated.
        let mut before: Option<K::Ref<'a>> = None;
        for key in &keys {
            if before.is_some_and(|b| b >= key) {
                return Err(Error::Unordered);
            }
            before = Some(key);
        }
        Ok(MapRef { keys, values })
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

/// The view of a `BTreeMap<K, V>`: its keys' column and its values' column,
/// the keys checked strictly ascending.
pub struct MapRef<'a, K, V> {
    keys: ListRef<'a, K>,
    values: ListRef<'a, V>,
}

impl<'a, K: WaveWire, V: WaveWire> MapRef<'a, K, V> {
    /// How many entries the map holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the map holds none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Entry `i`'s key alone, O(1).
    #[must_use]
    pub fn key(&self, i: usize) -> Option<K::Ref<'a>> {
        self.keys.get(i)
    }

    /// Entry `i`'s value alone, O(1).
    #[must_use]
    pub fn value(&self, i: usize) -> Option<V::Ref<'a>> {
        self.values.get(i)
    }

    /// Entry `i`, O(1).
    #[must_use]
    pub fn entry(&self, i: usize) -> Option<(K::Ref<'a>, V::Ref<'a>)> {
        Some((self.keys.get(i)?, self.values.get(i)?))
    }

    /// Entry `i`'s value alone, as a buffer of its own: its stack then its
    /// heap, one allocation — what `encode(&value).to_bytes()` gives.
    #[must_use]
    pub fn wire(&self, i: usize) -> Option<Wire<V>> {
        self.values.wire(i)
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
