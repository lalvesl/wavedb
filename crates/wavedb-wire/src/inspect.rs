//! JSON of any [`WaveWire`](crate::WaveWire) value (RFC 0089), through
//! serde, under the `inspection` feature.
//!
//! serde's own impls cannot give the shape wanted (a `Vec<u8>` prints as an
//! array of numbers) and `Serialize` cannot be implemented here for foreign
//! types (`ThinSlice`), so the wire has a trait of its own, [`Inspect`], the
//! way `WaveWire` has `encode_slice`: a type serializes itself, and a slice
//! of it serializes through [`Inspect::inspect_slice`], an array unless the
//! element overrides it (`u8` does: a hex string). [`Json`] wraps a
//! reference to give any `Inspect` value a `Serialize`.
//!
//! The shape:
//!
//! | value | JSON |
//! | --- | --- |
//! | integers, floats, `NonZero` | numbers |
//! | `bool`, `char`, `String` | bool, string |
//! | `Vec<u8>`, `[u8; N]`, `ThinSlice<u8>` | `"0x…"`, lowercase hex, `"0x"` empty |
//! | other lists, arrays, `ThinSlice<T>`, tuples | arrays |
//! | `Option<T>` | `null` or the value |
//! | `()` | `null` |
//! | `BTreeMap` | an object when the key is a string (or bytes), else an array of `[key, value]` pairs |
//! | derived struct | an object of its fields |
//! | newtype struct | its field; other tuple structs: an array |
//! | enum | serde's external tag: `"Unit"`, `{"Newtype": v}`, `{"Tuple": [..]}`, `{"Struct": {..}}` |
//! | `Wire<T>` | its decoded `T` |
//!
//! The derive emits `impl Inspect` and `impl Serialize` for every derived
//! type, wrapped in [`if_inspection!`](crate::if_inspection) so the deriving
//! crate declares no feature. A hand-written `WaveWire` type implements
//! `Inspect` itself (and [`inspect_serialize!`](crate::inspect_serialize)
//! gives it `Serialize`).

use std::collections::BTreeMap;
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128};

use serde::ser::{Error as _, SerializeMap, SerializeSeq, SerializeTuple};
use serde::{Serialize, Serializer};
use tools::ThinSlice;

use crate::{WaveWire, Wire};

/// A value that serializes as the inspect tool prints it.
pub trait Inspect: Sized {
    /// Whether the value serializes as a JSON string, so a map keyed by it
    /// is an object.
    const IS_STRING: bool = false;
    /// The same, for a slice of the type (`u8`: a hex string).
    const SLICE_IS_STRING: bool = false;

    /// Serialize the value.
    ///
    /// # Errors
    /// The serializer's.
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error>;

    /// Serialize a slice of the type: an array by default.
    ///
    /// # Errors
    /// The serializer's.
    fn inspect_slice<S: Serializer>(
        items: &[Self],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(items.len()))?;
        for item in items {
            seq.serialize_element(&Json(item))?;
        }
        seq.end()
    }
}

/// A reference to an [`Inspect`] value, as a `Serialize`.
pub struct Json<'a, T>(pub &'a T);

impl<T: Inspect> Serialize for Json<'_, T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.inspect(s)
    }
}

/// `impl serde::Serialize` for each type through its [`Inspect`] (for a
/// hand-written type; the derive does it for its own).
#[macro_export]
macro_rules! inspect_serialize {
    ($($t:ty),+ $(,)?) => {$(
        impl $crate::serde::Serialize for $t {
            fn serialize<S: $crate::serde::Serializer>(
                &self,
                s: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                $crate::Inspect::inspect(self, s)
            }
        }
    )+};
}

/// `bytes` as `"0x…"`: lowercase hex, no separators.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(2 + bytes.len() * 2);
    out.push_str("0x");
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 15)]));
    }
    out
}

/// `value` as `"0x…"` without leading zeros (`"0x0"` for zero): how an
/// id's parts print.
#[must_use]
pub fn hex_number(value: u128) -> String {
    format!("{value:#x}")
}

macro_rules! inspect_number {
    ($($t:ty => $m:ident),+ $(,)?) => {$(
        impl Inspect for $t {
            fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.$m(*self)
            }
        }
    )+};
}

inspect_number! {
    u16 => serialize_u16, u32 => serialize_u32, u64 => serialize_u64,
    u128 => serialize_u128, i8 => serialize_i8, i16 => serialize_i16,
    i32 => serialize_i32, i64 => serialize_i64, i128 => serialize_i128,
    f32 => serialize_f32, f64 => serialize_f64, bool => serialize_bool,
    char => serialize_char,
}

macro_rules! inspect_nonzero {
    ($($nz:ty => $m:ident),+ $(,)?) => {$(
        impl Inspect for $nz {
            fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.$m(self.get())
            }
        }
    )+};
}

inspect_nonzero! {
    NonZeroU8 => serialize_u8, NonZeroU16 => serialize_u16,
    NonZeroU32 => serialize_u32, NonZeroU64 => serialize_u64,
    NonZeroU128 => serialize_u128,
}

// A byte slice is one hex string, not an array of numbers.
impl Inspect for u8 {
    const SLICE_IS_STRING: bool = true;
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u8(*self)
    }
    fn inspect_slice<S: Serializer>(
        items: &[Self],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex(items))
    }
}

impl Inspect for () {
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_unit()
    }
}

impl Inspect for String {
    const IS_STRING: bool = true;
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self)
    }
}

impl<T: Inspect> Inspect for Vec<T> {
    const IS_STRING: bool = T::SLICE_IS_STRING;
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        T::inspect_slice(self, s)
    }
}

impl<T: Inspect> Inspect for ThinSlice<T> {
    const IS_STRING: bool = T::SLICE_IS_STRING;
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        T::inspect_slice(self, s)
    }
}

impl<T: Inspect, const N: usize> Inspect for [T; N] {
    const IS_STRING: bool = T::SLICE_IS_STRING;
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        T::inspect_slice(self, s)
    }
}

impl<T: Inspect> Inspect for Option<T> {
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Some(v) => s.serialize_some(&Json(v)),
            None => s.serialize_none(),
        }
    }
}

macro_rules! inspect_tuple {
    ($len:expr; $($name:ident $idx:tt),+) => {
        impl<$($name: Inspect),+> Inspect for ($($name,)+) {
            fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                let mut t = s.serialize_tuple($len)?;
                $(t.serialize_element(&Json(&self.$idx))?;)+
                t.end()
            }
        }
    };
}

inspect_tuple!(2; A 0, B 1);
inspect_tuple!(3; A 0, B 1, C 2);
inspect_tuple!(4; A 0, B 1, C 2, D 3);

impl<K: Inspect + Ord, V: Inspect> Inspect for BTreeMap<K, V> {
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if K::IS_STRING {
            let mut map = s.serialize_map(Some(self.len()))?;
            for (k, v) in self {
                map.serialize_entry(&Json(k), &Json(v))?;
            }
            map.end()
        } else {
            let mut seq = s.serialize_seq(Some(self.len()))?;
            for (k, v) in self {
                seq.serialize_element(&(Json(k), Json(v)))?;
            }
            seq.end()
        }
    }
}

impl<T: WaveWire + Inspect> Inspect for Wire<T> {
    fn inspect<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let value = self.decode().map_err(S::Error::custom)?;
        value.inspect(s)
    }
}
