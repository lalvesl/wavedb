# RFC 0089 — `wavedb-inspect`: a read-only view of a database

- **Status:** Implemented (opened 2026-12-03; phases 1–4 built 2026-12-03; phases 5–6 built 2026-12-04)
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
  layout <ADDR> [--blocks N] [--record AT] [--elements N|all]   (§6)
  index [--type T] [--leaf START] [--tree [--depth D] | --entries]   (§7)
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

### §6 The layout of a record

`page` says what a record holds; `layout` says where each part of it lies
in its bytes — the wire's stack and heap ([RFC 0003]), field by field:

```
layout <ADDR> [--blocks N] [--record AT] [--elements N|all]
```

- **A view of its own**, a listing beside `page` (one line a part, for
  `grep` and `awk`), over the same page: `<ADDR>` and `--blocks` as `page`
  takes them; `--record AT` keeps one record, by the `at` `page` gives it
  (decimal or `0x…`); without it, every record of the page, a pack's
  sections in order.
- **One frame a record.** Every offset is relative to the record's value —
  the bytes `page` delimits by `at` and `len` — so `at + offset` is the
  byte in the page's decoded body. A nested field does not restart at zero.
- **One line a part**, its path and its two ranges:

  ```
  slot	record	path	stack_at	stack_len	heap_at	heap_len
  ```

  `slot` as `pages` names it (`Thing`, `Thing.list(name)`,
  `Thing.recency.delta`); `record` the record's `at`; `path` the part's
  — `body.emails[0].address`, a tuple's member `.0`, an `Option`'s value
  `.some`, an enum's variant by its name, a map's `.keys` and `.values`. A
  part with no heap prints `-` there. Offsets and lengths are bytes, in
  decimal, as `page`'s `at` and `len`.
- **The envelope is parts too**, before the body: an anchor's
  `struct_hash` (8 bytes), `meta_len` (4), `metadata` and its fields, then
  `body` and its fields; a list entry's `len` (4) first, then the same; a
  pivot's `struct_hash`, then `body`; a delta's `op` (its tag, 1), then its
  value as its slot's; an id-only entry, no line. A head's bytes are in the
  stack columns.
- **Lists:** the list's own line (stack: its count in the parent's stack;
  heap: its whole region), its `ends` column when its elements have heap,
  then a line an element with its parts, up to `--elements` (16 by
  default; `all`); the elements left out are one line, `path[16..n]`, with
  no ranges. A list printed as one value — bytes, a string, a list that is
  only its length (`LENGTH_ONLY`) — is one line, with no elements.
- **Checked by its own walk:** the walk is `decode`'s, over the same two
  cursors, so a part's ranges are where `decode` read it. With every
  element listed, the parts with no parts under them cover the record's
  bytes exactly — no gap, no overlap. A value that does not decode prints
  its lines up to the fault, then a line with its `error`.
- **`--json`:** JSON Lines, one object a part, the same fields; a range
  absent is `null`.
- **How it is built:** a trait `Layout` in `wavedb-wire` under
  `inspection`, beside `Inspect`: a walk mirroring `decode` that reports
  each part's path and ranges to a sink (generic, no `dyn`). The derive
  emits it for every type, through `wavedb-wire-codegen` inside
  `if_inspection!`, whether `Inspect` is derived or by hand
  (`no_inspect` leaves only the JSON to a hand impl); the wire's own types
  and every hand `WaveWire` impl (`U48`, `Succession`, …) have one by hand.
  `Registry` gains `write_layout`, a `match` on `STRUCT_HASH` as
  `write_body` is, and `wavedb-inspect` the view.

### §7 The index as a tree

