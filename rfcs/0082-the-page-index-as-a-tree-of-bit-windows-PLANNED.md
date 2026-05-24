# RFC 0082 — The page index as a tree of bit windows

- **Status:** Planned. Opened 2026-11-20.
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

/// Entries from `first` on whose addresses count from `base_block`.
struct Group {
    first: u16,
    base_block: u64,
    shape: Shape,
}
```

**The quantum is a difference.** A key in the leaf lies at or past
`start`, so `d = bits(key, o, 128) − start₁₂₈` is not negative. `q = d >>
shift`.
- `q` past 65 535: the key is past the leaf's quanta. It belongs to the
  leaf's last entry, whose coverage runs to the next leaf's start.
- Otherwise its entry is the last one whose quantum is at or before `q`: a
  binary search over the `u32`s, as today.

So a leaf's quanta start where the leaf does, wherever that is in the
key's bits, and no carry breaks it: a leaf over `…0FFF0` to `…10010` is one
leaf with `start = …0FFF0`.

**A page's address.** An entry's group is the last group whose `first` is
at or before it; usually there is only the node's. The entry is decoded
from that group's base and shape, with a hole as today. A span its group
cannot reach starts a group, and the entries after it start another one at
the base they had. Two groups is ~24 bytes, against today's two ranges and
one more.

**Reshaping a leaf.** A difference re-bases by subtraction, so every
reshape keeps every page where it is:
- **A cut** inserts an entry at `q(right_first)`, as today. When both keys
  lie past the leaf's quanta, the right half opens a new leaf starting at
  `right_first`.
- **A page in one quantum** is refined. The page gets a leaf of its own
  starting at its first key, with the coarsest shift that tells its keys
  apart. The entries after it go to a leaf starting at the next quantum,
  each `q` less the quantum's. This is today's refine, without the 16-bit
  step: the shift can be anything from 0 to 112.
- **A leaf of 1 024 entries** splits at its middle entry `m`. The right
  leaf starts at `start + (q_m << shift)`, and its entries' `q` drop by
  `q_m`.
- **Two neighbouring leaves fold** when one shift and one start can hold
  them both, within 1 024 entries. Their groups go along, so their
  addresses need not be near.

The cap stays at today's `MAX_RANGE_ENTRIES`: a leaf restated whole takes
~5 KiB of a header.

### 5. Slots

A slot names an entry by its path: the child taken at each level, then the
entry in the leaf. With at most 128 children a level, eight levels name
2^56 leaves. A slot is `Copy`, `Eq`, `Hash`, `Ord`, and its order is the
key order. Like today's, it is valid until the index changes. `next` and
`prev` walk the path.

Callers that compare `at.range` (`merge_runs.rs`, `regroup.rs`,
`regroup_merge.rs`) ask `same_leaf` instead.

### 6. On disk

The records stay what RFC 0078 §6 made them, one level down: a header names
**leaves**, by their first key.
- `Whole`: the leaf's first key in full, its shift, its groups, and its
  entries.
- `Entries`: some entries of a leaf whose shift and groups have not changed
  since its last `Whole`, by quantum, each with its group's base and shape.
- `Gone`: no leaf starts there any more.

A reopen gathers the leaves as today (`Rebuild`), sorts them by first key,
and builds the inner nodes bottom up: runs of up to 128 leaves that 16 bits
can tell apart, then nodes over those, up to the root. Restating (the
spare room of a header, `restate.rs`) goes a leaf at a time, as it went a
range at a time.

No format version changes. Nothing written before this RFC is read after
it.

### 7. What it costs

| | today | here |
|---|---|---|
| a range or leaf, beside its entries | ~200 B, 3–4 allocations | 16 B node + ~80 B leaf, 4 allocations |
| an inner node | — | 16 B in its parent + its children's block |
| a span out of its page's reach | a range cut in three | two groups, ~24 B |
| a stream across a carry | a range opened | nothing |
| lookup | binary search over every range, then the entries | a count over ≤ 128 prefixes a level, then the entries |
| the round's clone | every range | every leaf (fewer, larger) |

Leaves are a thousandth of the pages. A store of 1 M pages holds ~1 000
leaves and ~10 inner nodes, where the same data under spans holds tens of
thousands of ranges.

## Phases

1. **`tools`.** `ThinSlice<T, H>`, then `ThinEither<A, B>`, each with its
   tests and a Valgrind run.
2. **Keys.** `bits` at any offset, the 128-bit difference, the comparison
   of skipped bits: in `ordered/key.rs`, against a model over byte strings.
3. **The leaf.** Quantum by difference, groups, cut, refine, split, fold:
   the same model tests `ordered/mod.rs` runs today, every key looked up
   again after every change.
4. **The tree.** Nodes, the descent, slots, bulk build, split and merge of
   inner nodes. `PageIndex` keeps its API, so the store's code changes
   only where it read `Slot::range`.
5. **Records.** Leaves in the headers, `Rebuild`, restate; the durability
   tests reopening a store whose index has many leaves and groups.
6. **Measured.** The durable update bench, its probe (ranges, leaves,
   groups, the round's clone), against RFC 0081's numbers.

## Alternatives

- **Gray code for the quanta.** Its highest differing bit between two keys
  is the binary one's, so its prefixes split the keys where binary ones do,
  and it loses the order a range scan needs.
- **A difference at every level, without bit windows.** A start per inner
  node, accumulated down the path. Correct, but every level needs 128-bit
  arithmetic and a start beside each child, and the windows above the
  leaves have 58 bits, which a carry rarely exhausts.
- **A B+-tree with whole keys as separators.** Exact and plain, but a
  separator is a key, up to tens of bytes, which is the prefix cost this
  RFC removes.
- **An `enum` node in `wavedb-storage`.** 24 bytes, no `unsafe`; the union
  in `tools` gives 16.
- **`unsafe` in `wavedb-storage` for the union.** Rejected: `tools` is the
  one crate allowed it, and the union is generic.

## Open questions

1. A leaf's cap: 1 024 keeps a `Whole` record at ~5 KiB. A larger one needs
   finer records first.
2. A list lane's counts: `u8` per page, saturating, as today. RFC 0078 §7
   says a counted page splits at 255 and the code does not. A `u16` per
   page and sums per node are for later.
3. The round's clone (`plan_slot`): this RFC makes it smaller. Planning the
   round, reserving once and applying without a clone is the next step.
