# RFC 0085 — One run, one pack, the tracker at its end

- **Status:** Planned (draft, opened 2026-11-24; open questions at the end)
- **Builds on:** [RFC 0079] (headers sized to their change), [RFC 0081]
  (§1 the pack and the header in its block, §2–§3 spans), [RFC 0082] (§8
  leaves in the headers, §10 records), [RFC 0072] (no journal: the newest
  batch is the only one a crash cuts)
- **Crates:** `wavedb-storage`
- **Code (target):** `crates/wavedb-storage/src/pack.rs`,
  `crates/wavedb-storage/src/window_pack.rs`,
  `crates/wavedb-storage/src/page/codec.rs`,
  `crates/wavedb-storage/src/header.rs`,
  `crates/wavedb-storage/src/header_room.rs`,
  `crates/wavedb-storage/src/disk_header.rs`,
  `crates/wavedb-storage/src/trailer.rs` (gone),
  `crates/wavedb-storage/src/roots_find.rs`,
  `crates/wavedb-storage/src/recover.rs`,
  `crates/wavedb-storage/src/ordered/persist.rs`,
  `crates/wavedb-storage/src/ordered/persist/rebuild.rs`,
  `crates/wavedb-storage/src/ordered/journal.rs`,
  `crates/wavedb-storage/src/ordered/leaf/groups.rs`

## Summary

A durable round writes its pages and then a header naming what it
changed. Today the header is its own whole blocks, and the index records
in it restate a leaf whole whenever a page leaves its group's reach. On a
durable update of the micro row that is 4–5 blocks a round where 1 would
hold it. This RFC writes a round as **one kind of run**, a pack, and puts
the header, the **tracker**, inside the last one:

1. **Every run is a pack.** One format, so no `TAG` tells a page from a
   pack.
2. **One crc per run.** A section has no envelope, no length prefix and no
   crc of its own: the pack's crc covers it.
3. **A slot may have several sections in a pack,** found by the slot and
   the page's first key, so a round's small pages share a block whatever
   slot they are of.
4. **The tracker is the last pack's own,** after its sections, under the
   same crc. An open finds it by testing the block starts of the file's
   last blocks: no trailer, and no header blocks of its own.
5. **Index records carry absolute addresses.** An entry is named by its
   quantum and place, and restated with its page's block and size, not a
   word relative to a group and that group's index. Groups live only in
   RAM, so a page that leaves its group's reach is an `Entries` record of
   ~14 bytes, not a `Whole` leaf of ~3.5 KB.

On disk the object store keeps its header at the start of its files and
its relaxed behaviour; only its pages take the one run format.

## Motivation

Measured 2026-11-22 (durable single micro row, 200 000 rows then 5 000
updates, probe feature; `3a395f6` against `ee0fedc`):

| KiB a durable update round | `ee0fedc` | `3a395f6` |
|---|---|---|
| pages (pack, the recency tail) | ~8 | ~8 |
| the round's own header | ~0 (in the pack's block) | ~5.3 (1–3 blocks of its own) |
| the restating header (32 blocks every 33 rounds) | ~3.9 | ~3.9 |
| **total** | **11.9** | **17.0** |

The records an update drained (a diagnostic build, 2026-11-22):

| Record | A round | Bytes | Why |
|---|---|---|---|
| `Whole` | ~0.9 | ~3.5 KB | the page rewritten at the file's end left its group's reach: `point()` gave it a group of its own, which shifts every later group's index, so no `Entries` record can say it |
| `Entries` | ~1.9 | ~450 B | ~1.4 entries named, and the leaf's whole group table (~30 groups) beside them, which a rebuild never reads |

Leaves reach ~355 entries and ~128 groups: each update adds up to two
groups and nothing merges them.

And the round's layout:

```text
[recency tail page, ~3 KB][pack: record span + old recency span, ~0.8 KB][header ×2–3 blocks + trailer]
```

The recency tail has a block to itself because a pack holds one section
per slot (`page_image` finds a section by `struct_hash`). The header has
blocks of its own because it is sized in whole blocks (`header_size`) and
shares the pack's block only when it fits there whole
(`HeaderSize::after`).

