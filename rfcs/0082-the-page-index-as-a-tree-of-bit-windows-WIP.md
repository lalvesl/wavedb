# RFC 0082 — The page index as a tree of bit windows

- **Status:** WIP. Opened 2026-11-20; phases 1–5 built 2026-11-20, phase 6
  (measured) open.
- **Revises:** [0078](0078-ordered-lanes-over-a-quantized-page-index-WIP.md)
  §3–§4 (the index in RAM; splitting, and new sub-headers), §6 (the records
  a header carries) and §7 (a page's count),
  [0081](0081-commit-blocks-slices-and-the-cleaner-PLANNED.md) §3a (the
  sub-header in bits); answers 0081's open questions 8 (how a range's prefix
  is held) and 10 (a span its range cannot name).
- **Keeps:** a page boundary is a quantum boundary; holes; one read per
  point lookup outside a collision; the index rebuilt from the headers at
  every open, nothing replayed.
- **Crates:** `tools` (the building blocks), `wavedb-storage`
- **Code (today):** `ordered/` (`index.rs`, `head.rs`, `reshape.rs`,
  `fold.rs`, `journal.rs`, `persist.rs`, `access.rs`), `plan.rs`,
  `partial.rs`, `cut.rs`, `regroup.rs`, `restate.rs`, `pages.rs`

## Summary

A lane's page index stops being a sorted list of ranges and becomes a
radix tree whose nodes are **16 bytes**.

- **An inner node** reads a **window** of the key: the `cons` bits right
  after its parent's. Its children are the values present there. No bit is
  skipped, so no bit has to be kept to check one.
- **A leaf** is one allocation holding the entries of up to 1 024 pages. A
  key's quantum there is a **difference** from the leaf's start, so no
  quantum boundary depends on where a carry falls. The leaf keeps only the
  bits of its start that its path does not already say: its **residue**.
- **An entry** is one word of 40 bits (48 in a list's lane): the quantum,
  three flags, the page's address and size, and in a list its count. The
  meta byte and the count byte fold into it, and the address gains the bits
  they wasted: a group reaches 256 MiB of file, where a range reaches 16.
- **A leaf holds groups:** runs of entries with a base of their own. A span
  written far from its page no longer cuts its range in three.
- **Keys the index cannot tell apart collide.** Past a depth of 64 bytes, a
  quantum may hold several pages, flagged as a **run**, in key order. A cut
  never fails, and the tree never grows deeper than that depth.

Only leaves are written to the headers. The inner nodes are rebuilt from the
leaves' starts when the index is.

## Motivation

**Durable updates regressed.** RFC 0081 brought them from 116 a second to
41.
- `plan.rs` clones the slot's whole index every round (`plan_slot`).
- The update bench's index holds ~25 000 ranges. Each one is a `SubHeader`,
  a boxed prefix and three vectors: ~200 bytes and 3–4 allocations.

The clone makes the count expensive; the count is what this RFC removes.
Ranges multiply for three reasons:

1. **A span cannot be named from its page's range.** A span (RFC 0081 §3,
   `partial.rs`) is written in the newest window, at the active file's end.
   Its page lies wherever it was written. With 12 address bits the range
   reaches 16 MiB from its base; past that, `SubHeader::encode` refuses the
   span and `isolate` gives it a range of its own, cutting the range in
   three. Under updates spread over the keys, ranges multiply with the
   spans. The regroup moves them back together on idle time, and under a
   steady load it does not keep up.
2. **A prefix of bits breaks at every carry.** A range's quanta are the 16
   bits after its prefix (RFC 0081 §3a). A stream crossing a carry
   (`…0FFFF` to `…10000`) leaves its prefix and opens a range. So does any
   range whose keys straddle a power of two: their shared prefix is short,
   and 16 bits after it cannot tell the pages apart.
3. **Every range holds its prefix whole,** a `Box<[u8]>`. Neighbouring
   ranges of one collection repeat the same bytes (0081 question 8).

And a page that cannot be cut, because its keys share a quantum at every
depth (`CutOutcome::Inseparable`, `cut.rs`), grows past its target without
bound.

## Design

### 1. Keys as bits

