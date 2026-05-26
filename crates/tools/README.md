# tools

Low-level building blocks, and the **one crate of the workspace where
`unsafe` is allowed** (every other crate root forbids it — `AGENTS.md`). Each
`unsafe` block carries a `// SAFETY:` comment (`clippy::undocumented_unsafe_blocks`
is denied here), and each building block is tested on its own.

| item | what |
|------|------|
| `TaggedBox<T>` | a `Box<T>` carrying a `u8` tag in its pointer's top byte: 8 bytes on x86-64, with `Option<TaggedBox<T>>` the same size |
| `ThinSlice<T, H = ()>` | a `Box<[T]>` behind one word — its length, and a header value `H`, at the head of its own block — and a `u8` tag: 8 bytes on any 64-bit target, `Option` too |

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
