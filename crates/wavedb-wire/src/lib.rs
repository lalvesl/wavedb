//! `wavedb-wire` — the standalone `WaveWire` (de)serialization format.
//!
//! Pure value ⇄ bytes. It knows **nothing** about `STRUCT_HASH`, the registry,
//! `Id`, permissions, or the engine — it is just a deterministic, platform-
//! independent codec. [`to_wire`] turns a value into a `Vec<u8>`; [`from_wire`]
//! turns bytes back into a value of a **caller-chosen** type. There is no type
//! tag on the bytes and no type validation on decode: `from_wire::<T>` simply
//! tries to read a `T` out of the buffer. The only thing that can go wrong is the
//! buffer not lining up with the type's layout — i.e. running short of bytes
//! ([`Error::UnexpectedEof`]) — plus the few intrinsic per-type checks (a `bool`
//! byte that isn't `0`/`1`, a non-scalar `char`, non-UTF-8 string bytes, an
//! out-of-range enum tag).
//!
//! A serialised value is two contiguous sections: a fixed-size **stack** section
//! (`T::STACK_SIZE` bytes, every offset a compile-time constant) followed by a
//! variable **heap** section. Dynamic fields keep a fixed slot in the stack
//! section (a `u32` length, element count and/or flag byte) and put their
//! payload in the heap.
//!
//! See `docs/wire_format.md` for the full specification. Two composition modes
//! (an enum payload and an `Option`'s value are self-contained units in the
//! heap):
//!
//! - **Flattened** (struct fields, array and tuple members): stack slots are emitted inline into the parent stack; heap
//!   payloads append to the shared heap.
//! - **List** (`Vec`, `BTreeMap`; RFC 0086): the parent's slot is the element
//!   count, and the region in its heap is the elements' stacks side by side,
//!   then (for elements with heap bytes) a column of ends, then their heaps,
//!   so any element is found in O(1).

// No unsafe code in this crate: `unsafe` lives in `crates/tools` alone
// (and the storage probe's counting allocator, under its `probe` feature).
#![forbid(unsafe_code)]
// Pedantic/nursery lints that fight terse, byte-precise (de)serialization code.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_lossless,
    clippy::cast_sign_loss,
    clippy::missing_const_for_fn
)]

// The derive emits absolute `::wavedb_wire::` paths; this lets the crate use its
// own derive (e.g. in tests).
extern crate self as wavedb_wire;

use thiserror::Error;

/// Derive a [`WaveWire`] impl for a struct or enum. Re-exported from
/// [`wavedb-wire-derive`](wavedb_wire_derive); see its docs for the supported
/// shapes (structs: named/tuple/unit; enums: canonical tag form).
pub use wavedb_wire_derive::WaveWire;

// `WaveWire` impls for the supported std types: the scalars, then String,
// Vec, arrays and tuples; `Option` and the `NonZero` numbers; `BTreeMap`;
// `tools::ThinSlice`.
mod compound;
mod impls;
mod map;
mod nonzero;
mod option;
mod thin;
// A list's layout and its view (RFC 0086), and the buffer views borrow from
// (RFC 0076).
mod layout;
mod list;
mod view;
mod wire_codec;

pub use layout::END_BYTES;
pub use list::{ListIter, ListRef};
pub use map::{MapIter, MapRef};
pub use view::{Wire, view_wire};

// The crc32-framed encoding.
#[cfg(feature = "validation")]
mod checked;

#[cfg(feature = "validation")]
pub use checked::{
    CRC_PREFIX_LEN, from_wire_checked, to_wire_checked, view_wire_checked,
};

// JSON of any value (feature `inspection`, RFC 0089).
#[cfg(feature = "inspection")]
mod inspect;

#[cfg(feature = "inspection")]
pub use inspect::{Inspect, Json, hex, hex_number};
#[cfg(feature = "inspection")]
pub use {serde, serde_json};