A key is a string of bits, padded with zeros past its end: the order the
index has always used (`key::cmp_padded`). Two keys equal when padded are
one key to the index.

`bits(key, at, n)` is the `n` bits of the key from bit `at`, as an unsigned
number: up to 58 for a window, 112 for a residue.

### 2. The tree

**Inner nodes** form the top, **leaves** the bottom. Each node reads its
children through a window, `cons` bits starting at its `o`:
- the root's `o` is 0;
- a child's `o` is its parent's `o` plus its parent's `cons`.

The windows are contiguous: every bit of a key down to a leaf is read by
exactly one node on its path. This is a radix tree with digits of any width
up to 58 bits. A node holds only the values present, at most 128 of them.

**An inner child holds the keys of one value.** Its `prefix` is that value
of its parent's window, and every key under it has it. The children are
sorted by `prefix`, strictly.

**A leaf child holds keys of one value too,** and starts anywhere within
it: several leaves may share a `prefix`, sorted by their residues (§4).

**A node's children are all of one kind:** inner nodes, or leaves. Above
leaves, `cons` is at most 16, the width of a leaf's `prefix`.

**Routing a key.** A descent carries the key, and at every level the child
before the one it takes — the subtree just before its path.

1. At an inner node, `w = bits(key, o, cons)`, and the child is the last
   one whose `prefix ≤ w`: a branchless count over at most 128 prefixes,
   which the compiler vectorizes.
   - No such child: the key lies before the node's keys. Its entry is the
     last one of the subtree before the path, or none at all (uncovered).
   - `prefix < w` above inner nodes: the key lies past every key of the
     child. Its entry is the child's last.
   - `prefix = w`: descend.
2. Above leaves, the leaf is the last one whose start is at or before the
   key (§4); none is as above.
3. In the leaf, the quantum (§4).

The floor is exact. A key's bits are each compared, in order, once.

**Shapes.** A node past 128 children splits in two; one under 32 merges with
a neighbour or takes some of its children. A chain of nodes with one child
each is what long shared bytes cost: 58 bits a level, at most 9 levels to
the 64-byte depth (§6).

### 3. Nodes

Both kinds are 16 bytes on x86-64: one pointer word, one `u64`.

**The pointer word.** User-space addresses have 47 bits on x86-64 (56 with
five-level paging). The top byte is free, as `tools::TaggedBox` already uses
it. Every block the index points at is aligned to 8, so the 3 low bits are
free too.

```rust
/// 16 B. Pointer: the children, inner (left) or leaves (right).
/// Word: `prefix` 58 | `cons` 6.
struct Inner {
    children: ThinEither<ThinSlice<Inner>, ThinSlice<LeafNode>>,
    word: u64,
}

/// 16 B. Pointer: the leaf's block.
/// Word: `prefix` 16 | `width` 7 | residue inline 41, when it fits.
struct LeafNode {
    block: ThinSlice<u8, LeafHead>,
    word: u64,
}
```

The root is always an inner node, so a lookup starts the same way in every
index: one leaf is a root with one child.

Off x86-64 the pointer has no spare byte (on AArch64 the top byte belongs to
MTE where it is on), and a node is 24 bytes. Nothing else changes.

**Where `unsafe` lives.** An inner node's pointer is one of two types. A Rust
`enum` of two variants that each hold a pointer and a `u64` has no niche
left for its tag, so it takes 24 bytes. The union is a `tools` type, safe to
use, and `wavedb-storage` keeps `#![forbid(unsafe_code)]`:
- `tools::ThinSlice<T, H>`: the slice gains a header value `H` in its block,
  beside its length, and `resize(len, fill)` reallocates it exactly.
  `ThinSlice<T>` is `ThinSlice<T, ()>`.
- `tools::ThinEither<A, B>`: one word holding either an `A` or a `B`, both
  owning pointers aligned to at least 8 (`unsafe trait Thin`, for `Box<T>`
  and `ThinSlice<T, H>`). The side is a low bit, and a `u8` tag rides the
  top byte. Borrowing a side yields a guard that derefs to it; the mutable
  guard writes the pointer back when dropped, since a block that grows may
  move.

### 4. Leaves

