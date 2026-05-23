# RFC 0087 — One ordered structure: orderings as copies, writes as deltas

- **Status:** Planned (opened 2026-11-27; its open questions settled the same day, at the end). Phase 1, the asserting writes, is built (2026-11-27); phases 2–5 are not
- **Builds on:** [RFC 0051] (declared lists), [RFC 0054] (no duplication
  by default), [RFC 0068] (the record cache as a log), [RFC 0078] (ordered
  lanes over the page index), [RFC 0081] (§2–§3 spans, §6 consolidation,
  §7 the cleaner), [RFC 0082] (the page index as a tree of bit windows)
- **Supersedes, if accepted:** [RFC 0085] §7 rules 2–3 (a removal a hole,
  an append a span)
- **Crates:** `wavedb-core` (the writes a collection emits),
  `wavedb-storage` (the page index, the settle, the record cache)
- **Code (today):** `crates/wavedb-storage/src/shape.rs`,
  `crates/wavedb-storage/src/partial.rs`,
  `crates/wavedb-storage/src/record_cache.rs`,
  `crates/wavedb-storage/src/record_keys.rs`,
  `crates/wavedb-storage/src/record_round.rs`,
  `crates/wavedb-storage/src/lane_read.rs`,
  `crates/wavedb-core/src/collection_write.rs`,
  `crates/wavedb-core/src/collection_remove.rs`,
  `crates/wavedb-core/src/index/chain.rs`

## Summary

A record is found by its `Id`, and by every ordering its type declares: a
`#[wavedb::list]` is a whole copy of the record, sorted by a field. Today
the copies live in pages of the ordered page index, but every write
reaches them through a second structure — the record cache's log, its
hash index and, per lane, a `BTreeSet` of the keys it holds — and each
settle round **reads every page it touches** to merge the writes into it.
An insert into a type with `K` lists reads `K + 2` pages to write a few
hundred bytes, `K` of them at random.

This RFC keeps the duplication and drops the second structure:

1. **The `Id` is the pillar.** The anchor, keyed by the `Id`, always
   exists. Every declared ordering is one more **copy in the page index**,
   keyed `[pivot][declaration][field ‖ anchor]`, exactly as a list's
   entries are today. The developer only adds orderings; there is no other
   kind of index to choose.
2. **A write is a delta.** A set or an unset in the middle of a page does
   not load the page: it goes into a small **shared page** of its own,
   attached to the entry that covers its key. The page under it is left as
   it is. A reader of the entry reads the page and its deltas and merges
   them, the delta winning.
3. **Deltas gather in RAM and fold in the background.** A delta stays
   resident after it is written, so later writes to the same entry join it
   and the next write of that entry carries N elements, not one. The
   cleaner and the consolidation fold an entry's deltas into its page.
4. **The record cache stays, as a read cache.** `Id → value`, written
   through by every write. It no longer buffers writes or keeps keys in
   order, so the `BTreeSet` per lane and the merge of the cache into every
   lane scan go.

## Motivation

### Where a write's reads are today

The API writes blind. `insert_with_meta` (`collection_write.rs`) builds
one batch of `Set`s and `Put`s and reads nothing; `Chain::insert` and
`Chain::remove` are `Write::Set` and `Write::Unset`, "whether or not the
key was there" (`chain.rs`). The reads are the settle's. `shape.rs` routes
a round's records to the pages their keys fall in, "the page loaded on
first touch", merges them, then `partial.rs` writes the span the round
changed alone when that is worth it. A page of one block is rewritten
whole.

What one write touches, for a NonUnique type with `K` lists:

| op | record slot | recency | dead | lists |
|---|---|---|---|---|
| insert | `Put` at the anchor (the tail: `KEY` is the insert instant) | `Set [t][R]` (tail) | — | `Set` in each, at the field's place |
| save | `Put` at the anchor (middle); the superseded version `Set` at its derived slot (`KEY` = its instant: beside the anchor on a first save, in the middle when that instant is old) | `Unset [t0][R]` (middle), `Set [t1][R]` (tail) | — | the record rewritten in each; `Unset` + `Set` where the field changed |
| remove | `Put` at the anchor, `removed` | `Unset [t0][R]` (middle) | `Set [t_rm][R]` (tail) | `Unset` in each |

