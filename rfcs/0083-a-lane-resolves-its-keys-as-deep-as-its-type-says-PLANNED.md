# RFC 0083 — A lane resolves its keys as deep as its type says

- **Status:** Planned (draft, opened 2026-11-22; open questions at the end)
- **Builds on:** [RFC 0082](0082-the-page-index-as-a-tree-of-bit-windows-WIP.md)
  (runs, §6; the refine, §10), [RFC 0075](0075-secondary-indexes-as-chains.md),
  [RFC 0051](0051-ordered-record-lists.md)
- **Crates:** `wavedb-core` (`IndexKey`), `wavedb-macros` (declarations,
  `storage_statics`), `wavedb-storage` (`StructStorage`, `ordered`)
- **Code (target):** `crates/wavedb-core/src/index/key.rs`,
  `crates/wavedb-macros/src/storage_statics.rs`,
  `crates/wavedb-storage/src/struct_storage.rs`,
  `crates/wavedb-storage/src/ordered/reshape.rs`,
  `crates/wavedb-storage/src/ordered/tree/mod.rs`

## Summary

The page index tells keys apart down to 64 bytes ([`DEPTH`], RFC 0082). A
lane's keys are `[pivot Id 16 B][declaration 1 B][field][anchor]`, and the
index cannot know whether two of them that share a quantum need finer
quanta, because they are different values the reads will tell apart, or
whether they just collide, because they hold one value and differ only in
the anchor behind it. It assumes the first and **refines**: the leaf gets
finer quanta and is parted in up to three. A secondary chain on a tag
then ends up with about one leaf per page (RFC 0082 §10).

The type does know. A `u32` has 4 bytes, an instant 8 and a `LocalId` 10;
a `String` or a `Vec` has no bound. So each declaration states, at compile
time, **how many bytes of its field the index resolves**: `N`, 8 by
default, the type's own width when that is smaller, and more, or all
(`inf`), when the developer asks for it in the declaration. Keys that agree
on their first `17 + N` bytes are one key to the index. Their pages form a
**run** (RFC 0082 §6), which a cut extends and never refines.

The pages stay sorted by the whole key, so no order is lost. What a read
gives up is the index's help inside a run: it finds its page by the run's
first keys.

The declaration is **data, not code**. The macro emits one number per
declaration into the lane's `StructStorage`, and the shared engine reads it.

## Motivation

Measured durable micro rows at 100 000 rows and 10 000 updates (the RFC 0082
§10 rows, 2026-11-21) show the trade a write-path refine leaves:

| Variant | Leaves (record / recency / pivot) | Index | Bytes written | Insert/s |
|---|---|---|---|---|
| Refine wherever a cut needs it (built) | 146 / 41 / 356 | ~45 KB | 699 MB | 316 |
| A span written alone refines only a whole leaf | 64 / 9 / 7 | ~14 KB | 875 MB | 309 |
| A span written alone never refines | 23 / 12 / 5 | ~8.5 KB | 2 764 MB | 185 |

A cut that cannot be made costs a page rewritten whole: 4× the bytes in the
last row, because every durable append rewrites the growing last page. A
cut that refines costs leaves: 356 leaves for the pivot lane's 365 pages.
Both costs come from one fact. The index tries to part keys that differ
only in the anchor behind a repeated value, here `tag-0042` and ~98 records
behind it, as if the parting meant something to a read. It does not. A
read of the tag `by_tag("tag-0042")` wants all ~98 anyway, in the order
the page already holds them.

A depth chosen at write time from what the keys look like (counting
neighbours, guessing density) is the guess the refine already makes. The
type is the one place that knows, and the declaration is already there.

## Design

### 1. A declaration's depth

Every chain declaration (`#[wavedb::pivot]`, `#[wavedb::list]`,
`#[wavedb::fuzzy]`, the built-in recency and removal chains) gets a
**depth** `N`: the bytes of its encoded field the index resolves. The
index's depth for a key of that chain is `17 + N` bytes, its prefix
included, at most [`DEPTH`] (64 B).