**The start.** A leaf starts at a key. Its path says the start's bits down
to its parent's window, and its `prefix` says the window's. The leaf keeps
the rest, down to its resolution: the **residue**, `width` bits (0 to 112)
after the parent's window. It lives in the node's word when it fits in 41
bits, else at the head of the block.

**The quantum is a difference.** For a key whose window value is the leaf's
`prefix`:

```
d = bits(key, o + cons, width) − residue
d < 0       → the key lies before the leaf: the previous leaf's last entry
d > 0xFFFF  → past the leaf's quanta: its last entry
otherwise   → q = d, the last entry whose quantum is at or before it
```

A quantum is one unit at the bit `o + cons + width`; a leaf spans 65 536 of
them from its start. Its quanta start where the leaf does, so no carry in
the residue breaks it: a leaf over `…0FFF0` to `…10010` is one leaf. The
leaves sharing a `prefix` are told apart by the same comparison, the last
one with `d ≥ 0`.

**A leaf never crosses its parent's window value.** A leaf reaching the end
of its value splits there; the halves each keep their full resolution, so a
carry costs one split, not a range at every power of two.

**The block,** one allocation:

```
[residue: ⌈width/8⌉ B, when not inline][groups: 10 B each][entries: 5 or 6 B each]
```

```rust
/// In the block's header, beside its length.
struct LeafHead {
    entries: u16,
    groups: u8,
    /// 5, or 6 in a list's lane.
    entry_bytes: u8,
}
```

**An entry** is one word read from its bytes (`u64::from_le_bytes` over a
copy, safe code):

| lane | bytes | layout |
|---|---|---|
| any | 5 | `q` 16 · flags 3 · address and size 21 |
| a list's | 6 | `q` 16 · flags 3 · count 12 · address and size 17 |

- **Flags:** `PENDING` and `EVICTED`, the store's (today's meta byte, which
  used two bits of eight), and `RUN` (§6). The `meta` column and its
  generic `M` go.
- **Count:** up to 4 095 a page, which a page of 32 KiB of small entries
  stays under. RFC 0078 §7's 255 meant a saturated page was read; this one
  rarely saturates.
- **Address and size:** split by the group's shape, as today. A disk lane's
  default becomes 16 address bits and 5 size bits: a window of 256 MiB of
  4 KiB blocks, against today's 16 MiB. A list's lane, with 17 bits, keeps
  today's reach: 12 and 5.

With `q` in the high bits, the binary search compares the masked words
directly. An insert in the middle is one `resize` and one `copy_within`.

