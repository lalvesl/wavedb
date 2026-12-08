# Points to improve

Known, deliberately deferred improvements: each is a choice made to keep the
current step simple, recorded so it is not forgotten. Each entry says
**what is there now**, **what to do instead**, and **where it was decided**.

An entry that grows into a design becomes an RFC (`rfcs/`) and is removed
from here. One that is done is removed too; the commit says so.

Each entry also carries a **difficulty** and a **gain**, each `low`,
`medium`, `high` or `xhigh`. The gain is subjective — performance,
readability, anything — and a cheap item can rate a high gain for being
cheap. They are agreed with the user when an entry is added; an entry
written before them reads `—` until it is rated. A difficulty of
`unknown` waits for a cause still to be found.

## Index

| entry | area | difficulty | gain |
|---|---|---|---|
| [Most leaves of an index hold one entry](#most-leaves-of-an-index-hold-one-entry) | Storage | medium | xhigh |
| [A durable write in a store of its own files takes three requests](#a-durable-write-in-a-store-of-its-own-files-takes-three-requests) | Storage | low | high |
| [A whole entry's read copies every delta of it](#a-whole-entrys-read-copies-every-delta-of-it) | Storage | medium | high |
| [A relaxed store reopens with a thousand reads](#a-relaxed-store-reopens-with-a-thousand-reads) | Storage | medium | high |
| [A save rewrites its anchor's whole page](#a-save-rewrites-its-anchors-whole-page) | Storage | high | high |
| [The node's compaction triggers know nothing of deltas](#the-nodes-compaction-triggers-know-nothing-of-deltas) | Storage | low | medium |
| [A delta slot's pages keep the engine's usual size](#a-delta-slots-pages-keep-the-engines-usual-size) | Storage | low | medium |
| [The object store writes no deltas](#the-object-store-writes-no-deltas) | Storage | high | medium |
| [A list's records are copied out of a lane scan](#a-lists-records-are-copied-out-of-a-lane-scan) | Wire | medium | medium |
| [A view from the record cache without the check](#a-view-from-the-record-cache-without-the-check) | Wire | xhigh | medium |
| [A durable store peaks at forty times its data on disk](#a-durable-store-peaks-at-forty-times-its-data-on-disk) | Storage | unknown | medium |
| [`in_run` collects a run's tails per lookup](#in_run-collects-a-runs-tails-per-lookup) | Storage | low | low |
| [`pages --all` calls a page of a deleted file dead](#pages---all-calls-a-page-of-a-deleted-file-dead) | Inspect | medium | low |
| [A leaf is searched with branches](#a-leaf-is-searched-with-branches) | Storage | high | low |
| [The allocator is kept whole between cleanups](#the-allocator-is-kept-whole-between-cleanups) | Storage | high | low |
| [The handles' spare byte is unused](#the-handles-spare-byte-is-unused) | Tools | high | low |
| [`cargo deny` reports unsound `heapless` releases](#cargo-deny-reports-unsound-heapless-releases) | Build | low | low |
| [Retry when the client is saturated](#retry-when-the-client-is-saturated--the-overload-auto-balancer) | Client | — | — |
| [At most 32 native caches open in one process](#at-most-32-native-caches-open-in-one-process) | Client | — | — |
| [The cache's tick settles everything at once](#the-caches-tick-settles-everything-at-once) | Client | — | — |
| [Pool sizes are plain constants](#pool-sizes-are-plain-constants) | Node | — | — |
| [Memory per connection](#memory-per-connection) | Node | — | — |
| [Every object-store request opens its own connection](#every-object-store-request-opens-its-own-connection) | Platform | — | — |
| [A large page is one PUT of one buffer](#a-large-page-is-one-put-of-one-buffer) | Platform | — | — |
| [Decoding copies every record out of its buffer](#decoding-copies-every-record-out-of-its-buffer--zero-copy-views) | Wire | — | — |
| [A bulk fill leaves its free space inside the data files](#a-bulk-fill-leaves-its-free-space-inside-the-data-files) | Storage | — | — |
| [Finding a record in a page is a plain binary search](#finding-a-record-in-a-page-is-a-plain-binary-search) | Storage | — | — |
| [A list's count reads the pages at its edges](#a-lists-count-reads-the-pages-at-its-edges) | Storage | — | — |

## Client

### Retry when the client is saturated — the overload auto-balancer

- **Now.** The connection manager runs its tasks from static pools
  (RFC 0066 step 4). When one is full it **refuses**, with
  `wavedb_net::Error::Saturated`:
  - a POST beyond `MAX_POSTS` (1024 by default, set at build time with
    `WAVEDB_CLIENT_MAX_POSTS`);
  - a watch connection beyond 64 per kind;
  - a WebSocket reader beyond 128.

  Nothing was sent, so trying again is safe. But nothing tries again: the
  application sees the error. Through `wavedb::Db` the error is
  `Error::Transport`, so a read may fall back to the local cache.
- **Instead.** A simple retry in the client, with **no attempt limit** and a
  **growing pause** between attempts (exponential backoff with a cap), only
  for `Saturated`. A burst then spreads itself out over time instead of
  failing — an automatic balancer of overload, with no queue to bound and
  no new state.
- **Decided** 2026-10-08, in RFC 0066 step 4 (client half): refuse now,
  keep it simple.

### At most 32 native caches open in one process

- **Now.** Each `Db::open` puts its cache's `PageStore` on a carrier of
  its own, served by one Embassy task from a static pool of 32
  (`cache::native::MAX_CACHES`). A 33rd open cache refuses with
  `Error::Backend` until one is dropped.
- **Instead.** One cache carrier per process with a task per cache, or a
  pool sized at build time like `WAVEDB_CLIENT_MAX_POSTS` — whichever an
  application that holds many app caches open at once actually needs.
- **Decided** 2026-10-16, in RFC 0072 phase 4: a client opens one cache,
  tests a handful; a fixed pool is the Embassy way.

### The cache's tick settles everything at once

- **Now.** Every 200 ms the cache's carrier runs a whole `drain` — every
  round of the batch and its `fsync` — before serving the next request; a
  durable write settles inline the same way. A large batch holds the
  application's cache reads for as long as it takes.
- **Instead.** Step the cycle in bounded rounds (`cycle_step`) between
  requests, as a node's BG task does, with a barrier helper so the
  `fsync` leaves the carrier too.
- **Decided** 2026-10-16, in RFC 0072 phase 4: a client's batches are
  small, and the node's valve would be machinery with nothing to weigh.

## Node

### Pool sizes are plain constants

- **Now.** `MAX_CONNECTIONS`, `MAX_JOBS`, `MAX_SHARDS`
  (`wavedb_quick_node::__rt`) are fixed in the source.
- **Instead.** Use the same build-time knob as the client's `MAX_POSTS`
  (`option_env!` parsed by a `const fn`). The pools are statics, so the size
  can only change at build time.

### Memory per connection

Measured 2026-10-08 with `schema-smoke`'s registry:
- a connection task was ~6 KB, of which ~5 KB was `Exposure::execute`,
  whose largest arm is a collection insert. Since RFC 0066 step 5 a
  connection routes every command to a shard, so that part now lives in
  the job pool, sized by operations in flight rather than connections open;
- an idle WebSocket connection is ~58 KB.

Fine for a server, and deferred for that reason ("escovação de bit"). In
order of cost:

1. **WebSocket outbound queue preallocates.** A bounded `async-channel`
   allocates all `WS_OUTBOUND_DEPTH` (256) slots of 192 bytes up front:
   ~51 KB per connection, empty or not. Use an unbounded channel and check
   `len()` against the depth on push; the disconnect policy is unchanged.
2. **A size budget test.** It fails when the connection future grows past a
   limit, ratcheting down only, like the 350-line rule. With static pools,
   future size is reserved memory.
3. **Shrink the insert/save path.** Hold fewer large values across
   `.await`, and flatten pass-through layers. `Box::pin` only rare arms
   (the natural-key upsert) last.

## Platform

### Every object-store request opens its own connection

- **Now.** `s3::exchange` sends `connection: close` and dials afresh for
  each request: a TCP handshake, and over HTTPS a TLS one too — about two
  extra round trips per GET or PUT against a public endpoint. rustls
  resumes sessions across connections (the `ClientConfig` is shared), which
  saves the certificate check but no round trip. The read of an evicted
  page waits on it.
- **Instead.** Keep connections alive: a small pool per `Bucket` in a
  `RefCell` (one thread, no lock), the response read by its own framing —
  which `exchange` already does (`content-length` or the last chunk) — and
  a request on a connection the peer closed while idle sent once more on a
  fresh one.
- **Decided** 2026-10-16, after RFC 0070 phase 9 (HTTPS): not now.

### A large page is one PUT of one buffer

- **Now.** A file goes up as one PUT of a body held whole in RAM. A page of
  up to 4 GiB makes a file of about that size (RFC 0070 §3) — inside S3's
  5 GiB single-PUT limit, but a fault anywhere sends all of it again.
- **Instead.** Multipart upload past a size threshold: parts sent and
  retried one by one, the object appearing only at the completing request
  (which must keep the create-only fence, `If-None-Match: *`).
- **Decided** 2026-10-16, after RFC 0070 phase 9: not now.

## Wire

### Decoding copies every record out of its buffer — zero-copy views

- **Now.** `decode(&b).value::<T>()` builds an owned `T`: every `String` and
  `Vec<u8>` is a copy of its bytes (one `memcpy` each since the bulk slice
  paths), every `Vec<T>` an allocation, and a page body one allocation per
  record (391 of them in a micro page). A decoded value is free to move —
  `Send`, no `Rc` — but paid for in allocations and copies its reader may
  never look at.
- **Instead.** Zero-copy reads: an owned buffer (`Wire<T>`, one
  `Box<[u8]>`, `Send`) with accessors the derive generates —
  `rec.name() -> &str`, `rec.blob() -> &[u8]`, `rec.tags() ->
  ListView<'_, u64>`, a nested struct as its `View<'_>`, scalars by value
  through `from_le_bytes` — and `rec.to_owned()` for the owned `T` when a
  write needs it. The struct a developer declares keeps its `String` and
  `Vec` (the owned shape writes take); nothing in it borrows, so the only
  lifetime a user meets is the `'_` of a view held past one call. The
  format moves each heap region's **offset** into the stack, so any field is
  O(1) without summing the ones before it. The first user is `SlotPage`:
  its decompressed buffer plus a sorted `(Id, offset)` index instead of a
  `BTreeMap<Id, Vec<u8>>`; then collection reads returning `Wire<T>`; then
  `#[server]` arguments and replies handed between threads as buffers.
  Safe Rust only: `&[T]` for `u8` alone (any other `T` needs aligned bytes
  and `unsafe`, so it is a `ListView` reading each element), and `&str`
  revalidated per access (`from_utf8`), unless an explicit `unsafe`
  exception is granted. Building the owned struct inside one allocation is
  not an option: `GlobalAlloc::dealloc` must receive the exact pointer and
  layout `alloc` returned, so a `Vec`/`String` carved out of a larger block
  is undefined behaviour when it drops.
- **Decided** 2026-10-18, after the read probe measured a page decode at
  1.39 ms, 1.1 ms of it the codec walking `Vec<u8>` byte by byte: the bulk
  `memcpy` for byte vectors now, the views as an RFC when they are taken up.
- **Taken up** 2026-10-23 as [RFC 0076](../rfcs/0076-zero-copy-views-WIP.md),
  which keeps the format: the views are built eagerly in one pass, so the
  offsets in the stack this entry planned buy nothing.

### A list's records are copied out of a lane scan

- **Now.** A point read hands its record over as the `ThinSlice<u8>` it
  was built in (one copy, from the cache's or the page's bytes). A lane
  scan does not: it yields entries as `(Vec<u8>, Vec<u8>)`, and a declared
  list's record (the value of its lane entry) is copied once more with
  `ThinSlice::from_vec` when it becomes a `Wire<T>`. Every record a
  `listed_by_*`, `_at_page` or the shop's `order_page` returns pays that
  copy.
- **Instead.** Scans yield their values as `ThinSlice<u8>`, built once
  where each value leaves its source, so `wire_record` takes it as it is.
  That reaches:
  - the `Store` trait's `scan` / `read_span` and every implementation —
    the in-memory stores, `Overlay`, `Durability`, the client's cache
    proxy, `IdbStore` (an IndexedDB cursor);
  - the storage engine's lane merge: pages (a `SlotPage` window), deltas
    (`Stored::Set(Vec)`), the record cache's ordered keys — `lane_merge.rs`,
    `delta_walk.rs`'s `Overlay`, `lane_edge.rs` / `delta_edge.rs`;
  - the count's recount and healing, which read those entries;
  - core's `Chain` walks (`scan_from`, `scan_skip`, `scan_back`).
  Keys may stay `Vec<u8>`.
- **Difficulty / gain.** medium / medium. Mechanical, like the point
  read's change (commit `d9076f53`), but three to four times its surface,
  and through the merge of pages and deltas that was reworked for the
  delta regression (RFC 0087, "Built: phase 2"): a slip there shows as a
  wrong merge or a wrong count, not as a wrong value. The gain is one copy
  per listed record; reads by `Id` were already fixed.
- **Decided** 2026-12-04, after the point read's copy was removed.

### A view from the record cache without the check

- **Now.** Every `view()` / `value()` walks the record's bytes and checks
  them (sizes, UTF-8, tags, map order), and every read copies the record
  out of the cache first.
- **Instead.** The cache checks a record once, when it is written, and
  hands out a `T::Ref` borrowed from its log's chunk: no copy, no
  `Result`, no walk (a type `Checked` for bytes known sound). Costs: a
  borrow of the cache (a `RefCell`) held across awaits, chunks that cannot
  move or go while a view lives, a second, trusting walk from the derive.
- **Difficulty / gain.** xhigh / medium.
- **Decided** 2026-12-03, parked in
  [RFC 0084](../rfcs/0084-bit-twiddling-the-handles-spare-byte-PLANNED-LOW.md).


## Storage

### A bulk fill leaves its free space inside the data files

- **Now.** The `large` seed's `data.bin` was 9.6 GB for 5 million inserts:
  ~1 920 bytes per row against ~260 in the dataset, where the 200 000-row
  tier suggests ~100 bytes live. Every settle relocates pages
  copy-on-write, and the bench fill never compacts.
- **Since** 2026-10-10 the storage half exists
  ([RFC 0069](../rfcs/0069-compaction-into-the-holes-DEPRECATED.md)): `PageStore::space()`
  reports total, free and deferred blocks, and `compact()` empties the holed
  files — since 2026-10-15 by carrying their runs forward into the active
  data file and deleting them
  ([RFC 0071](../rfcs/0071-data-files-by-address.md)).
  The embedded row's `compacted` point now runs it.
- **Instead.** Read `space()` at the end of the fill, and decide whether the
  fill should end with `compact()` — a bench question, needing a run.
- **Decided** 2026-10-08: not now.

### Finding a record in a page is a plain binary search

- **Now.** A page opened from disk is its body as read, three columns
  (RFC 0076 step 2): a `get` binary-searches the id column in place
  (`as_chunks`, `from_le_bytes`, `binary_search_by`, ~9 probes for the
  micro page's 391 records), and `iter` merges the body with the page's
  changes. The page bench (`crates/wavedb-storage/benches/page.rs`) has a
  `get` at ~47 ns and a record walked at ~5.9 ns, against ~41 ns and
  ~2.9 ns for the `BTreeMap` the columns replaced — noise beside the
  50–60 µs a page's open saves, but there to take.
- **Instead.** An interpolation search over the ids (a NonUnique's `KEY`
  leads with its instant, so a page's ids are near uniform: 1–2 probes,
  falling back to the binary search when a probe misses its guess), and a
  merge that walks the body alone while a page has no changes, as one read
  from disk has none. An Eytzinger layout of the ids buys little while the
  column fits in L1 (6 KiB for a micro page).
- **Decided** 2026-10-24, measuring RFC 0076: not now.

### A list's count reads the pages at its edges

- **Now.** A declared list's lane counts each page's entries, and a count
  or a skip passes a page the span covers whole by its count. A page is cut
  at the edge between two collections when it holds more than one (RFC
  0078 §4, since 2026-10-31), so a collection spanning pages owns them —
  but a page's coverage runs from one quantum boundary to the next, and a
  boundary falls on a collection's bounds (its 17-byte prefix, then zeros)
  only at a depth of 17 bytes. So the walk cannot tell its first and last
  pages hold nothing past the span, and a count reads them: two pages at
  most. A page the record cache holds anything unsettled of is read too.
- **Instead.** Either needs something the index does not hold:
  - each page's last key's collection, or a leaf refined at a
    collection's bounds — so a page's coverage can
    be proven inside the span;
  - for a page with writes pending, a tally of the cache's inserts and
    removals over it — exact only if a lane write said whether its key was
    new, which a blind `Write::Set` does not (a save rewrites a list entry
    in place).
- **Decided** 2026-10-31, in RFC 0078 phase 4 and again with the edge
  split: the counts are exact without either; two edge reads are what is
  left.

### Most leaves of an index hold one entry

- **Now.** An entry of the page index is one word of 40 bits (48 in a
  list's lane), and a leaf holds up to 1024 of them in one block
  ([RFC 0082](../rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md)).
  In the micro bench's kept database (2026-12-04, `index` view), 152 of
  the 238 leaves hold **one** entry, 36 hold 2 to 5, 50 hold 6 to 50, none
  more: 1024 entries in 9957 bytes of leaves, about 9.7 bytes an entry
  against the 5 or 6 a full leaf gives — before the tree's inner nodes,
  which the view does not count.

  The `index --tree` view (RFC 0089 phase 6) shows why. A cut whose right
  half falls past its leaf's quanta opens a leaf, and `resolution()` in
  `ordered/reshape.rs` resolves it `SPREAD` (6) bits below where the
  **page's own span** begins (its first key against its last). Ids from
  `key_nanos` come in bursts, a counter in the sub-millisecond digits, so a
  page's span is tiny and the leaf resolves at 62 to 68 bits: 101 of the
  125 one-entry leaves of the `Thing` slot sit there, the leaves of many
  entries at 42 to 50. The next burst lies a millisecond on, outside the
  leaf's 65 536 quanta, and opens a leaf of its own. Leaf `18ede0c60180`:
  95 records over 148 counter values at 62 bits, and the next page starts
  past its reach. The gap to the left neighbour (`parted`, the first bit
  where the cut's two keys differ) is already computed, but read only when
  the page holds one key.
- **Instead.** Resolve the leaf from the coarser of the two:
  `min(span, parted) + SPREAD`. A leaf opened at a burst boundary then
  reaches about a thousand gaps like the one that opened it, so a stream
  of bursts fills it. The cost: coarser quanta put more pages of one burst
  in one quantum, which a later cut refines (RFC 0082 §6) or cuts as a run.
  Measure both, entries a leaf and refinements, before and after.
- **Difficulty / gain.** medium / xhigh. The change is one line, but in
  the cut every write round goes through, and its trade-off against
  refinement needs a bench. The gain is the index's RAM a page, the cost
  RFC 0082 was built to bring down: here nearly doubled, and the index
  grows with the pages (the 50M-row tier has far more of them than this
  database).
- **Decided** 2026-12-04, reading the `index` view; cause found with
  `index --tree` the same day, rated then, fix ordered.
- **Done** 2026-12-04, in part. The cause is `refine`'s middle-leaf
  resolution (`span + 6`), not `resolution()`, which `min(span, parted)`
  fixes only for the carry case (208 leaves → 206). `REFINE_SPREAD` is now
  1: the bursty stream goes from 558 pages in 206 leaves to 715 in 155,
  the small-record one from 342 in 181 to 393 in 36, sequential keys
  from 638 pages in 9 leaves to 750 in 1, uniform keys unchanged
  (RFC 0082 §10, with the sweep).
  Bursts of 100 big records stay at ~5 pages a leaf; a leaf's 65 536
  quanta cannot reach more of them. The pages grew (bursty 558 → 715,
  sequential 638 → 750) as cuts fall on coarser quantum boundaries — to
  be seen in a bench. `tests/bursty_leaves.rs`
  guards it.

### A whole entry's read copies every delta of it

- **Now.** A walk wanting a few keys reads an entry's deltas by windows
  ([RFC 0087](../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md),
  "Built: phase 2"), but a walk over a whole entry whose count a read can
  put right — a declared list's lane, `order_page` — still copies every
  delta of the range and collects the whole page before merging. The shop
  bench's `order_page` stayed below the release before the deltas.
- **Instead.** The same windows for the whole-entry walk, the count put
  right from the merged stream as it passes.
- **Difficulty / gain.** medium / high.
- **Decided** 2026-12-04.

### The node's compaction triggers know nothing of deltas

- **Now.** The cleaner folds every entry with deltas when a compaction
  runs (RFC 0087 phase 4), but nothing starts one for deltas: a store that
  only grows deltas folds when something else triggers the cleaner.
- **Instead.** A `wants_fold` beside `wants_regroup`, so the node's
  triggers see a delta slot past a share of the data.
- **Difficulty / gain.** low / medium.
- **Decided** 2026-11-28, RFC 0087 phase 4.

### A delta slot's pages keep the engine's usual size

- **Now.** A delta slot's pages are cut at the engine's default target;
  one-block pages were unsafe until the index fixes of 2026-11-28.
- **Instead.** A one-block target for delta slots, measured on the bench.
- **Difficulty / gain.** low / medium.
- **Decided** 2026-11-28.

### The object store writes no deltas

- **Now.** A store with a remote (object-backed disk, or object mode)
  writes no deltas; uploads carry pages only.
- **Instead.** Deltas there too, each entry folded before its upload (a
  PUT is what the object store charges for), the delta slots out of the
  upload and its pending count.
- **Difficulty / gain.** high / medium.
- **Decided** 2026-11-27, RFC 0087 settled point 3.

### `in_run` collects a run's tails per lookup

- **Now.** A key that lands in a run of colliding keys collects the run's
  tails into a `Vec` to walk back through them (RFC 0088).
- **Instead.** Walk the tails without collecting them (the block's tails
  read forward once, kept in a small fixed array, or read backward).
- **Difficulty / gain.** low / low — runs are rare.
- **Decided** 2026-11-28, reviewing RFC 0088.

### A leaf is searched with branches

- **Now.** A leaf is searched by the scalar code RFC 0082 built.
- **Instead.** A summary array, then the block; the quanta as a `u16`
  column searched branchless so the compiler vectorises it on x86-64 and
  wasm alike. It matters only if reads by `Id` not cached come out close.
- **Difficulty / gain.** high / low.
- **Decided** 2026-11-27, RFC 0087 "Not in this RFC".

### The allocator is kept whole between cleanups

- **Now.** A storage shard's thread, and a data shard writing its own
  files, keep a `BlockAllocator` for as long as the store is open
  (`alloc.rs`, `file_space.rs`; object mode too). It records nothing per
  page: an allocation only moves the active file's end, and what a page
  occupies is the page index's to say. What it does hold is, per data
  file, its end and its **holes** — the free runs, coalesced, one
  `BTreeMap` entry each — and the frees waiting for a durable batch
  (RFC 0072 §8). The holes serve:
  - the free tail cut after every durable batch (`reclaim`, from
    `synced` in `storage_write.rs`), and the deletion of a file left
    empty;
  - the free and deferred counts the node's triggers and compaction's
    choice of files read (`space`, `files`);
  - the open's cut of what a crash left past the root (`cut_tails`,
    through `from_layout` over every run the indexes name).
- **Instead.** Between cleanups, only where the next run goes — the active
  file and its end (the ceiling, the roll) — which is all a data shard's
  reservation asks; and, if the triggers keep reading one, a count of
  free blocks per file (bytes per 10 GiB file, not per hole). The holes
  exist only while a cleanup runs, surveyed from the page indexes the way
  `wavedb-inspect`'s `alloc --ranges` does it (every run a data shard
  names, its headers and the roots blocks; the gaps are holes). The free
  tail cut and the emptied files' deletion move into the cleanup; the open
  needs only each file's last named block.
- **Difficulty / gain.** high / low. The holes are few and compaction
  bounds them — the micro bench's kept database (2026-12-04): one file,
  4327 blocks, 1003 live runs, 47 holes, about 1 KiB of entries — so the
  gain is a simpler model, not memory. The difficulty is its reach: the
  storage thread, a data shard's own files, object mode, compaction and
  defrag, the open. And the survey must still count as used every run the
  newest durable batch names, freed since by a batch not yet durable, or
  a cleanup would cut a run a crash reopens from.
- **Decided** 2026-12-04, reading the inspector's `alloc --ranges`.

### A save rewrites its anchor's whole page

- **Now.** A lane's writes to an entry that has a page are deltas
  ([RFC 0087](../rfcs/0087-one-ordered-structure-writes-as-deltas-PLANNED.md)
  §3), but anchors and derived slots, the `Id`-keyed records, keep the old
  path: a save's `Put` of the anchor, and the superseded version's `Set` at
  its derived slot beside it, make the settle rewrite the whole page they
  fall in. An insert lands at the tail (its anchor's `KEY` is the insert
  instant); a save lands wherever the record was born, in the middle. In
  the micro bench (2026-12-04T21-14Z, relaxed) an update writes 1.1 to
  1.2 KiB and 0.0096 requests to the disk, against an insert's 0.1 KiB and
  0.00075: each settle round of random updates rewrites hundreds of pages,
  each whole.
- **Instead.** RFC 0087's "anchors later": anchors and derived slots get
  delta slots like a lane's, a save writing only the new record, the fold
  merging it into the page later. A save should then cost about what an
  insert does.
- **Difficulty / gain.** high / high. It reaches the `Put` path, the
  `Expect` guard and the reads that resolve a record from its anchor's
  page today (every walk ends at an anchor), and the object store, which
  writes no deltas yet. The gain is every update's write cost, the
  operation most applications do most.
- **Decided** 2026-12-04, reading the first run with request counts.

### A durable write in a store of its own files takes three requests

- **Now.** In the micro bench (2026-12-04T21-14Z, durable) an insert costs
  3.0 write requests on `wavedb/single` and `wavedb/object`, 2.0 on
  `wavedb/multi` and on PostgreSQL. The guess, not yet verified: a store
  writing its own files (`Storage::Own`) appends past the file's end, so
  every `fsync` also journals the inode's new size, while the storage
  thread writes into space already there.
- **Instead.** Check it first: append and `fsync` against `fallocate`d
  space on the bench disk, counting requests. If the size change is the
  third request, preallocate the active data file (`fallocate`, a step
  ahead of the writes) and sync with `fdatasync`, which then has no
  metadata to journal.
- **Difficulty / gain.** low / high. A few lines where a data file opens
  and grows, and the allocator's notion of a file's end must ignore the
  preallocated tail. A third fewer requests on every durable write.
- **Decided** 2026-12-04, reading the first run with request counts.

### A relaxed store reopens with a thousand reads

- **Now.** The cold open after the micro bench (2026-12-04T21-14Z) reads,
  on `wavedb/single`, 17.1 MB in 1094 requests (455 ms) when the store was
  written relaxed, against 4.2 MB in 36 (94 ms) when it was written
  durable; `wavedb/multi` 416 against 59. PostgreSQL restarts in 60, MySQL
  in about 1 300, Valkey in about 680 (its whole AOF, 88 MB). The walk
  from the root reads one header a link, and the index records it rebuilds
  from lie scattered across many of them.
- **Instead.** First see why with `wavedb-inspect` on a relaxed store:
  how many headers the walk reads, how far apart, and what each restates.
  Then make the open's reads few and large (RFC 0085's restate cadence,
  and its 16 against 4 blocks read at once, are the first knobs).
- **Difficulty / gain.** medium / high. The open is what a restart, a
  crash and a client cache's start cost; the durable store already shows
  it can be 36 requests.
- **Decided** 2026-12-04, reading the first run with `reopen` measured.

### A durable store peaks at forty times its data on disk

- **Now.** In the micro bench a durable `wavedb` row peaks at 2.1 to
  2.7 GB allocated on disk for 50.8 MB of logical data (relaxed: 65 to
  121 MB), back to about 80 MB once compacted; the same at 8ef455e
  (2.1 GB). The likely cause is that each durable batch writes a window of
  its own (pages and header, whole blocks) and frees what it supersedes
  only for a later cleanup, but it is not measured where the space goes.
- **Instead.** Find where it goes with `wavedb-inspect` (`alloc`, `pages
  --all`) on a durable store before its compaction, then decide: reuse
  freed runs sooner, or compact on a lower ceiling during durable streams.
- **Difficulty / gain.** unknown / medium. Disk is the cheaper resource
  here, but 40x is a cleanup bill every durable workload pays.
- **Decided** 2026-12-04, reading the first run with request counts.

## Inspect

### `pages --all` calls a page of a deleted file dead

- **Now.** `pages --all` lists every run a header still in the files
  names, and calls `dead` each one no live index names
  (`inspection/page_list.rs`). A dead header keeps naming the pages of its
  time, so after a cleanup its rows include pages whose files the cleanup
  deleted: nothing is there to read (`records` empty), and they occupy no
  block. In the micro bench's kept database (2026-12-04), 1219 of the 1257
  dead rows lie below the one file left (`0x618c`); 81 are real blocks.
- **Instead.** A state of its own, `gone`, for a run no file holds — a
  data file in a directory, an object in an object store — so `dead`
  means only a run that still takes blocks (a hole the allocator counts).
- **Difficulty / gain.** medium / low. The check has to hold for both
  sources (a directory's data files and an object store's files, whose
  pages live inside objects), and the states are pinned by the TSV, the
  JSON and the end-to-end tests over `contact-book` and the bench's
  databases. The gain is a listing that does not overstate the dead.
- **Decided** 2026-12-04, reading `pages --all` after a cleanup.

## Tools

### The handles' spare byte is unused

- **Now.** On x86-64 every `tools` handle has a free top byte; the index
  builds them all with tag `0`.
- **Instead.** [RFC 0084](../rfcs/0084-bit-twiddling-the-handles-spare-byte-PLANNED-LOW.md):
  the byte for what can afford a cache miss, by `cfg`.
- **Difficulty / gain.** high / low.
- **Decided** 2026-11-24, RFC 0084 (Planned-Low).

## Build

### `cargo deny` reports unsound `heapless` releases

- **Now.** `cargo deny check advisories` fails on nine `unsound` advisories,
  most in `heapless` (a deque, the spsc queue, the treiber stack,
  `IndexMap`), pulled in through the dependency tree; none is from our code.
- **Instead.** Update or replace what pulls them in, or record a reasoned
  ignore per advisory in `deny.toml`.
- **Difficulty / gain.** low / low.
- **Decided** 2026-12-03.