// `if_inspection!`: the feature gate the derive wraps its serde impls in.
mod gate;

// Pipelines: encode or decode, checked, compressed (features `compress`,
// `compress-gzip`) and encrypted.
mod pipe;

#[cfg(any(feature = "compress", feature = "compress-gzip"))]
pub use pipe::Codec;
#[cfg(feature = "encrypt-gcm")]
pub use pipe::Gcm;
#[cfg(feature = "compress")]
pub use pipe::LEVEL;
#[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
pub use pipe::{
    Cipher, EncryptionKey, KEY_LEN, NONCE_LEN, Nonce, OVERHEAD, TAG_LEN,
};
pub use pipe::{Decode, Encode, Framing, Off, On, decode, encode};
#[cfg(feature = "compress-gzip")]
pub use pipe::{GZIP_LEVEL, Gzip};

/// A wire (de)serialization fault.
///
/// Every variant is a layout/shape mismatch between the bytes and the type the
/// caller asked to decode — never a "wrong type" error, because the wire bytes
/// carry no type identity. The dominant case is [`UnexpectedEof`](Error::UnexpectedEof):
/// the buffer didn't match the size the type needs.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum Error {
    /// A reader ran past the end of its buffer — the bytes didn't match the
    /// size the decoded type expected.
    #[error("unexpected end of wire buffer")]
    UnexpectedEof,
    /// A `String` field held bytes that were not valid UTF-8.
    #[error("invalid utf-8 in wire string")]
    Utf8,
    /// A `char` field held a `u32` that is not a Unicode scalar value.
    #[error("invalid char scalar {0:#x}")]
    InvalidChar(u32),
    /// An enum field held a tag outside the declared variant range.
    #[error("invalid enum tag {0}")]
    InvalidTag(u8),
    /// A `bool` field held a byte other than `0` or `1`.
    #[error("invalid bool byte {0}")]
    InvalidBool(u8),
    /// A `NonZero` number held zero.
    #[error("a non-zero number held zero")]
    Zero,
    /// A map's keys were not strictly ascending: out of order, or repeated.
    #[error("map keys not strictly ascending")]
    Unordered,
    /// A [`from_wire_checked`] buffer's CRC32 prefix did not match its payload —
    /// the bytes were corrupted or truncated in a way that still parses.
    #[cfg(feature = "validation")]
    #[error("crc mismatch: stored {stored:#010x}, computed {computed:#010x}")]
    CrcMismatch {
        /// The CRC32 read from the buffer's 4-byte prefix.
        stored: u32,
        /// The CRC32 computed over the payload that followed it.
        computed: u32,
    },
    /// The codec (zstd or gzip) could not compress the encoding: an
    /// allocation failed.
    #[cfg(any(feature = "compress", feature = "compress-gzip"))]
    #[error("could not compress")]
    Compress,
    /// The bytes were not one frame of the pipeline's codec (zstd or gzip)
    /// of a known size, or were damaged or cut short, or did not decompress
    /// to that size.
    #[cfg(any(feature = "compress", feature = "compress-gzip"))]
    #[error(
        "not one compressed frame of a known size, or not its size decompressed"
    )]
    Decompress,
    /// A frame did not authenticate: the wrong key, a ciphertext tampered
    /// with or corrupted, or a frame too short to hold a nonce and a tag.
    #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
    #[error("not authentic: wrong key, damaged bytes, or too short")]
    Decrypt,
    /// The plaintext was too long for the cipher to encrypt.
    #[cfg(any(feature = "encrypt", feature = "encrypt-gcm"))]
    #[error("the plaintext is too long to encrypt")]
    Encrypt,
}

/// Shorthand for a `Result` carrying the wire [`Error`](enum@Error).
pub type Result<T> = core::result::Result<T, Error>;

mod cursor;
pub use cursor::Cursor;

