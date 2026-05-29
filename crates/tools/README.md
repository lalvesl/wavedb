# tools

Low-level building blocks, and the **one crate of the workspace where
`unsafe` is allowed** (every other crate root forbids it — `AGENTS.md`). Each
`unsafe` block carries a `// SAFETY:` comment (`clippy::undocumented_unsafe_blocks`
is denied here), and each building block is tested on its own.

| item | what |
|------|------|
| `TaggedBox<T>` | a `Box<T>` carrying a `u8` tag in its pointer's top byte: 8 bytes on x86-64, with `Option<TaggedBox<T>>` the same size |
| `ThinSlice<T, H = ()>` | a `Box<[T]>` behind one word — its length, and a header value `H`, at the head of its own block — and a `u8` tag: 8 bytes on any 64-bit target, `Option` too |
| `ThinEither<L, R>` | one owning thin pointer of either of two types (`unsafe trait Thin`: `ThinSlice<T, H>`), the side in its low bit, a `u8` tag in its top byte: 8 bytes on x86-64, `Option` too |

## `TaggedBox<T>`

On x86-64 a user-space address fits in 56 bits whatever the paging mode —
47 with four levels, 56 with five (LA57) — so the top byte of every pointer
the allocator hands out is zero, and the box keeps its tag there. Every
access masks the tag off first (strict provenance: `map_addr`), so the
hardware never sees a tagged address.

Elsewhere the tag is a byte of its own beside the box (16 bytes on a 64-bit
target, 8 on wasm32): on AArch64 the top byte is free in principle (TBI),
but memory tagging (MTE) and some allocators keep their own tag in it, and
overwriting it would break the pointer. The API is the same on every target.

Sized `T` only: a `Box<[T]>` or `Box<dyn …>` is a fat pointer, whose second
word is not an address. A slice goes in a `ThinSlice`.

## `ThinSlice<T, H>`

One allocation, `[len][T; len]`: the handle is the pointer alone, where a
`Box<[T]>` carries the length beside it (two words). Its tag rides the
pointer's top byte on x86-64 (read without touching the block), and sits in
the block's head elsewhere — so the handle is one word on every 64-bit
target.

Sized exactly, as a `Box<[T]>` is: `insert` and `remove` reallocate the
block to its new length (`realloc`, which glibc and jemalloc often do in
place when shrinking or when the next chunk is free) and move the items
after the index. A removal whose shrink fails puts the item back before
reporting the allocation failure, so the slice is never left half-changed.
An out-of-range `insert` hands the value back, an out-of-range `remove` is
`None`: no panics.

Checked under Valgrind (`nix shell nixpkgs#valgrind`, the crate's test
binary): no invalid access, no leak. Miri is not shipped for the pinned
toolchain.

**The head.** `H` (`()` by default) sits in the block beside the length,
read and changed through `head` / `head_mut`; `with_head` builds one,
`into_parts` takes both back. `resize(len, fill)` reallocates the block to
`len` items exactly, cutting or filling — `T: Copy`, so nothing is dropped
and nothing can fail half-way; an insert of many is a `resize` and a
`copy_within`.

## `ThinEither<L, R>`

One word holding an `L` or an `R`, each an owning pointer whose low bit and
(on x86-64) top byte are zero — `unsafe trait Thin`, implemented for
`ThinSlice<T, H>` (its block is aligned to a `usize`; its own tag gives way
to the either's). The side rides the low bit and a `u8` tag the top byte, so
a node of a tree of slices — the pointer and a `u64` — is 16 bytes, where an
`enum` of two pointer-and-`u64` variants is 24. Off x86-64 the tag is a byte
of its own, as in `TaggedBox`.

Two slices (`ThinEither<ThinSlice<A, _>, ThinSlice<B, _>>`) are also read
and changed in place through `slices` / `slices_mut`: the items borrowed
straight from the block, which a borrow of the items cannot resize.

A side is read through `get` / `left` / `right`, a guard deref'ing to a copy
of the value that is never dropped. It is changed through `with_mut(f)`, not
a guard: a block that grows may move, and the pointer is put back when `f`
returns or unwinds — a guard the caller could `mem::forget` would leave the
either pointing at a freed block. `Box<T>` is not `Thin`: a rebuilt `Box`
asserts it is the only pointer to its value, which a shared copy is not.
