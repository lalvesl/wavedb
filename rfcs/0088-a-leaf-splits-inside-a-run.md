# RFC 0088 — A leaf splits inside a run

- **Status:** Implemented (opened 2026-11-28; built 2026-11-28)
- **Builds on:** [RFC 0082] (the page index as a tree of bit windows: runs
  of keys colliding past [`DEPTH`], their tails, leaves of one block,
  groups of entries)
- **Crates:** `wavedb-storage`
- **Code (target):** `crates/wavedb-storage/src/ordered/reshape/split.rs`,
  `crates/wavedb-storage/src/ordered/tree/mod.rs` (`starts_by`, `locate`),
  `crates/wavedb-storage/src/ordered/tree/build.rs`,
  `crates/wavedb-storage/src/ordered/index.rs` (`room_for_groups`),
  `crates/wavedb-storage/src/ordered/persist/rebuild.rs`,
  `crates/wavedb-storage/src/ordered/leaf/`

## Summary

Keys equal in their first 64 bytes ([`DEPTH`], 512 bits) are one key to
the index: their pages share a quantum and are told apart by their
**tails**, each later page's first key kept whole in the leaf. A leaf is
split only before an entry that starts a quantum, so a leaf never splits
inside a run, and a run of many pages keeps growing one leaf: past
[`MAX_LEAF_BYTES`] (12 KiB), and past the `u8` count of its address
groups. This RFC lets a leaf begin **inside** a run, its first key its
first page's tail, so the 12 KiB bound holds for every leaf.

## Motivation

Measured 2026-11-28 (`ordered/tests`, a run of colliding 70-byte keys
rewritten at scattered addresses): one leaf of 307 entries, 306 of them a
run, 255 groups — the count overflowed on the next page out of its
group's reach (a panic in a debug build, a wrapped count in a release
one). Its block was ~26 KB, 84% of it tails: `[residue][groups × 10 B]
[entries × 5 B][tails × (2 B + key)]`.

A block that large costs on every edit: an edit is a `splice` — a resize
of the exactly-sized block, which may copy it, then a move of everything
after the edit, tails included — and a cut in a run makes two to four of
them (the entry, its tail, a group or two). And `tail(i)` walks the tails
before it, so `in_run`, which steps back through a run calling it, is
O(r²) in the run's pages.

`room_for_groups` already splits a leaf before its groups would pass 255,
and the 12 KiB bound already splits long leaves; both fail in a run only
because `split` walks back to an entry outside it and finds none.

## Design

### §1 A leaf may begin inside a run

A leaf's first entry may be a run's later page: flagged `RUN`, with its
tail — its page's first key, whole — the leaf's first tail. Its start is
the run's quantum, as the leaf before it says: the two leaves share their
512 bits, and only that tail tells them apart.

The leaf invariant "a leaf's first entry is no run" becomes "a leaf's
first entry is no run, or is one with a tail".

### §2 Routing

`starts_by`, which picks a node's leaf, compares a key with a leaf's start
as now; and for a leaf whose first entry has a tail, a key still in that
entry's quantum (quantum 0 of the leaf, the quantum the leaf before ends
in) is past the leaf only once it reaches the tail, compared whole. (Built
as the quantum test, not an equality of the 512 bits: a key can lie past
the start by finer bits and still be in the quantum the previous leaf
holds.) Leaves of one run are kept in the order of their first tails, so
the leaf a key belongs to is the last whose start, then tail, is not past
it. Within a leaf, `locate` and `in_run` are as before, `in_run` stopping at
the leaf's first entry and reading the leaf's tails once for the walk (it
called `tail(i)`, a walk of the tails, at every step: O(r²)). Only leaves
that begin inside a run pay the comparison. The tree inserts a leaf by its
first tail (`Built::route_key`) and a rebuild sorts ties by it
(`Built::order`).

A node over leaves that tie on their start cannot read a window that
parts them, so it holds them as leaves (`build.rs`: their reach ends
where they tie).

### §3 Split

`split(at, m)` cuts before entry `m` whether or not `m` is in a run. When
it is, the right leaf's first entry keeps its `RUN` flag and its tail
moves with it as the right leaf's first; its start is the left leaf's
start plus `m`'s quantum, as for any split. The walk back to an entry
outside the run goes. A removal of a leaf's first page that began inside a
run hands its first tail to the page now first, so the leaf stays told
apart from the one before it.

With that, every leaf is bounded: by [`MAX_LEAF_ENTRIES`], by
[`MAX_LEAF_BYTES`], and by 255 groups (`room_for_groups`), and the `u8`
count is enough.

### §4 Headers and the rebuild

A leaf record (`WholeLeaf`) is unchanged in shape: its start, its
resolution, its groups, entries and tails, the first entry's tail among
them when the leaf begins inside a run. The rebuild accepts a first entry
flagged `RUN` when it has its tail, and a tree built from leaves that tie
on their start orders them by it (§2).

What names a leaf in a header changed: leaves of one run can share a start,
so a leaf is named by its start and, when it begins inside a run, its first
tail (`persist::name_of`: the start trimmed with zero bytes escaped, a
terminator, the tail — names sort as the leaves do). `LeafRecord::Entries`
and `Gone` carry that `name` where they carried the `start`, the journal and
the rebuild key by it, and the restate rotation's cursor is one. (No format
version: RFC 0081's policy.)

## Tests

- A run of hundreds of pages at scattered addresses (the measured case)
  keeps every leaf within 12 KiB and 255 groups, and every key is found
  in its page.
- The same lane rebuilt from its headers routes every key the same.
- Routing between two leaves of one run: keys before, at and past the
  second leaf's first tail.
- The page store under deltas with pages of one block (`delta.rs`'s
  `a_run_under_deltas_cut_to_single_blocks_reads_back`) still reads back.

## Not in this RFC

Tails out of the block (an array of offsets, so `tail(i)` is O(1) and an
edit to an entry moves no tail) and absolute addresses in place of
groups: both were discussed 2026-11-28; groups stay, and with leaves of
12 KiB the tails' walk is bounded.

[RFC 0082]: 0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
[`DEPTH`]: ../crates/wavedb-storage/src/ordered/bits.rs
[`MAX_LEAF_BYTES`]: ../crates/wavedb-storage/src/ordered/index.rs
[`MAX_LEAF_ENTRIES`]: ../crates/wavedb-storage/src/ordered/index.rs
