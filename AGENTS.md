# AGENTS.md

This file provides guidance to coding agents (Claude Code and others) when working with code in this repository.

## Docs describe the TARGET, not the code

This is a clean rebuild of WaveDB. Every README (root and per-crate) describes the
**target** architecture; much of it is not built. Before assuming a crate, API, or
mechanism exists:

1. Check `Cargo.toml` workspace `members` vs `exclude` — excluded crates do not build.
2. Check `rfcs/` — the numbered design + progress record. `rfcs/README.md` indexes
   every idea with its status and opens with a "Current state" snapshot; filename
   markers (`WIP`/`PLANNED`/`PLANNED-LOW`/`DEPRECATED`) show what is in flight,
   planned, or dropped. (This corpus replaced the former `todo.md`/`todo_done.md`.)

When an idea lands or changes, add or update its RFC in `rfcs/` (process in
`rfcs/0000-rfc-process.md`). READMEs carry `> Status:` blocks where a documented
mechanism isn't built yet — keep that honesty when editing docs.
Smaller deliberate deferrals — "simple now, better later" — live in
`docs/improvements.md`; an entry that grows into a design becomes an RFC.

## Commands

Development runs inside the Nix dev shell (`nix develop`); CI does the same. If already
in the shell (direnv), plain `cargo` works. The pre-commit bar:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets   # zero warnings (pedantic + nursery are warn = live)
cargo test --workspace                   # all green
scripts/check_file_length.sh             # 350 non-test lines per .rs file
```

Other commands:

```sh
cargo test -p wavedb-core                          # one crate
cargo test -p wavedb-storage --test nonunique_collection   # one integration test file
cargo test -p wavedb-core collection::             # filter by test name/path
cargo doc --workspace --no-deps                    # doc build (CI-gated)
cargo deny check                                   # license/advisory audit (CI-gated)
cargo nextest run --workspace --tests --release    # CI e2e job
nix build .#wasm                                   # size-optimised wasm artifact
# browser-only tests (IndexedDB store), from crates/wavedb-wasm — needs the
# nixpkgs chromedriver (the one wasm-pack downloads can't run on NixOS):
nix shell nixpkgs#chromedriver --command bash -c \
  'CHROMEDRIVER=$(which chromedriver) wasm-pack test --headless --chrome'
scripts/browser_demo.sh    # M5 exit: live node + browser demo (starts the
                           # contact-book example node, handles chromedriver)
scripts/registry_size.sh   # per-struct wasm cost of the exposure match
                           # (examples/registry-size at widths 1/16/64)
# probe: one line per settle round naming what its window holds, and a
# `reads` line per 20 000 typed reads and per bench phase (record- and
# page-cache hits, page read and decode time by part, what the record
# cache's log holds live and dead)
# a `memory` line per bench phase and per upload (the process heap — live,
# peak since the last line, allocations, from a counting allocator — beside
# what the store accounts for: caches, page indexes, heat stamps, pages
# not yet uploaded)
# (wavedb-storage `probe` feature; a probe build records no bench rows)
WAVEDB_PROBE=/tmp/probe.log cargo test -p wavedb-storage --features probe --test durability
(cd benches && cargo build --release --features probe --bins && \
  WAVEDB_PROBE=/tmp/probe.log target/release/bench --only wavedb --workload micro --tier smoke --force)
scripts/probe_summary.sh /tmp/probe.log 1000 4250545245450001=bptree   # KiB per round by component
# `wavedb/multi` on micro runs on a node's workers (`Router::start`,
# `benches/src/systems/node.rs`), one consumer per worker
# micro benches (criterion, one thread; clock pinned): decode against view,
# and a micro page read from its bytes (RFC 0076)
cargo bench -p wavedb-wire --bench views
cargo bench -p wavedb-storage --bench page
```

Toolchain is pinned by `rust-toolchain.toml` (1.99.0, edition 2024, includes
wasm32-unknown-unknown). Never build against anything else.

## Hard rules (breaking one is an architecture change)

Full rationale in `docs/development_standards.md`. The load-bearing ones:

- **No `dyn`, no sum-type registries.** All dispatch is a generated `match` on the
  64-bit `STRUCT_HASH` to concrete, monomorphized arms. This applies to macro
  expansions too — no fn-pointer tables, no runtime registration.
- **No serde.** Byte layouts are the `WaveWire` codec (`docs/wire_format.md`):
  `[STACK fixed-size][HEAP variable]`, little-endian, `usize`/`isize` never encodable.
  One exception, the way `probe` is to "no unsafe": `serde` and `serde_json`
  only under `wavedb-wire`'s `inspection` feature (RFC 0089) — JSON of a
  decoded value for the inspect tool, never in a production build; the derive
  wraps its impls in `wavedb_wire::if_inspection!`, so no deriving crate
  declares the feature. Beside `Inspect` the same feature has `Layout`, a
  walk mirroring `decode` that reports where each part of a value lies in its
  stack and heap (the inspect tool's `layout` view; the derive emits it for
  every type, `no_inspect` or not).
- **`seahash` is pinned `=4.1.0`** — STRUCT_HASH identity is load-bearing; never loosen.
  It is vendored in `crates/seahash` (safe, `const fn`, edition 2024 — thanks to Redox OS);
  `tests/golden.rs` there pins its output to the published 4.1.0 bit for bit, and a
  change to the algorithm is a change to every stored identity.
- **Everything that reaches stored bytes folds into `STRUCT_HASH`.** Fields, shape,
  `#[wavedb::key]`, and every `#[wavedb::list]`
  declaration **including their order** (RFC 0051), and every
  `#[wavedb::pivot]` declaration in order (RFC 0075) — as a synthetic `#name`
  hash entry when it isn't a real field. The engine does **no** migration (RFC 0040), so the only
  coherent answer to "can I change this on live data?" is that changing it yields a
  **new type** and moving the data across is application code. Never add a knob that
  touches stored bytes without folding it: a knob that can be flipped in place is a
  knob that silently falsifies whatever guarantee it declares. Behaviour that never
  reaches disk doesn't fold.