## Design

### 1. One run format

```text
run:  [len u32][crc32][zstd frame of wire: Pack { sections: Vec<Section>, tracker: Option<Tracker> }] … zero-padded
      Section { struct_hash: u64, first: Vec<u8>, body: PageBody }
```

The run is written by the wire's pipeline
(`encode(&pack).checked().compress_at(level).to_bytes()`, `docs/wire_format.md`
"Framing") and read by its twin (`decode(run).checked().decompress()`):

- **The whole pack is one zstd frame,** its sections and its tracker
  together: small sections (~400 B) compress poorly alone. Nothing says
  that it is compressed, nor by what, and the frame keeps its own content
  size, so the page's `PagePayload::{Raw, Zstd { raw_len }}` and the type's
  choice to compress go: everything on disk is compressed.
- **A section is the page's body,** its columns as today (`PageBody`), with
  no envelope of its own.
- A page alone is a pack of one section. Its framing costs ~10 bytes, on a
  run of at least a block.
- `TAG` (`u32::MAX` where a page has its length) goes. So does the
  section's copy of the `struct_hash` that the page's envelope also held:
  a section names it once.
- A move (compaction, merge, regroup) decodes the sections it carries and
  writes them into a new pack, compressed again: at the cleanup's level
  (19), as compaction already does, or the write path's (3).
- A read checks the run's crc, decompresses the frame once, and keeps the
  decompressed pack as the page cache's buffer: each section a view of it.

### 2. One crc per run

A run is checked once: its crc32 over the compressed frame, outside it,
so the decompressor never reads bytes that were not checked. The other
checks are not integrity checks:

- **zstd** writes no content checksum (the wire's `compress` stage leaves
  it off). A corrupt frame may fail to decode, and a corrupt one that
  decodes is not detected. The content size in its header bounds the
  output, nothing more.
- **The wire** checks structure: lengths, bounds and enum tags, not
  values.

A section's own crc would check bytes the pack's crc has just checked. It
goes, with the section's length prefix. `SlotPage::intact` becomes the
pack's check, and the page codec keeps the body's structural checks
(`check`).

### 3. Several sections of a slot

A section is found by its slot and its first key: the entry's page starts
at that key (`key_of`), and a read through an entry is clipped by its
coverage anyway (`clip`). `window_pack.rs` drops "a slot has at most one
section": a round packs its small pages, of any slot, as many as take
fewer blocks together than apart.

### 4. The tracker at the end

The header becomes the last pack's `tracker`: `at`, `prev`, `horizon`,
`shard`, `roots`, `end_of_batch`, `types` (each with its `changed`
records) and `remote`/`chain`, as today, minus `blocks` (the run's length
says it). A round that writes only large pages still ends in a pack: one
with the tracker and no section, or with the round's smallest pages.

**Finding the newest tracker at open.** Every run starts at a block. An
open reads the data file's last 16 blocks and tests their block starts,
newest first. A start is the end of the file's newest batch when:

1. its length prefix makes the run end in the file's last written block;
2. its crc32 is right;
3. its wire decodes, and it holds a tracker.

A false start must pass a length that lands exactly there and a 32-bit
crc, at one of 16 candidates: well under 16 × 2⁻³². A tracker larger than
16 blocks (a restating one, up to 128 KiB) is found the same way, reading
as far back as its length says.

**A batch a crash cut.** No start passes (1): its last run is torn. The
newest intact pack holding a tracker is then the batch before, read back
16 blocks at a time. Pages of the torn round that landed whole hold no
tracker and are passed over. This is the rule today, that only the newest
batch can be cut and its pages are checked, with the trailer's role taken
by the run's own length.

The trailer (`trailer.rs`, `WDBTRAIL`) goes.

### 5. Records with absolute addresses

An entry's record names the entry as now, by its quantum and place in its
quantum's run, and restates the page by its absolute address:

```rust
pub struct EntryRecord {
    pub q: u16,
    pub run: u16,
    /// Flags as the entry holds them (PENDING, EVICTED, RUN).
    pub flags: u8,
    /// The page: its first block and its size in blocks; none for a hole.
    pub page: Option<(u64, u64)>,
    /// A list's lane: the page's record count.
    pub count: Option<u16>,
}
```

- **Every record is idempotent and order-free.** It names an entry by
  where it is and says what it is, so the newest-first rebuild's "the
  first record met wins" holds for inserts, removals, appends and moves
  alike.
- **Groups leave the records.** A leaf's groups are how RAM compresses its
  addresses. A rebuild makes them again from the addresses: sorted, then
  cut wherever an address is out of the current group's reach. The record
  that meant "this page moved out of reach" becomes one `Entries` record,
  so a regroup no longer writes the leaf whole (`note_whole` on
  `Pointed::Regrouped` becomes `note_entry`).
- **`Whole` stays self-contained.** It may pack its entries with its own
  group table, since it is a snapshot that refers to nothing else. Newer
  `Entries` records override its entries by `(q, run)`.
- **Sizes as a check.** Each record carries its leaf's entry count after
  the change, and the tracker its index's leaf count, as `ranges` does
  now. A rebuild allocates each leaf from the count and checks that the
  records it gathered fill it.
- What still restates a leaf whole is a change of its shape: a refine or a
  split moves its resolution, and with it what a quantum means.

### 6. What a durable update writes

| | KiB a round |
|---|---|
| `3a395f6` | 17.0 |
| §3 + §4 + §5: the record span, the old recency span, the recency tail (~3.8 KB) and a tracker of ~0.2 KB in one pack | **~4 (1 block)**, 2 when the tail page nears its target |
| the restating header, unchanged | ~3.9 (see the open questions) |

### 7. What a durable round writes, page by page (under discussion)

Opened 2026-11-25, to be settled before it is built. [RFC 0087] (2026-11-27) proposes writes as deltas beside the entry's page instead, which would replace rules 2 and 3 below. §6 still writes the
recency's tail page whole and the unset's span as it is cut today; this
section is what would make a durable round one block whatever it
touches.

**What an update touches.** A `save` of a record `R` from instant `t0` to
`t1` is one batch: the record slot (the new version at the anchor, the
superseded one at its derived slot) and the recency chain's re-key, an
**unset** of `[t0][R]` and a **set** of `[t1][R]` (`collection_recency.rs`:
the chain holds exactly one entry per living record, at its live
version's instant). Measured at 200 000 rows (`3a395f6`, probe):

| Page | Slot | Bytes | Why |
|---|---|---|---|
| the new version and the archive | record | ~395 (2 records) | the data |
| the unset of `[t0][R]` | recency | ~389 (45 records) | a span cut on quantum boundaries around the key |
| the set of `[t1][R]` | recency | ~3 014 (259 records) | the lane's tail page is one block, and a page of one block is written whole |

The rules this section proposes:

1. **An update in the middle is a span,** as today (RFC 0081 §2–§3,
   `partial`): the new version under an entry of its own, the old page's
   entry parted either side of it, the old copy shadowed by the index
   (`clip`), not rewritten.
2. **A removal is a hole.** An unset in the recency, or a `remove` at an
   anchor, writes no page: the entry covering the key is parted around a
   **hole** over the removed key's range (`Found::Hole`). A read of the key
   finds the hole and reads absent; the counts stay exact (the left part's,
   0, the right part's), so a skip by counts stays O(1). Computing the
   parts' counts reads the old page's keys at write time (a read, likely
   from the cache), never a write. A hole covers whole quanta: where live
   keys share the removed key's quantum, they are written as a span of
   that quantum's survivors, a few records.
3. **An append to a lane's tail is a span too.** A page of one block was
   written whole because a span of its own took a block anyway; in a pack
   a span shares the round's block, so an append writes only its entries
   (~30 bytes) under an entry of its own.
4. **What these entries cost** is an entry a removal or an append (~5
   bytes in RAM, ~14 in the tracker). The consolidation (RFC 0081 §6,
   past `index_budget_bytes`) and the cleaner (§7 there) merge them off
   the write path.

The round they would make:

| Section of the pack | Bytes |
|---|---|
| record: the new version and the archive | ~300–400 |
| recency: the unset, a hole or a quantum's survivors | 0–50 |
| recency: the append, a span | ~30 |
| tracker: 3 entries' records, 3 types, the fixed fields | ~200 |
| **one zstd frame** | **< 1 KiB: one block, with room** |

**N types.** Every type a round touches is one more section and a few
more records. A pivot's chain entry is a key without a value (tens of
bytes); a `#[wavedb::list]` holds the record whole, so a type with `K`
lists writes `K + 1` copies of a record: one block up to `K ≈ 8–10` for
a record of ~300 bytes, then two, which is the duplication a list asks
for (RFC 0054).

**Rejected: a lazy unset.** Leaving `[t0][R]` in the recency and
validating each entry at its anchor on read (live at `t0`, or skipped)
saves the unset's write, and keeps every event once: a live version is
emitted by its own instant's entry, a removal by the removal log
(`[removal instant][anchor]`), which an id alone cannot search. But a
skip by counts (`scan_skip`, `_at_page`) would land in the wrong place,
or, with the count kept exact in the index, find its page and not its
place in it without validating every entry; and a reader holding an old
position could not tell what left a page without walking forward. The
unset stays eager; rule 2 makes it cheap.

**To measure first:** why the unset's span holds 45 records, where a
quantum at today's resolution (6 bits of spread, ~64 quanta a page of
~260 entries) should hold ~4. The cut's choice of boundary, or the
quantum's width, or something else: a diagnostic build counting the
span's records and the leaf's resolution at the cut.