/// A type with a deterministic, platform-independent wire layout.
///
/// Implementors guarantee that [`encode_stack`](WaveWire::encode_stack) writes
/// **exactly** `STACK_SIZE` bytes and that [`decode`](WaveWire::decode) reads exactly
/// `STACK_SIZE` bytes from its stack cursor.
pub trait WaveWire: Sized {
    /// Fixed number of bytes this type occupies in the stack section.
    const STACK_SIZE: usize;

    /// Whether a value can have heap bytes: a list of it keeps an ends
    /// column (RFC 0086). `false` for the numbers, `bool`, `char`, `()`,
    /// and what is built of them alone; a type that sets it `false` must
    /// write nothing in [`encode_heap`](WaveWire::encode_heap). `true` is
    /// always safe, as a column of empty ends still decodes.
    const HEAP: bool = true;

    /// Whether this type's stack is only the length of its heap (RFC 0086 §1):
    /// a `String`, and a `Vec` or `ThinSlice` of a type without heap bytes. A
    /// list of such a type keeps its ends and no stacks, and an element's
    /// stack is rebuilt from its heap's length. It requires `HEAP`, a stack
    /// of one `u32`, and [`LENGTH_UNIT`](WaveWire::LENGTH_UNIT). The derive
    /// leaves it `false`.
    const LENGTH_ONLY: bool = false;

    /// For a [`LENGTH_ONLY`](WaveWire::LENGTH_ONLY) type, how many heap bytes
    /// one unit of its stack counts: `1` for a string's bytes, the element
    /// width for a `Vec` of fixed elements.
    const LENGTH_UNIT: usize = 1;

    /// Number of heap bytes this value contributes (so a writer can reserve the
    /// whole buffer in one allocation).
    fn heap_size(&self) -> usize;

    /// Append exactly `STACK_SIZE` bytes to the stack buffer.
    fn encode_stack(&self, stack: &mut Vec<u8>);

    /// Append this value's heap payload (depth-first) to the heap buffer.
    fn encode_heap(&self, heap: &mut Vec<u8>);

    /// Reconstruct a value, reading `STACK_SIZE` bytes from `stack` and any
    /// payload from `heap`.
    fn decode(stack: &mut Cursor<'_>, heap: &mut Cursor<'_>) -> Result<Self>;

    /// The borrowed twin (RFC 0076): what [`view`](WaveWire::view) builds
    /// over a value's bytes — `&'a str` for a `String`, `&'a [u8]` for a
    /// `Vec<u8>`, a [`ListRef`] for any other `Vec`, a number as itself, and
    /// for a derived `Name`, the `NameRef<'a>` the derive emits beside it.
    type Ref<'a>: Copy + core::fmt::Debug;

    /// What a `Vec` of these borrows as: a [`ListRef`], or `&'a [u8]` for
    /// bytes.
    type SliceRef<'a>: Copy + core::fmt::Debug;

