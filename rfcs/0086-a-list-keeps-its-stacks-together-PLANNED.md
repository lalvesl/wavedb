# RFC 0086 — A list keeps its stacks together

- **Status:** Planned (opened 2026-11-24). The wire is built (§1–§6, 2026-11-25); §7, the store on it, is not. Open questions at the end
- **Builds on:** [RFC 0003] (the wire format), [RFC 0076] (views)
- **Feeds:** [RFC 0085] (a pack's sections and its tracker, on this
  layout)
- **Crates:** `wavedb-wire`, `wavedb-wire-codegen` (the derive's
  expansion), then `wavedb-storage` (the page body, the record cache)
- **Code (target):** `crates/wavedb-wire/src/compound.rs`,
  `crates/wavedb-wire/src/view.rs`, `crates/wavedb-wire/src/lib.rs` (the
  trait's slice hooks), `crates/wavedb-wire-codegen/src/`,
  `docs/wire_format.md`, `crates/wavedb-storage/src/page/body.rs`

## Summary

A `Vec<T>` whose `T` has heap bytes is today a run of self-contained
units, `[stack₀][heap₀][stack₁][heap₁]…`: the `i`-th element is found by
walking the `i` before it. This RFC lays such a list out as its elements'
stacks side by side, a column of where each element's heap ends, then the
heaps:

```text
Vec<T>, T with heap:     [stack₀ stack₁ … stackₙ₋₁][end₀ end₁ … endₙ₋₁ : u32][heap₀ heap₁ … heapₙ₋₁]
Vec<T>, T without heap:  [stack₀ stack₁ … stackₙ₋₁]                                 (as today)
```

Three things follow:

1. **Any element in O(1).** Its stack is at `i × STACK_SIZE`, its heap
   from `endᵢ₋₁` to `endᵢ`. A sorted list is binary-searched in
   O(log n), each probe O(1).
2. **An element out, as bytes, in two copies.** `heapᵢ` is exactly what
   `T::encode_heap` writes, so `stackᵢ ++ heapᵢ` is the element's own
   encoding: a `Wire<T>` of it needs no re-encode and no offset rewritten.
3. **A map.** A sorted list of `(K, V)` read by key, `BTreeMap<K, V>` on
   the wire, is what a page (`Id → record`) and a pack (`struct_hash →
   section`) are. The columns a page body writes by hand today are this
   layout.

The ends are inline in the list's region: nothing points elsewhere, and a
list stays one contiguous range of its parent's heap.

## Motivation

- **A view's `get(i)` is O(i)** for any list whose elements own a `String`,
  a `Vec` or an `Option` (`ListRef::get` walks to `i` unless every element
  is its stack alone). A binary search over such a list is O(n log n).
- **The page body works around it by hand** (RFC 0076): `keys` and `data`
  as byte runs, `key_width` or `key_ends: Vec<u32>`, and `ends: Vec<u32>`,
  so a key is found by a binary search over fixed-width columns. That is
  this layout, written once for one type.
- **The record cache copies a record out of a page** (`p.get(key)` →
  `to_vec`), and a pack's sections are found by walking them (RFC 0085).
  Both want an element by key, and its bytes as a value of its own.

## Design

### 1. The layout

For a list of `n` elements of a `T` that has heap bytes (§3):

- **The stacks**, `n × T::STACK_SIZE` bytes: each element's stack as
  `T::encode_stack` writes it. A heap field's slot keeps what it holds
  today, a length relative to the element's own heap, so an element's
  stack never names an address outside it.
- **The ends**, `n` little-endian `u32`: where each element's heap ends,
  from the start of the heaps. Non-decreasing; heap `i` starts where heap
  `i − 1` ended (or at 0).
- **The heaps**, back to back: each element's heap as `T::encode_heap`
  writes it, nested lists laid out the same way inside.

A `T` without heap bytes keeps today's layout, its stacks at a fixed
stride and no ends.

**The list's slot** in its parent's stack holds its **element count**
(today it holds the region's byte length). The region's length follows in
O(1): `n × STACK_SIZE`, plus `4n + endₙ₋₁` when `T` has heap. A parent
walking its heap takes that many bytes, as it takes the byte length now.

**A list of length-only elements** drops its stacks. A `String`, a
`Vec<u8>`, any `Vec<T>` or `ThinSlice<T>` of a heap-less `T`: its stack
is only what its heap's length already says (bytes, or `len / STACK_SIZE`
elements), and the ends say that length. Such a list is
`[end₀ … endₙ₋₁][heap₀ … heapₙ₋₁]`, the page body's `key_ends` and `ends`
made general; an element's view rebuilds its stack from its heap's
length, and `wire(i)` writes that stack before `heapᵢ`. A length-only type's stack is one `u32` (a string's bytes, a list's count). A list of units (`Vec<()>`, stack and heap both empty) is not length-only: its heap's length says nothing of its count.

**Cost:** 4 bytes an element, for lists of heap-bearing elements that are
not length-only, inline; nothing for a list of strings or byte strings,
whose ends replace the lengths their stacks held. Inside a compressed
frame (RFC 0085) the ends compress as rising numbers do.

#### Worked example

```rust
struct Row  { id: u64, name: String }
struct Page { hash: u64, rows: Vec<Row> }

Page { hash: 99, rows: [Row { id: 10, name: "a" }, Row { id: 20, name: "bcd" }, Row { id: 30, name: "" }] }
```

The type gives every fixed size (`Page`'s stack 12 bytes, `Row`'s 12);
the bytes give only the count and the ends. No byte is an address.

| Bytes | Value | What it is | Found at |
|---|---|---|---|
| 0–7 | `99` | `Page.hash` | the type: the first field |
| 8–11 | `3` | `Page.rows`: its count | the type: the second field |
| 12–19 | `10` | `rows[0].id` | `12 + 0 × 12` |
| 20–23 | `1` | `rows[0].name`: its length | `12 + 0 × 12 + 8` |
| 24–31 | `20` | `rows[1].id` | `12 + 1 × 12` |
| 32–35 | `3` | `rows[1].name`: its length | `12 + 1 × 12 + 8` |
| 36–43 | `30` | `rows[2].id` | `12 + 2 × 12` |
| 44–47 | `0` | `rows[2].name`: its length | `12 + 2 × 12 + 8` |
| 48–51 | `1` | `ends[0]` | `12 + 3 × 12` |
| 52–55 | `4` | `ends[1]` | `48 + 1 × 4` |
| 56–59 | `4` | `ends[2]` | `48 + 2 × 4` |
| 60 | `"a"` | `rows[0]`'s heap | `60 + 0 .. 60 + ends[0]` |
| 61–63 | `"bcd"` | `rows[1]`'s heap | `60 + ends[0] .. 60 + ends[1]` |
| — | `""` | `rows[2]`'s heap | `60 + ends[1] .. 60 + ends[2]` |

`rows[1]` out, `wire(1)`, is bytes 24–35 then 61–63: two copies, and the
15 bytes are `encode(&Row { id: 20, name: "bcd" })`. Its length, 3, was
never an address: it says only that its own heap is 3 bytes long.

#### Nested lists

A list inside an element's heap is laid out the same way, inside that
heap:

```rust
struct Foo { bar: u64, pages: Vec<Page> }
```

```text
Foo's stack:  [bar u64][pages: count]
Foo's heap:   pages' region
                stacks  [hash₀][rows count₀] [hash₁][rows count₁] …   each Page's stack
                ends    [end₀][end₁] …                                where each Page's heap ends
                heaps   Page₀'s heap = rows₀' region: stacks, ends, heaps
                        Page₁'s heap = rows₁' region: stacks, ends, heaps
```

Nesting moves an element's parts, and changes none of their bytes:

| `Page₁`'s part | Alone | In a `Vec<Page>` of 3 | Same bytes? |
|---|---|---|---|
| its stack, `[hash][rows count]` | at 0 | `region + 1 × 12`, the stacks column | yes |
| its heap, `rows₁`' region | at 12, after its stack | `region + 3 × 12 + 3 × 4 + ends[0]`, after the stacks, the ends and `Page₀`'s heap | yes |

Every count, length and end is relative to the region it is in, so a
block pushed forward by its neighbours reads the same. Taking an element
out at any depth puts its two parts back together, `stackᵢ ++ heapᵢ`, and
rewrites nothing. A path down is O(1) at each level, so O(depth) in all.

The encoder knows every place before it writes (the count, `STACK_SIZE`,
and each element's `heap_size`, which it already computes to allocate
once), so it writes each part where it ends up and moves nothing after.
What does move bytes is a change of size: an element's heap grown by `d`
pushes every later heap by `d` and adds `d` to their ends, as in any
contiguous encoding, today's included; the list is encoded again, its
unchanged elements copied as they are (§2).

### 2. Reading it

`ListRef<'a, T>` keeps its API and holds the three ranges:

- `get(i)`: `T::view` over a cursor on `stackᵢ` and one on `heapᵢ`, O(1).
- `iter()`: in order, each element O(1).
- `binary_search_by(|r: T::Ref<'a>| …) -> Result<usize, usize>`, like a
  slice's, its probes O(1).
- `wire(i) -> Wire<T>`: one allocation of `STACK_SIZE + |heapᵢ|` bytes,
  `stackᵢ` then `heapᵢ` copied in. It is a valid encoding of the element
  alone, whatever lists nest inside it.

Since a length-only element's stack is rebuilt for the call, `decode` and `view` take the stack cursor with a lifetime of its own (`stack: &mut Cursor<'_>`); a view borrows only from the heap.

A view is still checked once, when it is made, by the walk `decode`
would make: each element's view over exactly its own heap. A heap that
the element does not use up, ends that decrease, or an end past the
region are errors. Reading the view afterwards cannot fail.

**Changing it.** The bytes are a sealed encoding, and a view reads them;
a change makes new bytes:

- **A fixed field** (a number in an element's stack) keeps its width, so
  it can be written over in place at its offset, `i × STACK_SIZE` plus the
  field's: no other byte moves.
- **A change of size** (a string grown, an element inserted) moves every
  byte after it, so the list is encoded again. Its unchanged elements are
  copied, not decoded: `stackᵢ` into the new stacks, `heapᵢ` into the new
  heaps, and the ends recomputed. That is how a page already seals the
  writes it keeps beside its body (RFC 0076): one pass merging the old
  elements, as bytes, with the changes, sorted.

### 3. Whether a type has heap bytes

The layout is a type's, not a value's: a reader cannot ask the bytes.
`WaveWire` gains a constant, which the derive computes:

```rust
/// Whether a value can have heap bytes: a list of it keeps an ends column.
const HEAP: bool;
```

It is `false` for the numbers, `bool`, `char`, unit and arrays of such
types; `true` for `String`, `Vec<_>`, `ThinSlice<_>` and every `Option<_>`
(§4); for a struct or a tuple, whether any field's is; for an
enum, whether any variant has a field (its payload length is heap).

A second constant names the length-only types of §1, whose stack is
what their heap's length says; the derive leaves it `false`:

```rust
/// Whether this type's stack is only its heap's length: a list of it
/// keeps its ends and no stacks.
const LENGTH_ONLY: bool = false;
```

It is `true` for `String`, and for a `Vec<T>` or `ThinSlice<T>` of a `T`
without heap and with a stack (`Wire<T>` follows `T`). A third says what
one unit of the stack counts, so an element's stack is its heap's length
divided by it, and an end that does not divide is an error:

```rust
/// For a length-only type, how many heap bytes one unit of its stack
/// counts: 1 for a string, `T::STACK_SIZE` for a list of `T`.
const LENGTH_UNIT: usize = 1;
```

### 4. An `Option` stays a flag and a heap

An `Option<T>` keeps its encoding: a flag byte in the stack and, when
`Some`, `T`'s whole encoding in the heap. A `None` costs one byte, and
`HEAP` is `true` whatever `T` is. A list of options carries ends, so it
is O(1) still, at 4 bytes an element; such lists are rare.

A first draft (2026-11-24) put an `Option` of a heap-less `T` in the
stack, `[flag][T's stack]`, zeros for `None`, so that a list of them kept a
fixed stride, and let a type whose all-zero stack is no value (`NICHE`,
`NonZeroU64`) spend no flag. It was built and taken back the same day: an
option's width is its type's, in a list or not, so every record's metadata
(`previous: Option<u64>`, `pivot_id: Option<LocalId>`) grew from 27 to 45
bytes of stack, raw in the record cache, to make cheap a list nothing
uses. The `NonZero` impls stay, as fixed-width types whose zero is an
error (`Error::Zero`).

### 5. A map

```rust
impl<K: WaveWire + Ord, V: WaveWire> WaveWire for BTreeMap<K, V>
```

A map is two columns, not a list of pairs: its keys in order, then its
values in the same order, each a list laid out as in §1. Its slot in the
parent's stack is its count; the keys' region and the values' region
follow one another in its heap.

```text
BTreeMap<K, V>:  [keys: a list of K][values: a list of V]
```

A list of pairs would mix a key and a value in each element: a
fixed-width key would lose its stride, and every entry would pay a
length for each and an end. Two columns keep a fixed key at a fixed
stride and give a byte-string key or value its ends and no more, so a
page body as a map is its hand-written columns' bytes. Its view,
`MapRef<'a, K, V>`:

- `get_by(|k: K::Ref<'a>| …) -> Option<V::Ref<'a>>` and, where `K::Ref`
  orders as `K` does, `get(&key)`: a binary search over the keys'
  column, each probe O(1), then the value at the same index in O(1).
- `range`, `iter` in key order, `len`.
- `wire(i)` for an entry's value alone.

A map's keys are checked strictly ascending when its view is made; a
decode that finds them out of order or repeated fails as
`Error::Unordered`, a variant of its own.

A fixed-width key (`[u8; 16]`, an anchor's `Id`) has no heap, so its
column is a fixed stride and binary-searches as the page body's
`key_width` does. A variable key (a lane's) gets its ends, which are the
page body's `key_ends`.

### 6. An owned list is a `ThinSlice`

A decoded list is held in RAM, and a `Vec<T>` holds it in 24 bytes
(pointer, capacity, length) where a `ThinSlice<T>` (`tools`, RFC 0082)
holds it in 8: its length is at the head of its own block.

- **`WaveWire` for `ThinSlice<T>`,** with the same bytes as a `Vec<T>`:
  the container is RAM's, the layout §1's. `wavedb-wire` depends on
  `tools`, which depends on nothing.
- **The engine's own types hold lists as `ThinSlice`,** never `Vec`: a
  record, a page, a pack, a header and its records.
- **Allocated once, to size.** A `ThinSlice` is sized exactly, so an
  insert or a removal reallocates; the policy is to build a list at its
  final length. A decode reads the count from the list's slot (§1) and
  allocates once; a build collects from an iterator that knows its
  length. A list edited item by item is built as a `Vec` and handed over
  (`ThinSlice::from_vec`), one copy.
- **`Option<ThinSlice<T>>` for a list usually empty:** 8 bytes, its `None`
  no allocation, where an empty `ThinSlice` still allocates its head. On
  the wire it is §4's flag, or the list's count of zero.
- **Reads stay views.** A `ListRef` borrows the bytes and owns nothing;
  `ThinSlice` is what a decode, or `ListRef::to_owned`, gives back.

### 7. Where it goes in the store

- **The page body** becomes a map, key → record bytes, and its
  hand-written columns go. Its key is the slot's: `[u8; 16]` in a record
  slot (an anchor's `Id`: a fixed stride, no ends, as `key_width` today),
  a byte string in a lane (its ends, as `key_ends` today). Two page
  types, each with one layout, rather than one list that says its width
  or its ends.
- **The record cache** takes a record from a page view with `wire(i)`: the
  record's bytes, copied once.
- **A pack** ([RFC 0085]) holds its sections as a map,
  `(struct_hash, first key) → section`, and `tracker: Option<Tracker>`.

Each is its own change after the wire's, measured on its own.

## Measurement

- `cargo bench -p wavedb-wire --bench views`: `get(i)` at the start,
  middle and end of a list of 1 000 elements with a `String` each, `iter`,
  `decode`, and a binary search, before and after.
- The bytes a list takes before and after, raw and through zstd.
- For the page body as a map: `cargo bench -p wavedb-storage --bench
  page` (a page read from its bytes) and the micro row's `read_hot` and
  `read_cold`.

## Alternatives

- **Absolute offsets in an element's slots** instead of an ends column:
  O(1) too, with no column, but an element names addresses outside
  itself, and taking it out means rewriting them.
- **Relative pointers and vtables** (Cap'n Proto, FlatBuffers): O(1) and
  zero-copy, but a pointer per field and a rebase on every move. The wire
  keeps its stack and heap model.
- **Self-contained units, as now, with an index beside them** (a `Vec<u32>`
  field written by hand, as the page body does): the same reads, written
  type by type. That is the case this RFC makes general.
- **The column only for long lists:** two layouts for one type, chosen by
  a count the reader must read first. A list of a few elements pays a few
  words.

## Open questions

(Question 1 settled 2026-12-03, [RFC 0092] §4: a developer's types
choose `Vec` or `ThinSlice`.)

1. **Schemas' own lists:** the engine's types hold `ThinSlice` (§6). Do a
   developer's `#[wavedb]` types keep `Vec` (the same bytes), or are they
   held to `ThinSlice` too?

Settled 2026-11-24: a list's slot is its element count (§1); a record
slot's page keys its map by `[u8; 16]`, a lane's by its byte strings (§7); a list of
length-only elements drops its stacks (§1, §3); a map is two columns (§5);
an `Option` stays a flag and a heap (§4, a fixed one was tried and taken
back); a map's out-of-order keys are an
error of their own (§5); no older format is read, since the schema crate
compiles into client and node alike and nothing stored before is kept.

[RFC 0003]: 0003-wavewire-wire-format.md
[RFC 0076]: 0076-zero-copy-views-WIP.md
[RFC 0085]: 0085-one-run-one-pack-its-tracker-at-the-end-PLANNED.md
[RFC 0092]: 0092-one-way-in-and-out-of-the-wire-PLANNED.md