`index` lists the leaves, one row each; the snapshot holds the whole tree
(§3: the inner nodes from the root, each leaf's groups and entries), and
the view shows it at every level:

```
index [--type T] [--leaf START]                    one row a leaf
index --tree [--type T] [--leaf START] [--depth nodes|leaves|groups|entries]
index --entries [--type T] [--leaf START]          one row an entry
```

- **`--tree`** draws each slot's index of each data shard, indented, the
  levels in key order:

  ```
  Thing  sshard 0  dshard 0  nodes 3 (48 B)  leaves 197 (7.9 KiB)  entries 812
  └─ node  bits 0..8
     └─ node  bits 8..16  prefix 0x18
        ├─ leaf 18ed  bits 40  entries 1  groups 1  17 B
        │  ├─ group 0  first 0  base 0x6191  addr ×1  size ×1
        │  └─ entry 0  q 0  key 18ed  → 0x6191 (5 blocks)  group 0
        └─ leaf 18ede0c5ce2e…  bits 44  entries 4  groups 1  43 B
  ```

  The heading counts the inner nodes and their bytes beside the leaves',
  so the index's RAM per entry reads off it. A node is its window of key
  bits and the prefix that leads to it; a leaf its start, its resolution,
  its entries, groups and bytes (and `counted` in a list's lane); a group
  `first`, its base block and its address and size factors; an entry its
  quantum, the key the quantum stands for (the leaf's start plus the
  quantum at the leaf's resolution), its flags (`run`, `pending`,
  `evicted`), its count in a counted lane, the page it names and its
  group, and a run's `tail`. `--depth` stops at a level (`entries` by
  default).
- **`--entries`**: TSV, one row an entry, for `awk`:

  ```
  sshard	dshard	slot	leaf	entry	quantum	key	flags	count	group	base	page	blocks	tail
  ```

  `flags` joined by `,`, or `-`; `page` and `blocks` `-` for a hole.
- **`--leaf START`** keeps the leaves whose start, as printed, begins
  with `START` (hex), with the nodes above them.
- **`--json`**: with `--tree`, one document a slot's index, nested node →
  children → leaves → groups and entries; otherwise JSON Lines of the rows.
- Every column and level is documented in the subcommand's `--help`.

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
5. **Wire offsets (`layout`):** each part of a record with where its
   stack and heap lie in it (§6) — the derive emitting its layout under
   `inspection`; an inspector of the wire itself.
6. **The index as a tree (§7):** `index --tree`, `--entries`, `--leaf`,
   `--depth`, over what the snapshot already holds.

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

## Built: phase 2 (2026-12-03)

`wavedb-storage` feature `inspection` (off by default), module
`crates/wavedb-storage/src/inspection/`.

- **Entry points.** `Snapshot::open(dir)` → `Snapshot { manifest:
  ManifestInfo, storage_shards: Vec<StorageShard> }` (`Snapshot::data_shard(p)`
  finds a data shard's storage shard). `StorageShard`: `files`, `roots`
  (`RootsBlock`, newest first, the one a reopen roots in marked `live`),
  `data_shards`, `incomplete`, `allocator`, and the readers
  `pages() -> Vec<PageInfo>` and `page(addr, blocks: Option<u64>) ->
  PageView`. `DataShard`: `root`, `headers` (`HeaderInfo` with its
  `HeaderType`s and `LeafDiff`s: kind Whole/Entries/Gone, groups, entries),
  `indexes` (`SlotIndex`: the tree's `IndexNode`s, the `LeafInfo`s, each
  entry with quantum, flags, `run`, count, page, tail), `slots`, `error`.
  `Source` is the one place bytes are read (`Source::Dir(BlockFile)`; an
  enum, so the object store of phase 4 is a variant).
- **No lock.** `BlockFile::open_read_only` opens each data file read-only
  and skips `try_lock`; the rest of the engine's readers (`find_roots`,
  `find_own_root`, `DiskHeaders`, `walk`) run over that handle unchanged. It
  works while a `PageStore` or a node holds the directory (tested).
- **The walk** is the reopen's: `find_roots` for a storage shard shared by
  several data shards, `find_own_root` for one that writes its own files,
  then `walk` from each root. A walk needs the registered types, which a
  snapshot does not have: it passes every type the headers from the root
  down to its horizon name, which is what a registry holds at open. The
  headers the walk read are the **live** ones; the chain is then followed
  further down by `prev` as far as the files hold it, those marked `Dead`.
- **Cut windows.** What lies above the newest whole batch (above the
  roots block `find_roots` returns, or above the root header) is read by a
  scan for headers and roots blocks: `StorageShard::incomplete` gives its
  first block and length, the headers there that read whole (they enter
  their data shard's chain as `Incomplete`), the roots blocks, and — when
  the files end with a trailer whose header does not read — that torn
  header's address and length. A scan stops at 64 MiB above the root and
  reports the range only.
- **Pages** (`pages()`): one row per run any header names, per data shard,
  plus a row per header and per roots block; `Live` when the rebuilt index
  names the run, `Incomplete` when only headers above the newest whole batch
  do, else `Dead`. Kind comes from reading the run: pack (sections with slot,
  records, first and last key), delta (the slot is `delta_hash` of another a
  header names), page, header, roots. A run that cannot be read or fails its
  crc is a row with `error`, not a failure. `page()` works for any address.
  `SectionView.records` give `(at, len, key, value)`, `at` in the decoded
  body.
- **Allocator**: `BlockAllocator::from_layout` over the files and the runs
  the data shards name (live index runs, live headers, the roots block), then
  `reclaim(true)` as an open does, so `free_tail` is what an open would cut.
  Per file `live + holes + free_tail == blocks`; `deferred` is always 0 (a
  reopen holds nothing back). A header sharing its block with a page is a
  range of its own beside the page's, so live ranges can overlap there.
- **Exposed from the engine**: `BlockFile::open_read_only` (new),
  `DiskHeaders::read_so_far`, `BlockAllocator::holes`, `pack::sections_of`,
  `Tree::root`, `PageIndex::tree`, `SlotPage::envelope_info` (+ `EnvelopeInfo`)
  and `SlotPage::records_at`, all under the feature; `GroupRecord::group` is
  `pub` (visibility only). The rest is crate-internal and used from inside.
- **Different from §3**: a data shard's pages are listed per data shard (a
  pack's run is a row of the shard whose header names it); the allocator has
  a `FreeTail` range state beside live/hole/deferred; `deferred` can never
  show in a snapshot of a directory.
- Tests: `tests/inspection_snapshot.rs`, `inspection_sharded.rs`,
  `inspection_cut.rs`; run with
  `cargo test -p wavedb-storage --features inspection`.

## Built: phase 3 (2026-12-03)

- **The registry** (`wavedb-core`, module `inspect`, inside `if_inspection!`):
  `trait Registry { fn types(&self) -> Vec<TypeInfo>; fn write_body<W: Write>(&self,
  struct_hash: u64, body: &[u8], out: &mut W) -> Result<(), WriteError> }`,
  `TypeInfo { name, struct_hash, pivot_hash, lists, pivots, fuzzy }`
  (declarations in order, `lists`/`pivots` naming their fields joined by
  `,`), `write_json::<T, W>` (decode, then `serde_json::to_writer` — no
  `Value`) and `WriteError::{Io, Decode}`. `wavedb-inspect` re-exports them.
  `#[wavedb]` implements `Described` (name, declarations, `write_pivot`) for
  every type, also inside `if_inspection!`.
- **`expose_server!` emits `InspectRegistry`**, one `match` over the listed
  structs' hashes (a struct's own and its pivot's), concrete arms, no `dyn`.
  **Different from the task's first wording**: the gate is `wavedb-wire`'s
  feature `inspection` (`if_inspection!`, §1/§2), not a feature the schema
  crate declares; it also needs `server-side` and a native target, like the
  rest of the server registry. A schema crate adds nothing; its inspect binary
  has a feature `inspection` (kept out of `default`) enabling its optional
  `wavedb-inspect` dependency.
- **The crate `wavedb-inspect`** is **empty unless its feature `inspection`
  is on** (`#![cfg(feature = "inspection")]`; clap, serde_json, core, storage
  and wire are optional deps behind it). It is a workspace member, and a
  member that always depended on `wavedb-wire/inspection` would turn serde on
  for `cargo test --workspace` and every crate in it. `run(registry) ->
  ExitCode` and `run_with(&registry, args, out)` (testable).
- **Example**: `examples/contact-book`, feature `inspection` (`server-side` +
  the optional dep), `[[bin]] contact-book-inspect` with
  `required-features`; build with `cargo build -p contact-book --features
  inspection --bin contact-book-inspect`. The end-to-end test is
  `tests/inspect_e2e.rs` (`required-features`); `Contact` gained a
  `#[wavedb::list]` on `name` to have a list lane.
- **Different from §4–§5**:
  - `sshard` is the first column of `headers`, `pages` and `index` too —
    addresses repeat across storage shards — and `page` needs
    `--storage-shard` (or `--data-shard`) on a database of several.
  - Slot names: `Type`, `TypePivot` (the generated pivot record),
    `Type.list`, `Type.recency`, `Type.removals`, `Type.pivot`, `Type.fuzzy`,
    each with `.delta`. A lane's slot holds every declaration of its kind, so
    the declaration is named per record (`"declaration": "list(name)"`);
    `--type Type.list(field)` checks the declaration exists and selects the
    lane. `--type Type` selects all of the type's slots, `Type.lane` the lane
    and its delta, `Type.lane.delta` the delta alone, `0x…` one hash.
  - A pack is one row in `pages` (its `slot` the sections' slots joined by
    `,`); `page` of a pack carries `sections`, each with `slot`, `envelope`,
    `records`. A plain page carries them at top level. `kind` can also be
    `roots`.
  - `manifest` is one row (`version data_shards storage_shards per_storage
    object_backed seed`); `roots` is one row a data shard's root in a block
    (`state` `live`/`dead`/`incomplete`, or `own` for a storage shard writing
    its own files, which has no roots block); `headers --diffs` is one row
    a changed leaf; `index` one row a leaf; `alloc` one row a file, or a range
    with `--ranges`.
  - A list entry's lane value is the envelope as a wire `Vec<u8>`
    (`[len u32][envelope]`); the tool strips the prefix. A delta value is
    `[tag][lane value]`.
  - Indented JSON keeps the registry's body byte for byte, only whitespace
    added (a streaming re-indent of the text, not a re-serialization).
  - `--s3` answered "not built yet" until phase 4.
- Tests: `crates/wavedb-inspect` unit tests (addresses, keys, TSV, JSON
  Lines, slots, indenting), `crates/wavedb-macros/tests/inspection.rs`
  (`TypeInfo`, `write_json`), `examples/contact-book/tests/inspect_e2e.rs`
  (every view over a database of several batches, a store left open; `pages`
  count equals the snapshot's live pages, a record found by field name,
  deltas, `--json` lines, bad requests); run with `cargo test -p
  wavedb-inspect --features inspection` and `cargo test -p contact-book
  --features inspection --test inspect_e2e`.

## Built: phase 4 (2026-12-03)

The object store as a source: `--s3`, through `wavedb-platform`'s client and
the engine's own recovery.

- **Platform**: `Bucket::list(prefix) -> Vec<Listed { key, size }>`, a
  `ListObjectsV2` loop over continuation tokens (the one-key `first_key`
  stays). It is the only new request: the inspection sends GET and LIST,
  never PUT or DELETE.
- **Storage** (feature `inspection`): `Snapshot::open_remote(bucket, prefix)`;
  `StorageShard::open_remote(remote, n, per)`; `Source::Remote(RemoteSource)`
  (`RemoteSource::list` = the shard's files and sizes in one LIST; `read_run` =
  `Remote::fetch`, a ranged GET; `layout`). What it reuses unchanged:
  `newest_cut` (the recovery's choice of the newest whole batch, per data
  shard, from the newest listed file down), `walk` over `Lane::Types` and
  `Shape::REMOTE` (the same walk, a registry of every type the headers down to
  the horizon name), `Headers` (ranged GETs of roots blocks and headers), the
  rebuild into `PageIndex`, and phase 2's `DataShard` (`take`, `take_chain`,
  `adopt` were split out of the directory walk so both sources share them).
  `ManifestInfo` gained `origin: ManifestOrigin::{Dir, Bucket, Files}`.
- **Order**: the tool sorts its rows (the snapshot keeps each chain as it
  walked it): by storage shard, then address. `roots` and `headers`
  descending, newest first; `pages` and `alloc` ascending; `--json` the same.
- **An address** is the engine's remote block: file `f` owns blocks
  `f * 2048 ..` (`FILE_BLOCKS`), so a page's file is `address / 2048` and its
  bytes the range from `(address % 2048) * 4096` of
  `<prefix>storage/<nn>/1seg/<!f:016x>` (the complement, so a LIST names the
  newest first). A page that starts in a file may run past its 8 MiB; the file
  numbers it covers are never used. `pages`, `page <ADDR>`, `headers`, `roots`
  and `alloc` print this one number; `page` reads a run the same way, with or
  without `--blocks`.
- **What the bucket holds**: `<prefix>MANIFEST` (written create-only by the
  first open: the same bytes as the directory's, so the seed and the shard
  counts are the engine's own) and `<prefix>storage/<nn>/1seg/…`, `<nn>` the
  storage shard in hex. Each file is `[roots block][header][pages]`; every
  file's roots block names, per data shard, the newest header ending a batch
  at the time it was written. `MANIFEST` facts come from that object
  (`source` `bucket`); a bucket without one (deleted, or a prefix not
  created by this engine version) gets them from its files (`source` `files`):
  the storage shards are the `storage/<nn>/` found, the data shards per
  storage shard the width of a roots block, the seed 0 and the version 0 —
  said so in the `manifest` view. No `MANIFEST` and no `storage/` is
  `NoDatabase`.
- **State as of one LIST**: each storage shard's files are listed once and
  everything is read from that list, so a file uploaded afterwards is not
  seen, and one a compaction deletes afterwards shows as an error row on the
  page or header that lay in it (never as a different database). Files are
  whole objects, so there is no torn tail; a file above a data shard's newest
  cut — a batch not ended, or a copy — is `incomplete` (its roots block, and
  the header it opens with, are read; `StorageShard::incomplete` names them).
  Headers the walk read from the cut are `live`, those below it still in
  files `dead`; a page is `live` when the rebuilt index names it, else `dead`.
- **Allocator**, as the remote compaction's survey weighs it
  (`PageStore::remote_space`): per file `blocks` = the nominal 2048 (more if
  its pages run past), `live` = the blocks live index pages take, `free` the
  rest as a `free_tail` (no `holes`, `deferred` 0): the small files an upload
  interval leaves read as mostly free, which is what compaction carries
  forward. The per-file sums equal `remote_space` (tested). `alloc --ranges`
  is the objects' contents instead: pages, live headers and each file's roots
  block as `live`, `hole` for dead bytes inside an object, `free_tail` to the
  nominal end; so the two views differ by the headers and roots blocks.
- **CLI**: `--s3 s3://bucket/prefix --endpoint <URL> [--ca <cert.der>]...`
  (`--dir`/`--s3` an exclusive clap group; `--endpoint` and `--ca` need
  `--s3`). Credentials only from `WAVEDB_S3_ACCESS_KEY`,
  `WAVEDB_S3_SECRET_KEY`, `WAVEDB_S3_REGION`; a missing one is named, a
  secret never printed. Path-style addressing (`<endpoint>/<bucket>/<key>`),
  as the platform client speaks. `manifest` has a `source` column.
- **Read-only, how it is kept and shown**: the snapshot code names no
  `put`, `delete` or `When` (a test reads the sources and fails on them),
  takes no lease and never takes part in fencing (a PUT is what a writer is
  fenced by; the reader sends none); a test lists and reads every object of
  the bucket before and after inspecting (every page, every view) and
  compares the bytes; the end-to-end test does the same around the built
  binary.
- **Different from §3**: a data shard's chain in the bucket has one header a
  file, each naming that upload's ranges, so `headers` shows the uploads, not
  the disk's settle rounds; there are no packs or torn headers on the object store (no delta slot showed
  in any test: deltas are a disk-side form of a lane's write); only
  one source a run, as §4 says (a disk database with a
  bucket behind it shows two views, the disk's pages and the bucket's).
- Tests: `crates/wavedb-platform/tests/s3_bucket.rs` (a listing across
  pages), `crates/wavedb-storage/tests/inspection_remote.rs` (object mode:
  live pages = the engine's accounting, records read back, headers hold the
  uploads; disk + object: both sources agree on the records and the seed;
  bucket unchanged; no `MANIFEST`), `crates/wavedb-inspect` (url and
  credentials), `examples/contact-book/tests/inspect_s3_e2e.rs` (the binary
  over `--s3`, credentials by environment, a missing one named). Run with
  `cargo test -p wavedb-storage --features inspection --test inspection_remote`
  and `cargo test -p contact-book --features inspection --test inspect_s3_e2e`.

## Built: phase 5 (2026-12-04)

The `layout` view of §6, whole.

- **`wavedb-wire`** (feature `inspection`, files `inspect_layout.rs` and
  `inspect_layout_impls.rs`): the trait `Layout: WaveWire` with
  `fn layout(w: &mut Walk) -> Result<()>`, a walk that mirrors `decode` over
  the same two cursors. `Walk` holds the stack's and the heap's `Lane` (a
  `Cursor` and where it starts in the record) and gives the building blocks:
  `part::<T>(".name")` (a line over what `T`'s walk reads), `line` (the same
  over a closure), `leaf::<T>()` (a part with nothing under it: `T::decode`
  over the lanes), `inner` (an `Option`'s value, whose stack lies in its
  parent's heap), `variant` (an enum's payload) and `region::<T>(count)` (a
  list's region from the heap: its `.ends` column, a line an element up to the
  limit, `path[16..n]` for the rest, the rest read and checked without lines).
  `walk::<T, S: Sink>(bytes, at, root, limit, sink)` runs one; `Sink` has
  `part(&Part)` (path, stack and heap `Span`s) and `fault(path, &Error)`.
  Impls for the numbers, `bool`, `char`, `String`, `NonZero*`, `()`, `Vec`,
  `ThinSlice`, `[T; N]`, `Option`, tuples, `BTreeMap` (`.keys`, `.values`) and
  `Wire<T>` (as its `T`).
- **`wavedb-wire-codegen`** (`layout.rs`): the derive emits `Layout` inside
  `if_inspection!` for named, tuple and unit structs and enums, **whether
  `Inspect` is derived or not** (`no_inspect` skips only the JSON), so `Id`,
  `LocalId`, every `#[wavedb]` type and `{Name}PivotId` have one.
- **`wavedb-core`**: hand impls for `U48` and `Succession` (`.tag`, then
  `.CreatedAt` / `.Next`) in `inspection.rs`; `Registry::write_layout` (a
  `match` on `STRUCT_HASH`, body and pivot alike, generic over the sink) beside
  `write_body`; `Described` gained the supertrait `Layout`,
  `write_pivot_layout`, and the free `write_layout_of::<T, S>`; the arms are
  emitted by `expose_server!` in `InspectRegistry`
  (`crates/wavedb-macros/src/expose_inspect.rs`). `BlockDescriptor` needed
  none: no stored type holds it.
- **`wavedb-inspect`**: `views/layout.rs` and the subcommand `layout <ADDR>
  [--blocks N] [--record AT] [--elements N|all]` (`--help` documents each
  column). The envelope is walked by the view (`struct_hash`, `meta_len`,
  `metadata` through `Layout for Metadata`, `body` through the registry; a list
  entry's `len`; a pivot's `struct_hash`; a delta's `op`; an id-only entry has
  no line). `Table` gained columns only JSON carries (`error`).
- **Output**: TSV `slot record path stack_at stack_len heap_at heap_len`;
  `--json` the same fields and `error`. A range of no bytes prints `-`
  (`null`). A heap offset counts the value's whole stack before it, so
  `at + offset` is the byte in the page's decoded body.
- **Tests**: `crates/wavedb-wire/tests/layout_rows.rs` (reference rows for every
  kind of field, the limit) and `layout_tiling.rs` (the tiling over many values,
  the faults),
  `crates/wavedb-core/src/inspection.rs` (`Id`, `LocalId`, `U48`, `Succession`,
  `Metadata`), `crates/wavedb-macros/tests/inspection.rs` (a `#[wavedb]` body
  and its pivot), `crates/wavedb-inspect/src/views/layout.rs` (the envelope per
  slot kind over a fake registry), `examples/contact-book/tests/inspect_layout_e2e.rs`
  and `inspect_layout_flags_e2e.rs` (the binary: paths, envelope, every live
  record tiled; `--record`, `--elements`, `--json`). Run with `cargo test -p
  wavedb-wire --features inspection --test layout_rows --test layout_tiling`,
  `cargo test -p wavedb-wire -p wavedb-core -p wavedb-macros --features
  wavedb-wire/inspection`, `cargo test -p wavedb-inspect --features inspection`
  and `cargo test -p contact-book --features inspection --test
  inspect_layout_e2e --test inspect_layout_flags_e2e`.
- **Different from §6**:
  - **Tiling.** A part with parts under it keeps its own slot (a list's count,
    an `Option`'s flag, an enum's tag and payload length) in its line, so the
    parts with none under them do not cover those bytes alone. What holds, and
    is tested, is that every byte is in some part, the parts over one byte are
    a chain (each under the one before it, never two unrelated parts), and a
    heap byte of a part with children is covered by a child.
  - **Lines are delivered at the end of the walk**, not streamed: a part's
    heap range is known only when its children are read, and a part comes
    before them. The sink is still generic and gets the lines in order, those
    up to a fault included, then `fault(path, error)`.
  - **One line without elements** is any list whose elements have no heap bytes
    (bytes, numbers, a derived type of fixed fields: `!HEAP`, a superset of
    `LENGTH_ONLY`), and an array of them.
  - **Faults** are `path error: why` in the listing (`path` and `error` apart
    in JSON, ranges null); the path is the deepest part that failed, and an
    element past the limit is found (`path[i]`).
  - **Enums**: the variant is a line `.Name` under the enum's own (whose stack
    is the tag and length, and whose heap is the payload); a variant with no
    fields has a line with no ranges.
  - `Registry::write_layout` returns `WriteError`; the walk's fault also comes
    through the sink.

## Built: phase 6 (2026-12-04)

`index` drawn as a tree, one row an entry, and a leaf filter (§7), whole.

- **Snapshot additions** (`wavedb-storage`, feature `inspection`,
  `inspection/index_view.rs`): `LeafInfo::keys`, the key each entry's quantum
  stands for, from the engine's own `Bits::plus` (the leaf's start plus the
  quantum at its resolution, trailing zero bytes trimmed); `IndexNode::ram_bytes`,
  from a new `Inner::own_ram_bytes()` that `Inner::ram_bytes` now uses. Nothing
  else was needed: the leaves are in key order in `SlotIndex::leaves` and each
  node says how many hang under it (`Leaves(n)`), so one walk down the nodes
  takes them as it meets them.
