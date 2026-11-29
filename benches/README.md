# WaveDB comparative benchmark

Insert / read / update against the systems a developer would otherwise reach
for. Design, methodology and the reasoning behind every choice live in
[RFC 0060](../rfcs/0060-comparative-benchmark-suite-DEPRECATED.md); this file is
how to run it.

**Both brackets are implemented**: the WaveDB engine in-process against SQLite
(embedded), and MongoDB, PostgreSQL, MySQL and Valkey over a local connection
(server).
Nine rows, since every competitor carries a durable and a relaxed one and
WaveDB has only durable to offer.

**Two workloads**, printed as two tables:

- **micro** — one operation on one flat type: insert, read hot, read cold,
  update. Reported as **operations per second**.
- **shop** — an e-commerce schema (users, orders, line items) where a user *is*
  a tenant, and the phases are things a customer waits on: signup, checkout,
  profile, order page, order detail. Reported as **milliseconds, p50 beside
  p99**, because a rate hides the tail that a page render lives on. RFC 0060
  §3.1 has the modelling.

```sh
nix run .#bench                 # both workloads, fills from scratch, records
nix run .#bench-seeded          # same, but from the cached seeds (no fill)
nix run .#bench -- --quick      # smoke pass, records nothing
nix run .#bench -- --workload shop
nix run .#bench -- --only wavedb,mongodb
nix run .#bench -- --rows 1000000 --reads 200000 --updates 200000
nix run .#bench -- --users 2000 --checkouts 500   # default is 20 000 users
nix run .#bench -- --keep       # leave the scratch data dirs for inspection
```

Each server adapter **starts its own server** in the run's scratch directory,
on a unix socket (or a port derived from the process id, for MongoDB), and
shuts it down cleanly. No row is ever measured against whatever the machine
happens to be running: the durability column has to describe a server this run
configured, or it is a guess.

## The cage

Every run executes inside a fixed budget, so all five systems get the same
machine instead of each inferring a different one from the host:

| | |
|---|---|
| CPUs | **4**, via `taskset -c 0-3` |
| Memory | **500 MB**, via a `systemd-run --user --scope` cgroup (`MemoryMax`, `MemorySwapMax=0`) |
| Namespace | `bwrap --dev-bind / / --unshare-pid` |
| Server cache | **256 MB each**, pinned: `--wiredTigerCacheSizeGB 0.25`, `--innodb-buffer-pool-size=256M`, `shared_buffers=256MB` |

Three things about that table are worth reading twice. **Bubblewrap caps
nothing** — it is the namespace only; the limits are cgroups and affinity. The
memory cap bounds the **page cache**, which is what makes a cold read actually
cold instead of a memory read, and at 500 MB against a multi-gigabyte dataset
it is what finally answers RFC 0060's "larger than RAM" question. And the
server caches are pinned because each server sizes its cache from the
*machine's* RAM rather than the cgroup's — an unpinned MongoDB asks for
gigabytes it cannot have and is OOM-killed.

256 MB is not a tuning choice: it is **MongoDB's floor**
(`--wiredTigerCacheSizeGB` refuses less than 0.25), and equal budgets matter
more than a smaller one, so the least-adjustable server sets the number for all
three. Only one server runs at a time, so the cgroup holds one server plus the
benchmark process.

The cache is the only budget that is equalised; MySQL needs three more
settings to fit at all. With `mysqld` 8.4's defaults the cgroup's OOM killer
took it in every row (504 MB anonymous), so it runs with
`performance_schema = OFF` (telemetry), `innodb_log_buffer_size = 16M` (the
pre-8.0.28 default) and `log_bin = OFF` — the binary log is replication's, no
peer runs a replica, and it would add a second fsync to every commit even in
the relaxed row. Each row records them in its `settings`.