- `IndexKey` gains an associated constant, the encoded width:

  ```rust
  pub trait IndexKey {
      /// Bytes `encode_key` writes, when every value writes as many:
      /// `None` for a heap type (`str`, `String`, `Vec<_>`).
      const KEY_BYTES: Option<usize>;
      fn encode_key(&self, out: &mut Vec<u8>);
  }
  ```

  `u8..u128`/`i8..i128` are 1–16, `bool` 1, `char` 4, `U48` 6, `LocalId`
  10, `str`/`String` `None`. A composite list `(f1, f2)` adds its fields'
  widths up to the first heap field, which bounds nothing.
- **The default** is `N = min(KEY_BYTES, 8)`, or 8 for a heap type.
  - An instant (8 B) is resolved whole, so the recency and removal chains
    are exact as they are today.
  - A `u128`/uuid is resolved to its first 8 B, which almost never collide
    for random ids.
  - A `String` is resolved to its first 8 bytes, its terminator counted.
- **The override**, in the declaration, folded with it (§5):

  ```rust
  #[wavedb::pivot(tag, depth = 16)]   // 16 bytes of the field
  #[wavedb::list(name, depth = inf)]  // every byte, to DEPTH: today's index
  ```

  `depth = inf` is the index as built (RFC 0082): it refines wherever a cut
  needs it.

### 2. Keys past their depth are a run

[RFC 0082 §6](0082-the-page-index-as-a-tree-of-bit-windows-WIP.md) already
cuts keys that share 64 bytes as a run. In a run, pages share one quantum
and an entry flagged `RUN`, and each later page keeps its first key whole
in the leaf (its *tail*). This RFC makes the bound per key instead of one
constant:

- `cut_with` asks the index's depth for `keys.right_first` where it asks
  `DEPTH` today. When the two keys around the cut agree on their first
  `depth` bytes, the right half is the next page of the quantum's run
  (`insert_after` with a tail), which is not a refine.
- `refine` and `open_past` never resolve past the depth: a leaf's
  resolution is capped at it, so no leaf is finer than a read needs.
- A lookup in a run binary-searches the run's tails. Today `in_run` walks
  back one entry at a time, which is fine for the rare 64-byte collision
  but not for a run of a hundred pages.

The leaf's tails bound a run's cost in RAM: a run's page costs its first
key, ~40 B for a tag pivot's, against an entry's 5 B. A leaf past
[`MAX_LEAF_BYTES`] splits as now. A run long enough to fill leaves with
tails is the signal §6 acts on.

### 3. Declared, not generated

The depth is a **number in a table**. No per-declaration code is
generated, and the engine stays one body of code shared by every type.

- The macro emits, beside each lane's `StructStorage`, a `static` of the
  depths of the lane's declarations, indexed by the declaration byte (key
  byte 16): `StructStorage::new(hash).depths(&[8, 16, 64, …])`.
  `StructStorage` holds the `&'static [u8]`, which is `const`, `Copy` and
  takes no stack.
- The store hands the slice to the lane's `PageIndex` at open. The index's
  depth for a key is `17 + depths[key[16]]`; a key shorter than 17 B, or a
  declaration past the table, falls back to `DEPTH`.
- The record slot (anchors, 16 B) has no table and keeps `DEPTH`.

