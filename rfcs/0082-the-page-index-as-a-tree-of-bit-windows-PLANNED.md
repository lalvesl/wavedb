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
   bits after its prefix (RFC 0081 §3a). A stream whose keys cross a carry
   (`…0FFFF` to `…10000`) leaves its prefix, and a new range opens there.
   The same happens wherever a range's keys straddle a power of two: their
   shared prefix is short and 16 bits after it cannot tell the pages apart.

And one cost of its own: **every range holds its prefix whole**, as a
`Box<[u8]>`. Neighbouring ranges of one collection repeat the same bytes
(0081 question 8).

## Design

### 1. Keys as bits

A key is a string of bits, padded with zeros past its end, which is the
order the index has always used (`key::cmp_padded`). Two keys equal when
padded are one key to the index.

`bits(key, at, n)` is the `n` bits of the key starting at bit `at`, as an
unsigned number. `n` is at most 64 for a window and 128 for a leaf's start.

### 2. Nodes

Both kinds are 16 bytes on x86-64: one pointer word, one `u64`.

**The pointer word.** User-space addresses have 47 bits on x86-64 (56 with
five-level paging). The top byte is free, as `tools::TaggedBox` already
uses it. Every allocation the index points at is aligned to 8, so the 3
low bits are free too. A node therefore has 75 bits beside its pointer:
- 8 in the top byte;
- 3 in the low bits;
- 64 in the data word.

**An inner node:**

| field | bits | meaning |
|---|---|---|
| `kind` | 1 | what its children are: inner nodes or leaves |
| `prefix` | 58 | its own value in its parent's window |
| `skip` | 7 | bits its keys share after its parent's window starts (§3) |
| `cons` | 6 | its children's window: how many bits |
| spare | 3 | |

Its pointer is to one allocation: `[header][child; n]`, the children
sorted by `prefix`. The header holds the skipped bits (§3).

**A leaf node:**

| field | bits | meaning |
|---|---|---|
| `prefix` | 16 | its own value in its parent's window |
| `skip` | 7 | as an inner node's |
| `base_block` | 43 | its first group's base (2^43 blocks of 4 KiB) |
| `shape` | 6 | its first group's address and size fields |
| spare | 3 | |

Its pointer is to the leaf (§4).

**A node's children are all of one kind.** The parent's `kind` says which,
and so says how wide their `prefix` is: 58 bits for inner nodes, 16 for
leaves. A parent's `cons` is never wider than its children's `prefix`.

Off x86-64 the pointer has no spare byte (on AArch64 the top byte belongs
to MTE where it is on), and a node is 24 bytes. Nothing else changes.

**Where `unsafe` lives.** An inner node's pointer is one of two types,
chosen by its `kind`. A Rust `enum` of two variants that each hold a
pointer and a `u64` has no niche left for its tag, so it takes 24 bytes.
The union is a `tools` type, safe to use, and `wavedb-storage` keeps
`#![forbid(unsafe_code)]`:
- `tools::ThinSlice<T, H>`: the slice gains a header value `H` in its
  block, beside its length. `ThinSlice<T>` is `ThinSlice<T, ()>`.
- `tools::ThinEither<A, B>`: one word holding either an `A` or a `B`,
  both owning pointers aligned to at least 8. The side is a low bit; a `u8`
  tag rides the top byte, and the two other low bits are spare. Borrowing
  a side yields a guard that derefs to it. The mutable guard writes the
  pointer back when dropped, since a slice that grows may move.

### 3. Windows and skips

Every node `N` reads its children through a window: `cons` bits of the key
starting at bit `o(N)`.
- The root's `o` is its `skip`.
- A child's `o` is its parent's `o` plus its own `skip`.

**A child's `prefix`** is its subtree's first key, read in its parent's
window. The children of a node are sorted by it, strictly increasing: two
children with one value in the window are one child.

**The skip.** Every key under a child shares the bits from its parent's
`o` to its own `o`. They are the bits a descent does not consider at this
step. The child's header keeps them, up to 127 bits (a longer run is a
chain of nodes with one child each). The descent does not need them for a
key that is in the subtree. It needs them for one that is not.

**Routing a key.** A descent carries the key and keeps, at every level, the
child before the one it takes: the subtree just before its path.

1. **At a node, the skipped bits.** The key's bits from the parent's `o` to
   the node's `o` are compared with the node's.
   - Equal: go on.
   - The key's are greater: the key lies past every key in the subtree.
     Its entry is the subtree's last.
   - The key's are less: it lies before the subtree. Its entry is the last
     one of the subtree before the path, and if there is none, the key is
     before every page: uncovered.
2. **The window.** `w = bits(key, o, cons)`. The child is the last one
   whose `prefix ≤ w`: a branchless count over at most 128 prefixes, which
   the compiler vectorizes.
   - No child: the key is before the subtree (as above).
   - `prefix < w`: the key is past the child's every key: its subtree's
     last entry.
   - `prefix = w`: descend.
3. **At a leaf,** the quantum (§4).

This is a floor search, and it is exact. A key whose window value is
strictly between two children's lies after the first child's keys and
before the second's. One whose value equals a child's is decided by the
bits after, which the child's skip and its own children decide.

**Choosing a window.** A node's `o` is where its children's first keys
first differ. `cons` is the fewest bits from `o` that tell them all apart,
at most 58 above inner nodes and 16 above leaves. Children that 16 bits
cannot tell apart go under an inner node of their own.

Nodes hold 32 to 128 children. A node past 128 splits in two. A node under
32 merges with a neighbour, or takes some of its children. Adding a child
before a node's first or after its last can move its `o`; the node then
reads its children's prefixes again. Those come from their first keys,
which a descent carries.

### 4. Leaves

```rust
struct Leaf<M> {
    /// The leaf's first key: the bits after its parent's window's start,
    /// skipped and then 128 more. Every key in it shares the skipped ones.
    start: [u8; 32],
    /// Quantization: `q = (bits(key, o, 128) − start₁₂₈) >> shift`.
    shift: u8,
    /// Groups after the first (that one is in the node), by first entry.
    groups: Vec<Group>,
    /// One per page, by quantum: `q << 16 | address << size_bits | size`.
    pages: Vec<u32>,
    meta: Vec<M>,
    counts: Option<Vec<u8>>,
}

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
