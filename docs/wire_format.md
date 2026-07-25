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
variant has a field (its payload length is heap); for `Option<T>`, `T::HEAP`.
It is a constant of the type, not of the value, because a reader of a list
cannot ask the bytes which layout they are. The trait's default is `true`
(always safe: a column of empty heaps still decodes); a hand impl of a type
with no heap bytes sets it `false` (`own_view!()` does).

## Lists

A `Vec<T>` (and `ThinSlice<T>`) keeps its elements' **stacks side by side**:

```
T without heap bytes:  [stack₀ stack₁ … stackₙ₋₁]
T with heap bytes:     [stack₀ stack₁ … stackₙ₋₁][end₀ end₁ … endₙ₋₁: u32 LE][heap₀ heap₁ … heapₙ₋₁]
```

- **The list's slot** in its parent's stack is the element count `n`. The
  region's byte length follows in O(1): `n × STACK_SIZE`, plus `4n + endₙ₋₁`
  when `T::HEAP`. A parent walking its heap takes that many bytes.
- **The ends** are cumulative and relative to the start of the heaps: heap `i`
  is `end(i−1) .. end(i)` (the first from 0). They never decrease and the last
  is the length of the heaps. Every length, count and end in an element is
  relative to the region it is in, so nesting a list inside another moves
  bytes without changing any.
- **Element `i`** is its stack at `i × STACK_SIZE` and its heap between two
  ends: O(1). `stackᵢ ++ heapᵢ` is exactly `to_wire(&elementᵢ)`, so an element
  can be taken out as a `Wire<T>` in two copies and nothing rewritten, at any
  depth.
- **Encoding** writes every part where it ends up (the ends column is reserved
  and filled as each heap lands): one allocation, no move.
- **A view** checks the region once: it holds the stacks and ends, the ends do
  not decrease and the last is the heaps' length, each element views over
  exactly its own heap and uses it up. Any of these failing is
  `Error::UnexpectedEof`. Reading the view afterwards cannot fail.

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

`BTreeMap<K, V>` is a list of `(K, V)` in key order: the same count slot and
region, a tuple's stack being `K`'s then `V`'s and its heap `K`'s then `V`'s.
The keys are strictly ascending; a decode or a view that finds them out of
order or repeated fails as `Error::Unordered`. Its view `MapRef` finds a key by
binary search (each probe O(1)), reads a range of keys, and takes a value out as
a `Wire<V>`.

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
| `String`                          | `u32` byte-length              | UTF-8 bytes                                                           |
| `Vec<T>`, `ThinSlice<T>`          | `u32` element **count**        | the list region ([Lists](#lists)): stacks, then ends when `T::HEAP`, then heaps |
| `BTreeMap<K, V>`                  | `u32` entry **count**          | a `Vec<(K, V)>`'s region, keys strictly ascending                     |
| `Option<T>`, `T` has no heap      | `1 + T::STACK_SIZE`: flag, then `T`'s stack (zeros when `None`) | —                                      |
| `Option<T>`, `T::NICHE`           | `T::STACK_SIZE`: `T`'s stack, all zeros when `None` | —                                                                |
| `Option<T>`, `T` has heap         | `1` flag                       | `T`'s full encoding (`stack`+`heap`) when `Some`; nothing when `None` |
| struct                            | sum of field stack sizes       | fields' heap, declaration order                                       |
| enum, all variants field-less     | 1 (tag)                        | —                                                                     |
| enum, any variant with fields     | 1 (tag) + `u32` payload length | variant fields as a unit                                             |
| tuple                             | sum of member stack sizes      | members' heap, in order                                               |

`usize`/`isize` are **not** encodable — the layout must not depend on the
platform.

## Composition rules

Three ways a value nests, and they are different on purpose:

1. **Flattened** (struct field inside a struct, tuple member, array element,
   the `T` inside an `Option<T>` of a type without heap bytes or with a
   niche): the child's stack slots are emitted inline into the parent's stack
   section; the child's heap payloads are appended to the shared heap section
   in field order. This is what keeps every stack offset a compile-time
   constant.
2. **Unit** (an enum's variant payload, the `T` inside an `Option<T>` of a
   type with heap bytes): the value is self-contained — `[child stack][child
   heap]` back-to-back inside the parent's heap region. The enum's `u32`
   payload length (or `Option`'s flag) says whether and how much follows.
3. **List** (`Vec<T>`, `ThinSlice<T>`, `BTreeMap<K, V>`): the elements'
   stacks side by side, a column of ends when `T::HEAP`, then the heaps
   ([Lists](#lists)). The parent's slot is the count; each element's stack
   and heap are in the parent's heap region but not next to each other.

`Option<T>` takes its shape from `T`: with no heap bytes it is fixed width,
so a `Vec<Option<u64>>` is at a fixed stride and has no ends column; with
`T::NICHE` (a type whose all-zero stack is no value: the `NonZero` numbers, or
a hand impl that declares it) it is `T`'s stack alone, zeros for `None`. The
derive never infers `NICHE`.

## Framing: checked and compressed

A boundary may wrap a value's `[stack][heap]` in two stages, named by the
writer and by the reader alike (`encode(&v)…`, `decode(&b)…`) and recorded
nowhere in the bytes:

```
encode(&v)                         [ stack ][ heap ]
encode(&v).checked()               [ crc32 (u32 LE) ][ stack ][ heap ]
encode(&v).compress()              zstd frame of [ stack ][ heap ]
encode(&v).checked().compress()    [ crc32 (u32 LE) ][ zstd frame of [ stack ][ heap ] ]
```

- **The CRC32 is outermost**, whatever the order of the calls: it covers the
  bytes as stored, so they are checked before the decompressor reads them.
- **The frame** is one zstd frame, content size in its header (the
  decompressor's exact capacity, at most a `u32`), no checksum, no dictionary.
  The algorithm is not recorded: it is always zstd.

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
everything else; its stack is a fixed **45 bytes**:

| Field            | Type                    | Stack | Heap (when `Some`)        |
| ---------------- | ----------------------- | ----- | ------------------------- |
| `previous`       | `Option<u64>`           | 9     | — (flag, then the instant) |
| `succession`     | `Succession`            | 9     | —                         |
| `removed`        | `bool`                  | 1     | —                         |
| `pivot_id`       | `Option<LocalId>`       | 11    | — (flag, then the id)     |
| `user`           | `U48`                   | 6     | —                         |
| `device_created` | `u64`                   | 8     | —                         |
| `permission`     | `Option<PermissionRef>` | 1     | variable                  |

`Succession` (`CreatedAt(u64)` on the live version, `Next(u64)` on an archive)
is **hand-encoded** as a fixed 9-byte stack — `tag (1) + instant (8 LE)` —
rather than the derive's enum form: the payload never varies, so the derive's
`u32` length prefix would be dead weight on every stored record. A Unique first
version (every `Option` field `None`) is the minimal case: 45 stack bytes, zero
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
- `Option<T>` of a type with heap bytes uses **1 stack byte** (the flag) and
  puts `T`'s full encoding in the heap only when `Some`; `None` costs exactly
  1 byte. Of a type without, it is fixed width (`1 + T::STACK_SIZE`, zeros for
  `None`) so a list of them keeps its fixed stride: the zeros cost what
  compression leaves of them. Of a niche type (`NonZero*`) it costs nothing
  over the number.
- A list of elements with heap bytes spends 4 bytes an element (its end) for
  O(1) access to any element, and for an element to come out as its own
  encoding without a rewrite.
- In exchange: single-allocation writes, zero-copy-friendly sequential reads,
  compile-time sizes, no serde/postcard code in the binary.