This is the model the store has moved back to. Per-type code was what kept
types apart when each type was its own concurrent world. Since shards
(RFC 0067, RFC 0073) the unit of concurrency is the shard, not the type,
and code a macro emits per type costs binary size and the stack of every
statically sized task that runs it: ~6 KiB per Embassy worker at the last
measurement (RFC 0066's static task pools). The macro's work here is to
compute a number from what the types say. The engine reads the number,
and nothing is monomorphized per declaration.

### 4. What is kept, what is given up

- **Order is kept.** A page holds its records sorted by the whole key, and
  a run's pages are in key order, each named by its first key. A scan, a
  `by_*_range`, a list page are exactly as ordered as today.
- **The index's precision is given up past the depth.** A point lookup
  inside a run compares tails, a binary search over the run's pages
  rather than over quanta. A list's `_at_page` skip passes a run's pages by
  their counts as it passes any page.
- **Writes gain.** A cut past the depth is one entry with a tail: no
  refine, no leaf parted in three, no `Whole` restatement of the window,
  no page written whole because a cut gave up.

A design that drops order inside a run (pages in append order, sorted at
read) is not this RFC. Order here costs nothing the run does not already
pay, and a list's whole contract is its order. If a measurement ever shows
the sorted insert inside a run page to cost, that is its own RFC.

### 5. Folding

The depth is part of the declaration and folds into the `STRUCT_HASH` with
it, in the declaration's synthetic entry (`#pivot{i}`, the list's entry).
Whether it has to fold is an open question: the header's records say
everything a rebuild needs (a run's entries carry `RUN` and their tails),
so an index opened with another depth reads every leaf as written, and only
its later cuts follow the new depth. Folding is the conservative reading
of the hard rule: a knob that shapes what reaches disk is a schema change.
If the self-describing argument holds once it is built, unfolding it is a
smaller change than the reverse.

### 6. Later: counting, and depth in the background

Two refinements, each measured before it is built:

1. **Count the collisions.** The census already counts a lane's run pages
   (`collisions`). Per declaration, and per run length, it says where a
   depth is too shallow for its reads, and where a short run is cheap
   enough that the read pays for it.
2. **Order in the background.** The cleaner (RFC 0081 §7) already
   rewrites cold ranges whole. A long cold run is where it can resolve
   deeper, refining once, off the write path, the run's pages into leaves
   of their own, and give a read back the index's precision for data that
   no longer moves. The write path keeps the declared depth, and the
   cleaner may go past it where it costs nothing a write would see.

## Measurement

On the durable micro row (100 000/10 000), with `depth` at its default:
the pivot lane's leaves and index bytes against the 356 / ~27 KB built,
bytes written against 699 MB, and insert/update rates against 316/315.
Read-side: `by_tag` and a point read of one pivot entry against today's,
for a run of ~1, ~10 and ~100 pages. Then `depth = inf` must reproduce
today's rows exactly.

## Alternatives

- **Refine wherever a cut needs it** (as built, RFC 0082 §10). It writes the
  least, but one leaf per page on a repeated value.
- **A span written alone spares the refine** (`cut_sparing`, measured
  above). It gives fewer leaves for +25% bytes, or for 4× the bytes when it
  never refines. Dropped 2026-11-21.
- **A smaller `DEPTH` for every lane.** One number cannot fit an instant, a
  uuid and a name at once, and the record slot's 16-byte anchors need
  theirs whole.
- **A depth guessed on the write path** from how dense the keys look. That
  is the refine's guess again, made from what one round sees.
- **Prior art.**
  - MySQL's prefix indexes (`INDEX(name(10))`) are this RFC's override,
    mandatory there for `TEXT`.
  - RocksDB's fixed-length `prefix_extractor` resolves N bytes, and gives
    up total order unless asked for it (`total_order_seek`).
  - Masstree consumes keys in 8-byte slices, keys equal in a slice going
    down a layer; the default here is one slice.
  - Postgres keeps whole keys but truncates its separators to the bytes
    that part two pages (suffix truncation, PG12), with the heap TID as a
    tie-breaker, the role the anchor plays here.

## Open questions

1. Fixed-width types: default to `min(width, 8)` (as written) or to their
   whole width? A uuid's 16 B cost nothing when random, and resolving them
   whole keeps a point read exact.
2. Folding (§5): fold the depth, or rely on the records being
   self-describing?
3. A heap field's default of 8 B: count the string's terminator (as
   written), or count bytes of the value alone?
4. The fuzzy lane's posting keys are a gram, then the value's length in
   one byte: resolve them whole by the same rule (gram and length are
   short), or give them a default of their own?

[`DEPTH`]: ../crates/wavedb-storage/src/ordered/bits.rs
[`MAX_LEAF_BYTES`]: ../crates/wavedb-storage/src/ordered/index.rs
