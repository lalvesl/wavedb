//! What the inspect tool needs from a schema (RFC 0089 §1).
//!
//! A type's name, its declarations in order, and a way to write a stored body as JSON
//! straight to a writer. Compiled only under `wavedb-wire`'s feature
//! `inspection` (`if_inspection!` decides; this crate declares no feature).
//!
//! `#[wavedb]` implements `Described` for every type; `expose_server!`
//! emits an `InspectRegistry` implementing `Registry` — a generated
//! `match` on `STRUCT_HASH`, no `dyn`, no table.

wavedb_wire::if_inspection! {
    use std::io::Write;

    use wavedb_wire::serde::Serialize;
    use wavedb_wire::serde_json;
    use wavedb_wire::{Layout, Sink, walk};

    use crate::traits::WaveDbStruct;
    use crate::wire::{WaveWire, decode};

    /// Why a body did not reach the writer.
    #[derive(Debug)]
    pub enum WriteError {
        /// The writer failed (a closed pipe, a full disk).
        Io(std::io::Error),
        /// The bytes are not a value of the type: the decoder's message.
        Decode(String),
    }

    impl core::fmt::Display for WriteError {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            match self {
                Self::Io(e) => write!(f, "write failed: {e}"),
                Self::Decode(e) => f.write_str(e),
            }
        }
    }

    impl std::error::Error for WriteError {}

    /// Decode `bytes` as a `T` and write it as JSON to `out`, with no
    /// `serde_json::Value` between: a `u128` goes out whole.
    ///
    /// # Errors
    /// [`WriteError::Decode`] for bytes that are not a `T`,
    /// [`WriteError::Io`] when `out` fails.
    pub fn write_json<T: WaveWire + Serialize, W: Write>(
        bytes: &[u8],
        out: &mut W,
    ) -> Result<(), WriteError> {
        let value = decode(bytes).value::<T>()
            .map_err(|e| WriteError::Decode(e.to_string()))?;
        serde_json::to_writer(out, &value).map_err(|e| {
            if e.is_io() {
                WriteError::Io(e.into())
            } else {
                WriteError::Decode(e.to_string())
            }
        })
    }

    /// Walk `bytes` as a `T` and report where each part lies to `sink`
    /// (RFC 0089 section 6): `at` is where `bytes` start in their record,
    /// `root` the path of the whole, `limit` how many elements of a list
    /// are listed.
    ///
    /// # Errors
    /// [`WriteError::Decode`] for bytes that are not a `T`, after the parts
    /// up to the fault went to the sink.
    pub fn write_layout_of<T: Layout, S: Sink>(
        bytes: &[u8],
        at: usize,
        root: &str,
        limit: Option<usize>,
        sink: &mut S,
    ) -> Result<(), WriteError> {
        walk::<T, S>(bytes, at, root, limit, sink)
            .map_err(|e| WriteError::Decode(e.to_string()))
    }

    /// What `#[wavedb]` knows of a type that the inspect tool prints.
    pub trait Described: WaveDbStruct + Serialize + Layout {
        /// The type's name.
        const NAME: &'static str;
        /// `STRUCT_HASH` of the generated `Pivot` (NonUnique only).
        const PIVOT: Option<u64> = None;
        /// The `#[wavedb::list]` declarations in order, each its fields
        /// joined by `,`.
        const LISTS: &'static [&'static str] = &[];
        /// The `#[wavedb::pivot]` declarations in order.
        const PIVOTS: &'static [&'static str] = &[];
        /// The `#[wavedb::fuzzy]` fields in order.
        const FUZZY: &'static [&'static str] = &[];

        /// Write a stored `Pivot` body (no head) as JSON.
        ///
        /// # Errors
        /// As [`write_json`]; a type without a pivot refuses.
        fn write_pivot<W: Write>(
            _bytes: &[u8],
            _out: &mut W,
        ) -> Result<(), WriteError> {
            Err(WriteError::Decode("the type has no pivot".into()))
        }

        /// Walk a stored `Pivot` body, as [`write_layout_of`].
        ///
        /// # Errors
        /// As [`write_layout_of`]; a type without a pivot refuses.
        fn write_pivot_layout<S: Sink>(
            _bytes: &[u8],
            _at: usize,
            _root: &str,
            _limit: Option<usize>,
            _sink: &mut S,
        ) -> Result<(), WriteError> {
            Err(WriteError::Decode("the type has no pivot".into()))
        }
    }

    /// One listed type, as a registry reports it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TypeInfo {
        /// The type's name.
        pub name: &'static str,
        /// Its `STRUCT_HASH`.
        pub struct_hash: u64,
        /// Its generated pivot's, for a NonUnique.
        pub pivot_hash: Option<u64>,
        /// Its declared lists, in order.
        pub lists: &'static [&'static str],
        /// Its secondary indexes, in order.
        pub pivots: &'static [&'static str],
        /// Its fuzzy fields, in order.
        pub fuzzy: &'static [&'static str],
    }

    impl TypeInfo {
        /// The description of `T`.
        #[must_use]
        pub const fn of<T: Described>() -> Self {
            Self {
                name: T::NAME,
                struct_hash: T::STRUCT_HASH,
                pivot_hash: T::PIVOT,
                lists: T::LISTS,
                pivots: T::PIVOTS,
                fuzzy: T::FUZZY,
            }
        }
    }

    /// The schema as the inspect tool reads it: what `expose_server!` lists.
    pub trait Registry {
        /// Every listed type (and `store` entry), in declaration order.
        fn types(&self) -> Vec<TypeInfo>;

        /// Write the body of a value of the type whose `STRUCT_HASH` (or
        /// whose pivot's) is `struct_hash` as JSON to `out`; `body` is the
        /// wire bytes after the record head and its metadata.
        ///
        /// # Errors
        /// As [`write_json`]; a hash the registry does not list refuses.
        fn write_body<W: Write>(
            &self,
            struct_hash: u64,
            body: &[u8],
            out: &mut W,
        ) -> Result<(), WriteError>;

        /// Report where each part of the body of the type whose hash is
        /// `struct_hash` (or whose pivot's) lies in `body`, as
        /// [`write_layout_of`] does: `body` starts `at` bytes into its
        /// record.
        ///
        /// # Errors
        /// As [`write_layout_of`]; a hash the registry does not list refuses.
        fn write_layout<S: Sink>(
            &self,
            struct_hash: u64,
            body: &[u8],
            at: usize,
            root: &str,
            limit: Option<usize>,
            sink: &mut S,
        ) -> Result<(), WriteError>;
    }
}
