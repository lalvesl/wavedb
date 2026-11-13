# WaveDB Wire Format

A compact binary encoding for Rust values — the layout the `WaveWire` trait
implements. No `serde`, no `repr(C)`: the encoding is defined here, byte for byte.

> The `WaveWire` trait, its `#[derive(WaveWire)]`, and the built-in impls live in
> the standalone, dependency-free [`wavedb-wire`](../crates/wavedb-wire/README.md)
> crate.

Goal: a layout that can be reasoned about statically and shrinks the binary by
deleting serde's generic machinery. Each type has a compile-time-known **stack
size** and a heap section whose shape is described by its fields.

## Layout

A serialised value is two contiguous sections:

```
[ STACK section — exactly T::STACK_SIZE bytes, known at compile time ]
[ HEAP section  — variable bytes, length = value.heap_size()          ]
```

- **Stack section**: every fixed-width field packed little-endian in
  declaration order, no padding. Every _dynamic_ field contributes a fixed
  slot to the stack section too (its `u32` heap-length, plus flag/tag bytes),
  so all stack offsets are compile-time constants.
- **Heap section**: the dynamic payloads, appended in depth-first field
  declaration order. A parser walks it sequentially using the `u32` length
  slots from the stack section (a list's slot is its element **count**, see
  [Lists](#lists)).

Serialisation allocates **once**: `Vec::with_capacity(T::STACK_SIZE +
value.heap_size())`.

### Whether a type has heap bytes

`WaveWire::HEAP` says whether a *value* of the type can have heap bytes. It is
`false` for the numbers, `bool`, `char`, `()`, arrays of such types, and for a
struct or tuple none of whose fields has heap bytes; `true` for `String`,
`Vec<_>`, `BTreeMap<_, _>`, `ThinSlice<_>`; for an enum, `true` when any
variant has a field (its payload length is heap); for `Option<T>`, always (the flag is in the stack and `T` in the heap).
It is a constant of the type, not of the value, because a reader of a list
cannot ask the bytes which layout they are. The trait's default is `true`
(always safe: a column of empty heaps still decodes); a hand impl of a type
with no heap bytes sets it `false` (`own_view!()` does).

A second constant, `LENGTH_ONLY`, names the types whose stack is only the
length of their heap: `String`, and a `Vec<T>` or `ThinSlice<T>` of a `T`
without heap bytes (and with a stack: a `Vec<()>`'s count is not its length).
Its companion `LENGTH_UNIT` says how many heap bytes one unit of that stack
counts: 1 for a string, `T::STACK_SIZE` for a list. A derive leaves both at
their defaults (`false`, 1). A list of such elements has no stacks (below).

## Lists

A `Vec<T>` (and `ThinSlice<T>`) keeps its elements' **stacks side by side**:

```
T without heap bytes:  [stack₀ stack₁ … stackₙ₋₁]
T with heap bytes:     [stack₀ stack₁ … stackₙ₋₁][end₀ end₁ … endₙ₋₁: u32 LE][heap₀ heap₁ … heapₙ₋₁]
T length-only:         [end₀ end₁ … endₙ₋₁: u32 LE][heap₀ heap₁ … heapₙ₋₁]
```

- **The list's slot** in its parent's stack is the element count `n`. The
  region's byte length follows in O(1): `n × STACK_SIZE` (no stacks when `T`
  is length-only), plus `4n + endₙ₋₁` when `T::HEAP`. A parent walking its heap takes that many bytes.
- **The ends** are cumulative and relative to the start of the heaps: heap `i`
  is `end(i−1) .. end(i)` (the first from 0). They never decrease and the last
  is the length of the heaps. Every length, count and end in an element is
  relative to the region it is in, so nesting a list inside another moves
  bytes without changing any.
- **Element `i`** is its stack at `i × STACK_SIZE` and its heap between two
  ends: O(1). `stackᵢ ++ heapᵢ` is exactly `encode(&elementᵢ).to_bytes()`, so an element
  can be taken out as a `Wire<T>` in two copies and nothing rewritten, at any
  depth.
- **Encoding** writes every part where it ends up (the ends column is reserved
  and filled as each heap lands): one allocation, no move.
- **A view** checks the region once: it holds the stacks and ends, the ends do
  not decrease and the last is the heaps' length, each element views over
  exactly its own heap and uses it up. Any of these failing is
  `Error::UnexpectedEof`. Reading the view afterwards cannot fail.
- **A list of units** (`T::STACK_SIZE == 0` and no heap bytes: `Vec<()>`, a
  unit struct) takes no region, so its count alone could make a walk of up to
  `u32::MAX` steps. A count past **65 536** is refused as `Error::UnexpectedEof`,
  by view and decode alike.
- **A list of length-only elements** drops its stacks: a `String`, a `Vec<u8>`,
  a `Vec<u32>` has a stack that is only its heap's length (bytes, or bytes
  divided by the element width), which the ends already say. Such a list is
  `[ends][bytes]` and costs what it cost before the RFC, with O(1) access. An
  element's view rebuilds its stack from its heap's length (a length that
  does not divide by the element width is `Error::UnexpectedEof`), and
  `wire(i)` writes that stack before the heap, so it still equals
  `encode(&element).to_bytes()`. A `Vec<Vec<String>>` is not length-only: its inner
  list has ends of its own, so the outer keeps its counts as stacks.

A list of 3 `Row { id: u64, name: String }` inside `Page { hash: u64, rows:
Vec<Row> }` with `hash = 99`, rows `(10,"a")`, `(20,"bcd")`, `(30,"")`:

| Bytes | Value | What it is |
| ----- | ----- | ---------- |
| 0–7   | `99`  | `Page.hash` |
| 8–11  | `3`   | `Page.rows`: its count |
| 12–19, 20–23 | `10`, `1` | `rows[0]`: id, name's length |
| 24–31, 32–35 | `20`, `3` | `rows[1]` |
| 36–43, 44–47 | `30`, `0` | `rows[2]` |
| 48–59 | `1`, `4`, `4` | the ends |
| 60–63 | `"a"`, `"bcd"` | the heaps |

`rows[1]` out is bytes 24–35 then 61–63, the 15 bytes of `Row { 20, "bcd" }`.

### Maps

`BTreeMap<K, V>` is two columns, not a list of pairs: its slot is the entry
count, and its heap is the keys' list region (in key order) then the values'
list region, each laid out as above for its own type.

```
BTreeMap<K, V>:  [count]   heap: [keys: a list of K][values: a list of V]
```

A `BTreeMap<[u8; 16], Vec<u8>>` of `n` entries is the count, `16 × n` key
bytes at a fixed stride, the values' `n` ends, and the values' bytes (a page
body's columns); a `BTreeMap<Vec<u8>, Vec<u8>>` is the count, the key ends,
the key bytes, the value ends, the value bytes. The keys are strictly
ascending; a decode or a view that finds them out of order or repeated fails
as `Error::Unordered`, a view comparing the keys' views (`K::Ref: Ord`) with
no allocation. Its view `MapRef` finds a key by binary search over the keys'
column (each probe O(1)), reads its value at the same index of the values'
column, reads a range of keys, and takes a value out as a `Wire<V>`.

### `ThinSlice`

`tools::ThinSlice<T>` (one word where a `Vec` is three) is a `Vec<T>` on the
wire, byte for byte; a decode reads the count and builds it from one
allocation at that size.

## Per-type encoding

| Type                              | Stack bytes                    | Heap bytes                                                            |
| --------------------------------- | ------------------------------ | --------------------------------------------------------------------- |
| `u8..u128`, `i8..i128`, `f32/f64` | width, LE                      | —                                                                     |
| `bool`                            | 1 (`0`/`1`)                    | —                                                                     |
| `char`                            | 4 (`u32` scalar)               | —                                                                     |
| `NonZeroU8..NonZeroU128`          | width, LE (zero is `Error::Zero`) | —                                                                  |
| `[T; N]`                          | `N * T::STACK_SIZE`            | elements' heap, in order                                              |
| `String`                          | `u32` byte-length (rebuilt from the ends in a list) | UTF-8 bytes                                         |
| `Vec<T>`, `ThinSlice<T>`          | `u32` element **count**        | the list region ([Lists](#lists)): stacks (none when `T` is length-only), then ends when `T::HEAP`, then heaps |
| `BTreeMap<K, V>`                  | `u32` entry **count**          | the keys' list region, then the values', keys strictly ascending     |
| `Option<T>`                       | `1` flag (`0` or `1`)          | `T`'s full encoding (`stack`+`heap`) when `Some`; nothing when `None` |
| struct                            | sum of field stack sizes       | fields' heap, declaration order                                       |
| enum, all variants field-less     | 1 (tag)                        | —                                                                     |
| enum, any variant with fields     | 1 (tag) + `u32` payload length | variant fields as a unit                                             |
| tuple                             | sum of member stack sizes      | members' heap, in order                                               |

`usize`/`isize` are **not** encodable — the layout must not depend on the
platform.

## Composition rules

Three ways a value nests, and they are different on purpose:

1. **Flattened** (struct field inside a struct, tuple member, array element):
   the child's stack slots are emitted inline into the parent's stack
   section; the child's heap payloads are appended to the shared heap section
   in field order. This is what keeps every stack offset a compile-time
   constant.
2. **Unit** (an enum's variant payload, the `T` inside an `Option<T>`): the
   value is self-contained — `[child stack][child heap]` back-to-back inside the parent's heap region. The enum's `u32`
   payload length (or `Option`'s flag) says whether and how much follows.
3. **List** (`Vec<T>`, `ThinSlice<T>`, `BTreeMap<K, V>`): the elements'
   stacks side by side, a column of ends when `T::HEAP`, then the heaps
   ([Lists](#lists)). The parent's slot is the count; each element's stack
   and heap are in the parent's heap region but not next to each other.

`Option<T>` is always a flag in the stack and `T`'s whole encoding in the heap
when `Some`, whatever `T` is, so its `HEAP` is `true`: a list of options keeps
its ends column and is still O(1) by index.

## Framing: checked, compressed and encrypted

The pipelines are the only way in and out of the wire (RFC 0092): `to_bytes()` and
`bytes()` give a `ThinSlice<u8>`, `value`, `view` and `wire` read, and a `Wire<T>`
reads with `value()` and `view()`. A plain or checked encoding knows its length
before it is written (`STACK_SIZE` plus `heap_size()`, plus 4) and is written once
into a block of that length; a compressed or encrypted one costs one copy.

A boundary may wrap a value's `[stack][heap]` in three stages, named by the
writer and by the reader alike (`encode(&v)…`, `decode(&b)…`) and recorded
nowhere in the bytes:

```
encode(&v)                                      [ stack ][ heap ]
encode(&v).checked()                            [ crc32 ][ stack ][ heap ]
encode(&v).compress()                           zstd frame of [ stack ][ heap ]
encode(&v).encrypt(&k, n)                       [ nonce ][ ciphertext of [ stack ][ heap ] ][ tag ]
encode(&v).compress().encrypt(&k, n)           [ nonce ][ ciphertext of zstd frame ][ tag ]
encode(&v).checked().compress()                 [ crc32 ][ zstd frame of [ stack ][ heap ] ]
encode(&v).checked().encrypt(&k, n)             [ crc32 ][ nonce ][ ciphertext ][ tag ]
encode(&v).checked().compress().encrypt(&k, n) [ crc32 ][ nonce ][ ciphertext of zstd frame ][ tag ]
```

With the feature `compress-gzip` (RFC 0091) `compress_gzip()` takes zstd's
place, writing one plain gzip member instead (the browser's codec):

```
encode(&v).compress_gzip()                      gzip member of [ stack ][ heap ]
encode(&v).checked().compress_gzip()            [ crc32 ][ gzip member of [ stack ][ heap ] ]
encode(&v).compress_gzip().encrypt(&k, n)       [ nonce ][ ciphertext of gzip member ][ tag ]
encode(&v).checked().compress_gzip().encrypt(&k, n)
                                                [ crc32 ][ nonce ][ ciphertext of gzip member ][ tag ]
```

The stages always apply in one order, whatever order the calls name them:

```
write: [stack][heap] → compress → encrypt → crc32
read:  crc32 → decrypt → decompress → [stack][heap]
```

- **The CRC32 is outermost** (`u32` LE): it covers the bytes as stored, so
  they are checked before the decompressor or the cipher reads them, and a
  scrub verifies an encrypted frame without the key.
  `decode(&b).checked().verify()` is that scrub: `Ok(())` when the CRC32 matches
  the frame as stored, `CrcMismatch` or `UnexpectedEof` otherwise, with no key
  and nothing decrypted, decompressed or decoded (stages named in the chain
  are ignored).
- **The zstd frame** is one frame, content size in its header (the
  decompressor's exact capacity, at most a `u32`), no checksum, no
  dictionary. The algorithm is not recorded: the reader names it.
- **The gzip member** (feature `compress-gzip`, RFC 0091) is one plain
  RFC 1952 member (`1f 8b 08 …`, deflate, CRC32 and size mod 2^32 in its
  trailer), what the browser's `CompressionStream("gzip")` writes and
  `DecompressionStream("gzip")` reads. The decompressor allocates once from
  the trailer's size (a `u32` by construction; a size no deflate stream could
  fill is refused), reads, and checks the length that came out. Pure Rust
  (`flate2` on `miniz_oxide`). A damaged, cut or foreign member is
  `Error::Decompress`, as zstd's is.
- **One codec a pipeline.** The compression is a type-state naming its
  codec, so `compress()` and `compress_gzip()` (or `decompress()` and
  `decompress_gzip()`) on one chain do not compile; a reader names the codec
  the writer used.
- **The encrypted frame** (feature `encrypt`, RFC 0090) is AES-256-GCM-SIV,
  `[nonce 12 B][ciphertext][tag 16 B]`: 28 bytes over what it holds, no
  associated data. Compression comes first because ciphertext does not
  compress. The key (32 bytes) and the nonce come from the caller; the
  nonce travels in the frame, so a reader needs only the key. A frame that
  does not authenticate (wrong key, damaged bytes, shorter than 28 bytes)
  is `Error::Decrypt`.
- **The browser's cipher** (feature `encrypt-gcm`, RFC 0091 §3) is
  AES-256-GCM, with the frame, the key and the place in the order of the
  encrypted frame above: `encode(&v).encrypt_gcm(&k, n)` /
  `decode(&b).decrypt_gcm(&k)`. The WebCrypto has GCM and not GCM-SIV; disk
  and object store stay on `encrypt`. **GCM is not nonce-misuse
  resistant**: a nonce repeated under one key leaks the keystream and lets
  an attacker forge, so the caller draws a fresh random 96-bit nonce for
  every write. **One cipher a pipeline**, as one codec: `encrypt` with
  `encrypt_gcm` does not compile, and a frame of one cipher under the other
  is `Error::Decrypt`.
- **What each pipeline ends in:** `value`, `wire` and `bytes` after
  `decompress`, `decompress_gzip`, `decrypt` or `decrypt_gcm`; `view` only with neither (their bytes are new,
  with nothing to borrow from). `to_bytes` returns a `Result` when it
  compresses or encrypts.

## Engine record layout

The codec above is engine-agnostic (the `wavedb-wire` crate has no `STRUCT_HASH`
and no engine coupling), but the node and the client cache stack a few fixed
envelopes on top of it. Every stored value opens with an 8-byte little-endian
`STRUCT_HASH` head — storage routes on it and decode verifies it, so a stale or
foreign `Id` can never decode as the wrong type. Three envelope forms follow:

- **bare** (`Pivot` records — pure addressing, no history):
  `[STRUCT_HASH (8)][WaveWire bytes]`.
- **record** (Unique + NonUnique user data):
  `[STRUCT_HASH (8)][meta_len (u32 LE)][WaveWire(Metadata)][WaveWire body]` — the
  `meta_len` prefix splits two independently-decodable payloads, and carrying the
  `Metadata` header is what makes every version chainable.
- **B+tree node**: `[BPTREE_NODE_HASH (8)][kind (u8)][WaveWire bytes]`.

### `Metadata`

The per-record header records **who wrote a version, when, and under which
rule** — state review, not domain data (a domain fact like "member since"
belongs in the record's own fields). It rides `WaveWire` field-by-field like
everything else; its stack is a fixed **27 bytes**:

| Field            | Type                    | Stack | Heap (when `Some`)        |
| ---------------- | ----------------------- | ----- | ------------------------- |
| `previous`       | `Option<u64>`           | 1     | 8 (predecessor's instant) |
| `succession`     | `Succession`            | 9     | —                         |
| `removed`        | `bool`                  | 1     | —                         |
| `pivot_id`       | `Option<LocalId>`       | 1     | 10 (owning Pivot)         |
| `user`           | `U48`                   | 6     | —                         |
| `device_created` | `u64`                   | 8     | —                         |
| `permission`     | `Option<PermissionRef>` | 1     | variable                  |

`Succession` (`CreatedAt(u64)` on the live version, `Next(u64)` on an archive)
is **hand-encoded** as a fixed 9-byte stack — `tag (1) + instant (8 LE)` —
rather than the derive's enum form: the payload never varies, so the derive's
`u32` length prefix would be dead weight on every stored record. A Unique first
version (every `Option` field `None`) is the minimal case: 27 stack bytes, zero
heap.

Chain links are **authoring instants, not addresses**: `previous` and
`Succession::Next` carry the `u64` instant a version was written, and an
archive's slot is a pure function of `(type, shape, instant)` — so a link
written once stays correct forever and no archive is ever repointed. The slot
derivation lives in `crates/wavedb-core/src/record.rs`.

## Trade-offs vs postcard

- No varints: integers cost their full width before compression. Downstream
  compression eats the constant zero runs; predictable offsets are worth more
  than pre-compression byte count.
- `Option<T>` uses **1 stack byte** (the flag) and puts `T`'s full encoding in
  the heap only when `Some`. `None` costs exactly 1 byte. Postcard uses 1 byte
  for None too, but its Some also wastes `T::STACK_SIZE` in the stack when `T` is
  large — this encoding doesn't. (A fixed-width option, the flag and `T`'s
  stack inline, was tried and dropped: it cost every record's metadata 18 bytes
  of zeros.)
- A list of elements with heap bytes spends 4 bytes an element (its end) for
  O(1) access to any element, and for an element to come out as its own
  encoding without a rewrite.
- In exchange: single-allocation writes, zero-copy-friendly sequential reads,
  compile-time sizes, no serde/postcard code in the binary.