Every middle and every list position is a page the settle reads, and
decodes: a page's decode is ~216 µs in `cargo bench --bench page` on its
test page. RFC 0085 §7 measured one save at 200 000 rows: the unset's
span 389 bytes (45 records, cut on quantum boundaries), the tail's set
3 014 bytes (259 records, a one-block page written whole).

### Three structures for one set of keys

A lane key in the record cache is held three times over: its entry in the
type's log, a slot in the hash index (a `Loc` and a fingerprint), and a
copy of the key in the slot's `OrderedKeys` (`record_keys.rs`, a
`BTreeSet<Box<[u8]>>`, the key and ~40 bytes). The set holds every lane
key the log holds, settled or not, until eviction drops it
(`record_cache.rs`) or a settled tombstone does (`record_round.rs`). It
exists because the hash cannot list keys in order and a scan has to merge
the cache with the pages. On disk the same keys are already in order, in
pages, under the page index.

## Design

### §1 The `Id` is the pillar

Everything that resolves a record resolves it by `Id`: the version chain
(derived slots computed from instants), the recency and the dead log
(`Chain<()>`, ids only), sync, `adopt`, the `Expect` guard. The anchor
keyed by the `Id` stays the record's home. A type clustered by a field
instead would move its record whenever the field changed, and every one of
those would need an `Id → field` map: the roles inverted, not removed.

### §2 An ordering is a copy in the page index

A declared ordering is a key range of the type's lane, `[pivot][decl]`,
whose entries are `field ‖ anchor → envelope`. That is what a list is
today; what changes is that nothing else stands beside it. The tie-break
by anchor keeps every key unique, so a field with few values collides in
no key; it gives the index long shared prefixes, which is
[RFC 0083]'s concern (how deep a declaration's keys are resolved) and the
same fault the recency shows today (97% of its leaves prefix-tied after
RFC 0082 §11).

Pivots (pointer chains, `field ‖ anchor → ()`) stay for what does not
deserve a copy.

### §3 A write is a delta

A round that sets or unsets keys inside an entry's range writes them as a
**delta**: a shared page holding only those keys (a set with its value, an
unset as a tombstone), named by the entry beside its page. In a durable
round the delta is a section of the round's pack ([RFC 0085]), so a save
is the record's section, the deltas and the tracker in one block.

- **No page is loaded to write.** The old page is not read, decoded,
  merged or rewritten.
- **Deltas gather.** A delta stays resident after its round. A later write
  to the same entry is merged into the resident delta, and the next round
  writes the merged delta as the entry's newest: one entry of N keys, not N
  entries of one. Older deltas it replaces are free for the cleaner.
- **Appends are deltas too.** A key past an entry's last is a delta of the
  last entry, so the lane's tail page of one block is no longer rewritten
  for every append.
- **Bound.** An entry holds at most `D` deltas (4, settled below); a round
  that would pass it folds the entry's deltas into its page, which is the
  one case where a write path reads a page.

### §4 Counts, and an unset that asserts presence