**A group** is a run of entries whose addresses count from a base of their
own: `first` (u16, the run's first entry), then `base_block` (43 bits) and
the shape (21: address bits 5, address factor 8, size factor 8) in one
`u64`. Every leaf has at least one. An entry's group is the last whose
`first` is at or before it. A span its group cannot reach starts a group,
and the entries after it start another one at the base they had: ~20 bytes,
where today it is two ranges more.

**A leaf costs** 16 bytes in its parent, 8 of block header, 4 of
`LeafHead`, 10 per group: ~40 bytes and one allocation, against ~200 and
3–4 for a range.

### 5. Reshaping a leaf

A difference re-bases by subtraction, so no reshape moves a page:
- **A cut** inserts an entry at `q(right_first)`. Past the leaf's quanta,
  the right half opens a leaf starting at `right_first`.
- **A page in one quantum** is refined: it gets a leaf of its own starting
  at its first key, with the least `width` that tells its keys apart — any
  width, not steps of 16 — and the entries after it go to a leaf starting
  at the next quantum, each `q` less that quantum.
- **A leaf of 1 024 entries** splits at its middle entry `m`: the right leaf
  starts at `start + q_m`, its entries' `q` less `q_m`.
- **Two neighbouring leaves fold** when one width and one start hold them
  both within 1 024 entries. Their groups go along, so their addresses need
  not be near.

The cap stays `MAX_RANGE_ENTRIES`: a leaf restated whole takes ~5 KiB of a
header.

### 6. Collisions

The index resolves keys down to **64 bytes**. A leaf whose `o + cons +
width` would pass bit 512 does not refine; two keys in one quantum there
**collide**.

A page over target whose keys collide is cut anyway. The right half's entry
takes the **same `q`**, flagged `RUN`: the quantum's pages are consecutive
entries, in key order, disjoint. `q` repeats in every entry of the run, so
the column stays sorted for the binary search; `RUN` makes the run explicit
to a lookup and to the records.

| | in a run |
|---|---|
| scan | unchanged: the pages are in order |
| a key past the run's last | the run's last page, where the search lands: the hot one. Full, it is cut, and the run gains an entry |
| a key in the middle | the index cannot tell which page: a binary search over the run's pages by their first keys, log₂ k reads, most in the page cache |
| count | each page's own |

So `CutOutcome::Inseparable` goes, but for keys equal when padded, which are
one key. `find` answers `Found::Run { first, last }` for a quantum of more
than one page, and the readers that search a page for a key (`lane_read`,
`get`) probe the run's.

Only keys that collide pay, and they pay in reads, not RAM: the tree never
grows past 9 inner levels.

### 7. Slots

A slot names an entry by its path: the child taken at each level, then the
entry in the leaf. A slot is `Copy`, `Eq`, `Hash`, `Ord`, its order the key
order, and like today's valid until the index changes. `next` and `prev`
walk the path. Callers that compare `at.range` (`merge_runs.rs`,
`regroup.rs`, `regroup_merge.rs`) ask `same_leaf` instead.

### 8. On disk

A header names **leaves**, by their start: the key, trailing zero bytes
trimmed.
- `Whole`: the start, the width, the groups and the entries.
- `Entries`: some entries of a leaf whose width and groups have not changed
  since its last `Whole`, each named by its quantum and its place in the
  quantum's run, with its group restated.
- `Gone`: no leaf starts there any more.

A reopen gathers the leaves as today (`Rebuild`), sorts them by start, and
builds the tree bottom up: leaves under a parent while 16 bits tell their
values apart, then inner levels up to the root. Restating (`restate.rs`)
goes a leaf at a time. No format version changes; nothing written before
this RFC is read after it.

### 9. What it costs

| | today | here |
|---|---|---|
| a range or leaf, beside its entries | ~200 B, 3–4 allocations | ~40 B, 1 allocation |
| an entry | 4 B + meta 1 (+ count 1), three columns | 5 B (6), one column |
| an entry's reach from its base | 16 MiB | 256 MiB |
| a span out of reach | a range cut in three | two groups, ~20 B |
| a stream across a carry | a range opened | a leaf split |
| a page of colliding keys | grows without bound | cut, as a run |
| lookup | binary search over every range, then the entries | ≤ 128-wide count a level, then the entries |

A store of 1 M pages holds ~1 000 leaves and a handful of inner nodes, where
the same data under spans holds tens of thousands of ranges. The round's
clone is still there, smaller in proportion.

### 10. As built

The design above held where it met the store; where it did not, the code
took these choices (2026-11-20).

- **A leaf's word is `prefix` 16 · `width` 10 · residue 38.** The width
  reaches 512 bits, so a node over leaves can always hold a leaf whatever
  its depth: when no window can tell its leaves apart, they stay under one
  node, their residues in their blocks. The 41-bit inline residue becomes
  38.
- **A run's later pages keep their first keys,** whole, at the end of the
  leaf's block. The store names a page by a key — its coverage, the clip
  of a page to its entry, a round's staging — and a run's pages share a
  quantum, so a quantum cannot name them. With their keys, a lookup in a
  run is exact: no `Found::Run`, no page read, and the readers are
  unchanged. A run forms where the two keys of a cut share 64 bytes, or in
  a quantum that already holds a run. It costs its keys' bytes in RAM, only
  for keys that collide.
- **A group's shape records its size bits,** 5, not its address bits: the
  address takes what the layout's field leaves, 16 bits in a plain lane and
  12 in a list's, so one seed serves both.
- **The tree's shape is what a build makes of its leaves.** A node at
  offset `o` reads the widest window under which no leaf's entries straddle
  two values (a leaf's *reach*: the bits its entries' starts share) and
  which parts its leaves in at most 128; where they are at most 128 and
  their residues fit their words, it holds them itself. A new leaf goes
  where its start says; a node it overfills, or whose window its reach
  cannot meet, is rebuilt with its subtree. A removal drops the nodes it
  empties and merges nothing: the next rebuild of that subtree, or the
  next open, restores the build's shape. A path crosses at most 16 inner
  levels.
- **A leaf's start is exact; its resolution is its own.** The residue
  holds the start to its last set bit, and the head of its block the
  resolution (`bits`): a quantum is one unit at that bit, counted from the
  start, so a leaf may start at any key and still have quanta as coarse
  as its pages want. Tying the two made a leaf opened at a key of a dense
  stream (an `Id`'s instant, neighbours 1 apart) resolve 64 bits, and gave
  each page a leaf.
- **A cut past its leaf's quanta** opens a leaf at the right page's first
  key, its resolution 6 bits (`SPREAD`) below where the page's span — its
  last key less its first, `difference_bit` — begins: the page spans at
  most 64 of the 65 536 quanta, so ~1 000 pages like it fill the leaf.
  *2026-12-04.* The leaf resolves from the coarser of that span and
  `parted`, the first bit where the cut's two keys differ (`span.min(parted)
  + SPREAD`): a carry parts the two keys high where the span, a
  subtraction, begins low. Measured on ids shaped like `key_nanos`'
  (bursts of 100 a millisecond, 1 KiB records, `tests/bursty_leaves.rs`)
  it changes little: 558 pages in 206 leaves, 13 926 index bytes, against
  556 in 208 and 14 295 — and 175 refines against 174, no run cut either
  way; uniform and sequential keys are untouched. It covers only the
  carry case: of the 71 leaves cuts opened, 12 resolved at 63 bits or
  finer. The one-entry leaves come from the **refine** below.
- **A refine gives the leaf finer quanta, not the page a leaf.** A page in
  one quantum moves, with the entries around it, to a leaf
  `REFINE_SPREAD` (1) bits below where its span begins (16 finer at most;
  *2026-12-04*, it was `SPREAD`, 6): as many entries either
  way, runs whole, as the finer quanta still reach — the whole leaf, when
  they reach it — their `q` re-based and shifted, the entries before and
  after keeping their leaves. A page cut down from a long one (a first
  settle's) so refines its leaf once, not each piece; a cut of the two keys
  still in one quantum then falls on the boundary nearest it. Keys a burst
  wrote in one instant's sub-ms digits are the case it serves worst: a cut
  among them takes a leaf as fine as they are: at 6 the page was 64
  quanta, and the leaf reached little beyond its burst, so each burst took
  leaves of its own. Swept 2026-12-04 over four streams (pages / leaves /
  index bytes a page / refines; no run cut in any):

  | spread | bursty 100×120, 1 KiB | bursts of 600, small | uniform | sequential |
  |---|---|---|---|---|
  | 6 (was) | 558 / 206 / 25 / 175 | 342 / 181 / 37 / 133 | 654 / 2 / 5 / 0 | 638 / 9 / 6 / 10 |
  | 4 | 564 / 199 / 24 / 173 | 383 / 97 / 20 / 81 | 654 / 2 / 5 / 0 | 699 / 2 / 5 / 5 |
  | 3 | 667 / 178 / 19 / 172 | 399 / 68 / 15 / 54 | 654 / 2 / 5 / 0 | 733 / 8 / 6 / 10 |
  | 2 | 692 / 206 / 21 / 250 | 396 / 41 / 11 / 35 | 654 / 2 / 5 / 0 | 750 / 1 / 5 / 5 |
  | **1** | 715 / 155 / 17 / 290 | 393 / 36 / 10 / 43 | 654 / 2 / 5 / 0 | 750 / 1 / 5 / 6 |
  | 0 | 714 / 162 / 17 / 343 | 396 / 36 / 10 / 66 | 654 / 2 / 5 / 0 | 750 / 1 / 5 / 8 |

  1 gives the fewest leaves, no more refines than 6 on uniform or
  sequential keys, and 0 gains nothing over it. The write path's time
  (filling and settling each stream) did not move with it, within a
  second of 9 to 16. Bursts of 100 of 1 KiB records still take ~5 pages a
  leaf: a burst's pages crowd one quantum whichever the resolution, and a
  leaf of 65 536 quanta reaches only a few bursts. The cost is pages: cuts
  fall on coarser quantum boundaries, so the bursty stream writes 715
  pages for 558 and the sequential one 750 for 638 — less full, to be
  weighed in a bench.
- **A lookup reads 64 bits at a time.** Whether a leaf starts by a key,
  and in which of its quanta the key lies, compares the key's bits with
  the residue's, or subtracts them, 64 at a time, copying neither
  (`cmp_bits`, `quanta_of`). Exact starts made a record slot's residues
  ~112 bits, and building each as a 64-byte number per step of the search
  cost a cold read a quarter of its rate.
- **Records name a leaf's resolution absolutely** (`bits`, from the key's
  first bit), since the tree above it is rebuilt: `Whole` is the start,
  `bits`, whether it counts, its groups, its entries' words and its runs'
  keys; `Entries` restates the leaf's groups and each entry by quantum,
  place in its run, group and word. A cut inside a group is an `Entries`
  record; anything that moves a run's places, or the groups, is `Whole`.
- **`ThinEither` changes a side through `with_mut`,** a closure, not a
  guard: a guard the caller could forget would leave the either on a freed
  block. Its two slices are read and changed in place through `slices` /
  `slices_mut`, which cannot move the block.
- **A `Whole` record packs its entries** in 5 bytes each (6 in a list's
  lane), as the leaf holds them, and a leaf is split past 12 KiB of block
  (`MAX_LEAF_BYTES`) as past 1 024 entries, so a run's keys cannot grow a
  record past what a header holds. A leaf splits inside a run too (RFC 0088):
  the right half begins at a later page of the run, its first key the leaf's
  first tail.
- **The store counts groups where it counted ranges**: the census reports
  `leaves`, `groups` and `collisions`, and the regroup (RFC 0081 §3)
  gathers runs of small groups, which merge once their pages lie side by
  side. Its tests write a list's lane, whose groups reach 16 MiB: a plain
  lane's reach out of 256 MiB takes more than a test writes.
- **Two leaves do not fold yet.** A refine or a split leaves leaves a fold
  could join; at ~40 bytes a leaf, they cost little next to a range, and the
  measurements will say whether a fold earns its code.

### 11. Next: a node's word is all prefix

Built 2026-11-24 (`b69e9508`), not yet measured. The benches of 2026-11-22 (`3a395f6`
against `ee0fedc`, A/B on one host) measured `read_cold` 12–16% slower,
the time in the leaves' `partition_point`: a probe compares a leaf's
`prefix`, and on a tie its residue (`starts_by` → `read_residue` →
`cmp_bits`).

The tree's shape on the micro rows (2026-11-24) says why. A node over
leaves reads the window its leaves' reach allows (`fit`, the least reach
less `o`), and that is 0 bits for almost every one: 38 of the record
lane's 39 such nodes (relaxed, 822 leaves) and all 54 of the pivot
lane's (durable, 367 leaves). Every sibling's prefix is then 0, 91–98%
of the leaves tie with a sibling, up to 305 under one node, and their
residues are 65–128 bits wide, in the block: each probe is a pointer
chase. A wider window would not help, since the reach caps it, not
`LEAF_CONS`.

So a leaf's word holds its start's first 64 bits read from its node's
offset `o`, zero-padded: a key to compare, whatever the window. The
window value the descent needs is its first `cons` bits.

The rule: a node's word, in its parent's array, holds only what every
probe of it reads. What is read only once a probe has decided to look
closer goes into the block that this read reaches anyway.

| Datum | Read when | That read touches the block anyway? |
|---|---|---|
| a leaf's residue and its width | its word ties (`starts_by`), and in the leaf a lookup ends in (`quanta`) | yes: a tie reads the residue there, and the last leaf's `search` reads its entries |
| an inner node's `cons` | descending to its children | yes: the children's prefixes are in their block, beside its `len` |

```text
leaf  (16 B in its parent):  [ pointer 8 B ][ start's bits o..o+64 ]
      block:  [len | LeafHead { entries, groups, entry_bytes, bits, width }]
              [residue][groups][entries][tails]
inner (16 B in its parent):  [ pointer 8 B ][ prefix 64 ]
      children's block:      [len | cons][children…]
```

- `starts_by` compares the word with the key's 64 bits at `o`: only a tie
  (starts sharing 64 bits past `o`: a run, or keys a burst wrote in one
  instant) reads the residue. The residue stays whole in the block, from
  `base`, so the quanta, a leaf's place and its records are unchanged.
- `LEAF_CONS` and `INNER_CONS` go to 64. `width` (0 to `DEPTH`: ten bits)
  joins the `LeafHead`, and the residue is always in the block: the inline
  residue goes. `cons` (0 to 64, a `u8`) is the head (`H`) of the
  children's `ThinSlice`.
- With 64 bits a level, a path root → inner → leaf reads 128 bits by
  windows, a pivot's whole `Id`; the tree is shallower.
- The same code on every target: no pointer tag (RFC 0084 is where the tag
  is for). Records name a leaf by its start, so nothing on disk changes.

Measured before it was built: the tree's depths, the residues' widths and
how many leaves share their prefix with a sibling, per lane (the numbers
above). To measure now: the same ties on `b69e9508`, `read_cold` A/B
against `3a395f6` and `ee0fedc`, and the census' `index_bytes`.

## Phases

1. **`tools`.** `ThinSlice<T, H>` and `resize`, then `ThinEither<A, B>`,
   each with its tests and a Valgrind run.
2. **Keys.** `bits` at any offset, the residue difference: in
   `ordered/key.rs`, against a model over byte strings.
3. **The leaf.** Entries as words, groups, the difference, cut, refine,
   split, fold, runs: the model tests of `ordered/mod.rs`, every key looked
   up again after every change.
4. **The tree.** Nodes, the descent, slots, bulk build, split and merge.
   `PageIndex` keeps its API but `meta` (now flags) and `Found::Run`; the
   store changes where it read `Slot::range` or searched a page.
5. **Records.** Leaves in the headers, `Rebuild`, restate; durability tests
   reopening a store whose index has many leaves, groups and runs.
6. **Measured.** The durable update bench and its probe (leaves, groups,
   runs, the round's clone), against RFC 0081's numbers.
7. **Words all prefix** (§11): measured before and after.

## Alternatives

- **Skipping bits** (a Patricia tree's path compression). A node would read
  its window deeper than its parent's end, the bits between shared by its
  keys. A key that differs there must still be routed, so the bits have to
  be kept and compared; ignored and not kept, a key lands in a page beside
  keys it does not neighbour, scans come out of order, and once the window
  moves the key is found nowhere. Kept, they cost the bytes this RFC
  removes. The 64-byte depth and the runs bound what contiguous windows
  cost instead.
- **A difference at every level.** A start beside each child and 128-bit
  arithmetic a level, where windows of 58 bits rarely meet a carry.
- **Gray code for the quanta.** Its highest differing bit between two keys
  is the binary one's, so its prefixes split the keys where binary ones do,
  and it loses the order a range scan needs.
- **A B+-tree with whole keys as separators.** Exact and plain, but a
  separator is a key, up to tens of bytes: the prefix cost again.
- **Pushing every colliding key at the run's end.** Right while the keys
  come in order (a stream, a growing field), which is the run's fast path
  above. Out of order, the run's pages would overlap: a scan would merge
  them and a removal would need a tombstone.
- **The run marked by a repeated `q` alone,** with no flag: it costs no bit,
  but a lookup must look at its neighbours to know it is in a run.
- **`unsafe` in `wavedb-storage` for the union.** `tools` is the one crate
  allowed it, and the union is generic.

## Open questions

1. A leaf's cap: 1 024 keeps a `Whole` at ~5 KiB. A larger one needs finer
   records first.
2. Sums of counts per node, for a list's skip without walking every leaf.
   The inner node has no room for one; the leaf node's spare bits have.
3. The round's clone (`plan_slot`): this RFC shrinks it. Planning the round,
   reserving once and applying without a clone is the next step.
4. The depth: 64 bytes covers a chain's 17-byte prefix and 47 bytes of
   field. Whether a lane should choose its own.
5. A run's `q` repeats in every entry, 16 bits that say nothing past the
   first. They could widen a run entry's address and size, if the binary
   search stopped at a run's first entry and walked the run by its `RUN`
   flags. Left for after the measurements.
