# RFC 0089 — `wavedb-inspect`: a read-only view of a database

- **Status:** WIP (opened 2026-12-03; phase 1 built 2026-12-03)
- **Builds on:** [RFC 0003] (the wire format), [RFC 0070] (the object
  store), [RFC 0071] (data files by address), [RFC 0072] (headers and the
  walk), [RFC 0073] (data and storage shards), [RFC 0081] (packs, spans),
  [RFC 0082] (the page index), [RFC 0087] (delta pages)
- **Crates:** `wavedb-wire`, `wavedb-wire-codegen`, `wavedb-macros`,
  `wavedb-storage` (each behind a feature `inspection`), and a new
  `wavedb-inspect`
- **Code (target):** `crates/wavedb-inspect/`, `crates/wavedb-storage/src/inspection/`,
  `crates/wavedb-wire-codegen/src/` (the `Serialize` expansion),
  `crates/wavedb-macros/src/expose.rs` (the `InspectRegistry`), an example
  inspect binary under `examples/`

## Summary

A command line tool that shows what a database holds, as the engine sees
it: its `MANIFEST`, roots blocks, the chain of headers and the index diffs
they record, every page with its address and size, a page's records
decoded, the page indexes built from the headers, and the allocator. It
reads a data directory or an object store, never writes, takes no lock,
and runs beside a live database. Its output is text for a terminal and a
pipe, or JSON Lines for a script.

A page knows its keys and its bytes, not its types; the schema does. The
schema crate compiles into the node, so the tool is a **binary of the
application's**, built from the same registry `expose_server!` lists, with
one line of its own.

## Motivation

Every format change since RFC 0072 — headers sized to their change, packs,
spans, groups, runs, deltas — was debugged with `probe` lines and tests
written for the occasion. There is no way to look at a database as it lies
on disk: which pages are live, what a header changed, why an index has the
leaf it has, where the free space is. A tool that shows it reuses the
engine's own readers, so it shows what the engine reads.

## Design

### §1 One binary per application

The tool is a library, `wavedb-inspect`. An application builds it into a
binary of its own, beside its server:

```rust
fn main() -> std::process::ExitCode {
    wavedb_inspect::run(InspectRegistry)
}
```

`expose_server!` emits `InspectRegistry` when `wavedb-wire`'s feature
`inspection` is on (§2: checked in the wire crate, through `if_inspection!`,
not a feature the schema crate declares):
a match over the listed types' `STRUCT_HASH`es (no `dyn`, no table) giving
each its name, its lanes in declaration order (recency, removals, every
`#[wavedb::list]`, every `#[wavedb::pivot]`, fuzzy postings, their delta
slots), and a decode of its record bytes written straight to the output
(a `Serialize`, `Json(&value)`) — not through a `serde_json::Value`, whose
`Number` holds no integer past 64 bits without `arbitrary_precision`; the
writer takes a `u128` whole.

**Nothing of it reaches production.** Every API the tool needs is behind a
feature `inspection` in the crate that owns it, off by default; the server,
the client and the wasm build compile none of it. A note for an
application's workspace: features unify within one build, so the inspect
binary is built on its own (`cargo build -p app-inspect`), or left out of
`default-members`.

### §2 Wire: `inspection` emits `Serialize`

`wavedb-wire`'s feature `inspection` adds `serde` and `serde_json`
(re-exported as `wavedb_wire::serde` / `wavedb_wire::serde_json`), and the
derive (through `wavedb-wire-codegen`) emits `impl Inspect` and
`impl serde::Serialize`, wrapped in `wavedb_wire::if_inspection! { … }`: a
macro that expands to its input when `wavedb-wire`'s own feature is on and to
nothing otherwise. The feature is therefore checked in `wavedb-wire`, once —
no crate that derives `WaveWire` declares it, and none gets an
`unexpected_cfgs` warning — and turning it on anywhere in a build turns it on
for every type. The inspect binary is built on its own, so the server, the
client and the wasm build never get it. `Inspect` is a trait of the wire's
(serde's own impls would print a `Vec<u8>` as numbers, and a foreign type
like `ThinSlice` cannot take `Serialize` here); `Json(&v)` gives any
`Inspect` value a `Serialize`. Hand impls for the wire's own types:

- `Id`, `LocalId`: an object of their parts,
  `{"key":"0x…","tenant":"0x…","flag":0,"salt":"0x…"}`;
- `U48` and the integers: numbers; bytes (`Vec<u8>`, `[u8; N]`,
  `ThinSlice<u8>`): a hex string, `"0x…"`;
