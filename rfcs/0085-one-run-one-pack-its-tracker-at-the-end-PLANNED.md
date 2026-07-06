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
3. **A type's `compress` choice** (folded into its `STRUCT_HASH`) has
   nothing left to choose once every run is compressed: drop it from the
   macro, which changes the hash of the types that declared it.
4. **16 blocks:** the read an open makes first. Is a smaller first read
   (4 blocks) enough for a store of small rounds?

[RFC 0072]: 0072-the-settle-is-the-durability-point.md
[RFC 0079]: 0079-headers-sized-to-their-change-WIP.md
[RFC 0081]: 0081-commit-blocks-slices-and-the-cleaner-PLANNED.md
[RFC 0082]: 0082-the-page-index-as-a-tree-of-bit-windows-WIP.md
