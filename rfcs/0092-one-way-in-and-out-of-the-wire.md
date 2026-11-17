# RFC 0092 — One way in and out of the wire

- **Status:** Implemented (opened 2026-12-03, built 2026-12-04)
- **Builds on:** [RFC 0003] (the wire format), [RFC 0076] (views and
  `Wire<T>`), [RFC 0086] (§6, `ThinSlice`), [RFC 0090] and [RFC 0091] (the
  pipelines' stages)
- **Crates:** `wavedb-wire`, then every crate that encodes or decodes
- **Code:** `crates/wavedb-wire/src/{lib,view,out,checked,pipe}.rs`,
  `crates/wavedb-wire/src/pipe/`, `docs/wire_format.md`, every call site

## Summary

A value goes to bytes and comes back one way: the pipelines.

```rust
// out
let b: ThinSlice<u8> = encode(&v).to_bytes();
let b: ThinSlice<u8> = encode(&v).compress().encrypt(&key, nonce).checked().to_bytes()?;
let w: Wire<T>       = encode(&v).wire();

// in
let v: T           = decode(&b).value::<T>()?;
let r: T::Ref<'_>  = decode(&b).view::<T>()?;
let w: Wire<T>     = decode(&b).checked().decrypt(&key).decompress().wire::<T>()?;

// a Wire<T>, what a read hands back
let r = w.view()?;           // borrowed
let v: T = w.value()?;       // owned
let v: T = w.try_into()?;    // the same, Rust's TryFrom
```

The free functions that did the same in other words go, `Wire::decode`
becomes `value`, and what comes out as bytes is a `ThinSlice<u8>`.

## Motivation

Today one thing has several names: `from_wire`, `Wire::decode`,
`try_into` and `.value()` all give a `T`; `view_wire` and `.view()` a
view; `to_wire` and `encode(&v).to_bytes()` bytes; `Wire::encode(&v)` and
`encode(&v)` start the same work; and `decode` is both the pipeline's
start and `Wire`'s owned read. The checked twins (`to_wire_checked`,
`from_wire_checked`, `view_wire_checked`) repeat the pipeline's `checked`
stage. A reader of the code meets five spellings where one would do.

## Design

### §1 The words

| | owned `T` | borrowed `T::Ref` | buffer `Wire<T>` | bytes |
|---|---|---|---|---|
| out of a value | — | — | `encode(&v).wire()` | `encode(&v)….to_bytes()` |
| out of bytes | `decode(&b)….value::<T>()` | `decode(&b)….view::<T>()` | `decode(&b)….wire::<T>()` | `decode(&b)….bytes()` (after a decompress or decrypt) |
| out of a `Wire<T>` | `w.value()`, `w.try_into()` | `w.view()` | — | `w.bytes()`, `w.body()` |

- `value`, `view`, `wire` mean the same wherever they appear.
- `try_into()` stays: it is Rust's own spelling, through `TryFrom`.
- `decode` names the pipeline's start only.

### §2 What goes

- `to_wire`, `to_wire_pair` (a pair is a tuple: `encode(&(a, b))`),
  `from_wire`, `view_wire`;
- `to_wire_checked`, `from_wire_checked`, `view_wire_checked` — the
  pipeline's `checked()`;
- `Wire::encode` — `encode(&v).wire()`;
- `Wire::decode` — renamed `value`.

Raw framing of bytes that are not a value (`checked::seal` / `unseal`, if
a caller frames a payload it built itself) stays only where the pipeline
has no spelling for it, and says why.

### §3 Bytes out are a `ThinSlice<u8>`

`to_bytes()`, `bytes()` and the buffer a `Wire<T>` owns are
`ThinSlice<u8>`: 8 bytes against a `Vec`'s 24 (or a `Box<[u8]>`'s 16),
sized exactly, and never grown after — bytes out of the wire go to a
transport or a store as they are.

- **Allocated once.** A plain encoding knows its length before it is
  written (`STACK_SIZE` plus `heap_size()`): it is written straight into a
  `ThinSlice` of that length. A compressed or encrypted one learns it at
  the end; it may cost one copy, or a buffer sized to the codec's bound
  and shrunk — the build says which and why.
- **A caller that needs a `Vec`** (an API that takes one) converts at its
  edge; the wire does not hand out `Vec`s.

### §4 A developer's types choose