- lists, `Option`, maps: arrays, `null` or the value, objects (or arrays of
  pairs when a key is not a string);
- `Metadata`: its fields, the version chain included.

This is the one place the workspace uses serde: an exception to "No serde"
as `probe` is to "no unsafe", and recorded so in `AGENTS.md`.

### §3 Storage: a read-only snapshot

`wavedb-storage`'s feature `inspection` exposes what the open already
does, without the lock and without writing:

- the `MANIFEST`, the roots blocks, the header chain walked as a reopen
  walks it — on disk from the newest data file's last block, back block by
  block past a window cut mid-write to the newest whole header (the tool
  shows the database as it stood when it ran; a batch being written shows
  as incomplete); on the object store from its files, always whole;
- each header's index diffs (`LeafRecord::Whole`, `Entries`, `Gone`);
- the page indexes rebuilt from them, per data shard and slot;
- every page a header named — its address, blocks, kind (`page`, `pack`
  with its sections, `delta`, `header`, `roots`), slot, and whether an
  index still names it (`live`) or not (`dead`);
- a page read by address and blocks: its envelope (crc, codec, sizes) and
  its records as keys and bytes, or a pack's sections;
- the allocator of each storage shard: per file, live runs and their data
  shard, holes, frees deferred to the next durable batch, the free tail.

The readers are the engine's: `SlotPage`, the pack, the header, the
rebuild, the allocator's survey. Nothing is written twice.

### §4 The command line

```
wavedb-inspect <SOURCE> [SCOPE] <VIEW> [view args]

SOURCE (one a run):
  --dir <PATH>               a database directory (MANIFEST + storage/NN/)
  --s3 <s3://bucket/prefix>  an object store
    --endpoint <URL>         https://host[:port], or http:// for plain HTTP
    --ca <cert.der>          a root besides Mozilla's (repeatable)
    credentials from the environment only: WAVEDB_S3_ACCESS_KEY,
    WAVEDB_S3_SECRET_KEY, WAVEDB_S3_REGION

SCOPE:
  --storage-shard <S>        default: all
  --data-shard <P>           default: all

VIEW:
  manifest
  roots [--all]
  headers [--diffs]
  pages [--all] [--type T] [--kind page|pack|delta|header]
  page <ADDR> [--blocks N]
  index [--type T]
  alloc [--ranges]
```

- **One view a subcommand**, each with its own arguments and `--help`.
- **Credentials never on the command line**, where `ps` and the shell's
  history see them.
- **`<ADDR>`** is a block, absolute (4 KiB blocks, as data files are named),
  in decimal or `0x…`. Without `--blocks` the size comes from the index or
  the headers; with it, the bytes there are decoded whatever names them —
  a dead page too.
- **`--type T`** takes a type's name (from the registry) or its
  `STRUCT_HASH` in hex; a lane is `Type.recency`, `Type.removals`,
  `Type.list(field)`, `Type.pivot(field)`, `Type.fuzzy(field)`, and a delta
  slot `Type.recency.delta` and so on.
- **`pages`** lists live pages; `--all` adds the dead ones every header
  still in the files names, each marked.
- **A database with an object store behind its disk** is read from one
  source a run: `--dir` shows the disk (the cache), `--s3` the remote.

### §5 Output

- **Listings** (`roots`, `headers`, `pages`, `alloc`) are text: one line an
  item, columns separated by tabs, a header line first — for `grep`, `awk`,
  `sort`, `column -t`.
- **A page** (`page`) is JSON, indented.
- **`--json`**, on any view: JSON Lines, one object a line.
- **Addresses** in hex, `0x1a40`, no leading zeros.
- **Keys whole**, never cut, their parts separated by `.`, each part in
  hex: an anchor `key.tenant.flag.salt`, a lane entry
  `pivot.decl.field.anchor` (the pivot and the anchor as `Id`s). In JSON a
  key is an object of its parts.
- **Bytes** in hex.

Examples:

```
$ app-inspect --dir data pages --type Thing
addr	blocks	kind	state	dshard	slot	records	first_key	last_key
0x1a40	6	page	live	3	Thing	447	19a3f2c81e0a4400.1.0.2306	19a3f2c9010b2200.1.0.2306
0x1a47	2	delta	live	3	Thing.recency.delta	151	…	…

$ app-inspect --dir data headers
addr	blocks	dshard	batch_end	prev	types	whole	entries	gone	state
0x1a49	1	3	yes	0x1a30	2	1	3	0	ok
0x1b02	1	3	no	0x1a49	1	0	1	0	incomplete

$ app-inspect --dir data alloc --ranges
sshard	addr	blocks	state	dshard
0	0x1a40	6	live	3
0	0x1a46	2	hole	-
0	0x1a48	4	deferred	1
```

