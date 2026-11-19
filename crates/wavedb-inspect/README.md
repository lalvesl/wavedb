# wavedb-inspect

A read-only view of a WaveDB database, as the engine sees it on disk: the
`MANIFEST`, roots blocks, the chain of headers and the index diffs they
record, every page with its address and size, a page's records decoded, the
page indexes the headers rebuild, the allocator. It reads a data directory,
never writes, takes no lock, and runs beside a live database. It reads a
directory or an S3-compatible object store (GET and LIST only). Design:
[RFC 0089](../../rfcs/0089-wavedb-inspect-a-read-only-view-of-a-database.md).

> Status: complete (RFC 0089 phases 1–6) — every view over `--dir` (a
> directory) or `--s3` (an object store), `layout` and `index --tree`
> included.

## An application builds its own binary

A page knows its keys and its bytes, not its types; the schema does. So the
tool is a library, and the application's inspect binary is one line around
the `InspectRegistry` that `expose_server!` emits:

```rust
fn main() -> std::process::ExitCode {
    wavedb_inspect::run(my_schema::InspectRegistry)
}
```

`InspectRegistry` implements `wavedb_core::inspect::Registry` (re-exported
here): the listed types' names, their declarations in order and a decode of a
stored body straight to a writer. It exists only when `wavedb-wire`'s feature
`inspection` is on (`if_inspection!`; the schema crate declares no feature for
it) and, like the rest of the server registry, under the schema crate's
`server-side`. The example is [`examples/contact-book`](../../examples/contact-book):

```sh
cargo build -p contact-book --features inspection --bin contact-book-inspect
target/debug/contact-book-inspect --dir <data dir> pages
```

### Features unify

This crate is **empty unless its feature `inspection` is on**, and that
feature turns on `wavedb-wire/inspection` (serde, serde_json, a `Serialize`
for every derived type) and `wavedb-storage/inspection` for the whole build
it is part of. Cargo unifies features across a workspace build, so:

- build and test the inspect binary on its own (`cargo build -p app
  --features inspection --bin app-inspect`), never with the server, the
  client or the wasm artifact in the same invocation;
- keep the application's `inspection` feature off its `default` features;
- `cargo test --workspace` does not turn it on; the tool's tests run with
  `cargo test -p wavedb-inspect --features inspection` and the example's with
  `cargo test -p contact-book --features inspection --test inspect_e2e`.

## Usage

```
app-inspect (--dir <PATH> | --s3 s3://BUCKET/PREFIX --endpoint URL [--ca FILE]...)
            [--storage-shard S] [--data-shard P] [--json] <VIEW>

  manifest                             the MANIFEST
  roots [--all]                        roots blocks (default: the live one)
  headers [--diffs]                    the header chain; --diffs: a line a changed leaf
  pages [--all] [--type T] [--kind K]  live pages (--all: dead ones too)
  page <ADDR> [--blocks N]             one page, decoded, as indented JSON
  layout <ADDR> [--blocks N] [--record AT] [--elements N|all]
                                       where each part of a record lies in its bytes
  index [--type T] [--leaf START]      each slot's page index, a line a leaf
  index --entries [--type T] [--leaf START]
                                       a line an entry, the key its quantum stands for
  index --tree [--type T] [--leaf START] [--depth nodes|leaves|groups|entries]
                                       the index drawn as its tree
  alloc [--ranges]                     the allocator, per file or per range
```

- Listings are text: a header line, then one line an item, columns
  separated by tabs (`grep`, `awk`, `sort`, `column -t`). `--json` makes any
  view JSON Lines (an object a line, the columns as fields); `page` is
  indented JSON, one line under `--json`.
- Order: every listing is by storage shard, then address: `roots` and
  `headers` descending (newest first, an address being an age), `pages` and
  `alloc` ascending (file order); `--json` lines come in the same order.
- Addresses are blocks (4 KiB), hex without leading zeros (`0x1a40`);
  `<ADDR>` takes decimal or `0x…`. Without `--blocks` the size comes from the
  index or the headers; with it, the bytes there are decoded whatever names
  them — a dead page too.
- Keys are whole, parts joined by `.`, each hex without leading zeros: an
  anchor `key.tenant.flag.salt`; a lane entry `pivot.decl.field.anchor` (the
  pivot as `key.tenant.flag.salt`, `decl` the declaration byte, `field` its
  bytes in hex — empty when the order holds none — and the anchor as
  `key.flag.salt`); anything else plain hex. In JSON a key is an object of
  its parts.
