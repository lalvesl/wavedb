# wavedb-wire

A small, standalone **`WaveWire` codec**: turn a value into bytes and back.

```rust
use wavedb_wire::{decode, encode};

let bytes: ThinSlice<u8> = encode(&value).to_bytes();       // T -> bytes, one block
let value: T = decode(&bytes).value::<T>()?;               // bytes -> T
let view = decode(&bytes).view::<T>()?;                    // bytes -> T::Ref, borrowed
let wire: Wire<T> = encode(&value).wire();                 // T -> an owned buffer
```

That is the whole job, and the pipelines are the one way in and out
(RFC 0092): there are no free `to_wire` / `from_wire` functions. A plain encoding
is written once, straight into a `ThinSlice<u8>` of its exact length (`STACK_SIZE`
plus `heap_size()`), with no `Vec` in between; a caller that needs a `Vec` calls
`.to_vec()` at its edge. The crate's dependencies are `thiserror` and `tools` (the
workspace's one `unsafe` crate, which has no dependencies of its own: it gives
the wire `ThinSlice`) — plus `crc32fast` when the optional `validation` feature
is on, `zstd` with the `compress` feature (on by default; below), and
`aes-gcm-siv` with the `encrypt` feature (off by default; below), and
`flate2` with the `compress-gzip` feature (off by default; below), and
`aes-gcm` with the `encrypt-gcm` feature (off by default; below).

## The trait and the derive

`WaveWire` is the trait every encodable type implements; `#[derive(WaveWire)]`
generates it. The trait and the derive share the name (the same pattern as
`Clone`):

```rust
#[derive(wavedb_wire::WaveWire)]
struct Point { x: u64, y: u64 }
```

Built-in impls cover the common types: integers and floats, the `NonZero`
unsigned numbers, `bool`, `char`, `String`, `Vec`, `tools::ThinSlice` (the same
bytes as a `Vec`), `BTreeMap`, `Option`, arrays, and tuples. The derive handles:

- **structs** — named, tuple, or unit: fields encode in declaration order.
- **enums** — all variants field-less ⇒ a single `u8` tag; any variant with
  fields ⇒ `tag (u8) + payload length (u32)` plus the active variant's fields.
  Tags follow variant declaration order.

The derive emits absolute `::wavedb_wire::` paths, so it works from any crate that
depends on `wavedb-wire`. Its expansion lives in `wavedb-wire-codegen`, which
`wavedb-macros` shares (its paths go through `::wavedb_core::wire`).

## Views — reading without copying (RFC 0076)

Beside `Point`, the derive emits `PointRef<'a>`, its **borrowed twin**: the
same fields, each the field's view over the bytes — `&'a str` for a `String`,
`&'a [u8]` for a `Vec<u8>`, a `ListRef<'a, T>` for any other `Vec`, numbers
by value, nested twins for nested types.

```rust
let p: PersonRef<'_> = wavedb_wire::decode(&bytes).view::<Person>()?; // one checked walk
println!("{}", p.name);              // a &str into `bytes`, nothing allocated
let owned: Person = p.into();       // back to owned, for a write
```

- `view` makes the walk `value` makes and raises the same errors on
  the same bytes, but borrows where the decode copies, so reading the view
  afterwards cannot fail.
- `Wire<T>` owns one buffer (a `ThinSlice<u8>`, plus where `T` starts in it), is
  `Send + Sync` whatever `T` is, and drops as one deallocation;
  `wire.view()` checks its bytes on each call, so view once and keep the view.
- `Wire<T>` is itself `WaveWire`, with `T`'s exact bytes: a `Vec<Wire<T>>`
  encodes as a `Vec<T>` does, so records read from a store can be sent on as
  they were stored, and received as buffers to view. Decoding one views the
  `T` (every check) and keeps exactly its bytes.
- `ListRef::get(i)` and each step of `iter()` are O(1), whatever the elements
  hold (RFC 0086: the elements' stacks sit side by side, then a column of ends,
  then the heaps). `binary_search_by` finds an element of a sorted list in
  O(log n), and `wire(i)` takes one out as a `Wire<T>` of its own: two copies,
  nothing re-encoded, equal to `encode(&element).to_bytes()` at any depth.
- A list of zero-byte elements (`Vec<()>`) counts at most 65 536, past which a
  view or a decode is `Error::UnexpectedEof`: its count is the only thing a
  forged frame could inflate.
- `BTreeMap<K, V>` is two columns, its keys' list region then its values' (a
  fixed key at a fixed stride, a byte-string key or value as ends and bytes);
  its view `MapRef` finds a
  key by binary search (`get`, `get_by`), reads a `range`, and takes a value
  out as a `Wire<V>`. Keys out of order or repeated are `Error::Unordered`.
- A twin is `Copy`. `From<NameRef> for Name` (`.into()`) gives the owned
  value back, and `TryFrom<Wire<Name>> for Name` (`.try_into()?`) the
  owner's. A field alone comes back with std's own `to_owned()` /
  `to_vec()`.
- A list of length-only elements (`String`, `Vec<u8>`, `Vec<u32>`: a stack
  that is only the heap's length, `LENGTH_ONLY`) is its ends and its bytes,
  with no stack per element; an element's view rebuilds its stack from its
  heap's length.
- A hand-written impl provides `Ref`, `SliceRef`, `view`, `from_ref`,
  `view_slice` and `from_slice_ref`, and sets `HEAP` to `false` when it has no
  heap bytes (a list of it is then at a fixed stride; the default, `true`, is
  always safe). A type with no heap bytes that is
  `Copy + Debug` is its own view, and `wavedb_wire::own_view!()` writes them,
  `HEAP = false` included.
  A derived one says so with `#[wave_wire(own_view)]`: no twin, the type
  itself is the view (an id, a handle — where a twin would only be a copy
  to convert back).