- **The view** (`wavedb-inspect`): `views/index.rs` (the leaf rows, the entry
  rows, the `--leaf` filter and the selection of slot indexes shared by the
  forms), `views/index_tree.rs` (the drawing and its counts) and
  `views/index_json.rs` (the nested document). `Output` gained `Tree { lines,
  docs }`: text lines, or one document a line under `--json`. The subcommand's
  `--help` documents every level and every column.
- **Forms**: `index` (a row a leaf, as before), `index --entries` (the §7
  columns), `index --tree [--depth nodes|leaves|groups|entries]`; all three
  take `--type` and `--leaf START` (hex, `0x` accepted; the leaves whose printed
  start begins with it, with the nodes above them). `--json`: JSON Lines of the
  rows, or with `--tree` one document a slot index: `slot`, `sshard`, `dshard`,
  `nodes`, `node_bytes`, `leaves`, `leaf_bytes`, `entries`, and `root`, a node
  (`kind`, `offset`, `cons`, `prefix`, `children`) over nodes or leaves (`kind`,
  `start`, `bits`, `n_entries`, `n_groups`, `bytes`, `counted`, `groups`,
  `entries`; a group has `first`, `base`, `address_factor`, `size_factor`; an
  entry `quantum`, `key`, `flags`, `count`, `group`, `page`, `blocks`, `tail`).
  `--depth` also bounds the document.