- `--type T` takes a type's name or its `STRUCT_HASH` (`0x…`). A name selects
  all the type's slots; `Type.recency`, `Type.removals`, `Type.list`,
  `Type.pivot`, `Type.fuzzy`, `Type.anchors` select one lane and its delta
  (`Type.list(field)` names a declaration and checks it exists);
  `Type.recency.delta` the delta alone. The generated pivot record is
  `TypePivot`. A hash no listed type owns prints as `0x…`.
- Errors go to stderr with a nonzero exit; stdout is data only. A closed
  pipe (`| head`) ends quietly.
- A page of a storage shard: addresses repeat across storage shards, so
  `page` wants `--storage-shard` (or `--data-shard`) on a database with
  several.

### An object store: `--s3`

```sh
export WAVEDB_S3_ACCESS_KEY=…  WAVEDB_S3_SECRET_KEY=…  WAVEDB_S3_REGION=…
app-inspect --s3 s3://my-bucket/prod/db --endpoint https://s3.example.com pages
# a private authority's root, DER (repeatable); plain HTTP for a local server
app-inspect --s3 s3://b/db --endpoint https://minio.lan:9000 --ca lan-ca.der headers
app-inspect --s3 s3://b/db --endpoint http://127.0.0.1:7070 manifest
```

- **Credentials only from the environment** (`WAVEDB_S3_ACCESS_KEY`,
  `WAVEDB_S3_SECRET_KEY`, `WAVEDB_S3_REGION`), never a flag, so `ps` and the
  shell history never see them; a missing one is named in the error.
- `s3://bucket/prefix` is path-style (`<endpoint>/<bucket>/<key>`); the
  prefix is the one the node was given (`Remote::new(bucket, "db/")`), taken
  verbatim: everything after the bucket's first `/`. It is a key prefix, not
  a directory — `s3://b/db` (keys `dbMANIFEST`, `dbstorage/…`) and
  `s3://b/db/` (keys `db/MANIFEST`, …) are different databases; `s3://b`
  and `s3://b/` are the bucket's root. `--dir`
  and `--s3` are exclusive; every view works over either.
- **Only GET and LIST are sent** — no PUT, no DELETE, no part in the
  writer's fencing — so it can read the prefix of a running node. The state is
  as of one LIST per storage shard: a file uploaded after it is not seen, one
  a compaction deletes after it shows as a fault on the page that lay in it.
- An **address** is the engine's remote block: file `f` owns blocks
  `f * 2048 ..`, a page's file is `address / 2048` and its bytes the range
  from `(address % 2048) * 4096` of `…/storage/<nn>/1seg/<!f:016x>`. The same
  number is what `pages`, `page <ADDR>`, `headers`, `roots` and `alloc` print.