```json
$ app-inspect --dir data page 0x1a40
{"addr":"0x1a40","blocks":6,"kind":"page","state":"live","dshard":3,
 "slot":{"type":"Thing","lane":"anchors","struct_hash":"0x230639205664c829"},
 "envelope":{"crc":"ok","codec":"zstd","stored_bytes":22233,"body_bytes":135270},
 "records":[{"at":0,"len":302,
   "key":{"key":"0x19a3f2c81e0a4400","tenant":"0x1","flag":0,"salt":"0x2306"},
   "value":{"struct_hash":"0x230639205664c829","metadata":{},"body":{}}}]}
```

`at` and `len` are relative to the page's body, as decoded: a page's
address is absolute, in blocks; what is inside it is relative to what
holds it.

## Phases

1. **Wire `inspection`:** the `Serialize` expansion and the hand impls,
   tested against reference JSON.
2. **Storage `inspection`:** the read-only snapshot of §3 over a directory,
   tested against a database a test writes (and one cut mid-batch).
   Phases 1 and 2 touch different crates.
3. **The registry and the tool:** `InspectRegistry` from `expose_server!`,
   the crate `wavedb-inspect` (`clap`, `serde_json`) with every view over
   `--dir`, an inspect binary for an example application, and an
   end-to-end test running it.
4. **The object store:** `--s3`, through `wavedb-platform`'s client and the
   engine's remote recovery.
5. **Wire offsets (`--layout`):** each field of a record with where its
   stack and heap lie in it — the derive emitting its layout under
   `inspection`; an inspector of the wire itself.

## Built: phase 1 (2026-12-03)

- `wavedb-wire`: feature `inspection` (off by default; `serde`,
  `serde_json`), the trait `Inspect` (with `inspect_slice`, the hook that
  prints `u8` slices as hex without specialization), `Json<'a, T>`,
  `hex`/`hex_number`, `inspect_serialize!`, and `if_inspection!` (two
  `#[cfg]`'d definitions). Impls for the numbers, `bool`, `char`, `String`,
  `NonZero*`, `()`, `Vec`, `[T; N]`, `ThinSlice`, `Option`, tuples,
  `BTreeMap`, `Wire<T>` (its decoded `T`). The borrowed twins have none.
- `wavedb-wire-codegen`: the derive emits `Inspect` + `Serialize` inside
  `if_inspection!`; `#[wave_wire(no_inspect)]` leaves them to a hand impl.
  `wavedb-macros`' derive and `PivotId` take it for free; core's `wire`
  module now also glob-re-exports the wire so `::wavedb_core::wire::…` finds
  the new names.
- `wavedb-core`: hand impls in `inspection.rs` for `Id`, `LocalId`, `U48`,
  `Succession`; `Metadata` and the rest are derived.
- JSON shape: struct → object of fields; newtype → its field (so a
  `{Name}PivotId` prints as its `LocalId`); other tuple struct and tuple →
  array; enum → serde's external tag (`"Unit"`, `{"V": x}`, `{"V": [..]}`,
  `{"V": {..}}`); bytes → `"0x…"` lowercase, `"0x"` empty; map → object when
  the key prints as a string (`String`, byte containers), else an array of
  `[key, value]` pairs; `Option` → `null` or the value; `Id` →
  `{"key","tenant","flag","salt"}`, `LocalId` without `tenant`, parts in hex
  without leading zeros, `flag` 0 or 1; `U48` → number.
- Tests: reference JSON in `crates/wavedb-wire/tests/inspection.rs`,
  `crates/wavedb-core/src/inspection.rs`,
  `crates/wavedb-macros/tests/inspection.rs`; run with
  `cargo test -p wavedb-wire -p wavedb-core -p wavedb-macros --features wavedb-wire/inspection`.

## Not in this RFC

An interactive interface (no TUI: the tool is a pipe), writing or
repairing anything, and the wasm target's IndexedDB store.

[RFC 0003]: 0003-wavewire-wire-format.md
[RFC 0070]: 0070-object-storage-backend.md
[RFC 0071]: 0071-data-files-by-address.md
[RFC 0072]: 0072-the-settle-is-the-durability-point.md
[RFC 0073]: 0073-data-shards-and-storage-shards.md
[RFC 0081]: 0081-commit-blocks-slices-and-the-cleaner-PLANNED.md
[RFC 0082]: 0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
[RFC 0087]: 0087-one-ordered-structure-writes-as-deltas-PLANNED.md