- **Tests**: `crates/wavedb-inspect/src/views/index_tree.rs` (a synthetic index
  with a root over two inner nodes: the drawing, `--depth`, `--leaf`, the
  document), `examples/contact-book/tests/inspect_index_e2e.rs` (a database of
  1 200 contacts of 5 KB over three batches: the counts of leaves, groups,
  entries and nodes agree across `--tree`, `--entries`, `--json` and plain
  `index`; the key property below) and `inspect_index_filters_e2e.rs`
  (`--leaf` and `--depth`; the help; bad requests). Run with `cargo test -p
  wavedb-inspect --features inspection` and `cargo test -p contact-book
  --features inspection --test inspect_index_e2e --test
  inspect_index_filters_e2e`.
- **The key a quantum stands for**, tested over every entry that names a page of
  a page or pack slot: the page's first key is **at or after** the entry's key,
  and the page's **last** key is before the next entry's key in the leaf (the
  stronger form of "first key before it": a page lies inside its entry's quanta).
  It holds exactly, runs and tails included. It does not apply to delta pages,
  whose records are a lane's changes, not its keys, so they are left out.
- **Different from §7**:
  - The heading counts what is shown: under `--leaf` it counts the kept leaves
    and the nodes above them, so every form agrees with the others for the same
    arguments.
  - A leaf or key of no set bit prints `0`, not nothing, in all three forms (and
    in plain `index`, whose `start` column printed an empty cell before).
  - The root node has no `prefix`.
  - The end-to-end database has several leaves a slot under one node, not inner
    nodes below the root: a node holds inner nodes only past 128 leaves, and
    leaves come a few a hundred pages (a 40 MB database of 20 KB records made 23
    leaves in 80 seconds). Nested drawing, `--leaf` above nested nodes, and
    `--depth` are tested over a synthetic `SlotIndex` instead.
- **What the tree showed** in a kept bench database (`Thing`, 3 data shards, 197
  leaves of which 125 hold one entry, 101 of those at resolution 60 or finer):
  a cut that opens a leaf past its neighbour's quanta gives it the resolution
  `span + 6` bits, `span` being where the *page's own* keys differ (RFC 0082's
  `SPREAD`); keys minted by `key_nanos` are bursty (milliseconds times 1e6 plus a
  counter), so a page is one burst whose keys differ only in the counter, its
  leaf is resolved 62 to 65 bits fine and reaches only 2^-46 of the key space,
  and the next page, a millisecond burst away, falls outside it and opens a leaf
  of its own, again.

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