## Measurement

The durable micro row under the probe, as in the motivation: KiB a round
by component, header blocks a round, and the records drained by kind.
Then the full micro suite, against `3a395f6` and `ee0fedc`. Opens: the
cold open of a written and a compacted store, and a store whose newest
batch is torn, which must open on the batch before.

## Alternatives

- **Keep the per-section crc.** It checks bytes the pack's crc just
  checked, and costs a length and a crc per section.
- **zstd's content checksum instead of the crc** (`ZSTD_c_checksumFlag`).
  Checking after decompression feeds unchecked bytes to the decoder.
- **A frame per section, and a flag saying whether a page is compressed**
  (today's `PagePayload`, and a type's choice). Small sections compress
  poorly alone, and a flag records what the reader already knows.
- **The crc inside the compression.** The decompressor would read bytes
  nothing checked, and a check would cost a decompression first.
- **Scan for the header byte by byte, no trailer.** A false positive at
  each of ~32 000 offsets; block starts bound it to 16 tries.
- **Keep the trailer.** It names what the run's own length already says.
- **Groups append-only, by id, in the records.** Order-free too, but the
  record still names RAM's compression. Absolute addresses name the page
  itself, and the groups become a RAM detail free to change.
- **A pack bit in the entry,** instead of every run being a pack. It costs
  a bit in every entry for what one format gives free.

## Open questions

1. **The restating header** (`WALK_BOUND`, 64 headers): restate by the
   walk's bytes instead (once it reaches k times the index's size), so
   its ~3.9 KiB a durable round shrink? Here or in its own RFC?
2. **The object store's pages:** they take the one run format. Does
   anything there read a page's own crc today?
3. **16 blocks:** the read an open makes first. Is a smaller first read
   (4 blocks) enough for a store of small rounds?
4. **§7's rules** (a removal a hole, an append a span): accepted as they
   stand, and after the 45-record diagnostic?
5. **Entries a durable round adds** (§7 rule 4): what bound on them before
   the consolidation merges them, and does the cleaner take them first?

Settled 2026-11-24: a type's `compress` choice is gone (`f1890cd7`);
every run is compressed.

[RFC 0072]: 0072-the-settle-is-the-durability-point.md
[RFC 0079]: 0079-headers-sized-to-their-change-WIP.md
[RFC 0081]: 0081-commit-blocks-slices-and-the-cleaner-PLANNED.md
[RFC 0082]: 0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
[RFC 0087]: 0087-one-ordered-structure-writes-as-deltas-PLANNED.md