## Layout

A value is two contiguous parts:

```
[ STACK — T::STACK_SIZE bytes, fixed ][ HEAP — variable ]
```

Fixed-width fields pack little-endian into the stack at compile-time offsets;
dynamic fields (`String`, `Vec`, …) keep a `u32` slot in the stack (a string's
length, a list's element count) and put their payload in the heap, so
serialisation allocates once. A list of elements with heap bytes is their
stacks side by side, a column of `u32` ends, then their heaps; an `Option`
is a flag in the stack and, when `Some`, the value's encoding in the heap. Full spec in
[`docs/wire_format.md`](../../docs/wire_format.md).

## Feature `validation` — crc32-framed encoding

For bytes that cross an unreliable boundary (disk, transport), the `validation`
feature adds the `checked` stage that frames the plain encoding with a CRC32:

```rust
let bytes = encode(&value).checked().to_bytes();               // [crc32 4 B LE][stack][heap]
let value: T = decode(&bytes).checked().value::<T>()?;       // verify crc, then decode
```

- The prefix is a little-endian `u32` CRC32 of the `[stack][heap]` payload;
  `CRC_PREFIX_LEN` (= 4) names the framing size. Encoding stays one allocation
  (the slot is reserved, then patched).
- A mismatch fails as `Error::CrcMismatch { stored, computed }` **before** any
  decode; a buffer shorter than the prefix as `Error::UnexpectedEof`.
- The two framings don't mix: a plain `decode` on a checked buffer would read
  the CRC bytes as the value's stack. Pick one per boundary.
- Integrity only, not identity: the CRC says the bytes weren't corrupted, not
  that they encode the `T` you asked for (that stays the caller's job).

`wavedb-core` forwards the feature (`wavedb-core/validation`) and re-exports the
pair via `wavedb_core::wire`.

## Pipelines — checked, compressed and encrypted

`encode` and `decode` chain the stages a boundary wants, like an iterator's
adapters, and run them at the end:

```rust
use wavedb_wire::{decode, encode};

let bytes = encode(&value).checked().compress().to_bytes()?;    // [crc32][zstd([stack][heap])]
let value: T = decode(&bytes).checked().decompress().value()?;  // check, decompress, decode
```

- **`.checked()`** (feature `validation`) frames the bytes with a CRC32;
  **`.compress()`** / **`.compress_at(level)`** (feature `compress`, on by
  default) makes them one zstd frame, at `LEVEL` (3) unless told otherwise.
- **The order of the calls does not matter.** The CRC32 is always outside the
  compression: a reader checks the bytes before the decompressor reads them,
  and `.compress().checked()` makes the same bytes as `.checked().compress()`.
- **The bytes record nothing of their stages.** No flag says whether they are
  checked or compressed, nor by what codec (zstd, or gzip under `compress-gzip`): the reader names the
  stages it was written with. zstd's frame header keeps the decompressed size,
  and the frame carries no checksum of its own — the CRC32 is the check.
- **The stages are types.** A stage applies once; only a pipeline that
  compresses can fail on `to_bytes` (`Error::Compress`); `decompress` fails on
  bytes that are not one frame of a known size (`Error::Decompress`).
- **Ends:** `value::<T>()` (owned), `wire::<T>()` (a `Wire<T>`, its own
  buffer), `view::<T>()` (borrowed from the bytes — only without `decompress`
  or `decrypt`, since those bytes are new), and `bytes()` after either.

### The `encrypt` feature (RFC 0090)

Off by default; adds `aes-gcm-siv` (RustCrypto, pure Rust) and `zeroize`.
A third stage, AES-256-GCM-SIV, with a key and a nonce the caller draws
(`EncryptionKey` of 32 bytes, zeroed on drop; `Nonce` of 12):

```rust
let bytes = encode(&value).compress().encrypt(&key, nonce).checked().to_bytes()?;
let value: T = decode(&bytes).checked().decrypt(&key).decompress().value()?;
```

- The stages always apply compress, then encrypt, then crc32, whatever the
  order of the calls; the frame is `[nonce 12 B][ciphertext][tag 16 B]`, 28
  bytes over what it holds. The CRC32 is over the ciphertext, so a scrub
  verifies a frame without the key.
  `decode(&bytes).checked().verify()` is the scrub's read: `Result<()>`, `Ok`
  when the CRC32 matches the frame as stored, whatever other stages the chain
  names (no key, nothing decrypted, decompressed or decoded).
- A frame that does not authenticate (wrong key, damaged bytes, too short)
  is `Error::Decrypt`, never a CRC or wire error; `to_bytes` can fail with
  `Error::Encrypt` (a plaintext too long for the cipher).

The workspace takes this crate with `default-features = false`, so a build
that must not link zstd (the browser client) does not; `wavedb-storage` turns
`compress` on.

### The `compress-gzip` feature (RFC 0091)

Off by default; adds `flate2` on its pure-Rust `miniz_oxide` backend (no C
zlib, so it builds for wasm). `.compress_gzip()` / `.compress_gzip_at(level)`
(0 through 9; `GZIP_LEVEL` is 6) and `decode(&b).decompress_gzip()` take
zstd's place in the stage order (compress, encrypt, crc32; the reverse on
the way in), writing one plain gzip member (RFC 1952) that the browser's
`CompressionStream("gzip")` reads:

```rust
let bytes = encode(&value).compress_gzip().checked().to_bytes()?;  // [crc32][1f 8b 08 ...]
let value: T = decode(&bytes).checked().decompress_gzip().value()?;
```

- **One codec a pipeline**: the compression is a type-state naming its codec,
  so `.compress()` with `.compress_gzip()` does not compile.
- Ends as after `decompress`: `value`, `wire`, `bytes`, no `view`. A damaged,
  cut or foreign member is `Error::Decompress` (a member under 18 bytes too,
  never `UnexpectedEof`); the output is allocated once from the trailer's
  size and checked against the length that came out.
- The wasm build (`wavedb-wasm`) turns this feature on and never `compress`.

### The `encrypt-gcm` feature (RFC 0091 section 3)

Off by default; adds `aes-gcm` (RustCrypto, pure Rust) and `zeroize`. The
browser's WebCrypto has AES-GCM and not GCM-SIV, so a second cipher, named
by its algorithm, with the same frame `[nonce 12 B][ciphertext][tag 16 B]`,
the same `EncryptionKey` and `Nonce`, and the same place in the order:

```rust
let bytes = encode(&value).compress_gzip().encrypt_gcm(&key, nonce).checked().to_bytes()?;
let value: T = decode(&bytes).checked().decrypt_gcm(&key).decompress_gzip().value()?;
```

- **One cipher a pipeline**: `.encrypt()` with `.encrypt_gcm()` (or
  `decrypt` with `decrypt_gcm`) does not compile; a GCM frame read as GCM-SIV
  (or the reverse) is `Error::Decrypt`. Disk, the object store and the node
  stay on `encrypt` (GCM-SIV).
- **GCM is not nonce-misuse resistant.** A nonce repeated under one key leaks
  the keystream and lets an attacker forge: draw a fresh random 96-bit nonce
  for every write (the browser's `crypto.getRandomValues`).
- Ends as after `decrypt`; failures are `Error::Decrypt` / `Error::Encrypt`.
- The wasm build (`wavedb-wasm`) turns this feature on and never `encrypt`.

## Feature `inspection` — JSON of any value

Off by default (RFC 0089): adds `serde` and `serde_json` (re-exported as
`wavedb_wire::serde` / `serde_json`), the trait `Inspect`, the wrapper
`Json(&value)` (a `Serialize`) and the gate macro `if_inspection!`. The
derive emits `impl Inspect` and `impl serde::Serialize` for every type inside
`if_inspection!`, so no deriving crate declares the feature and turning it on
anywhere in a build turns it on for every type. The shape — objects for
structs, `"0x…"` hex for bytes, arrays for lists, `null` or the value for
`Option`, serde's external tag for enums — is in `src/inspect.rs`. It is a
tool's feature (the inspect binary), never part of a production build.

## What it does *not* do

- **The bytes carry no type tag.** `value::<T>` does not check "is this really
  a `T`?" — it just reads a `T` out of the buffer. Picking the right `T` is the
  caller's job; this crate only moves bytes.
- **No validation beyond layout.** A decode fails only on a size/shape mismatch:
  the buffer is too short (`Error::UnexpectedEof`, the common case) or an intrinsic
  per-type check trips (`InvalidBool`, `InvalidChar`, `Utf8`, `InvalidTag`).
  Decoding the wrong type against a long-enough buffer yields some other value, not
  an error.
