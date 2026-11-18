//! [`Layout`] for the wire's own types (RFC 0089 §6): the numbers, `bool`,
//! `char`, `String`, `NonZero*`, `()`, lists, arrays, `Option`, tuples,
//! maps and `Wire<T>`, each walking what its `decode` reads.
//!
//! A list is its own line (the count in the parent's stack, the region in
//! its heap), its `ends` column when its elements have heap bytes, a line an
//! element up to the walk's limit and one line for the rest. A list of
//! elements with no heap bytes (bytes, numbers, a type built of them) is one
//! value: one line, checked as `decode` checks it.

use std::collections::BTreeMap;
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128};

use tools::ThinSlice;

use crate::inspect_layout::Lane;
use crate::inspect_sink::Span;
use crate::layout::{END, le32, length_only, region_len, stack_width};
use crate::{Error, Layout, ListRef, Result, Walk, Wire};

macro_rules! layout_leaf {
    ($($t:ty),+ $(,)?) => {$(
        impl Layout for $t {
            fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
                w.leaf::<Self>()
            }
        }
    )+};
}

layout_leaf! {
    u8, u16, u32, u64, u128, i8, i16, i32, i64, i128, f32, f64, bool, char,
    (), String,
    NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128,
}

impl<'a> Walk<'a, '_> {
    /// A list's region of `count` elements, read from the heap: its
    /// elements as lines when they have heap bytes, one value otherwise.
    ///
    /// # Errors
    /// What `decode` raises on the region.
    pub fn region<T: Layout>(&mut self, count: usize) -> Result<&'a [u8]> {
        let len = region_len::<T>(count, self.heap.rest())?;
        let (at, region) = self.heap.take_at(len)?;
        if T::HEAP {
            self.elements::<T>(count, region, at)?;
        } else {
            T::decode_slice(count, region)?;
        }
        Ok(region)
    }

    /// The `ends` column and the elements of a region, each over its own
    /// stack and heap, those past the limit read and not reported.
    fn elements<T: Layout>(
        &mut self,
        count: usize,
        region: &'a [u8],
        at: usize,
    ) -> Result<()> {
        ListRef::<T>::layout(count, region)?;
        let width = stack_width::<T>();
        let ends = count * width;
        let heaps = count * (width + END);
        let end = |j: usize| {
            region
                .get(ends + j * END..)
                .and_then(le32)
                .map(|e| e as usize)
                .ok_or(Error::UnexpectedEof)
        };
        self.st.range_line(
            ".ends",
            Span {
                at: at + ends,
                len: count * END,
            },
        );
        let shown = self.st.limit.map_or(count, |l| l.min(count));
        let muted = self.st.mute;
        let result = (|| {
            for i in 0..count {
                if i == shown {
                    self.st.skipped(shown, count);
                    self.st.mute += 1;
                }
                let start = if i == 0 { 0 } else { end(i - 1)? };
                let stop = end(i)?;
                let heap = region
                    .get(heaps + start..heaps + stop)
                    .ok_or(Error::UnexpectedEof)?;
                let units = heap.len() / T::LENGTH_UNIT;
                let bytes = u32::try_from(units)
                    .map_err(|_| Error::UnexpectedEof)?
                    .to_le_bytes();
                let stack = if length_only::<T>() {
                    if units * T::LENGTH_UNIT != heap.len() {
                        return Err(Error::UnexpectedEof);
                    }
                    Lane::hidden(&bytes)
                } else {
                    let from = i * width;
                    let slice = region
                        .get(from..from + width)
                        .ok_or(Error::UnexpectedEof)?;
                    Lane::new(slice, at + from)
                };
                let mut child = Walk {
                    st: &mut *self.st,
                    stack,
                    heap: Lane::new(heap, at + heaps + start),
                };
                let outcome = child.part::<T>(&format!("[{i}]"));
                let spare = child.heap.rest().len();
                if outcome.is_err() && i >= shown {
                    let path = format!("{}[{i}]", self.st.path);
                    self.st.fault_at(path);
                }
                outcome?;
                if spare != 0 {
                    return Err(Error::UnexpectedEof);
                }
            }
            Ok(())
        })();
        self.st.mute = muted;
        result
    }
}

impl<T: Layout> Layout for Vec<T> {
    fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
        let count = w.stack.u32()? as usize;
        w.region::<T>(count).map(drop)
    }
}

impl<T: Layout> Layout for ThinSlice<T> {
    fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
        let count = w.stack.u32()? as usize;
        w.region::<T>(count).map(drop)
    }
}

impl<T: Layout, const N: usize> Layout for [T; N] {
    fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
        if !T::HEAP {
            return w.leaf::<Self>();
        }
        let shown = w.st.limit.map_or(N, |l| l.min(N));
        let muted = w.st.mute;
        let mut result = Ok(());
        for i in 0..N {
            if i == shown {
                w.st.skipped(shown, N);
                w.st.mute += 1;
            }
            result = w.part::<T>(&format!("[{i}]"));
            if result.is_err() {
                break;
            }
        }
        w.st.mute = muted;
        result
    }
}

impl<T: Layout> Layout for Option<T> {
    fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
        match w.stack.u8()? {
            0 => Ok(()),
            1 => w.inner(T::STACK_SIZE, |c| c.part::<T>(".some")),
            other => Err(Error::InvalidBool(other)),
        }
    }
}

macro_rules! layout_tuple {
    ($($name:ident $idx:tt),+) => {
        impl<$($name: Layout),+> Layout for ($($name,)+) {
            fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
                $(w.part::<$name>(concat!(".", $idx))?;)+
                Ok(())
            }
        }
    };
}

layout_tuple!(A 0, B 1);
layout_tuple!(A 0, B 1, C 2);
layout_tuple!(A 0, B 1, C 2, D 3);

impl<K, V> Layout for BTreeMap<K, V>
where
    K: Layout + Ord,
    for<'k> K::Ref<'k>: Ord,
    V: Layout,
{
    fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
        let count = w.stack.u32()? as usize;
        let mut keys: &[u8] = &[];
        w.line(".keys", |c| {
            keys = c.region::<K>(count)?;
            Ok(())
        })?;
        w.line(".values", |c| c.region::<V>(count).map(drop))?;
        let keys = K::decode_slice(count, keys)?;
        if keys.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(Error::Unordered);
        }
        Ok(())
    }
}

impl<T: Layout> Layout for Wire<T> {
    fn layout(w: &mut Walk<'_, '_>) -> Result<()> {
        T::layout(w)
    }
}