The budget is part of the **host key**, so a caged run and an uncaged one on the
same hardware are different lanes. Both budgets are read back from the kernel
(`Cpus_allowed_list`, the cgroup's `memory.max`) rather than assumed, so a
recorded row states what it really ran under. The CPU's frequency ceiling
(cpufreq's `scaling_max_freq`) is in the key for the same reason: this host has
been measured pinned at 2.3 GHz and at 2.0 GHz, and a lower clock is a slower
machine for every CPU-bound row, so the two are lanes
(`…-4c-2300mhz-500m-btrfs-…`), never a trend.

So is the disk under the work directory (`src/host_disk.rs`): its model,
and the layers between it and the filesystem — an encryption layer with its
sector size, LVM, md — read by walking sysfs from the mount's device down to
the physical disk. A durable row is bound by its device's flush, so the
system NVMe and a dedicated SATA disk are two lanes even under one
filesystem (`…-500m-kingston-sa400s3-crypt4096-xfs-…`,
`…-500m-adata-legend-850-lite-crypt512-btrfs-…`). The work directory follows
`TMPDIR`; point it at the disk to measure.

### One configuration, no exceptions

There is exactly one measured configuration, and both of the ways out of it are
closed:

- **Fills run inside the cage too.** They used to be able to open it
  (`BENCH_FILL_MEM`), on the theory that a preload is scaffolding and should
  get the machine. It measured *worse*: 8 000 shop users filled in 27 s at
  500 MB and 483 s at 10 GB on an idle machine. A fill is write-bound, and the
  extra RAM only lets dirty pages pile up until something forces the kernel to
  write them all back at once. The escape hatch is gone and the scope is now
  created **at** the budget rather than loosened and tightened.
- **An uncaged run cannot record.** `cargo run` still works — it just prints.
  Recording requires the budgets the wrapper declares (`BENCH_MEM_MAX`,
  `BENCH_CPU_BUDGET`) to match what the process actually observes;
  `--force` overrides, and the row is then marked `"forced": true` in its
  provenance beside `"caged"`.

That refusal is the same reasoning as the load-average guard. An uncaged number
is not a worse number, it is a number from **another machine**: its lane name
differs, nothing in the corpus is comparable with it, and the three servers
inside it have each taken a different fraction of the RAM.

## Seeds

Refilling every database before every run is the tedium that stops a benchmark
from being run at all, and a filled data directory is a pure function of
(system, version, rows, seed) — which is what a derivation is for.

```sh
nix build .#bench-dataset       # the portable TSV, generated once
nix build .#bench-seed-sqlite   # …-wavedb, -postgres, -mysql, -mongodb
```

All five exist, including the three whose Rust adapters do not: the dataset is
emitted once as TSV and each system loads that same file with its own bulk tool
(`.import`, `\copy`, `LOAD DATA`, `mongoimport`) inside the builder, so those
seeds are pinned and verified before the client code that will use them.

**Every fill settles WaveDB in bulk** — the Nix seed and the shop preload both:
its writes are durable at the settles a byte threshold triggers
(`FILL_SETTLE_BYTES`, [RFC 0072](../rfcs/0072-the-settle-is-the-durability-point.md)),
not one by one. A fill is not a measurement, and a durable write per record is
a barrier per record: that is why the WaveDB seed used to take minutes where
the others took seconds. The other four get the same courtesy under other
names — `.import`, `\copy`, `LOAD DATA` and `mongoimport` are not the
per-statement commit path either.

The fill's settles are **not** the row's: durability is the driver's choice
in the measured phases. WaveDB reports **two rows** like everyone else, and
they call the two kinds of write the API has (RFC 0072 §12): `durable` writes
through the `_durable` twins (`insert_durable`, `save_durable`, …; a shop
checkout ends with one, which makes the writes before it durable too) — each
returns once its batch is settled and synced, inside the timed window, since
a store nobody ticks settles a durable write itself — and `relaxed` writes
through the standard ones, settled per elapsed `RELAXED_WINDOW` (one second)
outside the timed window, a node's tick in the embedded bracket. One second lands mid-pack
rather than flattering: PostgreSQL's `synchronous_commit = off` risks ~600 ms,
MySQL's `innodb_flush_log_at_trx_commit = 2` flushes once a second, and
SQLite's `synchronous = NORMAL` holds until a checkpoint. None of those are
equal to each other either; each row reports the configuration that system's
own docs call relaxed, with the window named in its `settings` so a reader can
discount it.

## The engine axis: `wavedb` and `wavedb-sharded`

WaveDB reports each durability twice, over two engine seams — four micro rows.
`wavedb` is the `PageStore` in the benchmark's own thread. `wavedb-sharded` is
the [RFC 0064](../rfcs/0064-pivot-owned-concurrency-PLANNED.md) shape: the
engine owned by a **disk actor** on its own thread, reached by message through
a `ShardStore` with its own cache. Same workload, same index layer, generic over
the seam (`systems::engine`); nothing above `Store` knows the difference.

**What the pair shows is the cost of the boundary, not the benefit of
parallelism**, and the reason is structural twice over. The harness issues one
operation at a time (`block_on` per op, each timed alone), so a second shard
never has a second operation to run. And the brake that keeps two operations on
one owner from interleaving keys on the owner — a collection's Pivot — while
this workload is one collection, so it would still be *one owner* even under a
concurrent client. Measuring the concurrency the shards exist for needs a
concurrent client over many collections.

One column is **not** comparable across the pair: `read_cold`. `ShardStore`
memoises on read, and the engine's per-type cache is a write cache that reads
never populate — so the sharded row carries a read cache the direct row does
not (the gap RFC 0044 names, filled as a side effect of a shard owning its
cache). A faster `read_cold` on that row is that difference, not a faster read
path. The row's own `notes` say so in the results file.

## The read phases

A micro row runs `insert`, `read_hot`, `read_cold`, `read_disk`, `update`. The
two cold ones differ in **which caches are empty**:

- `read_cold` — the engine's own caches are empty (WaveDB's records and its
  decoded pages) and the OS page cache is warm:
  a database restarted on the same machine, reusing the fs cache. At the
  small tier the data fits in the cage's RAM, so this stays close to
  `read_hot`.
- `read_disk` — the engine's caches **and** the OS page cache of its data files
  are empty, so the reads hit the disk. The system is quiesced first (WaveDB
  drained, SQLite checkpointed and closed, a server stopped), every file of
  its directory is dropped with `posix_fadvise(DONTNEED)` (no root; clean
  pages only), and it is brought back. Valkey, resident by design, reads
  memory in both.

The start that brings a system back at that boundary is outside every read
window, so it is timed apart: the row's `reopen` record (RFC 0065 §16) holds
its wall time, the cage's read and write requests, the device's bytes and the
process counters, from the moment the start begins until the system answers
reads with its data loaded — Valkey's `PING` answers `-LOADING` until the AOF
is replayed, a SQL server or MongoDB accepts a query, SQLite has read its
header. The stop and the page-cache drop are not in it. `post-benchs` shows
`reopen ms`, `reopen disk MB` and `reopen disk IO` in the micro table, so
Valkey's replay is seen beside what the others pay per read. WaveDB's
`read_disk` does not restart the store, so its record is its timed cold open
(`opens`). The shop's restart after its write phases, which does not drop the
page cache, is recorded the same way, flagged `warm` (not tabled).

Rows recorded before `read_disk` existed lack the phase and show `—`.
WaveDB rows before 2026-12-03 emptied only its record cache at both
boundaries: its decoded pages (up to `page_cache_bytes`, 64 MiB) stayed warm,
so their `read_cold` and `read_disk` read pages from RAM — `read_disk` faster
than `read_cold`, with almost no bytes from the disk.

The MongoDB seed additionally needs **unprivileged user namespaces** on the
build host: `mongod` aborts in the Nix sandbox (its tcmalloc `CHECK`s on
`/sys/devices/system/cpu/possible`, which the sandbox does not provide), so that
one fill runs inside a `bubblewrap` namespace with a synthetic `/sys`. RFC 0060
§6 has the details.

Two properties are why this is Nix and not `~/.cache`: the server package is a
derivation input, so bumping it in `flake.lock` invalidates the seed (an ad-hoc
cache would hand a PostgreSQL 18 datadir to PostgreSQL 19); and every seed
**verifies its own row count** in the builder, because a bulk loader that fails
quietly produces a green build and an empty database.

Keep the `result` symlinks as GC roots, or `nix-collect-garbage` eats the fill.
A seeded run has no insert phase — the insert benchmark *is* a fill, so it can
never be served from a seed.

This crate is **outside the cargo workspace** on purpose: it links four
competitor drivers (`rusqlite`, `postgres`, `mysql`, `mongodb`), and none of
those may reach the shipped dependency graph or `cargo deny check`. SQLite comes
from the system library pinned by `flake.lock`, never `rusqlite`'s bundled copy
— that pinning is why the suite runs under Nix.

Valkey has no driver crate: RESP2 is five reply types, so the client is
`systems/drivers/resp.rs`, hand-rolled like the workspace's own HTTP and
WebSocket halves, and pipelined — a checkout is one `MULTI … EXEC` round trip.
It is the one peer with **no cache budget**: every key is resident, the AOF is
its only copy on disk (`appendfsync always` durable, `everysec` relaxed, no RDB
snapshots, rewritten only by the row), and a restart replays the AOF, so its
`read_cold` and `read_disk` read a resident dataset. Each row says so in its
notes.

The three server drivers sit behind a `servers` feature, on by default. It
exists for `bench-gen`, which fills WaveDB and writes a TSV and needs no
database client: it is a build input of *every* seed, so without the gate each
seed rebuild would compile three drivers first. `nix build .#bench-gen` passes
`--no-default-features`.

## Reading a result

Runs are recorded to `results/<host-key>/<timestamp>-<sha>.json`, one appended
line per run in `results/index.md`. The corpus is **append-only**: a past run is
never edited to look better.

`nix run .#post-benchs -- results/rows/<lane>` appends a lane's unrecorded runs
to `results/index.md`: tables plus one SVG chart per column under
`results/charts/<lane>/<stamp>/` (relaxed left, durable right). The index ends
with a **WaveDB history** between `wavedb-history` markers, every `wavedb` row
of every lane run by run, with the lane marked on the x axis; each run of the
script rebuilds that block and `results/charts/history/` from the rows.

> **Two rows are comparable only when their host keys match.** A different
> machine is a different lane, never a trend line.

**Requests, beside bytes.** Each table has two kinds of IO column per phase,
in sequence: `KiB/<phase>` then `write IO/<phase>`, and `disk B/<phase>` then
`disk IO/<phase>`. The bytes say how much the disk moved; the IO columns say in
how many requests it moved it, which is what a disk is scarce in (an operation
costing 0.03 requests is one request carrying thirty operations). They are
requests completed per operation, to three significant digits. Each row records
them per phase as `read_ios` and `write_ios`, and where they came from as
`io_source`:

- `cgroup` (preferred): `rios` and `wios` of the row's cage in cgroup v2
  `io.stat`, for the device under the work directory. Under dm-crypt the kernel
  charges the dm device and the disk beneath it alike, so only the dm line is
  counted. The cage holds the harness, the server and the object-store
  gateway, so `wavedb/object` is counted whole.
- `diskstats`: the deltas of `/proc/diskstats` for that device, used only when
  the cage has no `io.stat`; machine-wide, so noisier.

A row recorded before these existed has neither field (the schema stays
`wavedb-bench/2`: the decoder reads absent fields as empty) and shows a dash.

**Bytes from the same source (2026-12-04).** The device's bytes come from the
same sample as the requests, so bytes and requests describe the same reads and
writes (partial-page reads and readahead included): `rbytes`/`wbytes` of
`io.stat`, or the sectors of `/proc/diskstats` x 512. Each phase records them
as `device_read_bytes` and `device_write_bytes`, beside the process counters
(`read_bytes`, `bytes_written`, `rchar` from `/proc/<pid>/io`), which stay.
`post-benchs` shows `KiB/<phase>` and `disk B/<phase>` from the device fields
when the row has an `io_source`, and from the process counters otherwise (every
row before 2026-12-04). `wavedb/object`'s gateway runs in the cage, so with a
source its `disk B` is measured; without one it stays a dash.

Five things the numbers do not mean without their context:

- **Embedded and server rows are different brackets.** A server row carries a
  connection round trip per operation that an in-process row does not. Compare
  WaveDB to SQLite, or MongoDB to PostgreSQL to MySQL to Valkey — never across.
- **The shop table's `checkout` is not a like-for-like race either.** The other
  four commit the order and its line items in one transaction, one barrier;
  WaveDB has no multi-record transaction, so it is one batch and one barrier per
  record. That gap is the data model, not tuning.
- **`payload` and `log` are separate on purpose.** `log` is preallocated
  recovery capacity (`pg_wal`, `#innodb_redo`, the WiredTiger journal): a
  configured constant, the same size at 200 000 rows and at 20. Summing them
  would make the space headline a comparison of default log settings. `amp` is
  payload only, and it still includes the **empty-system baseline** printed
  under the table — an empty PostgreSQL cluster is ~24 MB of catalogs and an
  empty MySQL ~55 MB, which at small row counts is most of the ratio.

- **The update row is not a like-for-like race.** WaveDB retains every
  superseded version; nobody else does. Read it beside the footprint. The
  `+history` control that would make it comparable is RFC 0060 phase 4.
- **The relaxed row is asymmetric on purpose.** WaveDB has no relaxed
  durability mode to offer — one op is one batch is one `fsync`, always. The
  gap in that row is the measured price of the missing group commit.
- **Small `--rows` exaggerates fixed overhead.** Superblock, page indexes
  and B+tree nodes are constant; at a few thousand rows they
  dominate the footprint ratio.

## Inspecting a kept database

`bench-row … --keep` (or `bench … --keep`) leaves the row's scratch directory
instead of removing it, and prints `kept: <dir>`. The WaveDB rows keep their
store there (`wavedb-sharded-relaxed`, `wavedb-single-…`; for the object row,
`wavedb-object-relaxed/s3`, the files the object store holds). The read-only
inspect tool of RFC 0089 reads them. Its binary is built here, on its own,
because the feature `inspection` turns on serde for the whole build:

```sh
nix develop -c cargo build --release --features inspection --bin bench-inspect
I=target/release/bench-inspect

$I --dir <scratch>/wavedb-sharded-relaxed/data manifest
$I --dir <scratch>/wavedb-sharded-relaxed/data pages --type Thing
$I --dir <scratch>/wavedb-sharded-relaxed/data page 0x1a40
```

`--dir` takes `<scratch>/wavedb-<variant>-<durability>/data`: the store is under `data/`.

The registry names every type the benchmark stores (`Thing` of the micro
workload; `User`, `Shopping` and `Product` of the shop), so slots read as
`Thing`, `Thing.recency`, … with keys dotted and records decoded. The views and
flags are in `crates/wavedb-inspect/README.md`.

The object row's database is in S3 form: serve the kept `s3/` directory with
the same gateway the row uses, then read it by prefix (`db` is a key prefix,
used verbatim, not a directory):

```sh
nix develop -c versitygw --access wavedb-bench --secret wavedb-bench-secret \
  --port 127.0.0.1:7070 posix <scratch>/wavedb-object-relaxed/s3 &

WAVEDB_S3_ACCESS_KEY=wavedb-bench WAVEDB_S3_SECRET_KEY=wavedb-bench-secret \
WAVEDB_S3_REGION=us-east-1 \
  $I --s3 s3://wavedb-bench/db --endpoint http://127.0.0.1:7070 roots
```

## Guards

Two guards, both `--force`-overridable. A missing row beats a slow row that a
future bisect blames on a commit.

**Noise.** The 1-minute load average at start must be under **half the CPUs the
run may use** — 2.00 inside the standard 4-CPU cage, 4.00 uncaged on 8 cores,
never below a floor of 2.00. It was a flat 1.00, which reads as one core's worth
of demand and refuses an ordinary desktop; the contention being guarded against
scales with the budget, so the limit does too. It stays a heuristic: `taskset`
confines the benchmark to `benchCpus`, while load average counts the whole
machine.

**Disk.** On btrfs, at least **10% of the device must be unallocated**. That is
the number that governs: while unallocated space lasts, a write that finds
existing block groups awkward just carves a fresh chunk. How full the allocated
data groups are is recorded beside it but *not* guarded — `btrfs balance` packs
the groups it keeps, so it raises that figure while restoring the headroom that
matters, and guarding on it would refuse the disk somebody had just repaired.
The state that correlated with a 22× spread on one machine was both at once:
8.5% unallocated and 96% fill.

A run from an uncommitted tree records but is permanently marked `dirty`.