- `manifest` shows `source`: `bucket` (the bucket's `MANIFEST` object), `dir`
  or `files` — a bucket with none gets its shard counts from its files, the
  seed unknown (zero), the version 0.
- `alloc` is the remote compaction's view: each listed file at its nominal
  8 MiB, `live` the blocks live pages take, the rest `free` (no `holes`; a
  mostly free file is one the compaction carries forward). `--ranges` shows
  the objects' contents: pages, live headers and each file's roots block as
  `live`, `hole` for what is dead inside an object, `free_tail` up to the
  nominal end.
- A database with an object store behind its disk is read from one source a
  run: `--dir` shows the disk, `--s3` the remote (its own pages, 128 KiB, in
  files of `[roots block][header][pages]`).

### One example per view

```
$ app-inspect --dir data manifest
version	data_shards	storage_shards	per_storage	object_backed	source	seed
1	1	1	1	no	dir	0xec41f0f2c2a8f695.0x40cef2c3d41cec6b.0x7934faa9b868cff2.0xb747fafd415a7522

$ app-inspect --dir data roots
sshard	addr	state	dshard	header	blocks	prev
0	-	own	0	0x2	1	-

$ app-inspect --dir data headers
sshard	addr	blocks	dshard	batch_end	prev	slots	leaves_whole	leaves_part	leaves_gone	state
0	0x2	1	0	yes	0x1	16	9	5	0	live
0	0x1	1	0	yes	0x0	16	13	2	0	dead

$ app-inspect --dir data headers --diffs
sshard	addr	dshard	slot	kind	name	start	bits	entries	groups	tails
0	0x2	0	Contact	whole	18ed0000	18ed	16	1	1	0
0	0x2	0	Contact.recency.delta	part	18ed0000	-	-	1	1	0

$ app-inspect --dir data pages --type Contact.list
sshard	addr	blocks	kind	state	dshard	slot	records	first_key	last_key
0	0x0	1	pack	live	0	Contact,Contact.list,ContactPivot,Contact.pivot,Contact.recency	161	-	-

$ app-inspect --dir data index --type Contact.list
sshard	dshard	slot	start	bits	entries	pages	groups	bytes	counted
0	0	Contact.list	18ed	16	1	1	1	17	yes

$ app-inspect --dir data --data-shard 0 index --tree --type Thing --leaf 18ede0c5ce2e
Thing  sshard 0  dshard 0  nodes 1 (32 B)  leaves 1 (43 B)  entries 4
└─ node  bits 0..28
   └─ leaf 18ede0c5ce2e18750000000000014829  bits 44  entries 4  groups 1  43 B
      ├─ group 0  first 0  base 0x0  addr ×1  size ×1
      ├─ entry 0  q 0  key 18ede0c5ce2e18750000000000014829  → 0x6319 (5 blocks)  group 0
      ├─ entry 1  q 20  key 18ede0c5cf6e18750000000000014829  → 0x631e (4 blocks)  group 0
      ├─ entry 2  q 22  key 18ede0c5cf8e18750000000000014829  → 0x6322 (3 blocks)  group 0
      └─ entry 3  q 31  key 18ede0c5d01e18750000000000014829  → 0x6549 (4 blocks)  group 0

$ app-inspect --dir data alloc --ranges
sshard	addr	blocks	state	dshard
0	0x0	1	live	0
```

`index --tree` draws a slot's index of a data shard level by level (the heading
counts inner nodes and their RAM, leaves, entries); `--entries` is the same
entries one a row for `awk`; `--leaf START` keeps the leaves whose printed start
begins with START and the nodes above them. The key of an entry is the leaf's
start plus its quantum at the leaf's resolution: its page's keys lie from it to
the next entry's.

A page, decoded (a pack lists its `sections`; a plain page carries `slot`,
`envelope` and `records` itself; `at` and `len` are relative to the decoded
body):

```
$ app-inspect --dir data page 0x0
{
  "addr": "0x0",
  "blocks": 1,
  "kind": "pack",
  "state": "live",
  "dshard": 0,
  "sections": [
    {
      "slot": {"name": "Contact", "type": "Contact", "lane": "anchors", …},
      "envelope": {"crc": "ok", "codec": "zstd", "stored_bytes": 608, "body_bytes": 4101},
      "records": [
        {
          "at": 820, "len": 83,
          "key": {"key": "0x18eddc9a051480c1", "tenant": "0x7", "flag": 0, "salt": "0x21e2"},
          "value": {
            "struct_hash": "0x44bd44160aa421e2",
            "metadata": {…},
            "body": {"name": "Name 000", "phone": "555-0000", "city": "Lisbon"}
          }
        }
```

A list entry carries its `declaration` (`list(name)`); a delta slot's value is
`{"op":"set","value":…}` or `{"op":"tombstone"}`; an id-only chain's value is
`null`; what fails to decode is its hex and an `error`, never a crash.

Where each part lies (`layout`, one line a part; offsets are bytes from the
start of the record's value, a heap offset counting the stack before it, `-`
for a range a part has not):

```
$ app-inspect --dir data layout 0x0 --record 820
slot	record	path	stack_at	stack_len	heap_at	heap_len
Contact	820	struct_hash	0	8	-	-
Contact	820	meta_len	8	4	-	-
Contact	820	metadata	12	27	39	10
Contact	820	metadata.succession.tag	13	1	-	-
…
Contact	820	body	49	12	61	22
Contact	820	body.name	49	4	61	8
Contact	820	body.phone	53	4	69	8
Contact	820	body.city	57	4	77	6
```

A list is its own line (its count in the stack, its whole region in the heap),
its `.ends` column when its elements have heap bytes, then a line an element up
to `--elements` (16; `all`) and one `path[16..n]` for the rest. A value that
does not decode prints its lines up to the fault, then `path error: why`.

## Code

| Module | Holds |
| --- | --- |
| `cli` | the command line (clap) |
| `views/` | one module a view |
| `slots` | hashes → `Type`, `Type.recency`, … and `--type` |
| `value` | a stored value decoded by its slot, through the registry |
| `views/layout` | a stored value walked by its slot: the envelope as parts, then the registry's layout |
| `fmt`, `node`, `pretty` | addresses and keys; the JSON tree and tables; indenting |