A counted lane (a list's, `StructStorage::counted`) keeps each entry's
count exact so a skip by counts stays O(1). A delta changes its entry's
count by the keys it adds and the tombstones it holds — without reading the
page, which it can only do if it knows each key's prior state:

- a `Set` of a key the delta does not already hold counts `+1` only when
  the key is new; a list's key is new on an insert, and on a save whose
  field changed;
- an `Unset` counts `−1` only when the key was there.

Core already knows both. The recency holds one entry per living record,
`remove` acts only on a living anchor, and every list write is gated on
the built-in chain's liveness verdict. The batch says so: a `Write::Unset`
that **asserts** the key's presence (or a variant of its own), and a
`Write::Set` that says new or replacing. An unset of an absent key is a
fault of the caller, not a count the store guesses.

### §5 Reads

- **By `Id`, hot:** the record cache, unchanged.
- **By `Id`, not cached:** the page index finds the entry, the page and
  its deltas are read and merged. One more read than today per delta not
  resident, bounded by `D`.
- **A scan of an ordering:** each entry's page merged with its deltas, in
  key order. The merge with the cache's `OrderedKeys` goes.
- **A skip by counts:** the entries' counts, exact by §4; a page is read
  only where the skip lands inside it, as today.

### §6 The record cache, a read cache

The log and its hash index stay; they hold values by `Id` and serve gets.
Every write updates or drops the entry for its `Id`, so a get never sees a
value older than the newest write. What goes: `OrderedKeys`, the
settledness cursor as the record of what is unsettled (the resident deltas
are that record), and the cache as the source of a settle round.

### §7 What stays as it is

- The `Store` seam: `Set`/`Unset`/`scan`/`count` per lane. It is an
  ordered key–value interface, which is what the wasm target maps onto
  IndexedDB (`idb_lanes.rs`) and what keeps placement by owner.
- Every mutating collection op is one atomic batch.
- `STRUCT_HASH` folding: no declaration changes meaning.

## Phases

1. **Asserting writes** (§4): the `Unset` that asserts presence and the
   `Set` that says new, emitted by core, checked by a debug assertion in
   the store against the page it still loads.
2. **Deltas in the index** (§3): the settle writes deltas instead of
   loading pages; readers merge an entry's page and deltas; the bound `D`.
3. **The cache as a read cache** (§6): writes go to resident deltas and
   through to the cache; `OrderedKeys` and the cache-merge in scans go.
4. **Folding** (§3): the cleaner and the consolidation fold deltas first,
   oldest entry first.
5. **Measuring**, against the hypotheses below.

### Built: phase 1 (2026-11-27)

The batch says what core knows. `Write::SetNew(lane, key, value)` asserts
the key is absent before the write and `Write::UnsetPresent(lane, key)`
that it is held; `Set` and `Unset` stay, for a caller that does not know,
and neither says anything. `Chain` has the matching `insert_new` and
`remove_present` (and `insert_as`, one or the other by a flag the caller
holds), and `plan_remove`, which has just read the key, emits the
asserting unset.

A violated assertion is the caller's fault, so it is a typed refusal —
`Error::PresenceMismatch { lane, key, expected_present }`, on the wire
`NodeErrorKind::PresenceMismatch` — before anything of the batch is
written. The check is `store::Presence`, one step per write in the batch's
order, so a key unset and set again in one batch is checked against the
batch's own writes. The in-memory stores make it always; the page engine
only in a debug build (`presence.rs`, `cfg(debug_assertions)`), against
the record cache and then the page, through the read the `Expect` guard
makes — so the whole debug test suite meets every asserting call site with
real state, and a release build commits blind as before.

Core asserts only where it can show the prior state:

- **insert** of a minted id — the recency entry, every list entry and
  every secondary are `SetNew` (the instant is above both chains' maxima,
  the anchor is new); the removal log's entry in `remove` the same;
- **save** — the recency move (`plan_chain_move`, which read the entry:
  `UnsetPresent`, then `SetNew` at the new instant), and, gated on that
  read, every list whose key moved and every secondary re-keyed;
- a **keyed insert** at a vacant anchor, which the `Expect` guard keeps
  vacant to the commit.

The rest stays blind: a list entry rewritten in place (a replace, not a
new key), the fuzzy postings (a text's grams may repeat), a revival, a
mirror's adopt (a foreign id), and — the finding that changes phase 2 —
**`remove`'s unsets**. A living anchor does not imply that the chains
hold it: a `save` to a never-inserted id writes a living, unindexed first
version (the documented upsert), and removing it has nothing to take out.
Phase 2 needs "living implies filed", which means giving that save the
filing an insert has, or a removal that reads first; until then a count
kept from `remove`'s unsets would be a guess.

### Settled after phase 1 (2026-11-27, with the user)

- **Living implies filed.** A `save` to a never-inserted id is filed as an
  insert is: the recency entry, every ordering's copy, every secondary.
  Then a living anchor is in every chain, and `remove` — by `Id` only,
  never by another property — asserts every unset it makes: the recency's
  and one per ordering the record is copied into (`UnsetPresent`). Built
  with phase 2.
- **A wrong assertion heals.** A release build checks nothing. An
  asserting unset of a key the entry never held decrements the entry's
  count anyway; the first read of the entry merges its page and deltas,
  finds that the tombstone took out no key, and puts the count right in
  the index (one read, the one a read of the entry makes anyway). The
  cleaner, folding the entry, meets the same tombstone, finds no key under
  it and drops it. Until a read or the cleaner reaches the entry, a skip by
  counts can land one record off; a removal of an id that never existed is
  the only way to get there, and `remove` reads the anchor first, so it
  takes a store that disagrees with itself.
- **The browser is untouched.** The wasm store is IndexedDB
  (`crates/wavedb/src/cache/idb_lanes.rs`): one `lanes` object store keyed
  `[lane hash][key]`, a span one cursor over its range, `count` and
  `advance` the browser's. IndexedDB is itself an ordered tree with its own
  write path, so there is no page, delta or settle of ours to change: the
  orderings stay copies, as records of that store, and the asserting writes
  are applied as their blind twins there.

## Hypotheses to measure

| case | expected |
|---|---|
| get by `Id`, hot (`read_hot`) | the same |
| get by `Id`, not cached (`read_cold`, `read_disk`) | slightly worse, bounded by `D` |
| scan of an ordering | the same or better |
| relaxed write, everything in RAM | better: no page decoded and re-encoded per round |
| durable write | much better: one block a round, no page read |
| updates concentrated on one range | depends on the cleaner keeping up |

Measured with the micro and shop rows, `disk B/<phase>` and `KiB/<phase>`
beside the rates.

## Alternatives

- **Keep the cache as the write buffer and only stop the settle's reads**
  (RFC 0085 §7 rules 2–3: a removal a hole, an append a span). It takes
  the reads away but keeps three structures in RAM, and a hole still reads
  the page's keys to split the entry's count.
- **No copies, pivots only.** One copy of each record and every ordering a
  pointer chain: a page of N results is N random reads of the records. That
  is what [RFC 0051] and [RFC 0054] chose the declared copy against.
- **A field-clustered anchor.** See §1.
- **An LSM.** Sorted runs and leveled compaction. The page index already
  addresses pages and spans by key; a delta per entry (as in a Bw-tree)
  buffered in RAM until it is worth writing (as in a Bε-tree) keeps the
  index the one place a key is found.

## Not in this RFC

The leaf's search — a summary array then a block, the quanta as a `u16`
column searched branchless so the compiler vectorizes it on x86-64 and
wasm alike — is a bit-twiddling RFC of its own, beside [RFC 0084]. It
matters here only if the reads by `Id` not cached come out close.

## Settled

Settled 2026-11-27, with the user:

1. **A delta and the cache entry** hold two copies of the bytes at first;
   sharing them waits for a measurement.
2. **`D` is counted in deltas, 4 an entry.** A round that would pass it
   folds the entry into its page.
3. **The object store** gets an entry folded before its upload: a PUT is
   what it charges for, and its pages are 128 KiB.
4. **A delta under pressure** (past `pressure_percent`) is written early
   and leaves RAM; nothing is held.

[RFC 0051]: 0051-ordered-record-lists.md
[RFC 0054]: 0054-no-duplication-by-default.md
[RFC 0068]: 0068-record-cache-as-a-log-WIP.md
[RFC 0078]: 0078-ordered-lanes-over-a-quantized-page-index-WIP.md
[RFC 0081]: 0081-commit-blocks-slices-and-the-cleaner-PLANNED.md
[RFC 0082]: 0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
[RFC 0083]: 0083-a-lane-resolves-its-keys-as-deep-as-its-type-says-PLANNED.md
[RFC 0084]: 0084-bit-twiddling-the-handles-spare-byte-PLANNED-LOW.md
[RFC 0085]: 0085-one-run-one-pack-its-tracker-at-the-end-PLANNED.md