The engine's own types hold lists as `ThinSlice` ([RFC 0086] §6). A
`#[wavedb]` type of an application holds `Vec<T>` or `ThinSlice<T>`, its
developer's choice: both have the same bytes on the wire. This settles
RFC 0086's open question 1.

### §5 Views stay checked

`view()` and `value()` return `Result`: a view is built by the walk that
checks the bytes (sizes, UTF-8, tags, map order), whoever hands them over.
A view without that walk, for bytes the record cache already checked when
they were written, is parked in [RFC 0084] (a read from the cache without
a copy is its real gain, and a borrow of the cache across awaits its
cost).

## Built

- **Gone:** `to_wire`, `to_wire_pair`, `from_wire`, `view_wire`, the three
  `*_checked` twins, `Wire::encode`; `Wire::decode` is `Wire::value`. A
  pair is a tuple (`encode(&(a, b))`); where a call site holds a borrowed
  second value (`&T` of a client write) it writes the pair by reference,
  `plain_pair(&a, v)` / `plain_triple` (`out.rs`, encode-only: a borrow has
  no decode), byte for byte the tuple, in the frame's one block.
- **`Out` (`out.rs`):** `encode_stack` / `encode_heap` write into an `Out`
  where they wrote into a `Vec<u8>`: a cursor over a `ThinSlice<u8>` block
  of the encoding's exact length (`STACK_SIZE + heap_size()`, plus 4 for a
  CRC), so a plain or checked encoding is **one allocation, written in
  place, no `Vec` in between**. A `heap_size` that is short grows the
  block, one that is long is cut by `finish`: the bytes are right either
  way. `tools` gained `ThinSlice::filled` and `from_slice` (one allocation
  of the exact size), `as_slice`, and comparison to `Vec`/slices/arrays.
- **Compressed and encrypted outputs cost one copy**, not a bound buffer
  shrunk after: the codecs (zstd, flate2, the AEADs) hand back a `Vec` they
  sized themselves, so a bound buffer would be a slice handed to them and a
  reallocation to shrink, which the allocator may answer with a copy;
  moving the finished `Vec` into the block (or framing it there, under the
  CRC) is one `memcpy` of the already-smaller output. Nothing was measured.
- **`seal` / `unseal` are the `checked` stage's own framing**, `pub` inside
  a private module: no caller outside the wire frames raw bytes that are
  not a value, so they are not API.
- **`Wire<T>`** holds a `ThinSlice<u8>`; `new`, `into_parts`, `body`,
  `bytes` keep their meaning. `into_body` stays (it returns a
  `ThinSlice<u8>`: the buffer itself when there is no envelope, a copy of
  the body otherwise): the node's replies and a walk item's frame carry a
  record's body. `encode(&v).wire()` exists on the plain chain alone.
- **The engine's types** that carry what the wire hands out are
  `ThinSlice<u8>` now: `Reply::{Value, Values, Returned}`, `NodeReply`,
  `NodeOp` bodies, `Change::Saved`, `Mutation::body`, `CommandFrame`
  payloads, `StreamFrame::{Item, Sync}`, `RecordEvent::body`, the frame
  reader's frames and the client's `Db` calls. `Store::get` / `get_of`
  hand a record back as a `ThinSlice<u8>` built once where it leaves the
  record cache or the page, which `wire_record` takes as it is, and a client
  write's pair is encoded once into the frame: neither spot holds or copies
  a `Vec` now. The store's `Vec<u8>` keys, a lane entry's value, a chain
  entry, the record envelope and the page body stay `Vec<u8>`, converted at
  the edge of the encoding (a later RFC's to move).
- **§4** is tested (`crates/wavedb-wire/tests/thin.rs`): a struct with a
  `Vec<u32>` and one with a `ThinSlice<u32>` encode to the same bytes and
  decode both ways.

## Not in this RFC

The layout of a record's fields for the inspect tool (RFC 0089 phase 5),
built on the same words afterwards.

[RFC 0003]: 0003-wavewire-wire-format.md
[RFC 0076]: 0076-zero-copy-views-WIP.md
[RFC 0084]: 0084-bit-twiddling-the-handles-spare-byte-PLANNED-LOW.md
[RFC 0086]: 0086-a-list-keeps-its-stacks-together-PLANNED.md
[RFC 0090]: 0090-an-encrypt-stage-in-the-wire-pipelines.md
[RFC 0091]: 0091-the-browsers-stages-gzip-and-aes-gcm.md