- **No format versioning pre-release (policy).** `FORMAT_VERSION` pinned at 1; on-disk
  layouts change freely between commits with no bump, no migration notes. An older
  database is simply unsupported.
- **No `unsafe`, no locks, no atomics.** Every crate root holds
  `#![forbid(unsafe_code)]`; a store is used from one thread (`Cell`/`RefCell`).
  Two exceptions. `crates/tools` is the one crate where `unsafe` is
  allowed: low-level building blocks (`TaggedBox<T>`, a box with a `u8` in
  its pointer's top byte), each `unsafe` block under a `// SAFETY:` comment
  (`clippy::undocumented_unsafe_blocks` denied there) and tested on its own —
  `unsafe` code goes there, not into another crate. The other is
  diagnostic: under wavedb-storage's `probe` feature the counting allocator
  (`probe_memory`) is `unsafe` and atomic, in that module alone — a plain
  build forbids it (`cfg_attr(not(feature = "probe"), …)`).
- **Errors are typed per layer** (`wavedb_wire::Error`, `wavedb_core::Error`,
  `StorageError`, net/node/client errors). Never fabricate a foreign layer's error
  inline — convert at the documented seam (`StorageError` → `core::Error::Backend`,
  core → `NodeError::from_core`, etc.). No `unwrap`/`expect`/`panic!` in library paths.
- **File budget: 350 non-test lines per `.rs`** (colocated `#[cfg(test)]` doesn't
  count). Over budget ⇒ split by layer. Complexity thresholds live in `clippy.toml`
  only (single source of truth, ratchet down only) — don't repeat numbers in docs.
- **`async` end to end**; the engine's futures are deliberately non-`Send`
  (one executor per thread: Embassy carriers in the node, RFC 0066) —
  `#![allow(clippy::future_not_send)]` at crate root is the established stance
  in core/storage/quick-node.

## Architecture (bottom-up)

Dependency chain: {`wire`, `platform`} → `core` → {`macros`, `storage`} → `net` →
`quick-node` → `wavedb` → `wavedb-wasm`; `tools` (no dependencies) sits below
them all, for whichever needs it. `wavedb-inspect` (RFC 0089, off by default,
empty unless its feature `inspection` is on) sits beside `quick-node`: `core` +
`storage`, one binary per application.
The schema crate compiles into client and node — the schema IS the protocol; there is
no DTO layer and no query DSL (filtered reads = `#[server]` functions).

- **wavedb-platform** — the native ⇄ browser seam, cfg-switched (no traits): `time`
  (`SystemTime` / `Date.now()` — `SystemTime::now()` **panics** on wasm32; + `sleep`), `s3`
  (native only: the object-store client half — ranged GET, conditional PUT,
  DELETE, one-key and prefix LIST, SigV4 over RustCrypto; HTTPS to an `https://`
  endpoint by rustls on *ring*, Mozilla's roots plus `Bucket::trusting`;
  RFC 0070),
  `rand` (`RandomState` keys / `window.crypto`), `http` (the tunnel's **client half**:
  hand-rolled TcpStream POST / `fetch` + streamed body), `ws` (the WebSocket client
  half: hand-rolled RFC 6455 / browser `WebSocket`; `Conn::split()` for reader-task
  patterns), `task` (browser only: `spawn_local` and `spawn_detached`, which runs the
  client manager there — natively it runs on a carrier), `io` (native sockets from
  `async-io`, a node's listeners an `SO_REUSEPORT` group on Linux via `rustix`;
  protocols are generic over `embedded-io-async`), `limits` (native: the
  open-files soft limit raised to the hard one, since a node holds every data
  file open — RFC 0071) and `carrier`
  (native: an OS thread running one Embassy executor whose tasks come from
  static pools — the node runs on these).
  Everything above must route clock/entropy/client-HTTP through it — never name
  `SystemTime` or a socket directly.
- **wavedb-wire / wavedb-wire-derive** — standalone `WaveWire` codec (no STRUCT_HASH,
  no engine coupling) + derive. Gotcha: `#[derive(WaveWire)]` emits absolute
  `::wavedb_wire::` paths, so any crate using it needs `wavedb-wire` as a direct dep.
  The pipelines are the one way in and out (RFC 0092): `encode(&v).to_bytes()`,
  `encode(&v).wire()`, `decode(&b).value::<T>()` / `.view::<T>()` / `.wire::<T>()`,
  with stages `.checked()` (feature `validation`: `[crc32][wire]`, every
  disk/transport boundary uses it), `.compress()`, `.encrypt()`; no free
  `to_wire`/`from_wire` functions, no structure hand-rolls a byte layout. Bytes out
  are a `ThinSlice<u8>` (a plain encoding is written once into a block of its exact
  length through the `Out` sink that `encode_stack`/`encode_heap` take; a stage costs
  one copy); a caller that needs a `Vec` converts at its edge. A developer's type
  may hold `Vec<T>` or `ThinSlice<T>`: the same bytes.
  Every type also has a **borrowed twin** (RFC 0076): `type Ref<'a>` + `view`
  (`decode(&bytes).view::<T>()`, one checked walk, `&str`/`&[u8]`/`ListRef` where
  decode copies), the derive emitting `NameRef<'a>` beside `Name` with
  `From` back (and `TryFrom<Wire<Name>>`); `Wire<T>` is the one-buffer `Send` owner.
  `Wire<T>` is itself `WaveWire` with `T`'s exact bytes, so a `#[server]` fn
  returns what it read (`Result<Vec<Wire<T>>>`) and nothing is re-encoded. Both
  derives (this one and `wavedb-macros`') expand through `wavedb-wire-codegen`;
  a hand impl of a heap-free `Copy` type adds `wavedb_wire::own_view!()`, a
  derived one `#[wave_wire(own_view)]` (`Id`, `LocalId`, every `{Name}PivotId`).
- **wavedb-core** — `Id` (`KEY u64 · TENANT u48 · FLAG 1 · SALT 15`), `LocalId`
  (80-bit, tenant-stripped), `U48`, `Metadata` (version chain + `pivot_id` back-link +
  permission), the `Store` trait (`get`/`get_of`/atomic `apply`, and
  `apply_durable` — resolves once the batch is durable; defaults to `apply`,
  and every forwarding store must forward it), `Durability<S>` (a store
  whose `apply` goes durable on a flag — every `_durable` operation is its
  plain twin over it, RFC 0072 §12), ordered **lanes** in the same seam
  (`Write::Set(lane, key, value)` / `Write::Unset(lane, key)`, and their
  asserting twins `SetNew` / `UnsetPresent` for a caller that knows the
  key's prior state — checked by the in-memory stores always and by the page
  engine in a debug build, RFC 0087 §4 —
  `scan(lane, &Span)` — `[lo, hi)`, either way, past a skip, to a limit —
  and `count(lane, lo, hi)`; `read_span`/`read_count` answer them for a
  sorted map), the `Store`-generic `Chain<P>` every index is (the key range
  `[pivot Id 16 B][declaration u8]` of its lane, each entry `field ‖ anchor`
  keyed by `SecKey`; an insert or removal is one blind write, `scan_from` /
  `scan_skip` / `scan_back` read 256 entries a scan — RFC 0078 §7),
  `Collection<T>` (the developer surface over the chains),
  `record.rs` (envelopes, id minting, `plan_chained_save`), `Overlay` (batch-pending
  read view so multiple plans on one chain compose into one atomic batch), and the
  `expose` module (`Command`/`Reply`/`Exposure` — the registry contract).
- **wavedb-macros** — `#[wavedb]` computes `STRUCT_HASH` (SeaHash over
  name+shape+fields — any schema change = new type), emits `WaveWire`, generated
  `{Name}Pivot`/`{Name}PivotId`, per-command exec steps `__wavedb_{get,save,insert,update,remove,all}`,
  per-type `static StructStorage` slots (native only; wasm expansion omits them), and
  secondary-index hooks from `#[wavedb::pivot(field)]` (a pointer chain each, its
  declaration folded into the STRUCT_HASH as `#pivot{i}`), and natural-key anchors
  from `#[wavedb::key(f1, …)]` (NonUnique only; emits `natural_key()` — seahash
  of the fields' wire bytes — and folds the declaration into the STRUCT_HASH,
  so changing the key is a schema change), and **declared lists** from
  `#[wavedb::list]` (field-level) / `#[wavedb::list((f1, f2))]` (struct-level,
  composite) — one more chain per
  declaration, this one holding **whole records inline**, sorted by that
  property, with `listed_by_*` / `_at_page(page, page_size)` / `_len` readers and the same
  `by_*` / `by_*_range` lookups a pivot gets, records inline (a pivot and a
  list on one ordering is a compile error: the list already answers it —
  RFC 0075). **A list is the
  only way to ask for duplication** (RFC 0054); declarations *and their
  order* fold into the STRUCT_HASH (RFC 0051). `#[server]` emits a fn-type
  (own STRUCT_HASH + dispatch), the body retyped onto `ServerDb`, and a client stub.
  `expose_server!`/`expose_client!` are the **declared allowlist registry**: one match
  per operation over exactly the listed items; unlisted/excluded/wrong-shape all refuse
  as uniform `UnknownStructHash` (deliberately indistinguishable — security).
  **Side features (no-leak contract)**: a crate expanding these macros declares
  features named exactly `server-side`/`client-side`; body + dispatch +
  `expose_server!` compile only under `server-side`, stubs + `expose_client!` only
  under `client-side` (fn-type/STRUCT_HASH always). Deployed binaries pull the schema
  `default-features = false` + their side — the other side is never *compiled* in
  (the cfg is the guarantee, not LTO). Server-only helpers outside `#[server]` bodies
  carry the cfg by hand; wasm32 + `server-side` is a `compile_error!`. Defaults keep
  both on so schema-crate tests run the full loop. `expose_server!` also emits
  `wavedb_quick_node::node_tasks!(ServerRegistry)` — the node's Embassy tasks made
  concrete for the registry (static pools need the concrete type, RFC 0066) — so a
  schema crate's `server-side` feature must enable an optional `wavedb-quick-node`
  dependency (native target).
  **Inspection (RFC 0089)**: `expose_server!` also emits `InspectRegistry`
  (`wavedb_core::inspect::Registry`: names, declarations in order, a body decoded
  straight to JSON) inside `wavedb_core::wire::if_inspection!`, so it exists only
  when `wavedb-wire`'s feature `inspection` is on (and under `server-side`) — the
  schema crate declares **no** feature for it, only an app's inspect binary does
  (`contact-book`'s `inspection` enables its optional `wavedb-inspect` dep). Never
  in `default`: features unify, so the binary is built on its own.
- **wavedb-storage** — the node engine behind `Store`: per shard, **data files**
  of 4 KiB blocks named by the block each starts at (16 hex digits, found by
  listing the directory; writing only appends, a file closes at
  `StoreOptions::file_bytes`, 10 GiB — RFC 0071), an ordered page index per
  registered slot (RFC 0078: pages hold contiguous ranges of byte keys — an
  anchor's the `Id`'s 16 big-endian bytes, a lane entry's its chain's prefix
  and its own — found through a radix tree of 16-byte nodes reading windows
  of the key's bits, down to one-block leaves of up to 1024 entries of 40
  bits (48 in a declared list's lane, `StructStorage::counted`: quantum
  from the leaf's start, flags, count, address and size) in groups that
  reach their pages by base block; a page its group cannot reach starts a
  group, keys sharing 64 bytes are cut as a run — RFC 0082; a page over
  target is cut on a quantum boundary in the round that rewrites it, and a
  round that changes a page of more than one block in one span — appends
  past it, an update or a removal in it — writes the span alone under an
  entry of its own, the page named either side (RFC 0081 §2–§3, `partial`;
  a run named twice, or a pack's, is counted in RAM, `shares`; past
  `StoreOptions::index_budget_bytes` of entries a clean index would not
  hold, a batch's first round merges them, `consolidate`, §6) — a page is
  read through its entry, which may cover less than it holds; a round's
  small pages share one run, a section per slot (`pack`); a lane's writes
  to an entry that has a page are **deltas** (RFC 0087 §3: records of a
  delta slot beside the lane's, a set or a tombstone per key, folded into
  the page by the round that finds an entry at 4 of them; on a disk store,
  `StoreOptions::deltas`) and a counted lane's counts stay exact through
  them, from the asserting writes' priors (`priors`); a lane
  scan merges the pages, their deltas and the record cache's ordered keys, and passes a
  counted page the span covers whole by its count when the cache holds
  nothing of it unsettled, 255 meaning "read it"), `SlotPage`
  (checked-wire envelope, zstd per page with no dictionary — RFC 0081 §9;
  the body columns — keys (one width, or their ends), value ends, values —
  held as read, one buffer, with
  the writes since beside it until an encode seals them, RFC 0076),
  **no journal** (RFC 0072): `apply` commits a batch to the record cache
  and returns; a **settle cycle** (every 200 ms on a node — a tick with
  nothing written opens none) marks the logs' ends and settles them in
  bounded rounds, each one window `[pages][header]` at the end of the active
  file, the header — whole blocks, sized to what it names, a trailer in
  its last block saying how long it is (RFC 0079); one that fits after the
  page of the window's last block, a one-block run, is written in that
  block, so a durable round of small pages is one block (RFC 0081 §1) —
  naming the addresses the round changed (and in
  its spare room restating those of the type restated longest ago); the
  round that ends the batch says so, and **one barrier** makes the batch
  durable — inline, or on the worker's helper thread (`use_barrier`,
  RFC 0067 §4). `apply_durable` waits for it (a store nobody ticks settles
  inline); everything committed before a durable write on the same store is
  durable with it — on a node, the same shard.
  On open, nothing is replayed: the newest whole batch's header — found from
  the newest data file's last block: a storage thread's roots block, or a
  header's trailer, back by `prev` to the newest header ending a batch in a
  store writing its own files, which writes no roots block (RFC 0081 §1) —
  roots a walk back along each type's `last` and down by `prev` (every link
  to a header carries its size: one read each) while a registered type is unnamed, never
  below the root's `horizon` (a type unnamed there is new, and empty); only
  the newest batch can be cut by a crash, its pages checked by crc. A store
  dropped settles what it holds. The same header and walk serve the object
  store. Per-type routing is compile-time (`StructStorage` statics are
  declarations: the hash); the per-type state (its page
  index) belongs to the open store (RFC 0067 step 1), and so does the
  record cache — one log per type in chunks + one Dashtable-shaped index;
  settledness is a cursor, eviction compacts settled chunks that are mostly
  superseded copies and only then drops settled chunks, and
  `under_pressure()` says when the unsettled bytes pass `pressure_percent`
  (50) of the record budget — the caller settles then (RFC 0068). Compaction
  carries the runs of the data files worth emptying (≥ `victim_free_percent`
  free, 50; the oldest and emptiest first, an address being an age) forward
  into the active one, compressed again at the cleanup's zstd level (19,
  against the write path's 3) — after restating every address, so no header
  in them is live; with no file to empty it restates nothing — and once a
  batch over the moves is durable, cuts the free tails and deletes the
  emptied files. Its merges take the holes beside them, and merge a cold
  range (all its pages behind the newest quarter of the files) into full
  pages, a recent one to half (RFC 0081 §7–§8); its regroup takes back the
  groups a span over a cold page starts (the whole group moved, RFC 0081 §3);
  stepped, on the node's triggers (daily UTC time, disk ceiling, free
  share, a quiet spell after writes, an index past its budget by such
  groups — RFC 0071, RFC 0081 §6–§7).
  A database created with `StoreOptions::remote` (`Server::object_store` on a
  node) keeps its pages in an S3-compatible object store, the disk caching
  them (RFC 0070 phase 3): settle rounds flag the pages they write, `upload`
  rebuilds the object store's pages meeting each flagged page's key range
  (its own ordered index over the same keys, 128 KiB pages, files of
  `[roots block][header][pages]` under `storage/<n>/`, the header whole
  blocks sized to what it names), and the
  remote indexes ride the disk's headers; the mode is fixed in the
  `MANIFEST`. Past the compaction ceiling the least recently used uploaded
  pages leave the disk (phase 4): a read of one goes to the object store, a
  write brings its page back before it commits, so a settle never meets
  an evicted page. A database whose disk is gone opens from its files
  alone (phase 5): the same headers and walk, so no snapshot object is
  needed; only a **cut** (an upload that
  left nothing waiting) is recovered, so no batch comes back in part.
  **Object mode** (`PageStore::open_object`, `Server::object_mode`; phase 6)
  has no disk at all: pages in RAM until uploaded and as a cache, no
  settle to disk — a write is durable once an upload carries it, on 8 MiB or
  `upload_interval` (10 s) — every open a recovery from the files; no
  lease, but every file is PUT create-only, so a second writer on the
  prefix is `Fenced`, never merged. The object store **compacts by file**
  (phase 7, `compact_remote`): a survey run like a recovery finds the
  horizon and the files nothing names (the store, the newest cut, the
  disk's two newest batches), which are DELETEd blind; mostly free files below the
  horizon have their pages carried forward first. `convert(dir, types,
  options, Backend)` moves a database from or to disk mode offline (the
  object store's files are kept on the way down). A store
  is used from one thread: plain cells, no lock, no atomic; `Send`, not `Sync`. **One open `PageStore`
  per data directory** — every data file is locked while open, a
  second open is `EngineBusy` — and stores over different directories coexist
  in one process. A database is **sharded** (RFC 0067): `MANIFEST` (magic,
  version, the data shard count `P` — 64 on a node — and the **storage
  shard** count `S` dividing it — 4 on a node — both fixed at creation, the
  seed and the mode; RFC 0071 §2, RFC 0073) + `storage/00../`, one directory
  of data files per storage shard; each data shard a `PageStore` (its
  directories, caches, headers), data shard `p` writing through storage
  shard `p / (P / S)`. One data shard per storage shard writes its own files
  inline (`Storage::Own`: the client cache, `PageStore::open(dir)` — a
  database of one shard, the same shape); several share a **storage
  thread** (`Storage::Shared`) that owns the allocator and the files: a
  round **reserves** its window by message and awaits it (`wait::Gate`
  keeps the round's directories its own), hands the built window over and
  reads it from RAM until it lands; the thread writes what gathered every
  200 ms — runs end to end as one write — plus a **roots block** naming
  every data shard's root, and one `fsync` (on its helper) makes every
  sealed batch in it durable. A reopen roots in the newest whole roots
  block, each data shard walking from its root through its own read
  handles (`open_shards`; storage shards reconstruct in parallel,
  `open_shards_with`); compaction is an evacuation the storage shard
  directs. With an object store, a **remote thread** per storage shard
  assembles its data shards' uploads into one file — their sections
  reserved, built at their bases, PUT together — headed by a roots block
  of its own, and compacts by the data shards' reports.
  A record lives in shard `seahash(owner bytes) % P` (`core::placement`).
- **wavedb-net** — hand-rolled minimal HTTP/1.1 POST as a **dumb tunnel**: no headers,
  cookies, or status semantics as API; the body is a self-contained
  `Request { tenant, CommandFrame { struct_hash, command, payload } }` and a WaveDB
  refusal is a 200 carrying `NodeError`. Functions and structs share one hash space —
  a fn call is indistinguishable from an object op at the frame level. `NetClient` +
  `frames::FrameReader` are target-independent (POST/body via `wavedb-platform`);
  only the server half (`net::http`) is native-gated. **Every exchange routes through
  `net::manager`** — one never-ending background task per process (M7, user-directed):
  it runs all POSTs, multiplexes all watches of one `(addr, identity)` over ONE
  WebSocket connection (`Hello` once, per-topic subscribe, fan-out; lifecycle owned by
  the manager loop), and can watch over plain HTTP instead ("anything new?" polls —
  `net::sync`, reserved hash `"WDB.SYNC"` routed before the registry; **stateless**:
  each declared topic carries an instant cursor and the node answers by navigating
  the recency/dead logs or the Unique chain (`Command::Changes`) — no per-session
  node state, an outage or restart loses nothing; same-record writes within one tick
  coalesce to the live state).
- **wavedb-quick-node** — library (no bin): `Server::new(REGISTRY).data_dir(d).serve(addr)`;
  `.threads(n)` workers each **own** a contiguous range of the data shards — their
  `PageStore`s move onto the worker's thread, operations are plain calls there
  (the storage shards' threads start with the database, `.storage_shards(n)`,
  4 by default — RFC 0073),
  and a BG task beside the jobs opens a settle cycle per 200 ms tick and steps
  it when they leave room — first when a durable write waits on it, whose
  batch it opens at once rather than on the tick (woken by every job;
  RFC 0067 step 4, RFC 0072 §12; one executor per thread, no `unsafe`).
  `Router::maintain` asks every worker to settle or evict now, as a job
  (a benchmark's phase boundary). A frame with its
  `durable` bit set (and a durable `NodeOp`) runs its step over
  `Durability::new(store, true)`, the owner held until the shard's batch is
  durable (RFC 0072 §12). Each worker also
  **accepts its own connections** — one listener per worker, an
  `SO_REUSEPORT` group on Linux (`Listener::bind_many`; one listener
  elsewhere) — and routes every operation by owner, to its own queue or
  another's; a topic's subscriptions live on its owner's worker, which
  publishes straight into each session's outbox (step 5). On shutdown each
  worker closes and drops its stores before reporting. Node-side seeding goes through
  `RouteHandle::new(&bound.route(), tenant)` — each op on its owner's shard.
  `expose_server!` also emits `StorageRegistry`, so `.registry(REGISTRY)` alone opens
  the `PageStore`. Gates 4–6 (permission/validate/preprocess) are an M8 seam.
- **wavedb (client)** — `Db::connect(addr, user, tenant)` (transport-only) and the
  M6 `Db::open(CLIENT_REGISTRY, addr, user, tenant, app)` family attaching the local
  **write-through cache** — WaveDB caching WaveDB, cfg-switched like the platform
  seam: native = `PageStore` under `~/.cache|XDG_CACHE_HOME|%LOCALAPPDATA%`
  `/<app>` (the app is the leaf directly under the base, XDG-style, no shared
  `wavedb/` parent; auto-created; `open_at` for an explicit dir) on a
  **carrier of its own** with the 200 ms settle tick, reached through a
  proxy `CacheStore` by channel at the `Store` seam (`cache::native`,
  RFC 0072 §11; dropping the last `Db` settles and closes it before
  returning), wasm =
  `wavedb::cache::IdbStore` (`wavedb-wasm` only re-exports it). Both
  suspend, so every mirror takes the cache's turn (`cache::Turn`). Semantics
  (`client_cache.rs`): **node-first** — acknowledged ops mirror best-effort under
  node-minted ids (`Collection::adopt`; `All` frames carry `(Id, T)` for this);
  reads fall back only on `Error::Transport` and only when the cache holds the
  answer (absence propagates the fault; refusals never fall back); an offline
  Unique save queues (W8), other offline writes refuse, and a `_durable` one
  always refuses offline. `db.local()` is the cache's direct `LocalHandle`. One
  engine per process ⇒ a `Db::open` client and a node never share one (tests run
  the node as a child process — see `local_cache_e2e.rs`). Typed calls spell
  `T::get(&db)` / `v.save(&db)` / `T::collection(pivot)` via the `DbHandle` seam —
  a `get` returns `Option<Wire<T>>` and every walk yields `Wire<T>`, read by
  `.view()?`, owned by `.try_into()?` (RFC 0076; `DbHandle::Error` takes wire
  faults, so `?` works anywhere; a walk's item frame is `expose::framed`, its
  head then the record's body, so the client's `Wire` is the frame itself) —
  every write with a `_durable` twin (`v.save_durable(&db)`,
  `col.insert_durable(&db, v)`, `T::create_pivot_durable(&db)`, …) answered
  once durable on the node — one `durable` bit on the `CommandFrame`;
  `ServerDb` mirrors it node-side for `#[server]` bodies, plus
  `db.lock(&[Owner])`: owners held across awaits (leases, RFC 0067 §5) — all
  in one call, nothing reached past them (`Error::LockOrder`). Live sync (M7):
  `db.watch_unique::<T>()` / `db.watch_collection::<T>(pivot)` (token required)
  yield typed `WatchEvent`s and mirror each into the cache before yielding; watches
  multiplex through `net::manager` (one WS connection per identity), or poll over
  HTTP with `db.watch_via_polling(interval)`.

## Data-model invariants

- `save` is an upsert — there is no `create`. The live record sits at the shape's
  **anchor** (Unique: `KEY = STRUCT_HASH`/`FLAG=1`; NonUnique: the immutable
  insert id/`FLAG=0`); a save archives the superseded version at a **derived
  slot** — `KEY` = that version's authoring instant, `SALT = trunc(STRUCT_HASH)`
  (types never collide in a flat keyspace, e.g. IndexedDB), `FLAG` = the anchor's
  bit **flipped** — and chains it through `Metadata`
  (`previous: Option<u64>` + `Succession::{CreatedAt(u64), Next(u64)}`): links are
  **instants, addresses are computed**, so no archive is ever repointed; a forward
  walk that MISSes a derived slot has reached the live anchor. Bytes are never
  destroyed; only `remove` writes the `dead` tree. Every save batch opens with a
  `Write::Expect` guard (validated pre-batch, stripped before the commit) — a lost race is a typed `Error::Conflict`, never
  overwritten history. The chain records **who/when/permission per version**;
  it is state review, not domain data, and ends at the STRUCT_HASH boundary.
- NonUnique record identity `Id` is minted at `insert` and never changes; `save`
  re-keys only the secondary indexes whose fields changed (primary key is the
  immutable `CREATED_AT`; a `save` to a never-inserted id files it as an
  insert does, so a living record is in every chain). All minting bottoms out in `platform::time::key_nanos()`
  — real ms × 1e6 + a process counter in the sub-ms digits (same formula both
  targets; collision-free even on the browser's millisecond clock).
- `#[wavedb::key(f1, …)]` (NonUnique only) makes identity **content-derived**:
  anchor `KEY` = seahash over the key fields' wire bytes (`core::natural_key_hash`,
  one per-build derivation), so `insert` IS the upsert at that anchor — vacant →
  guarded first version; living → chained save; dead → **revival** (chains onto
  the prior history; the dead log keeps the removal as a historical event and
  catch-up merges both tails by instant, so `Removed` then `Saved` replays in
  order). A save addressing a foreign anchor refuses typed (`Error::KeyMismatch`)
  — renaming = explicit `remove` + `insert`. The key declaration folds into
  STRUCT_HASH (synthetic `#key` entry); keyed walks come out in hash order, not
  insertion order (modification order lives in the record chain, and any other
  order is a declared `#[wavedb::list]`).
- **No duplication by default** (RFC 0054). A record lives at its anchor and
  nowhere else — it has to, since history and the dead log resolve it there, and
  for a time-keyed NonUnique the anchor's own `KEY` **is** its `CREATED_AT`, so
  creation order needs no structure at all.
  Every collection carries two instant-keyed `Chain`s, **the same
  shape as each other**: ids and nothing else (`Chain<()>`, keyed
  `[instant BE][anchor]` — the key already names the record). They are the
  **recency** chain — one entry per living record at its live version's
  authoring instant (insert adds, save re-keys, remove deletes) — and the
  **dead** log, keyed by the removal instant. Together they answer "what
  changed" and "what died"; a tail scan from a cursor over both is exactly
  "changed since" (the W6 catch-up structure). One scan of the range gives
  membership and order; each record is then resolved at its anchor.
- **`all()` is recency-ordered, and that is the feature.** Most-recently-changed
  first is what a listing usually wants, and it is why the same structure serves
  live sync. A save therefore *does* move a record to the front — a caller who
  wants a stable, domain-meaningful order declares a `#[wavedb::list]` on the
  property they want it ordered by.
  Every collection-minted instant goes through `core::mint::mint_instant(floor)`
  where `floor` = both chains' maxima — strictly monotone per collection even
  against a rewound clock (Unique needs no floor: catch-up is chain-forward).
- `#[wavedb::list]` is **the only opt-in to duplication** (RFC 0051): each
  declaration adds one more chain of the same records, same lane, this time
  holding **whole records inline**, sorted by the declared property and
  tie-broken by the **anchor** (immutable ⇒ a save relocates only when that
  property changed — but it still **rewrites** the record in every list, since
  the bytes are duplicated there and only the position is unchanged). Copies of
  each record on disk: **1** by default, **1 + K** with K declared lists. A
  rendered page is a skip into the list's range and a read of the records
  there; its length and the skip sum the lane's page counts, reading only the
  pages at the list's edges. Every list is maintained in the
  same atomic batch, gated on the built-in chain's liveness verdict, and read by
  the generated `listed_by_*` / `_at_page` / `_len` and `by_*` / `by_*_range`.
  It costs a full copy of
  every record per declaration — that duplication *is* the design.
- Every mutating collection op is exactly **one atomic `Store::apply` batch**
  (record + an entry set or unset in each chain it touched — recency,
  removals, lists, secondaries, fuzzy). No op writes the Pivot.
- Stored values are STRUCT_HASH-headed: user records
  `[STRUCT_HASH][meta_len][Metadata][body]`; Pivots `[STRUCT_HASH][wire]`. A
  chain entry is a key of its lane; its value is the payload's wire bytes —
  nothing for an id-only chain, the record's envelope in a list. Decode
  verifies the head.
- Pivot instances are created explicitly (`create_pivot`), **one per holder** —
  *not* one per tenant per type: the API imposes no such limit, so a nesting
  NonUnique mints one per record and a type has as many collections as there
  are holders (the shop workload: one `Product` collection per `Shopping`).
  The holder stores the `PivotId`. The Pivot holds only `permission` and is
  written once; its id is every chain's prefix, and an op checks it exists
  (`check_pivot`). Two collections of one type share nothing but their lanes,
  which is what makes the Pivot instance the unit of concurrency (RFC 0064).

## Testing conventions

- Unit tests colocate in `#[cfg(test)] mod tests`; cross-module behaviour in `tests/`.
- Codecs get roundtrip + failure cases asserting the **specific** error variant.
- Storage changes need a durability angle (reopen-and-replay or kill-during-write).
- Test names state behaviour (`tampered_payload_is_crc_mismatch`), not the method.
- Anything touching `PageStore` opens it over its **own** directory (a tempdir
  per test); a directory has one open store at a time. Tests over different
  directories run in parallel — no gate needed.
- A node is one per process (the token secret is process-global, set at bind),
  so node tests keep the single-test pattern
  (`crates/wavedb-quick-node/tests/node_http.rs`). Cache-and-node tests run the
  node as a child process — re-exec the test binary
  (`examples/contact-book/tests/local_cache_e2e.rs`) — which is also the real
  deployment shape.

## Commits

Conventional commits (`feat:`/`fix:`/`docs:`/`refactor:`/`perf:`/`test:`), imperative
subject, body explains why when the diff doesn't.
