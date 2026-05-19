# tools

Low-level building blocks, and the **one crate of the workspace where
`unsafe` is allowed** (every other crate root forbids it — `AGENTS.md`). Each
`unsafe` block carries a `// SAFETY:` comment (`clippy::undocumented_unsafe_blocks`
is denied here), and each building block is tested on its own.

| item | what |
|------|------|
| `TaggedBox<T>` | a `Box<T>` carrying a `u8` tag in its pointer's top byte: 8 bytes on x86-64, with `Option<TaggedBox<T>>` the same size |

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
word is not an address.
