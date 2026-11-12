# RFC 0084 — Bit-twiddling: the handles' spare byte

- **Status:** Planned-Low (opened 2026-11-24). Deferred: the handles keep
  their tags as they are until this is taken up.
- **Builds on:** the `tools` crate (`TaggedBox`, `ThinSlice`, `ThinEither`;
  `crates/tools/README.md`), [RFC 0082] (their first user, the page index)
- **Crates:** `tools`
- **Code (target):** `crates/tools/src/tagged_box.rs`,
  `crates/tools/src/thin_slice.rs`, `crates/tools/src/thin_either.rs`,
  `crates/tools/src/top_byte.rs`

## Summary

On x86-64 every handle in `tools` carries 8 bits for free: a user-space
address fits in 56 bits, so a pointer's top byte is zero and a `u8` rides
it. Elsewhere that byte costs something: it sits in the block a handle
points at (a cache miss to read), or beside the pointer (a handle twice
as wide).

This RFC makes the byte usable for more than a tag, by `cfg`, under one
rule: **it holds only what can afford a cache miss.** On x86-64 it is read
from the pointer, and elsewhere from memory, so nothing a hot path reads on
every step goes there, and a target without the free byte pays nothing on
a hot path.

## Motivation

The tags are there and unused. The page index builds every `ThinEither`
and `ThinSlice` with tag `0` (`tree/node.rs`, `leaf/mod.rs`): the side of
a `ThinEither` rides the pointer's low bit, not its top byte. That is
8 bits per node and per leaf, free on the target the store runs on.

They are free only on x86-64, which is why the rule matters. A use that
puts a datum every probe reads into the byte is fast on x86-64 and slow
elsewhere. RFC 0082 §11 met it: a node's window width (`cons`) in its
`ThinEither`'s tag would have made a node 24 bytes off x86-64, so it went
into the children's block instead, which the descent reads anyway.

## Design

### 1. Where the byte is, per target

| Handle | x86-64 | Elsewhere (64-bit) | wasm32 |
|---|---|---|---|
| `ThinSlice<T, H>` | top byte, 8 B handle | the block's head, 8 B handle | the block's head, 4 B |
| `ThinEither<L, R>` | top byte, 8 B handle | beside the pointer, 16 B handle | beside, 8 B |
| `TaggedBox<T>` | top byte, 8 B handle | beside the box, 16 B handle | beside, 8 B |

Off x86-64 the top byte is not used: on AArch64 it is free in principle
(TBI), but memory tagging (MTE) and some allocators keep their own tag
there, and a 32-bit target has no spare byte at all.

### 2. One API, its cost the target's

`tag()` / `set_tag()` stay the one way in, on every target and every
handle. The `cfg` decides where the byte lives; the caller never names a
target. Its documentation says what the read costs where:

- x86-64: the pointer only, no memory;
- elsewhere: the block's head (`ThinSlice`), or a field of the handle
  (`ThinEither`, `TaggedBox`).

### 3. What the byte may hold

Only what can afford a cache miss:

- **Yes:** a hint read once a probe has already decided to look at the
  block, a flag a rare path checks, a count a census reads.
- **No:** a datum every probe reads, such as a prefix, a window width or a
  side. Off x86-64 it becomes a miss on the hot path, or a wider node.

### 4. One word off x86-64

`ThinSlice` already keeps the byte in its block's head. The other two keep
it beside the pointer, which doubles the handle on a 64-bit target:

- **`ThinEither`** holds one of two `ThinSlice`s, each with a head of its
  own. Its byte can go into the head of whichever it holds (the `ThinSlice`
  gives its own tag way to the either's, as on x86-64), and the handle
  stays one word on every target.
- **`TaggedBox`** points at a bare `T`. Its byte in the pointee means
  allocating `(u8, T)`, with two costs: a box made from a `Box<T>`, or
  taken back as one, reallocates, and a read of the tag touches memory.
  The gain is one word on every target.

### 5. Candidates in the index

Each one measured before it is built:

- a leaf's "has runs" flag, so a lookup skips `in_run` where no run is;
- a leaf's group count, read by the census and the regroup.

## Measurement

For a use in the index: the census' `index_bytes`, and `read_cold` and the
durable rows A/B on x86-64. For §4, the same on wasm32 (`nix build
.#wasm`, the IndexedDB store's handles) and an AArch64 cross build's
`size_of` tests.

## Alternatives

- **The top byte on AArch64 too (TBI).** It breaks under MTE and allocators
  that tag there; one target-specific failure is not worth one byte.
- **No tag off x86-64.** The API would differ by target, and code using a
  tag would need a `cfg` of its own at every use.
- **A tag bit from the pointer's low bits.** Alignment gives `ThinEither`
  one, already its side; more would force alignment the items do not need.

## Parked here

- **A view without the check, from the record cache** (2026-12-03, from
  [RFC 0092] §5). The cache could check a record's bytes once, when they
  are written, and hand out a `T::Ref` borrowed from its log's chunk with
  no copy and no `Result` — a type `Checked` for bytes known sound. The
  gain is the hot read without a copy (today every read copies the record
  into a buffer of its own); the cost is a borrow of the cache (a
  `RefCell`) across awaits, chunks that cannot move or go while a view
  lives, and a second, trusting walk the derive would emit.

## Open questions

1. `TaggedBox` off x86-64: the byte beside the box (16 B, as now) or in the
   pointee (8 B, reallocating at the `Box<T>` seam)?
2. Should anything in the index take the byte at all, once RFC 0082 §11 is
   built?

[RFC 0082]: 0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
[RFC 0092]: 0092-one-way-in-and-out-of-the-wire-PLANNED.md
