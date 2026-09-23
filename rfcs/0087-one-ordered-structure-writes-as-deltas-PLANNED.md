# RFC 0087 — One ordered structure: orderings as copies, writes as deltas

- **Status:** Planned (opened 2026-11-27; its open questions settled the same day, at the end). Phase 1, the asserting writes, is built (2026-11-27), and phase 2, the deltas, for the disk store; the rest is not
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

#### §3, in detail (written 2026-11-27, before phase 2's code)

What follows is the mechanism the code is built from. It is grounded in
what the engine does today — `shape.rs` routes a round's records to pages
and loads each on first touch, `partial.rs` writes the span a round changed
under entries of its own, `window.rs` and `checkpoint.rs` place the round's
images in one window whose header (`disk_header.rs`) names what every
index's journal recorded, `reopen.rs` and `recover.rs` walk those headers
back, `pack.rs` shares a run among small pages — and it changes as little
of that as it can. Every choice is numbered; the last paragraph lists them.

**Representation: a delta page is a page of a sibling lane.** The entries
of the index (RFC 0082) are bit-packed words — a quantum, flags, a count,
an address and a size, in 40 or 48 bits — with no room to name four more
runs, and every structure that reshapes them (cut, regroup, consolidation,
the cleaner's merges, restating, the recovery's rebuild) would have to
carry the names along. So the entry names its page and nothing else, and
the deltas live beside the index, not in it: each registered slot of hash
`h` has a **delta slot** of hash `delta_hash(h)` (SeaHash over a tag and
`h`, as `Lane::hash` derives a lane's), a slot like any other — its own
page index, runs, journal, root and `last` in the headers, restated with
the others — so what is written for it, recovered, packed and cleaned is
the machinery that exists, with no new kind of entry and no new record in
a header. A delta record is the base lane's own key, whole, and a value
`[tag][bytes]`: tag `1`, a set, with the value after it; tag `0`, a
tombstone, with nothing after it. The delta slot's pages are cut like any
page (`partial` writes the span a round changed, so a round that adds a few
deltas to a large delta page still writes a few blocks), and a round's
small pages share a run (`pack`), so a durable save's deltas ride the block
that holds its record's section and the tracker. (An earlier draft cut
delta pages over one block; the page index met a fault there that a
default-sized page never does, so the engine's usual size is kept.)

**Which writes become deltas.** Only an ordered lane's writes — `Set` and
`Unset` in all four forms, the chains of RFC 0078 §7 — and only on a store
with a disk. A round's records for a lane slot are routed by the base
index, as today but without loading: a key the index finds in an entry
**with a page** is written to the delta slot; a key in a hole or past every
entry gets a page of its own in the base, which needs no page read either,
as `shape` does now. A key past the last entry's last key is found by the
last entry — its coverage runs to the end of the lane — so appends are
deltas of the last entry, as the RFC says. Anchors, the `Id`-keyed slots,
keep the path they have: a save's `Put` of the anchor reads its page in
the settle until a later phase gives them deltas, and `Remove`/`Expect`
read through the record cache as they do.

**What an entry's deltas are.** The delta pages whose coverage meets the
entry's coverage `[lo, hi)` — counted from the index, no page read. Delta
pages are
cut by their own size, not by the base's entries, so one delta page may
serve several entries and an entry may meet several delta pages; the
count of the latter, `entries_between` on the delta index, is what `D` (4)
bounds. A round that writes into an entry which already meets `D` folds it
(below) instead; a round's own new pages may take an entry past `D` once,
and the next write to it folds it, so the bound holds at the start of every
round and a reader never merges more than `D` plus one round's pages.

**Counts.** A counted lane's entry keeps the exact number of keys its
coverage holds in the merged view — its page and its deltas — in the same
count word it has now. A round changes it without reading the page, from
what the writes asserted (§4): `+1` for a key the batch said was new,
`−1` for one it said was held, `0` for one that stays. The record cache
keeps no history of a key — it holds the newest bytes — so the assertion
is kept beside it: **a prior**, per key of a counted lane's slot, set by
the first write to the key since it was last settled (`SetNew` → absent,
`UnsetPresent` → held, a plain `Set`/`Unset` → unknown), and moved to the
key's state after a round once the round plans, so a write arriving while
the round awaits finds the state the round leaves; a failed round puts the
priors back. A round computes, per key, `final − prior` and adds it to the
entry's count in a plan of the base slot that carries **no page**: an index
clone whose entry counts changed, which the header names through the
index's journal like any change. A key whose prior is unknown — a blind
`Set` or `Unset`, the list's rewrite in place, a mirror's adopt — is
resolved by reading: the delta slot first, then the base page, the one
read a blind write costs (a later phase may give the rewrite an asserting
twin). A counted entry whose count is saturated (`COUNT_SATURATED`, "read
it") is left saturated. Lanes that are not counted keep no priors and
need no counts.

A key set and unset again within one window, its prior absent, writes no
delta; any other unset writes a tombstone, whether or not the base holds
the key, since the round does not read to know.

**Reading.** A point read of a lane key goes record cache, delta slot, base
page: a tag `1` hit is the value, a tag `0` hit is absent, a miss goes on
(`read_through.rs`). The untyped `get` skips delta slots. A lane scan
(`lane_walk.rs`) reads each entry's page as now and, when the delta index
has pages in the entry's range, merges the deltas' keys in range — a set
replaces or adds, a tombstone drops, the delta winning over the page — and
the record cache's keys over both, in the walk's order, forth or back.
`known()`, which passes an entry whole by its count, is unchanged: the
count is exact for the merged view, and the cache-settled check still
guards the unsettled. `count` and a skip are the same walk.

**Healing.** A release build checks no assertion (§4), so an unset of a
key the entry never held takes one off its count. A walk that reads an
entry whole — its page and its deltas, the cache settled over it — counts
the merged keys; where that differs from the entry's count it records the
entry, and when the walk's borrow of the index ends the store puts the
count right (`set_count`, journaled like any change), one more entry in
the next header and no more reads than the walk made. The fold computes
the count from the page it writes, as every written page does, so a fold
heals the entries it meets, and drops a tombstone that found no key under
it by not writing it.

**Fold.** A round, planning slot `S`'s lane records, finds each entry they
touch and the delta pages meeting it; for an entry already at `D`:

1. the entry's page is loaded (the one read), clipped to its coverage;
2. the delta slot's keys inside that coverage are read, from the pages
   `entries_between` named, and merged over the page — a set replaces or
   adds, a tombstone removes — then the round's own records for the entry
   over those;
3. the result goes through `shape` as records of the base slot (the entry's
   keys, removals included) — the page is rewritten, or its span (`partial`)
   written, cut over target, its count recomputed from the page; and
4. the same keys are removed from the delta slot in the same round — a
   plan of the delta slot whose records are those keys with `None` — so the
   deltas it replaced are free for the cleaner.

The base plan and the delta plan are two plans of one window, one header:
a fold is atomic with the round that asked for it, as any round is.

**Durability and recovery.** There is nothing new to recover. A delta page
is a page of a slot the headers already name, written in the round's
window with the checksum every page carries; the base's changed counts are
journal entries of the base index in the same header. A header that ends a
batch names every change of every plan of its rounds (`disk_header.rs`: only
a header that leaves nothing unrecorded may end one), so the base's counts
and the delta pages of a round are in the batch or are not, together. A
reopen roots in the newest whole batch's header and walks each slot — the
delta slots among them — back along `last`; only the newest batch can be
cut by a crash, its pages checked by crc, and a cut batch is dropped whole.
The record cache starts empty on a reopen, so no prior survives one: there
is nothing unsettled for a prior to describe.

**What reads, rewrites or counts a base page must meet the deltas.** The
settle's fold is the only path that rewrites a base page of a lane with
deltas and recomputes its count. The others do not: a compaction's move, a
regroup and a restore carry a page's bytes and its count verbatim; a
merge of small runs (`regroup_merge.rs`), which rebuilds pages from their
records, skipped a run whose coverage meets the delta slot until a fold
had emptied it (phase 4 folds them in the merge: see "Built: phase 4"); and an **upload** to the
object store, which rebuilds the remote pages from the disk's, folds every
entry that has deltas first, as a round of the settle, so a PUT never
carries a page a delta has superseded (RFC 0087 settled, 3). The delta
slots are resident and are never uploaded; their pages leave RAM as any
page does, by the page cache's budget, which is the settled answer to a
delta under pressure (settled, 4): nothing is held for it beyond what an
unsettled write holds in the record cache, and the cache's pressure
settles it early. An object-mode store (no disk) writes no deltas.

**Choices made.** (1) A delta is a page of a sibling slot, not an entry
kind of the base index: the RFC's "named by the entry beside its page" is
kept as "found by the entry's key range". (2) Lanes only; anchors later.
(3) Deltas only on a store with a disk of its own files — not an
object-backed one, nor object mode (see "Built: phase 2"). (4) A key
finding a page is a delta; a key finding a hole or nothing builds a page,
as now. (5) Delta pages are cut at the engine's usual size; `D` counts the
delta pages meeting an entry.
(6) A fold reads the entry's page and every delta in its coverage, the one
read a write path makes. (7) Counts live in the base entry, exact for the
merged view, changed by a page-less plan; priors, kept per key of a counted
lane, carry what the record cache does not keep. (8) A blind write in a
counted lane is resolved by a read. (9) A tombstone is written for any
unset not known to be redundant. (10) Heal on a whole-entry walk, apply
after the walk. (11) Merges skip entries with deltas; an upload folds
first. (12) The record cache is untouched in phase 2, so a delta and the
cache entry hold the bytes twice until phase 3 (settled, 1).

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
   oldest entry first (built 2026-11-28).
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

### Built: phase 2, for the disk store (2026-11-27)

Built as §3 in detail describes, in `delta.rs` (the delta slot, its
values, point reads), `delta_plan.rs` (routing a lane round, the counts,
the fold), `delta_walk.rs` (a walk over deltas, healing), `priors.rs` and
the tests of `tests/deltas.rs`:

- every slot has a delta slot beside it (`struct_storage::delta_hash`),
  resident and never counted; a lane round's keys that find an entry with a
  page become deltas, any other key builds a page as before;
- a counted lane's counts are exact through deltas, from the priors of
  asserting writes, and a read where a write said nothing;
- reads merge page, deltas and cache, forth and back; a walk of a whole
  entry heals a count a release build's wrong assertion moved;
- an entry meeting `D = 4` delta pages is folded by the next round that
  writes into it, atomically with that round; a cut batch loses its deltas
  and its counts together;
- a merge of small runs leaves an entry with deltas alone (until phase 4);
- `StoreOptions::deltas` (default on) turns the writing off — a test of
  the page index's own shape needs every key to reach a page — and reads
  merge the deltas a database holds whatever it says.

**Not built.** The object store: a store with a remote (object-backed disk,
or object mode) writes no deltas, so there is nothing to fold before an
upload; folding an entry before its upload, and keeping the delta slots out
of the upload and its pending count, is the work that lets it. Anchors (the
`Id`-keyed slots) keep their path. The cleaner and the consolidation do not
fold (built in phase 4, below). **Found on the way:** the page index mis-names a page when
a lane's pages are cut at one block (an entry left at its stand-in after a
round); delta pages are cut at the engine's usual size, which a test shows
clean, and the fault itself is not chased here.

**Found by the micro bench, fixed (2026-11-28).** Relaxed writes were 3x
slower with deltas on (insert 11 335 -> 3 844 ops/s). The settle was not
the cost (same blocks and anchor pages with deltas on or off at one
cadence); the **reads** were: every NonUnique insert, save and remove asks
`instant_floor` for the last key of the recency chain and of the dead log,
a one-key scan back at the end of a lane — where appends pile up as deltas
— and a walk read the entry whole: every delta of its range copied (two
`Vec`s each, ~1 500 of them) and merged with the page collected whole
(`delta_walk::overlay`), ~250 us a walk, in a test of 8 000 appends 383 us
an insert against 37 us with deltas off. Now `lane_edge.rs` walks an entry
**by windows**: `delta_edge.rs` takes the deltas nearest the walk's start
(first 4, then doubling), `SlotPage::window` finds the page's records in the
window they are complete for by a binary search over the key column, and
`delta_walk::Overlay` merges them lazily — a one-key scan copies ~5 deltas
and reads a handful of records, with deltas off as well (insert 37 -> 14 us).
The semantics and the disk format are unchanged; an entry whose count a
whole read can put right is still read whole. Insert 383 -> ~26 us and save
583 -> ~36 us in that test, settle included (deltas off: ~19 and ~24; without
the settle, ~8 and ~14 against ~5 and ~11). The update phase's 4.7x more
settle rounds and 13x more anchor pages were this slowness itself: the
settle follows the clock, a slow write leaves fewer writes per tick, so more
rounds rewrite the same pages (same test, a batch of 230 instead of 700
writes: 35 rounds instead of 12, blocks x2 with deltas off too). At one
cadence deltas write ~1.4-1.9x the blocks of a page rewrite in a save phase
(213 against 150 at 230 writes a round) and the same in an append phase.
`tests/delta_tail.rs` bounds the deltas a one-key scan copies and holds
scans passing more tombstones than a window to the model.

### Built: phase 4, folding by the cleaner (2026-11-28)

Built in `delta_fold.rs` (the fold step and its queue), `delta_plan.rs`
(`plan_fold`, beside the settle's own fold), `regroup_merge.rs` and
`delta.rs` (`run_deltas`) and the tests of `tests/deltas_clean.rs`:

- **A compaction step of its own.** `Phase::Folding` runs after the
  restatement and before the merges and the moves: every entry that holds
  deltas — found by reading the delta slot's pages, each key to the entry it
  falls in — is queued by the address of the **oldest delta page** naming it
  (an address is an age, so what lies in the oldest files, the victims', is
  folded, and its delta pages freed, before anything is moved). A pass takes
  rounds of at most 64 entries of one slot, until the compaction's block
  budget is spent, and the rest waits for the next step. A compaction that
  has no file to empty starts here when any entry has deltas.
- **The round is the settle's fold.** `plan_fold` is the settle's fold
  with no round records: the entry's page and the deltas over its coverage
  merged, shaped into the base slot, the same keys removed from the delta slot
  in a second plan of the same window — atomic, as any round is; the delta
  pages it consumes are superseded pages, holes once the batch is durable,
  and the delta slot's index drops them.
- **A tombstone that took out no key is dropped, and the count healed.** A
  fold that changes no key leaves the page alone — a removal of an absent
  key changes nothing — so a counted entry's count would keep what a wrong
  assertion made of it. The cleaner therefore reads the page of any entry
  its round left untouched and sets the count to the keys its coverage
  holds (`heal_counts`); a page it did rewrite has its count from the
  rewrite, as every page has.
- **The merges fold what they merge.** `plan_merge`, the one merge both the
  compaction (`regroup_merge`) and the inline consolidation
  (`consolidate.rs`, a batch's first round past the index budget) use, no
  longer skips a run that meets deltas: it reads the deltas over the run's
  range (`run_deltas`), lays them over the pages' records — a set replaces or
  adds, a tombstone drops — and removes them from the delta slot in a second
  plan of the same round. It returns the plans of the round, so a merge round
  is the base's and the delta slot's together.
- **A round with no page still reaches the header.** `place_in` dropped a
  round that wrote no page unless the batch ended or something was
  unrecorded; a fold whose only change is a delta page gone, or a count put
  right, is such a round, and it would have been lost. The plans' own
  indexes are asked as well.

**Decided: the cleaner folds entries outside the victim files too, every
entry with at least one delta, oldest first.** The rule that keeps the
deltas from growing without bound under a write-only workload is the simplest
one — fold them all — because the settle's own bound (`D`) does not hold
that workload: a round's deltas gather into the delta slot's pages, which
are cut by size, not by entry, so a lane of small writes keeps all of them
in **one** delta page that meets every entry once, however many keys it
holds (a test saw 534 tombstones in a single page), and an entry is never at
`D` to be folded by a write. Unfolded, the delta slot only grows, and every
read of the lane pays a second page read for it. Bounded per step: a pass
stops at its block budget (a fold writes a page, so the budget is what the
cleaner already spends), and the queue is walked once a compaction, so an
entry that does not fit waits for the next step; nothing else is held. What
it costs: a compaction rewrites a page for every entry that was written to
since the last one — the write amplification of the page rewrite the delta
saved the write path, paid once in the cleaner's idle time, and not per
write. A cap on the entries a compaction folds (hottest left alone, say) is
a measurement for phase 5.

**Not built.** The node's compaction triggers do not yet know of deltas:
a store that grows only deltas folds when something else (the day, the disk,
the index) starts a compaction; a `wants_fold` signal beside `wants_regroup`
(deltas past a share of the pages) is the small follow-up. The object store
is untouched (phase 2: it writes no deltas). The regroup and the moves carry
pages and counts verbatim as before; only the folds and the merges rebuild.

### Settled after phase 1 (2026-11-27, with the user)

- **Living implies filed.** A `save` to a never-inserted id is filed as an
  insert is: the recency entry, every ordering's copy, every secondary.
  Then a living anchor is in every chain, and `remove` — by `Id` only,
  never by another property — asserts every unset it makes: the recency's
  and one per ordering the record is copied into (`UnsetPresent`). Built
  2026-11-27 (phase 2, step A): the fuzzy postings and the secondaries
  assert too, a save to a dead record re-keys nothing (a dead record is in
  no chain), and a revival files every entry as new.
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