    /// Build the twin from `STACK_SIZE` bytes of `stack` and this value's
    /// payload in `heap` — the walk [`decode`](WaveWire::decode) makes,
    /// borrowing what it would copy. Every check `decode` makes happens here.
    fn view<'a>(
        stack: &mut Cursor<'_>,
        heap: &mut Cursor<'a>,
    ) -> Result<Self::Ref<'a>>;

    /// The owned value back from its twin: the copies `decode` would have
    /// made.
    fn from_ref(r: Self::Ref<'_>) -> Self;

    /// View a `Vec` of `count` of these from its whole region.
    ///
    /// # Errors
    /// As [`decode_slice`](WaveWire::decode_slice) on the same region.
    fn view_slice(count: usize, region: &[u8]) -> Result<Self::SliceRef<'_>>;

    /// The owned `Vec` back from its view.
    fn from_slice_ref(r: Self::SliceRef<'_>) -> Vec<Self>;

    /// Bytes a `Vec` of these takes in its parent's heap (RFC 0086): the
    /// elements' stacks side by side, and for a `T` with [`HEAP`](Self::HEAP)
    /// a column of `u32` ends then the heaps. A fixed-width scalar overrides
    /// it with a product, so a byte vector's length is not a walk over its
    /// bytes.
    fn slice_heap_size(items: &[Self]) -> usize {
        crate::layout::heap_size(items)
    }

    /// Append a `Vec` of these to `heap` as [`slice_heap_size`] counts it,
    /// every part written where it ends up. A fixed-width scalar overrides
    /// it, `u8` with one copy.
    ///
    /// [`slice_heap_size`]: WaveWire::slice_heap_size
    fn encode_slice(items: &[Self], heap: &mut Vec<u8>) {
        crate::layout::encode_slice(items, heap);
    }

    /// Decode a `Vec` of `count` of these from its whole `region`. A
    /// fixed-width scalar overrides it with a walk over fixed chunks, `u8`
    /// with one copy — the same bytes either way.
    ///
    /// # Errors
    /// [`Error::UnexpectedEof`] when the region does not hold `count`
    /// stacks, its ends decrease or run past it, or an element does not use
    /// up its own heap; an element's own decode fault.
    fn decode_slice(count: usize, region: &[u8]) -> Result<Vec<Self>> {
        crate::layout::decode_slice(count, region)
    }
}

/// Serialise a value to a single `[stack][heap]` byte vector in one allocation.
///
/// `STACK_SIZE` (a compile-time sum over every field, including nested `WaveWire`
/// types) plus the recursively-computed `heap_size()` give the exact final length
/// up front. `encode_stack` appends the `STACK_SIZE`-byte stack section, then
/// `encode_heap` appends the heap section to the same buffer — no second
/// allocation, no concat.
#[must_use]
pub fn to_wire<T: WaveWire>(value: &T) -> Vec<u8> {
    let mut buf = Vec::with_capacity(T::STACK_SIZE + value.heap_size());
    value.encode_stack(&mut buf);
    value.encode_heap(&mut buf);
    debug_assert_eq!(buf.len(), T::STACK_SIZE + value.heap_size());
    buf
}

/// Serialise two borrowed values as the tuple `(A, B)`.
///
/// Byte-identical to `to_wire(&(a, b))` — a tuple encodes its members' stacks
/// in order, then their heaps in order — without requiring owned values to
/// build the tuple.
#[must_use]
pub fn to_wire_pair<A: WaveWire, B: WaveWire>(a: &A, b: &B) -> Vec<u8> {
    let mut buf = Vec::with_capacity(
        A::STACK_SIZE + B::STACK_SIZE + a.heap_size() + b.heap_size(),
    );
    a.encode_stack(&mut buf);
    b.encode_stack(&mut buf);
    a.encode_heap(&mut buf);
    b.encode_heap(&mut buf);
    buf
}

/// Deserialise a value from a `[stack][heap]` byte slice.
///
/// No type tag is consulted — the caller picks `T`, and decode just tries to read
/// a `T`. A buffer shorter than `T::STACK_SIZE` is the size mismatch that fails as
/// [`Error::UnexpectedEof`].
pub fn from_wire<T: WaveWire>(bytes: &[u8]) -> Result<T> {
    if bytes.len() < T::STACK_SIZE {
        return Err(Error::UnexpectedEof);
    }
    let (stack, heap) = bytes.split_at(T::STACK_SIZE);
    let mut sc = Cursor::new(stack);
    let mut hc = Cursor::new(heap);
    T::decode(&mut sc, &mut hc)
}

#[cfg(test)]
mod tests {
    use super::{WaveWire, from_wire, to_wire};

    fn roundtrip<T: WaveWire + PartialEq + core::fmt::Debug>(value: &T) {
        let bytes = to_wire(value);
        assert_eq!(bytes.len(), T::STACK_SIZE + value.heap_size());
        let back: T = from_wire(&bytes).expect("decode");
        assert_eq!(*value, back);
    }

    #[test]
    fn scalars() {
        roundtrip(&0u8);
        roundtrip(&u128::MAX);
        roundtrip(&-7i32);
        roundtrip(&2.5f64);
        roundtrip(&true);
        roundtrip(&'🌊');
    }

    #[test]
    fn strings_and_vecs() {
        roundtrip(&String::new());
        roundtrip(&"wave".to_string());
        roundtrip(&vec![1u32, 2, 3]);
        roundtrip(&vec!["a".to_string(), String::new(), "ccc".to_string()]);
        roundtrip(&vec![vec![1u8], vec![], vec![2u8, 3]]);
    }

    /// A scalar vector is its element count then its elements' LE bytes back
    /// to back — the bulk paths write exactly the bytes the per-element walk
    /// does, so the layout is the same with or without them.
    #[test]
    fn scalar_vectors_keep_the_unit_layout() {
        assert_eq!(to_wire(&vec![7u8, 8, 9]), [3, 0, 0, 0, 7, 8, 9]);
        assert_eq!(to_wire(&vec![1u16, 0x0302]), [2, 0, 0, 0, 1, 0, 2, 3]);
        assert_eq!(to_wire(&Vec::<u64>::new()), [0, 0, 0, 0]);
        roundtrip(&vec![0xA5u8; 100_000]);
        roundtrip(&vec![u64::MAX, 0, 42]);
        roundtrip(&vec![i16::MIN, -1, i16::MAX]);
    }

    /// A scalar vector whose region is not a whole number of elements is
    /// short, not silently truncated.
    #[test]
    fn a_ragged_scalar_region_is_eof() {
        use super::Error;
        // 3 elements declared for a Vec<u16>, 3 bytes held.
        let bytes = [3u8, 0, 0, 0, 1, 2, 3];
        assert_eq!(from_wire::<Vec<u16>>(&bytes), Err(Error::UnexpectedEof));
    }

    #[test]
    fn options() {
        roundtrip(&Option::<u64>::None);
        roundtrip(&Some(42u64));
        roundtrip(&Some("x".to_string()));
        roundtrip(&vec![Some(1u8), None, Some(2)]);
    }

    #[test]
    fn arrays_and_tuples() {
        roundtrip(&[1u32, 2, 3]);
        roundtrip(&["a".to_string(), "bb".to_string()]); // array of heap-bearing elems
        roundtrip(&[Some(1u8), None]);
        roundtrip(&(1u8, "x".to_string(), 9u64));
        roundtrip(&(vec![1u16, 2], 'z', Option::<u32>::None, true));
    }

    #[test]
    fn short_buffer_is_eof() {
        // The defining failure: bytes that don't match the type's size.
        use super::Error;
        assert_eq!(from_wire::<u64>(&[0u8; 4]), Err(Error::UnexpectedEof));
        assert_eq!(from_wire::<u32>(&[]), Err(Error::UnexpectedEof));
    }

    // ---- #[derive(WaveWire)] ------------------------------------------------
    // `WaveWire` (trait + derive macro, same name) is imported at the top of the
    // module.

    #[derive(WaveWire, PartialEq, Debug)]
    struct Named {
        a: u64,
        b: String,
        c: Vec<u16>,
    }

    #[derive(WaveWire, PartialEq, Debug)]
    struct Tuple(u32, String);

    #[derive(WaveWire, PartialEq, Debug)]
    struct UnitS;

    #[derive(WaveWire, PartialEq, Debug)]
    enum FieldlessEnum {
        A,
        B,
        C,
    }

    #[derive(WaveWire, PartialEq, Debug)]
    enum MixedEnum {
        Nothing,
        One(u64),
        Many(u32, String),
        Struct { x: u8, label: String },
    }

    #[test]
    fn derive_structs() {
        roundtrip(&Named {
            a: 7,
            b: "wave".to_string(),
            c: vec![1, 2, 3],
        });
        roundtrip(&Tuple(42, String::new()));
        roundtrip(&UnitS);
    }

    #[test]
    fn derive_fieldless_enum_is_one_byte() {
        assert_eq!(FieldlessEnum::STACK_SIZE, 1);
        assert_eq!(to_wire(&FieldlessEnum::A), vec![0]);
        assert_eq!(to_wire(&FieldlessEnum::C), vec![2]);
        roundtrip(&FieldlessEnum::B);
    }

    #[test]
    fn derive_enum_with_fields() {
        assert_eq!(MixedEnum::STACK_SIZE, 1 + 4); // tag + payload length
        roundtrip(&MixedEnum::Nothing);
        roundtrip(&MixedEnum::One(0xDEAD_BEEF));
        roundtrip(&MixedEnum::Many(9, "x".to_string()));
        roundtrip(&MixedEnum::Struct {
            x: 5,
            label: "hello".to_string(),
        });
    }

    #[test]
    fn derive_enum_bad_tag_is_invalid_tag() {
        // tag 9, zero payload length — no such variant.
        let bytes = [9u8, 0, 0, 0, 0];
        assert_eq!(
            from_wire::<MixedEnum>(&bytes),
            Err(super::Error::InvalidTag(9))
        );
    }

    // ---- feature `validation`: crc32-framed encoding -------------------------

    #[cfg(feature = "validation")]
    mod checked {
        use super::Named;
        use crate::{
            CRC_PREFIX_LEN, Error, from_wire_checked, to_wire_checked,
        };

        #[test]
        fn roundtrips_with_crc_prefix() {
            let v = Named {
                a: 7,
                b: "wave".to_string(),
                c: vec![1, 2, 3],
            };
            let bytes = to_wire_checked(&v);
            assert_eq!(
                bytes.len(),
                CRC_PREFIX_LEN + crate::to_wire(&v).len(),
                "checked buffer = crc prefix + plain encoding"
            );
            assert_eq!(&bytes[CRC_PREFIX_LEN..], crate::to_wire(&v));
            assert_eq!(from_wire_checked::<Named>(&bytes).unwrap(), v);
        }

        #[test]
        fn tampered_payload_is_crc_mismatch() {
            let mut bytes = to_wire_checked(&42u64);
            *bytes.last_mut().unwrap() ^= 0xFF;
            assert!(matches!(
                from_wire_checked::<u64>(&bytes),
                Err(Error::CrcMismatch { .. })
            ));
        }

        #[test]
        fn a_checked_view_borrows_and_checks_the_crc() {
            let v = Named {
                a: 7,
                b: "wave".to_string(),
                c: vec![1, 2, 3],
            };
            let mut bytes = to_wire_checked(&v);
            let view = crate::view_wire_checked::<Named>(&bytes).unwrap();
            assert_eq!((view.a, view.b), (7, "wave"));
            assert_eq!(Named::from(view), v);
            *bytes.last_mut().unwrap() ^= 0xFF;
            assert!(matches!(
                crate::view_wire_checked::<Named>(&bytes),
                Err(Error::CrcMismatch { .. })
            ));
            assert_eq!(
                crate::view_wire_checked::<u64>(&[0u8; 3]),
                Err(Error::UnexpectedEof)
            );
        }

        #[test]
        fn tampered_prefix_is_crc_mismatch() {
            let mut bytes = to_wire_checked(&42u64);
            bytes[0] ^= 0xFF;
            assert!(matches!(
                from_wire_checked::<u64>(&bytes),
                Err(Error::CrcMismatch { .. })
            ));
        }

        #[test]
        fn short_buffer_is_eof() {
            assert_eq!(
                from_wire_checked::<u64>(&[0u8; 3]),
                Err(Error::UnexpectedEof)
            );
            // Prefix intact but payload truncated: crc fails first.
            let bytes = to_wire_checked(&42u64);
            assert!(matches!(
                from_wire_checked::<u64>(&bytes[..bytes.len() - 1]),
                Err(Error::CrcMismatch { .. })
            ));
        }
    }
}
