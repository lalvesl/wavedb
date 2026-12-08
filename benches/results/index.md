# Benchmark results

Append-only (RFC 0060 §7). One section per recorded run — the table it printed,
under the machine it ran on; the JSON record beside it carries the full
configuration. **Rows are comparable only within one host key**: a different
machine is a different lane, never a trend line, and every heading names its
lane for that reason.

`update` columns: WaveDB retains every superseded version and the others retain
none, so read them beside `payload` and `amp`.

The entries below the header and above the first `##` heading are older runs in
the previous one-line-per-run format. They are left exactly as they were
recorded: the format changed, the history did not.

- `2026-08-22T22-30Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-500m-btrfs-e636 · `3e171bf` **(dirty tree)** — wavedb/durable: insert 221/s, read_cold 774/s, update 140/s, 6.81× space; wavedb/relaxed: insert 1053/s, read_cold 775/s, update 327/s, 7.07× space
- `2026-08-23T02-50Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-500m-btrfs-e636 · `3e171bf` **(dirty tree)** — wavedb/durable: insert 206/s, read_cold 778/s, update 155/s, 6.57× space; wavedb/relaxed: insert 984/s, read_cold 778/s, update 326/s, 6.35× space; wavedb-sharded/durable: insert 230/s, read_cold 919/s, update 156/s, 6.58× space; wavedb-sharded/relaxed: insert 726/s, read_cold 917/s, update 296/s, 6.59× space

## `2026-10-17T09-26Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-104a · `4590276`

`micro`, `small` tier (200 000 records, 50.8 MB logical), 1 consumer, caged.
WaveDB only (`--only wavedb`); the four `shop` rows were OOM-killed in the
cage (exit 137) and recorded nothing. Rows `3b043ed6c9d2ee70`, `5c0ceeb0e5609510`.

| system | durability | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb | durable | 101.6 | 1 648.8 | 1 673.1 | 72.5 | 75.0 ms | 272.9 | 262.2 | 48 819.1 | 28.9 |
| wavedb | relaxed | 921.9 | 1 647.0 | 1 689.9 | 263.4 | 1.3 ms | 7.5 | 27.8 | 2 949.3 | 28.1 |

## `2026-10-17T16-21Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-104a · `7adaa11` **(dirty tree)**

`micro`, `small` tier (200 000 records, 50.8 MB logical), 1 consumer, caged,
every system. The tree was dirty by one storage test file, which no bench
builds. Every WaveDB row here is one store (`PageStore::open`): one data
shard writing its own files, so one storage shard (RFC 0073). `peak` is the
payload at the end of the load (`hot`), `compacted` after the row's own
compaction; `log` is preallocated recovery capacity, apart on purpose.

Embedded:

| system | durability | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB | log MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb | durable | 87.6 | 1 661.9 | 1 701.3 | 64.8 | 81.2 ms | 305.5 | 276.4 | 55 641.2 | 28.8 | 0 |
| wavedb | relaxed | 907.8 | 1 666.9 | 1 674.4 | 254.3 | 1.0 ms | 7.4 | 28.1 | 2 954.6 | 27.7 | 0 |
| sqlite | durable | 267.2 | 107 808.9 | 109 675.4 | 249.9 | 68.7 ms | 92.0 | 98.8 | 68.2 | 56.8 | 4.2 |
| sqlite | relaxed | 5 367.1 | 108 754.2 | 107 525.0 | 3 366.3 | 0.1 ms | 12.3 | 19.7 | 68.2 | 56.8 | 4.2 |

Server:

| system | durability | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB | log MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| postgres | durable | 258.5 | 21 530.6 | 20 420.8 | 269.1 | 72.1 ms | 80.8 | 81.6 | 194.6 | 190.4 | 100.7 |
| postgres | relaxed | 17 569.1 | 20 611.7 | 19 377.1 | 14 840.6 | 0.1 ms | 1.4 | 0.7 | 211.1 | 240.6 | 151.0 |
| mysql | durable | 266.0 | 13 867.4 | 11 121.1 | 245.6 | 66.8 ms | 83.4 | 125.2 | 290.0 | 280.8 | 155.2 |
| mysql | relaxed | 7 464.1 | 13 824.4 | 11 942.2 | 4 707.2 | 0.2 ms | 2.3 | 9.6 | 290.0 | 280.8 | 155.2 |
| mongodb | durable | 263.5 | 5 423.4 | 5 304.4 | 250.2 | 66.4 ms | 78.9 | 81.5 | 262.8 | 242.0 | 210.2 |
| mongodb | relaxed | 5 321.3 | 5 423.3 | 5 277.0 | 3 904.9 | 0.3 ms | 0.6 | 1.4 | 258.0 | 258.1 | 209.9 |
| valkey | durable | 392.7 | 39 365.0 | 39 500.2 | 486.2 | 48.7 ms | 80.7 | 82.0 | 113.2 | 45.4 | 0 |
| valkey | relaxed | 18 518.2 | 39 368.6 | 39 156.3 | 12 572.7 | 0.1 ms | 0.4 | 0.5 | 113.2 | 45.4 | 0 |

Rows `6f188bef81bf2229`, `868d0b03b49e9e49` (wavedb), `b7e1fe26d6b4a968`,
`988c76e18478bb4c` (sqlite), `3c22146ed4065ace`, `4b3bc88b27967abe`
(postgres), `7aa21981b1df61d4`, `db1d919c8c5fe638` (mysql),
`899ba828e288f8d7`, `cd4b7d2ceadce067` (mongodb), `8f2fd54af265036e`,
`010d54c97ac3ebde` (valkey).

## `2026-10-18T06-54Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-104a · `e63a9d0`

`micro`, `small` tier (200 000 records, 50.8 MB logical), 1 consumer, caged,
WaveDB only (`--only wavedb`), clock pinned at 2.3 GHz like the `7adaa11` run
above, so the two compare row for row. The first run with RFC 0074
(extendible hashing: a page over target splits in the round that rewrites
it) and RFC 0075 phases 1–4 (every secondary and fuzzy index a chain, the
B+tree deleted). One store, so one storage shard (RFC 0073).

| system | durability | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB | log MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb | durable | 94.3 | 1 621.8 | 1 622.1 | 71.3 | 77.7 ms | 201.6 | 240.2 | 33 393.9 | 25.5 | 0 |
| wavedb | relaxed | 1 031.1 | 1 631.2 | 1 654.7 | 302.7 | 1.0 ms | 5.4 | 23.2 | 2 303.1 | 24.8 | 0 |

Against `7adaa11`, durable: insert +7.7%, update +10.0%, **KiB written per
insert 305.5 → 201.6 (−34%)**, per update 276.4 → 240.2 (−13%), peak
55 641.2 → 33 393.9 MB (−40%), compacted 28.8 → 25.5 MB; reads −2.4%.
Relaxed: insert +13.6%, update +19.0%, KiB per insert 7.4 → 5.4, peak
2 954.6 → 2 303.1 MB. A durable insert is still one fsync, so its rate moves
far less than its bytes.

What the bytes are, from the settle-round probe (a `probe` build, which
records no row; `micro` at the `smoke` tier, durable inserts, KiB written
per round = per insert, by thousands of records): before RFC 0074 (`0a87229`)
a round grew with the database, 127.6 KiB at 0–10 k to 265.7 at 90–100 k,
the B+tree's share alone 37.5 → 158.8 and the recency chain's 21 → 57; now
it holds flat at 110–126 KiB, the secondary chain 21–25 KiB of it and the
recency chain 20–29. The fixed 32 KiB header is now about a quarter of every
round, and the largest single cost left.

Rows `a34996ed82d3e90f`, `13fdaca239500caf`.

## `2026-10-18T17-30Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-104a · `1fd1c9f`

`micro`, `small` tier (200 000 records, 50.8 MB logical), caged, WaveDB only
(`--only wavedb`), clock pinned at 2.3 GHz like the `e63a9d0` run above.
The first run with the bulk wire codec (`7ee2042`: a `Vec<u8>` and a vector of
fixed-width scalars encode and decode as one copy, not per element), the
compacting record cache (`7f03357`, RFC 0068 amendment: eviction rewrites
settled chunks that are mostly superseded copies before it drops any), and
the first `wavedb/multi` micro rows (`1fd1c9f`, RFC 0065 revision): three
consumers, each its own thread owning one data shard and one `Thing`
collection on it, row `n` consumer `n % 3`'s, every data shard writing
through one storage shard. `wavedb/single` is the row that compares across
commits; `multi` is the same dataset split by owner, so its rates are the
three threads together.

| system | durability | consumers | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB | log MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/single | durable | 1 | 110.4 | 185 914.4 | 21 413.6 | 87.2 | 76.0 ms | 202.7 | 241.3 | 33 569.4 | 25.5 | 0 |
| wavedb/single | relaxed | 1 | 1 829.5 | 21 381.9 | 23 815.3 | 817.1 | 0.6 ms | 3.8 | 12.6 | 1 420.7 | 24.6 | 0 |
| wavedb/multi | durable | 3 | 208.2 | 664 070.8 | 85 018.4 | 163.6 | 82.8 ms | 187.6 | 217.0 | 9 296.6 | — | 0 |
| wavedb/multi | relaxed | 3 | — | — | — | — | — | — | — | — | — | — |

`wavedb/multi relaxed` was OOM-killed in the cage (exit 137) and recorded
nothing. Each of its three stores opens with the default caches, a 64 MiB
page cache and a 96 MiB record cache, so the budgets alone are 480 MiB of the
cage's 500 MiB; a relaxed store also holds its unsettled span, which the
record cache cannot evict, and the shared storage thread holds each window
in RAM until it lands. The durable row survives because its unsettled span
is near zero. The `multi` rows take no compacted footprint (never seeded,
RFC 0065), so `peak` is the settled one.

Against `e63a9d0`, `wavedb/single` durable: **read_hot 1 621.8 → 185 914.4
(×115, p50 1.06 µs)**, read_cold 1 622.1 → 21 413.6 (×13), insert +17%,
update +22%; bytes written, peak and compacted footprint unchanged. Relaxed:
read_hot 1 631.2 → 21 381.9 (×13), read_cold 1 654.7 → 23 815.3 (×14),
**insert +77%, update ×2.7**, KiB per insert 5.4 → 3.8 and per update
23.2 → 12.6, peak 2 303.1 → 1 420.7 MB (−38%).

Where it comes from, from the read-path probe (a `probe` build, which records
no row; `micro` relaxed at this tier, in the cage). Before, a hot read was
605 µs. The record cache answered 0.8% of reads, because its 96 MiB were
almost all dead copies of chain segments and index nodes, rewritten whole by
every write, and eviction dropped whole chunks, records and all. Every miss
decoded a page in 1.39 ms, 1.1 ms of it WaveWire walking the page's
`Vec<u8>` records one byte at a time. The bulk codec cut the decode to
0.34 ms, of which zstd is now 0.27 ms. Exact capacities also let the 64 MiB
page cache hold 467 pages instead of 297, so its hit rate went from 58% to
90%. Compaction is what lifts the durable read_hot: each durable write
settles at once, so nearly the whole log is compactable and the records stay
in the cache. On the relaxed row the 1 s window keeps up to ~70 MB of the
96 MiB unsettled, which compaction cannot touch (RFC 0068 amendment), so its
read_hot is the page path, level with read_cold. The relaxed write gain is
the codec on the settle side (every rewritten page encodes its records). A
faster insert also likely carries more records per 1 s window, so each
round's segment rewrites spread over more of them; that is plausible but not
measured.

`multi` durable against `single` durable: insert ×1.89 and update ×1.88 on
three threads, each fsync-bound on its own batches; read_hot ×3.6 and
read_cold ×4.0, more than the thread count, since each store's caches hold a
third of the dataset. Bytes written per insert are close (187.6 against
202.7 KiB), yet the end-of-load footprint is 9.3 GB against 33.6 GB. That gap
is not yet explained.

Rows `20bdf2d53b48a0c3`, `1c569a761bf08be3`, `94408997a9d9ae54`.

## `2026-10-18T20-29Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-104a · `da2ce57`

`shop`, `small` tier (200 000 users preloaded, each a tenant with their orders
and line items), caged, every system, clock pinned at 2.3 GHz. Each row
preloads, untimed, then times 100 signups, 200 checkouts, 10 000 profile
reads, 1 000 order pages and 1 000 order details. `peak` is the footprint at
the end of the load, `compacted` after the row's own compaction.

| system | durability | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | checkout p99 | peak MB | compacted MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb | durable | — | — | — | — | — | — | — | — |
| wavedb | relaxed | — | — | — | — | — | — | — | — |
| wavedb/multi | durable | — | — | — | — | — | — | — | — |
| wavedb/multi | relaxed | — | — | — | — | — | — | — | — |
| sqlite | durable | 564.9 | 565.5 | 148 591.3 | 21 241.4 | 22 144.2 | 2.3 ms | 46.7 | 44.1 |
| sqlite | relaxed | 1 317.3 | 9 816.3 | 147 368.4 | 24 120.8 | 21 738.3 | 0.2 ms | 46.7 | 44.1 |
| postgres | durable | 520.1 | 488.8 | 20 351.2 | 5 314.3 | 4 054.2 | 3.2 ms | 373.1 | 355.1 |
| postgres | relaxed | 7 794.9 | 3 843.1 | 20 850.4 | 5 322.2 | 4 010.9 | 0.5 ms | 373.1 | 355.1 |
| mysql | durable | 228.8 | 163.8 | 13 852.4 | 3 583.9 | 2 180.7 | 59.2 ms | 359.0 | 345.6 |
| mysql | relaxed | 8 854.3 | 2 528.9 | 13 459.3 | 2 270.2 | 2 249.2 | 0.6 ms | 359.0 | 345.6 |
| mongodb | durable | 194.5 | 141.0 | 4 423.7 | 1 293.7 | 429.5 | 66.7 ms | 337.2 | 337.3 |
| mongodb | relaxed | 1 606.1 | 464.3 | 4 336.7 | 1 308.8 | 564.5 | 2.8 ms | 337.1 | 337.3 |
| valkey | durable | 579.2 | 544.1 | 33 855.5 | 12 615.6 | 10 280.9 | 2.2 ms | 177.6 | 97.8 |
| valkey | relaxed | 23 628.4 | 11 342.8 | 33 978.2 | 12 586.4 | 10 224.5 | 0.2 ms | 177.6 | 97.8 |

All four WaveDB rows were OOM-killed in the cage (exit 137), 12–16 s in,
still in the untimed preload, durable and relaxed alike. They recorded
nothing, as in the `4590276` run. A heaptrack profile of the
`wavedb/single relaxed` row run outside the cage puts the heap peak at
788.8 MB, in the preload's last `drain()`:

- 474 MB in one settle round's plan:
  - every page the round touches decoded at once (`plan::staged_page`,
    222 MB);
  - their images (64 MB);
  - the rest of the round.
- 230 MB in the record cache, which the fill evicts to 192 MiB.
- 84.5 MB in the assembled window.

`drain()` steps the settle with an unbounded round (`usize::MAX` ids), so a
round is everything unsettled, up to the fill's 64 MiB. A plan holds every
page it stages until it has applied the whole round, because each image must
bind one dictionary state and splits are decided last. A round's memory is
therefore the number of distinct pages it touches. A node's 4 096-id bound
does not cap it either, since 4 096 ids spread over a nesting shape can
touch as many pages.

Rows `881aa4504b0ab49a`, `80a3b4fbaa2a71be`, `b2038921c693c8f0`,
`bbcfb8007bf8d0a0`, `fc50563a10570306`, `e298462eaa825aea`,
`5bd33ad5241e1e27`, `4fe8309ca0fa7af7`, `17654b00eb0c4610`,
`a2b3d67de3091ec0`.

## `2026-10-23T19-07Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-cee3 · `5fc77d4`

`micro`, `small` tier (200 000 records, 50.8 MB logical), caged, WaveDB only,
clock pinned at 2.3 GHz. The lane key differs from the `104a` runs above. Its
hash covers CPU, cores, CPU and memory budgets, total memory, kernel,
filesystem, disk class, virtualisation and clock. The code computing it is
unchanged, the CPU, clock, cage and kernel (6.18.38) are the same, and the
NixOS system was reconfigured on 2026-10-19 and rebooted since. Total memory
is the likely field; this is unconfirmed. The comparison below with `1fd1c9f`
is therefore across lanes, on the same hardware.

What changed (`da2ce57`, `5fc77d4`):

- The bench drivers evict to the store's own record budget, a data shard's
  share, instead of a 96 MiB constant per consumer.
- They act only after a write: a durable write evicts, and a relaxed write
  settles and evicts on its window or once `PageStore::under_pressure()`
  says the unsettled bytes passed half the record budget (RFC 0068,
  amendment 2026-10-23).
- Before, they evicted after every operation, reads included, each time
  summing every chunk of the record cache.

| system | durability | consumers | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB | log MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/single | durable | 1 | 115.2 | 616 707.2 | 21 963.0 | 87.5 | 74.4 ms | 201.2 | 238.8 | 33 191.5 | 25.5 | 0 |
| wavedb/single | relaxed | 1 | 1 376.0 | 52 674.0 | 23 846.4 | 671.0 | 0.6 ms | 7.5 | 18.7 | 2 477.5 | 24.5 | 0 |
| wavedb/multi | durable | 3 | 208.5 | 2 102 350.8 | 101 423.8 | 165.7 | 81.0 ms | 188.1 | 215.4 | 9 405.3 | — | 0 |
| wavedb/multi | relaxed | 3 | 5 463.5 | 204 311.3 | 107 096.9 | 2 379.1 | 0.4 ms | 5.0 | 14.3 | 1 705.7 | — | 0 |

`wavedb/multi relaxed`, OOM-killed on `1fd1c9f`, now completes. Its three
stores together evicted to 288 MiB of records before the budget fix, and to
96 MiB after it.

**The per-read eviction was most of a hot read.** On `wavedb/single`
durable, read_hot went from 185 914.4 to **616 707.2/s (×3.3)**. Its wall time
per read fell from 5.38 to 1.62 µs, while the timed read stayed at ~0.9 µs.
About 3.8 µs of every read was the driver's eviction walk. The ~0.7 µs left
outside the timed window is the generator-to-consumer hand-off.
`wavedb/multi` durable reads **2 102 350.8/s** on three threads, against
664 070.8. Writes are unchanged on the durable rows: insert 110.4 → 115.2,
update 87.2 → 87.5, multi 208.2 → 208.5.

**Pressure helps relaxed reads and costs relaxed writes, as built.**

Reads: `wavedb/single` relaxed read_hot went from 21 381.9 to **52 674.0/s
(×2.5)**. Settling at half the budget leaves the other half settled,
which compaction can keep.

Writes: insert fell 1 829.5 → 1 376.0 (−25%) and update 817.1 → 671.0
(−18%). Bytes written rose, 3.8 → 7.5 KiB per insert and 12.6 → 18.7 per
update, and peak rose 1 420.7 → 2 477.5 MB. Settles are more frequent and
smaller, and each one is the driver's `drain()`, which waits for its barrier
on the consumer thread and is counted in wall time. A relaxed insert's
wall time is 727 µs against 367 µs timed. A node settles with
`settle_step` and takes the barrier on a helper (`use_barrier`), never
waiting. The relaxed driver should do the same: settle without awaiting
the barrier.

Rows `873ba15255870fa9`, `a78ee165b302c1c9`, `974caf2ecc391932`,
`d67b6af9a022d936`.

## `2026-10-31T22-14Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-cee3 · `404a19b`

`micro`, `small` tier (200 000 records, 50.8 MB logical), caged, WaveDB only,
clock pinned at 2.3 GHz, same lane as the `5fc77d4` run above. Clean tree, but
every row records `forced`: the run bypassed a bench precondition, so read it
as provisional. The first run with the RFC 0078 engine (quantized page index,
ordered lanes, folding, regrouping and merging in compaction), the bounded
drain (`778f502e`) and the shop preload fix (`404a19b`).

| system | durability | consumers | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB | log MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/single | durable | 1 | 63.7 | 328 489.8 | 105 630.9 | 98.3 | 80.2 ms | 190.3 | 185.4 | 28 525.0 | 24.5 | 0 |
| wavedb/single | relaxed | 1 | 185.8 | 464 105.0 | 231 525.0 | 503.7 | 4.0 ms | 1.4 | 15.8 | 1 050.7 | 36.7 | 0 |
| wavedb/multi | durable | 3 | 159.0 | 903 727.2 | 314 403.1 | 157.1 | 85.2 ms | 186.2 | 179.3 | 6 697.4 | — | 0 |
| wavedb/multi | relaxed | 3 | 820.8 | 1 571 846.3 | 760 263.1 | 805.6 | 4.2 ms | 1.0 | 14.3 | 915.7 | — | 0 |

Against `5fc77d4`:

- **Cold reads**: ×4.8 (single durable, 21 963.0 → 105 630.9), ×9.7 (single
  relaxed, 23 846.4 → 231 525.0), ×3.1 (multi durable) and ×7.1 (multi
  relaxed).
- **Bytes written**: per update 238.8 → 185.4 KiB (single durable, −22%) and
  215.4 → 179.3 (multi durable, −17%); per insert 201.2 → 190.3 (−5%) and
  188.1 → 186.2. Relaxed per insert 7.5 → 1.4 (single) and 5.0 → 1.0 (multi).
- **Peak footprint**: single durable 33 191.5 → 28 525.0 MB, multi durable
  9 405.3 → 6 697.4, single relaxed 2 477.5 → 1 050.7, multi relaxed
  1 705.7 → 915.7.
- **Compacted footprint**: single durable 25.5 → 24.5 MB, single relaxed
  24.5 → 36.7 MB (larger).
- **Hot reads** are mixed: single relaxed 52 674.0 → 464 105.0 and multi
  relaxed 204 311.3 → 1 571 846.3, but single durable 616 707.2 → 328 489.8
  and multi durable 2 102 350.8 → 903 727.2.
- **Insert rates fell** in all four rows: single durable 115.2 → 63.7
  (−45%), single relaxed 1 376.0 → 185.8 (−87%), multi durable 208.5 → 159.0
  (−24%), multi relaxed 5 463.5 → 820.8 (−85%). Updates: single durable
  87.5 → 98.3 (+12%), single relaxed 671.0 → 503.7 (−25%), multi durable
  165.7 → 157.1, multi relaxed 2 379.1 → 805.6 (−66%). The cause is not
  measured here; the relaxed insert drop is the first thing to profile.

The `multi` rows take no compacted footprint (never seeded, RFC 0065).

Rows `ff5ea958a153ece6`, `8d824e079bbc2c06`, `60130dccb750ffc1`,
`6706afb63db423b5`.

## `2026-11-08T03-45Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-btrfs-afab · `32f83e5` **(dirty tree)**

`micro` and `shop`, `small` tier, caged, WaveDB only, clock pinned at 2.3 GHz,
not forced. The tree was dirty only by the run's own log file, untracked in
the repository root; the code is `32f83e5`. The first run with the lane-walk
fix (`af53801d`) and RFC 0079 phases 1–4 (headers sized to their change).

The host fingerprint changed since the `404a19b` run, so this is the `-afab`
lane, not `-cee3`: same CPU, clock and cage. The comparisons below cross
the two lanes and are indicative, not a trend line.

| system | durability | consumers | insert/s | read_hot/s | read_cold/s | update/s | insert p99 | KiB written/insert | KiB written/update | peak MB | compacted MB | log MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/single | durable | 1 | 129.0 | 354 807.5 | 141 817.3 | 142.4 | 70.6 ms | 159.1 | 163.6 | 20 721.2 | 33.1 | 0 |
| wavedb/single | relaxed | 1 | 11 609.1 | 551 705.1 | 223 936.8 | 2 654.4 | 0.2 ms | 0.1 | 3.0 | 174.1 | 17.9 | 0 |
| wavedb/multi | durable | 3 | 232.3 | 1 215 736.7 | 428 672.8 | 217.3 | 81.8 ms | 156.7 | 155.5 | 9 979.6 | — | 0 |
| wavedb/multi | relaxed | 3 | 41 078.0 | 1 865 164.2 | 715 342.9 | 8 473.3 | 0.1 ms | 0.1 | 1.4 | 87.0 | — | 0 |

Against `404a19b`:

- **Bytes written, durable** (RFC 0079): per insert 190.3 → 159.1 KiB
  (single, −16%) and 186.2 → 156.7 (multi, −16%); per update 185.4 → 163.6
  (−12%) and 179.3 → 155.5 (−13%). About 30 KiB a durable round, the 32 KiB
  header become one block plus its share of restating headers.
- **Bytes written, relaxed**: per insert 1.4 → 0.1 KiB (single) and 1.0 →
  0.1 (multi); per update 15.8 → 3.0 and 14.3 → 1.4.
- **Insert rates**: single durable 63.7 → 129.0 (×2.0), multi durable
  159.0 → 232.3 (+46%), single relaxed 185.8 → 11 609.1 (×62), multi
  relaxed 820.8 → 41 078.0 (×50). The relaxed regression of the `404a19b`
  run is gone: it was the lane walk (`af53801d`).
- **Updates**: single durable 98.3 → 142.4 (+45%), multi durable 157.1 →
  217.3 (+38%), single relaxed 503.7 → 2 654.4 (×5.3), multi relaxed
  805.6 → 8 473.3 (×10.5).
- **Reads**: cold +34% (single durable), −3% (single relaxed), +36% (multi
  durable), −6% (multi relaxed); hot +8%, +19%, +35%, +19%.
- **Peak footprint**: single durable 28 525.0 → 20 721.2 MB, multi durable
  6 697.4 → 9 979.6 (larger), single relaxed 1 050.7 → 174.1, multi relaxed
  915.7 → 87.0. Compacted: single durable 24.5 → 33.1 MB (larger), single
  relaxed 36.7 → 17.9.

The first WaveDB `shop` rows recorded: every earlier attempt was OOM-killed
in the preload (the `da2ce57` run). The other systems' rows are in that run,
on the `-104a` lane.

| system | durability | consumers | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | checkout p99 | peak MB | compacted MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/single | durable | 1 | 214.6 | 116.1 | 528 723.9 | 14 783.5 | 3 325.1 | 15.9 ms | 98.6 | — |
| wavedb/single | relaxed | 1 | 101 442.0 | 1 184.1 | 529 378.2 | 14 851.7 | 3 428.2 | 2.0 ms | 75.9 | — |
| wavedb/multi | durable | 3 | 193.8 | 119.4 | 1 219 419.4 | 46 278.6 | 9 021.0 | 102.7 ms | 114.8 | — |
| wavedb/multi | relaxed | 3 | 140 882.0 | 4 028.9 | 1 765 117.9 | 27 481.4 | 9 234.4 | 1.9 ms | 77.7 | — |

The `multi` micro rows take no compacted footprint (never seeded, RFC 0065);
no `shop` row recorded one.

Rows `3b16318e0152eaf1`, `43a1243fb8608f11`, `d68c7324f15ef342`,
`9efa278f0718f566`, `46b4c0986de612b1`, `913c247891b70d51`,
`5ede10e2c99d02e4`, `b070b078a2aa2638`.

## `2026-11-13` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-9485 · `60d8d88` and `54a7aad`

The first run on the dedicated SATA disk (KINGSTON SA400S37240G, LUKS2 4096
sectors, XFS; the host key names it, so this is the `-9485` lane, not
comparable with the earlier btrfs lanes). `micro` and `shop`, `small` tier,
caged (500 MB), clock pinned at 2.3 GHz, not forced. Two code states, one
disk, one night:

- **`60d8d88`**, before RFC 0081: every system, 29 rows (the baseline for
  the new lane). Postgres, MySQL and Valkey failed their first pass, a Unix
  socket path over 107 characters under the long mount path; they were run
  again through a short symlink to the same mount (same lane key).
- **`54a7aad`**, RFC 0081 phases 0, 2–6 (sub-header in bits, clip by
  coverage, packs, spans as entries, merge consolidation, Own writes no
  roots block): WaveDB only, 8 rows. Phase 9 (no dictionaries) is not in
  it.

Two rows are missing, both killed by the cage's memory bound (exit 137,
SIGKILL under the 500 MB `memory.max`): `wavedb/object durable micro` on
both code states (the baseline's left an orphan `bwrap` for 2 h 22 until it
was killed by pid), and **`wavedb/single durable micro` on `54a7aad` only**,
which fits on `60d8d88`. That one is a lead for RFC 0081, not yet explained:
the probe build is the way to see what the row holds in RAM.

Peak MB is the largest footprint the row recorded (`hot` or `settled`),
compacted MB the one at the compacted point; `—` where the code did not
record one (multi and shop on `60d8d88`, RFC 0081 phase 0).

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | update/s | KiB/insert | KiB/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | 7b91f024 | 344.1 | 5333.1 | 5275.8 | 533.4 | 4.5 | 821.3 | 270 | 239.5 |
| mongodb/- | relaxed | — | 857262be | 5198.2 | 5310.7 | 5243.7 | 3815.3 | 0.5 | 2.6 | 264 | 257.5 |
| mysql/- | durable | — | ddc2d881 | 510.5 | 14102 | 9950.7 | 467.5 | 10.3 | 40.8 | 290 | 280.8 |
| mysql/- | relaxed | — | 9ba47903 | 7890.8 | 14026.8 | 10321.9 | 5482.4 | 2 | 7 | 290 | 280.8 |
| postgres/- | durable | — | f507b0c3 | 772.8 | 21730.6 | 19519.9 | 774 | 895.5 | 905.2 | 221 | 208.3 |
| postgres/- | relaxed | — | 7ae0797a | 17762.7 | 21050.8 | 19991.5 | 14911 | 1.6 | 0.7 | 283 | 243.9 |
| sqlite/- | durable | — | 871e20d5 | 764.4 | 109077.8 | 108202.3 | 768.1 | 15.3 | 20.8 | 68 | 56.8 |
| sqlite/- | relaxed | — | 7cfbbd85 | 12554.3 | 109523.1 | 111634.6 | 9175.1 | 11.3 | 16.8 | 68 | 56.8 |
| valkey/- | durable | — | eca5ee46 | 424.6 | 38166.1 | 38834.1 | 375.5 | 4.4 | 4.5 | 241 | 45.4 |
| valkey/- | relaxed | — | 04ad5dd1 | 20747.7 | 35489.6 | 38484.7 | 13444.8 | 0.4 | 0.5 | 223 | 45.4 |
| wavedb/multi | durable | `54a7aad` | e86e0b5d | 373.4 | 529493.5 | 106004 | 313.1 | 12.8 | 21.3 | 3713 | 40.3 |
| wavedb/multi | durable | `60d8d88` | 0de03365 | 267.3 | 970029.9 | 284883.8 | 271.3 | 79 | 83.7 | 9771 | — |
| wavedb/multi | relaxed | `54a7aad` | 9019e69e | 38225 | 1962234.3 | 720505.2 | 8599.1 | 0.1 | 1.6 | 95 | 19.1 |
| wavedb/multi | relaxed | `60d8d88` | 504d0b27 | 34066.8 | 1852694.3 | 740987.5 | 7855.4 | 0.1 | 1.8 | 110 | — |
| wavedb/object | relaxed | `54a7aad` | 75a687f6 | 8792.8 | 543241.9 | 217535.3 | 984 | 0.1 | 4.4 | 245 | 24.4 |
| wavedb/object | relaxed | `60d8d88` | ea99b6ec | 8980.1 | 541981.4 | 215501.9 | 1097.4 | 0.1 | 4.3 | 241 | 18 |
| wavedb/single | durable | `60d8d88` | 5f38023a | 111.6 | 325657.3 | 104333.8 | 116.2 | 80.5 | 85.3 | 20858 | 36.3 |
| wavedb/single | relaxed | `54a7aad` | 2d827785 | 9741.7 | 561007.9 | 223037.3 | 2289.5 | 0.1 | 3.9 | 220 | 21.1 |
| wavedb/single | relaxed | `60d8d88` | ef31117e | 11706.8 | 551954.7 | 223555.8 | 2606.8 | 0.1 | 3.6 | 203 | 17.7 |

Against `60d8d88`, durable (WaveDB multi, the only durable pair with both
rows): insert 267.3 → 373.4 /s (+40%), update 271.3 → 313.1 /s (+15%), KiB
written per insert 79 → 12.8 and per update 83.7 → 21.3, peak footprint
9 771 → 3 713 MB. Relaxed is within noise (single insert 11 707 → 9 742 /s,
multi 34 067 → 38 225 /s): the target of RFC 0081 is the durable round.

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | f3c1c7fc | 452.8 | 359.5 | 4183.9 | 1226.7 | 555.1 | 4.9 | 337 | 337.2 |
| mongodb/- | relaxed | — | 681b2078 | 2869.1 | 513.7 | 4225.9 | 1300.7 | 644.7 | 0.7 | 337 | 337.3 |
| mysql/- | durable | — | 5b05e737 | 745.7 | 402.5 | 13114.8 | 2915.6 | 1858 | 88.9 | 359 | 345.8 |
| mysql/- | relaxed | — | 092773e5 | 9048.3 | 2484 | 13465.3 | 3039.2 | 1767.2 | 1.1 | 359 | 345.8 |
| postgres/- | durable | — | 7d89d0c2 | 681.9 | 684.5 | 21875.5 | 5300.3 | 4370.9 | 1024.4 | 418 | 358.4 |
| postgres/- | relaxed | — | 9e8d0158 | 9005.9 | 3925.9 | 21195.1 | 5039.6 | 4252.8 | 0.4 | 418 | 358.5 |
| sqlite/- | durable | — | 6264ccf8 | 161.3 | 239.3 | 141813.6 | 23750.4 | 22038.7 | 25.9 | 47 | 44.1 |
| sqlite/- | relaxed | — | 6fc8cc21 | 1064.1 | 15816.7 | 144830.7 | 23863.9 | 21417.9 | 21.9 | 47 | 44.1 |
| valkey/- | durable | — | b642aa89 | 421.3 | 426.1 | 33937.8 | 12560 | 10181.9 | 4.8 | 178 | 97.8 |
| valkey/- | relaxed | — | 34fcf3e4 | 26863.3 | 13330.3 | 33673.8 | 12598.9 | 10210.4 | 0 | 178 | 97.8 |
| wavedb/multi | durable | `54a7aad` | 81be1baa | 281.5 | 247 | 1536946.8 | 45159.6 | 8860.7 | 41.2 | 82 | 89.5 |
| wavedb/multi | durable | `60d8d88` | 775f2686 | 237.2 | 187.5 | 1796210.2 | 49175.2 | 9363.7 | 116.9 | 112 | — |
| wavedb/multi | relaxed | `54a7aad` | 6df41395 | 59230.8 | 9219.1 | 1472065.7 | 26719.1 | 9122.1 | 9.8 | 67 | 73.7 |
| wavedb/multi | relaxed | `60d8d88` | 8db90b82 | 140733.9 | 3194.4 | 1838865.7 | 26929.7 | 9204.6 | 24.9 | 81 | — |
| wavedb/single | durable | `54a7aad` | 27608490 | 189.2 | 102.1 | 456327.6 | 13739 | 3169 | 32.7 | 68 | 71.9 |
| wavedb/single | durable | `60d8d88` | 6352cea3 | 149.9 | 104.4 | 506868.5 | 14288.2 | 3312.2 | 90.4 | 97 | — |
| wavedb/single | relaxed | `54a7aad` | ba5951f2 | 156040.6 | 2992.6 | 461293.2 | 16114.1 | 3362.4 | 21 | 65 | 68.3 |
| wavedb/single | relaxed | `60d8d88` | 5489cbd7 | 102543.4 | 1160.2 | 465410.9 | 14960.1 | 3396.5 | 21.1 | 76 | — |

Against `60d8d88`, durable checkout: single 104.4 → 102.1 /s (equal), multi
187.5 → 247.0 /s (+32%); KiB written per checkout 90.4 → 32.7 (single) and
116.9 → 41.2 (multi). Reads move by up to ~15% either way (WaveDB multi profile 1.80 M → 1.54 M
/s, order page 49 175 → 45 160 /s); the run is one pass, so that is
indicative, not a trend.

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-9485/`.

## `2026-11-25T16-39Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-a818 · `a5aeb8d`

`micro`, `small` tier (200 000 records), caged, WaveDB only (`--only wavedb`). Code: the leaf word
as the start key's first 64 bits (RFC 0082 §11), pipelines, no per-type compress, RFC 0086's
wire (length-only lists, a map in two columns). Disk: the SATA lane (the host key changed from
`-66e8` to `-a818`, so `cmp` ran across lanes; the disk is the same).

| system | durability | insert/s | read_hot/s | read_cold/s | update/s | hot MB | compacted MB | row |
|---|---|---:|---:|---:|---:|---:|---:|---|
| wavedb/single | durable | 286.7 | 160 695 | 50 854 | 250.2 | 2 229 | 86.0 | d30a5063 |
| wavedb/single | relaxed | 10 967.7 | 552 797 | 231 129 | 2 850.9 | 164 | 29.8 | 298b582c |
| wavedb/multi | durable | 617.3 | 468 611 | 174 230 | 333.7 | 2 653 | 85.4 | 383e7d75 |
| wavedb/multi | relaxed | 43 466.0 | 1 947 913 | 765 136 | 10 245.9 | 74 | 17.2 | 69d10f08 |
| wavedb/object | durable | 252.9 | 159 615 | 49 882 | 101.2 | 2 392 | 85.3 | 040d5e84 |
| wavedb/object | relaxed | 12 859.0 | 535 173 | 220 407 | 1 221.5 | 166 | 26.8 | b52999ec |

Against `3a395f6` (RFC 0082 before §11), same disk: `read_cold` +11% (multi durable), +7% (single relaxed),
+5% (object relaxed), +3% elsewhere; `read_hot` within ±3% except single durable (0.90, one pass);
`update` single durable 224 → 250 /s (+12%), multi relaxed +15%, object durable −11%; KiB written
equal within 8%. Against `ee0fedc` (flat index): `read_cold` +15% (multi durable), +12% (multi relaxed),
`update` multi durable +51%, single durable 41.8 → 250 /s; `read_cold` single relaxed −6%, object
relaxed −5%; `read_hot` −2 to −7%. One pass per row: indicative, not a trend.

Rows: `benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-a818/`.

## `2026-11-26T04-38Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-adata-legend-850-lite-crypt512-btrfs-3b94 · `0b3d284`

`micro` and `shop`, tagged `smoke` tier via `--tier smoke` on `nix run .#bench`
(which kept `--rows 200000`, so `micro` still measured 200 000 records / 50.8 MB
logical, and `shop` 20 000 preloaded users), caged (500 MB, 4 CPUs), clock
pinned at 2.3 GHz, `forced` (`--force`), clean tree, every system (30 rows).
Executed under `/home/lalvesl/bench` on the NVMe system disk (`ADATA LEGEND 850 LITE`,
LUKS2 512, btrfs — the `-3b94` lane, not comparable with the `-9485`/`-a818` SATA lanes).
Peer versions: SQLite `3.53.3`, PostgreSQL `18.6`, MySQL `8.4.11`, MongoDB `8.2.12`, Valkey `9.1.2`.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | update/s | KiB/insert | KiB/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | ff5f447b | 330.9 | 5510 | 5504.4 | 226.9 | 78 | 224 | 263 | 239.9 |
| mongodb/- | relaxed | — | 619dc9d1 | 5367.7 | 5543.7 | 5520.5 | 2591.6 | 0.7 | 6.2 | 258 | 257.9 |
| mysql/- | durable | — | bdbe00fd | 317.1 | 14031.5 | 11236.3 | 295.2 | 87.2 | 128.7 | 290 | 280.8 |
| mysql/- | relaxed | — | 62aa32e3 | 7512.5 | 14037.6 | 11644.5 | 4221.3 | 2.3 | 9.4 | 290 | 280.8 |
| postgres/- | durable | — | 9993539e | 362.2 | 22911.2 | 21579.7 | 402 | 329.9 | 332.5 | 228 | 223.9 |
| postgres/- | relaxed | — | 15d05c05 | 14715.4 | 21428.3 | 20020.8 | 15160 | 1.8 | 0.7 | 211 | 240.6 |
| sqlite/- | durable | — | d087527c | 351 | 109832.6 | 110403.5 | 351.8 | 92.4 | 98.1 | 68 | 56.8 |
| sqlite/- | relaxed | — | 71cb82f9 | 12180.1 | 110621.1 | 111736.7 | 6663.9 | 12.5 | 20.1 | 68 | 56.8 |
| valkey/- | durable | — | 3e1445da | 363.2 | 44096.1 | 43685.3 | 403.9 | 79.5 | 80 | 113 | 45.4 |
| valkey/- | relaxed | — | 55caf8c2 | 19693.6 | 43384 | 43169.2 | 13230.7 | 0.4 | 0.5 | 113 | 45.4 |
| wavedb/multi | durable | `0b3d284` | f5c3068d | 472.9 | 436080 | 171170.2 | 421 | 59.5 | 73.6 | 2610 | 87.2 |
| wavedb/multi | relaxed | `0b3d284` | 1deb9737 | 41021 | 1990788.5 | 784783.8 | 10563.4 | 0.1 | 1.6 | 95 | 17.1 |
| wavedb/object | durable | `0b3d284` | 4a9e84cd | 232.8 | 163464.3 | 47998.5 | 110 | 83.7 | 96.6 | 2389 | 83.8 |
| wavedb/object | relaxed | `0b3d284` | ec180844 | 12875.7 | 556620.4 | 224482.9 | 1200.5 | 0.1 | 3.1 | 180 | 30.9 |
| wavedb/single | durable | `0b3d284` | 80d35667 | 275.7 | 176963.4 | 49400.4 | 273 | 83.6 | 96.3 | 2232 | 85 |
| wavedb/single | relaxed | `0b3d284` | 010e8b45 | 10126.9 | 512481.8 | 235056.6 | 3096.8 | 0.1 | 2.9 | 168 | 21.3 |

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | bf197a1c | 218.9 | 262.7 | 4420.4 | 1221.6 | 649.8 | 88.3 | 337 | 337.2 |
| mongodb/- | relaxed | — | e0f60a32 | 2389.9 | 497.3 | 4498.8 | 1275.2 | 628.8 | 2.5 | 337 | 337.3 |
| mysql/- | durable | — | 4e492eec | 256.4 | 188.2 | 13674.8 | 3447.9 | 1906.6 | 111.9 | 359 | 345.8 |
| mysql/- | relaxed | — | 6e9812d5 | 9733.5 | 2547 | 13399.3 | 3542.6 | 1910.8 | 1.1 | 359 | 345.8 |
| postgres/- | durable | — | 23705ba5 | 478.5 | 425 | 22983.7 | 5408.4 | 4296.1 | 338.1 | 373 | 355.1 |
| postgres/- | relaxed | — | 8a5ebfbd | 8601.1 | 4120.1 | 22984.2 | 5477.6 | 4273.7 | 0.4 | 373 | 355.1 |
| sqlite/- | durable | — | fe589c64 | 43.5 | 316.9 | 144214.7 | 24036.9 | 21600.1 | 95.9 | 47 | 44.1 |
| sqlite/- | relaxed | — | 73f2ebca | 3145.3 | 9804.4 | 141681.2 | 24001.4 | 21751.6 | 24.7 | 47 | 44.1 |
| valkey/- | durable | — | 6ccd59cb | 555.6 | 531.6 | 37247.3 | 13361.8 | 10767.1 | 84.8 | 178 | 97.8 |
| valkey/- | relaxed | — | 279d28cb | 24495 | 12064.6 | 37710.2 | 13442 | 11144.5 | 0.8 | 178 | 97.8 |
| wavedb/multi | durable | `0b3d284` | e4cca44f | 814.8 | 474.2 | 1539709.7 | 48102.7 | 10688.4 | 78.4 | 63 | 69.9 |
| wavedb/multi | relaxed | `0b3d284` | ce146e26 | 161645.7 | 6098.2 | 1558278.5 | 30475.6 | 10691.2 | 9.9 | 62 | 68 |
| wavedb/single | durable | `0b3d284` | 641d848f | 272 | 140.4 | 465885.1 | 16107.8 | 3898.8 | 85.5 | 62 | 67.1 |
| wavedb/single | relaxed | `0b3d284` | cf5df96b | 176215.8 | 3191.2 | 465008.7 | 18253.4 | 3877.9 | 9.3 | 61 | 66.7 |

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-adata-legend-850-lite-crypt512-btrfs-3b94/`.

## `2026-11-26T07-01Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-adata-legend-850-lite-crypt512-btrfs-3b94 · `0b3d284` **(dirty tree)**

`micro` and `shop`, `small` tier (200 000 records / 50.8 MB logical in `micro`,
20 000 preloaded users in `shop`), caged (500 MB, 4 CPUs), clock pinned at
2.3 GHz, `forced` (`--force`), every system (30 rows). The tree was dirty only
by the untracked JSON rows written by the `2026-11-26T04-38Z` pass just before
it; the code is `0b3d284`. Same `-3b94` NVMe lane and peer versions as above.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | update/s | KiB/insert | KiB/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | 9cc14e7b | 310.8 | 5544.3 | 5530.9 | 250.9 | 78 | 222.7 | 263 | 239.9 |
| mongodb/- | relaxed | — | 2967e316 | 5368.5 | 5618.8 | 5491.7 | 2319.8 | 0.7 | 4.2 | 258 | 258.2 |
| mysql/- | durable | — | 1a2b7ff9 | 362.7 | 14005.2 | 11247.3 | 332.9 | 86.8 | 127.4 | 290 | 280.8 |
| mysql/- | relaxed | — | 2d61250b | 7025.6 | 14004.5 | 11701 | 3753 | 2.3 | 9.9 | 290 | 280.8 |
| postgres/- | durable | — | e1f04552 | 353.8 | 22882.8 | 21488.5 | 355.6 | 330.3 | 331.4 | 212 | 240.7 |
| postgres/- | relaxed | — | bd1495ed | 12503.4 | 21214.6 | 20288.2 | 15349.5 | 1.8 | 0.7 | 211 | 240.6 |
| sqlite/- | durable | — | ae33cce3 | 361 | 110268.9 | 110254.5 | 372 | 92.2 | 98.1 | 68 | 56.8 |
| sqlite/- | relaxed | — | 42bd8600 | 7668.3 | 110094.5 | 109281.5 | 6146 | 12.4 | 19.9 | 68 | 56.8 |
| valkey/- | durable | — | ef918c2a | 377.9 | 43412 | 43814.6 | 384.9 | 79.5 | 80.6 | 113 | 45.4 |
| valkey/- | relaxed | — | 99a9af57 | 19494.9 | 43573.1 | 43171 | 13296.9 | 0.4 | 0.5 | 113 | 45.4 |
| wavedb/multi | durable | `0b3d284` | 94736859 | 489.3 | 461545.5 | 179609.1 | 427.9 | 59.6 | 76.8 | 2758 | 84.9 |
| wavedb/multi | relaxed | `0b3d284` | 34f38de5 | 41325.3 | 1946588.1 | 781812.7 | 9695.9 | 0.1 | 1.7 | 99 | 17.3 |
| wavedb/object | durable | `0b3d284` | 1af7f462 | 242 | 170519.8 | 48015.5 | 112.4 | 84 | 96.3 | 2420 | 83.9 |
| wavedb/object | relaxed | `0b3d284` | 34212ad2 | 10590.6 | 547085.4 | 232027.7 | 932.1 | 0.1 | 3.3 | 183 | 36 |
| wavedb/single | durable | `0b3d284` | dc73fb77 | 286.6 | 168771.9 | 49978 | 251.5 | 83.2 | 97.6 | 2297 | 84.9 |
| wavedb/single | relaxed | `0b3d284` | 03d2c75c | 9742.6 | 553161.9 | 242027.9 | 3067.1 | 0.1 | 3 | 172 | 22.1 |

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | 8af0d0ac | 184.5 | 91.6 | 4499.6 | 1377 | 634 | 88.7 | 337 | 337.3 |
| mongodb/- | relaxed | — | 0e933b09 | 2824.1 | 483.8 | 4293.6 | 1388.8 | 637.3 | 14 | 337 | 337.1 |
| mysql/- | durable | — | a4307eff | 236 | 205 | 13791 | 3253.2 | 1963.2 | 117.2 | 359 | 345.8 |
| mysql/- | relaxed | — | aa2182c6 | 8773.5 | 2557.9 | 13434.6 | 3350.9 | 1956.6 | 1.1 | 359 | 345.8 |
| postgres/- | durable | — | 9c7499b1 | 487.6 | 431.5 | 22049.1 | 5211.7 | 4087.4 | 337.8 | 373 | 355.1 |
| postgres/- | relaxed | — | 6d9b8033 | 9600.3 | 4089.6 | 23142.9 | 5381.5 | 4312.5 | 0.4 | 373 | 355.1 |
| sqlite/- | durable | — | 16d8bc83 | 474.3 | 480.2 | 149248.2 | 24167.8 | 22000.4 | 101.2 | 47 | 44.1 |
| sqlite/- | relaxed | — | 1b3725b2 | 2982.4 | 9634.3 | 144699 | 23771 | 21474.4 | 24.6 | 47 | 44.1 |
| valkey/- | durable | — | d89e5499 | 547.4 | 509.8 | 37675 | 13315.3 | 11103.1 | 68.8 | 178 | 97.8 |
| valkey/- | relaxed | — | c739cf04 | 24374.8 | 11071.3 | 37443.3 | 13480.7 | 10806.1 | 0.8 | 178 | 97.8 |
| wavedb/multi | durable | `0b3d284` | 207fc756 | 842.7 | 501.3 | 1570986.5 | 46851.1 | 10615.6 | 73 | 63 | 68.9 |
| wavedb/multi | relaxed | `0b3d284` | 8fd6629b | 161333 | 5640.3 | 1559198.6 | 30688.5 | 10660.2 | 10.4 | 62 | 67.9 |
| wavedb/single | durable | `0b3d284` | 7e5b3d98 | 491.4 | 204.4 | 465845 | 16098.2 | 3865.6 | 92.2 | 62 | 67.1 |
| wavedb/single | relaxed | `0b3d284` | f7c6da3a | 171707.7 | 3145.3 | 435277.8 | 18318.1 | 3861.9 | 9.6 | 61 | 73.7 |

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-adata-legend-850-lite-crypt512-btrfs-3b94/`.

## `2026-11-26T16-42Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-f947 · `0b3d284` **(dirty tree)**

`micro` and `shop`, `smoke` tier (every row records 200 000 live records /
50.8 MB logical), caged (500 MB, 4 CPUs), clock pinned at 2.3 GHz, `forced`,
dirty tree, every system (28 rows). On the dedicated SATA disk (KINGSTON
SA400S3, LUKS2 4096, XFS), the `-f947` lane. The `postgres durable` and
`postgres relaxed` `shop` rows are missing: no record was written.
Peer versions: SQLite `3.53.3`, PostgreSQL `18.6`, MySQL `8.4.11`, MongoDB
`8.2.12`, Valkey `9.1.2`.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | update/s | KiB/insert | KiB/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | 8319670c | 616.3 | 5478.6 | 5445 | 353.5 | 4.5 | 846.8 | 266 | 240.3 |
| mongodb/- | relaxed | — | 1040a83f | 5439 | 5504.2 | 5557.8 | 2341.6 | 0.5 | 10.3 | 264 | 258.5 |
| mysql/- | durable | — | 4d9ececf | 687.7 | 14238.9 | 11041.6 | 565.3 | 10.3 | 39.8 | 290 | 280.8 |
| mysql/- | relaxed | — | b2ee7a89 | 8305.5 | 14092 | 11081.4 | 5432.6 | 2 | 7.8 | 290 | 280.8 |
| postgres/- | durable | — | cc852642 | 760.5 | 22768.9 | 21470.5 | 755.8 | 895.7 | 912.9 | 230 | 208.3 |
| postgres/- | relaxed | — | 4b8a2e8f | 11799.2 | 22312.2 | 20999.3 | 15592.2 | 1.9 | 0.7 | 283 | 243.9 |
| sqlite/- | durable | — | d76b982f | 762.2 | 110576.7 | 111340 | 750 | 15.3 | 20.8 | 68 | 56.8 |
| sqlite/- | relaxed | — | cbc1e72b | 11522.2 | 110327.1 | 111211.4 | 7756.9 | 11.3 | 16.8 | 68 | 56.8 |
| valkey/- | durable | — | 35545653 | 423 | 43567.1 | 43706.9 | 410.6 | 4.4 | 4.5 | 223 | 45.4 |
| valkey/- | relaxed | — | 35f8c9ea | 22283.6 | 44409.8 | 43437.7 | 14485.3 | 0.4 | 0.5 | 223 | 45.4 |
| wavedb/multi | durable | `0b3d284` | 86763b37 | 554.2 | 486787.8 | 166337.3 | 309 | 7.7 | 23 | 2759 | 84.7 |
| wavedb/multi | relaxed | `0b3d284` | 609f81ed | 43522.9 | 1990217.3 | 792476.7 | 10535.9 | 0.1 | 1.5 | 92 | 16 |
| wavedb/object | durable | `0b3d284` | 1ec8e454 | 232.8 | 150045.6 | 42840.3 | 109.9 | 7 | 18.3 | 2360 | 85.5 |
| wavedb/object | relaxed | `0b3d284` | 6be58fb5 | 12687.5 | 554833.8 | 226362.2 | 1264.9 | 0.1 | 2.9 | 173 | 24.5 |
| wavedb/single | durable | `0b3d284` | 12919510 | 291.8 | 173883.6 | 51058 | 234.1 | 6.4 | 19.7 | 2321 | 83.8 |
| wavedb/single | relaxed | `0b3d284` | 9dfc7263 | 11014.7 | 582520.1 | 232984.5 | 2864.6 | 0.1 | 3.2 | 186 | 30.7 |

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | 0ce3e936 | 173.1 | 143.4 | 4356.5 | 1312.1 | 565.6 | 12.2 | 337 | 337.4 |
| mongodb/- | relaxed | — | 15956971 | 2662.9 | 508.7 | 4358.2 | 1387.5 | 637 | 8.8 | 337 | 337.3 |
| mysql/- | durable | — | a63fc331 | 747.9 | 504.8 | 13771.2 | 3158.2 | 1984.2 | 18.6 | 359 | 345.8 |
| mysql/- | relaxed | — | e3c00723 | 8565.6 | 2621 | 13467.6 | 3064.2 | 1777.2 | 1.1 | 359 | 345.8 |
| sqlite/- | durable | — | 8c6c547f | 382.7 | 316.8 | 145524.4 | 24130.8 | 22227.2 | 25.9 | 47 | 44.1 |
| sqlite/- | relaxed | — | 40728136 | 1586.3 | 15381.5 | 144263.6 | 24023.8 | 21445.3 | 21.9 | 47 | 44.1 |
| valkey/- | durable | — | 72b93ebf | 424.7 | 398.2 | 37585.2 | 13344.9 | 11084.9 | 4.8 | 178 | 97.8 |
| valkey/- | relaxed | — | c679e190 | 28002 | 13255.2 | 38115.4 | 13425.9 | 11154.4 | 0.8 | 178 | 97.8 |
| wavedb/multi | durable | `0b3d284` | ed6de040 | 335.5 | 284.7 | 1516969.8 | 47677.6 | 10702.8 | 13.7 | 63 | 68.5 |
| wavedb/multi | relaxed | `0b3d284` | 57cdbae0 | 158168.8 | 6167.5 | 1544064.6 | 30104.3 | 10749.9 | 9.3 | 62 | 67.9 |
| wavedb/single | durable | `0b3d284` | 1b118a29 | 352.5 | 178.4 | 474517 | 15608 | 3834.7 | 12 | 62 | 67.2 |
| wavedb/single | relaxed | `0b3d284` | 1933c237 | 175216.7 | 3096.3 | 450183.6 | 17532.4 | 3854.2 | 9.2 | 61 | 73.7 |

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### micro charts

**insert/s** (higher is better)

```text
durable
  sqlite         ████████████████████████████████████████       762.2
  postgres       ███████████████████████████████████████▉       760.5
  mysql          ████████████████████████████████████▏          687.7
  mongodb        ████████████████████████████████▍              616.3
  wavedb/multi   █████████████████████████████▏                 554.2
  valkey         ██████████████████████▎                          423
  wavedb/single  ███████████████▍                               291.8
  wavedb/object  ████████████▎                                  232.8

relaxed
  wavedb/multi   ████████████████████████████████████████    43 522.9
  valkey         ████████████████████▌                       22 283.6
  wavedb/object  ███████████▋                                12 687.5
  postgres       ██████████▉                                 11 799.2
  sqlite         ██████████▋                                 11 522.2
  wavedb/single  ██████████▏                                 11 014.7
  mysql          ███████▋                                     8 305.5
  mongodb        █████                                          5 439
```

**read_hot/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   486 787.8
  wavedb/single  ██████████████▎                            173 883.6
  wavedb/object  ████████████▍                              150 045.6
  sqlite         █████████▏                                 110 576.7
  valkey         ███▋                                        43 567.1
  postgres       █▉                                          22 768.9
  mysql          █▏                                          14 238.9
  mongodb        ▌                                            5 478.6

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 990 217.3
  wavedb/single  ███████████▊                               582 520.1
  wavedb/object  ███████████▏                               554 833.8
  sqlite         ██▎                                        110 327.1
  valkey         ▉                                           44 409.8
  postgres       ▌                                           22 312.2
  mysql          ▎                                             14 092
  mongodb        ▏                                            5 504.2
```

**read_cold/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   166 337.3
  sqlite         ██████████████████████████▊                  111 340
  wavedb/single  ████████████▎                                 51 058
  valkey         ██████████▌                                 43 706.9
  wavedb/object  ██████████▎                                 42 840.3
  postgres       █████▏                                      21 470.5
  mysql          ██▋                                         11 041.6
  mongodb        █▎                                             5 445

relaxed
  wavedb/multi   ████████████████████████████████████████   792 476.7
  wavedb/single  ███████████▊                               232 984.5
  wavedb/object  ███████████▍                               226 362.2
  sqlite         █████▋                                     111 211.4
  valkey         ██▎                                         43 437.7
  postgres       █                                           20 999.3
  mysql          ▌                                           11 081.4
  mongodb        ▎                                            5 557.8
```

**update/s** (higher is better)

```text
durable
  postgres       ████████████████████████████████████████       755.8
  sqlite         ███████████████████████████████████████▊         750
  mysql          █████████████████████████████▉                 565.3
  valkey         █████████████████████▊                         410.6
  mongodb        ██████████████████▊                            353.5
  wavedb/multi   ████████████████▍                                309
  wavedb/single  ████████████▍                                  234.1
  wavedb/object  █████▉                                         109.9

relaxed
  postgres       ████████████████████████████████████████    15 592.2
  valkey         █████████████████████████████████████▏      14 485.3
  wavedb/multi   ███████████████████████████                 10 535.9
  sqlite         ███████████████████▉                         7 756.9
  mysql          █████████████▉                               5 432.6
  wavedb/single  ███████▍                                     2 864.6
  mongodb        ██████                                       2 341.6
  wavedb/object  ███▎                                         1 264.9
```

**KiB/insert** (lower is better)

```text
durable
  valkey         ▎                                                4.4
  mongodb        ▎                                                4.5
  wavedb/single  ▎                                                6.4
  wavedb/object  ▍                                                  7
  wavedb/multi   ▍                                                7.7
  mysql          ▌                                               10.3
  sqlite         ▋                                               15.3
  postgres       ████████████████████████████████████████       895.7

relaxed
  wavedb/multi   ▍                                                0.1
  wavedb/object  ▍                                                0.1
  wavedb/single  ▍                                                0.1
  valkey         █▍                                               0.4
  mongodb        █▊                                               0.5
  postgres       ██████▊                                          1.9
  mysql          ███████▏                                           2
  sqlite         ████████████████████████████████████████        11.3
```

**KiB/update** (lower is better)

```text
durable
  valkey         ▎                                                4.5
  wavedb/object  ▊                                               18.3
  wavedb/single  ▉                                               19.7
  sqlite         ▉                                               20.8
  wavedb/multi   █                                                 23
  mysql          █▊                                              39.8
  mongodb        █████████████████████████████████████▏         846.8
  postgres       ████████████████████████████████████████       912.9

relaxed
  valkey         █▎                                               0.5
  postgres       █▋                                               0.7
  wavedb/multi   ███▋                                             1.5
  wavedb/object  ██████▉                                          2.9
  wavedb/single  ███████▋                                         3.2
  mysql          ██████████████████▋                              7.8
  mongodb        ████████████████████████▌                       10.3
  sqlite         ████████████████████████████████████████        16.8
```

**peak MB** (lower is better)

```text
durable
  sqlite         █                                                 68
  valkey         ███▎                                             223
  postgres       ███▍                                             230
  mongodb        ███▉                                             266
  mysql          ████▎                                            290
  wavedb/single  █████████████████████████████████▋             2 321
  wavedb/object  ██████████████████████████████████▎            2 360
  wavedb/multi   ████████████████████████████████████████       2 759

relaxed
  sqlite         █████████▍                                        68
  wavedb/multi   ████████████▊                                     92
  wavedb/object  ███████████████████████▉                         173
  wavedb/single  █████████████████████████▋                       186
  valkey         ██████████████████████████████▊                  223
  mongodb        ████████████████████████████████████▍            264
  postgres       ███████████████████████████████████████          283
  mysql          ████████████████████████████████████████         290
```

**compacted MB** (lower is better)

```text
durable
  valkey         ██████▌                                         45.4
  sqlite         ████████▏                                       56.8
  wavedb/single  ███████████▉                                    83.8
  wavedb/multi   ████████████▏                                   84.7
  wavedb/object  ████████████▏                                   85.5
  postgres       █████████████████████████████▋                 208.3
  mongodb        ██████████████████████████████████▎            240.3
  mysql          ████████████████████████████████████████       280.8

relaxed
  wavedb/multi   ██▎                                               16
  wavedb/object  ███▌                                            24.5
  wavedb/single  ████▍                                           30.7
  valkey         ██████▌                                         45.4
  sqlite         ████████▏                                       56.8
  postgres       ██████████████████████████████████▊            243.9
  mongodb        ████████████████████████████████████▉          258.5
  mysql          ████████████████████████████████████████       280.8
```

#### shop charts

**signup/s** (higher is better)

```text
durable
  mysql          ████████████████████████████████████████       747.9
  valkey         ██████████████████████▊                        424.7
  sqlite         ████████████████████▌                          382.7
  wavedb/single  ██████████████████▉                            352.5
  wavedb/multi   ██████████████████                             335.5
  mongodb        █████████▎                                     173.1

relaxed
  wavedb/single  ████████████████████████████████████████   175 216.7
  wavedb/multi   ████████████████████████████████████▏      158 168.8
  valkey         ██████▍                                       28 002
  mysql          ██                                           8 565.6
  mongodb        ▋                                            2 662.9
  sqlite         ▍                                            1 586.3
```

**checkout/s** (higher is better)

```text
durable
  mysql          ████████████████████████████████████████       504.8
  valkey         ███████████████████████████████▌               398.2
  sqlite         █████████████████████████▏                     316.8
  wavedb/multi   ██████████████████████▌                        284.7
  wavedb/single  ██████████████▏                                178.4
  mongodb        ███████████▍                                   143.4

relaxed
  sqlite         ████████████████████████████████████████    15 381.5
  valkey         ██████████████████████████████████▌         13 255.2
  wavedb/multi   ████████████████                             6 167.5
  wavedb/single  ████████                                     3 096.3
  mysql          ██████▉                                        2 621
  mongodb        █▍                                             508.7
```

**profile/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████ 1 516 969.8
  wavedb/single  ████████████▌                                474 517
  sqlite         ███▉                                       145 524.4
  valkey         █                                           37 585.2
  mysql          ▍                                           13 771.2
  mongodb        ▏                                            4 356.5

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 544 064.6
  wavedb/single  ███████████▋                               450 183.6
  sqlite         ███▊                                       144 263.6
  valkey         █                                           38 115.4
  mysql          ▍                                           13 467.6
  mongodb        ▏                                            4 358.2
```

**order_page/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    47 677.6
  sqlite         ████████████████████▎                       24 130.8
  wavedb/single  █████████████▏                                15 608
  valkey         ███████████▎                                13 344.9
  mysql          ██▋                                          3 158.2
  mongodb        █▏                                           1 312.1

relaxed
  wavedb/multi   ████████████████████████████████████████    30 104.3
  sqlite         ███████████████████████████████▉            24 023.8
  wavedb/single  ███████████████████████▎                    17 532.4
  valkey         █████████████████▉                          13 425.9
  mysql          ████▏                                        3 064.2
  mongodb        █▉                                           1 387.5
```

**order_detail/s** (higher is better)

```text
durable
  sqlite         ████████████████████████████████████████    22 227.2
  valkey         ████████████████████                        11 084.9
  wavedb/multi   ███████████████████▎                        10 702.8
  wavedb/single  ██████▉                                      3 834.7
  mysql          ███▋                                         1 984.2
  mongodb        █                                              565.6

relaxed
  sqlite         ████████████████████████████████████████    21 445.3
  valkey         ████████████████████▊                       11 154.4
  wavedb/multi   ████████████████████                        10 749.9
  wavedb/single  ███████▎                                     3 854.2
  mysql          ███▍                                         1 777.2
  mongodb        █▎                                               637
```

**KiB/checkout** (lower is better)

```text
durable
  valkey         ███████▍                                         4.8
  wavedb/single  ██████████████████▌                               12
  mongodb        ██████████████████▉                             12.2
  wavedb/multi   █████████████████████▏                          13.7
  mysql          ████████████████████████████▊                   18.6
  sqlite         ████████████████████████████████████████        25.9

relaxed
  valkey         █▌                                               0.8
  mysql          ██                                               1.1
  mongodb        ████████████████▏                                8.8
  wavedb/single  ████████████████▊                                9.2
  wavedb/multi   █████████████████                                9.3
  sqlite         ████████████████████████████████████████        21.9
```

**peak MB** (lower is better)

```text
durable
  sqlite         █████▎                                            47
  wavedb/single  ██████▉                                           62
  wavedb/multi   ███████                                           63
  valkey         ███████████████████▉                             178
  mongodb        █████████████████████████████████████▌           337
  mysql          ████████████████████████████████████████         359

relaxed
  sqlite         █████▎                                            47
  wavedb/single  ██████▊                                           61
  wavedb/multi   ██████▉                                           62
  valkey         ███████████████████▉                             178
  mongodb        █████████████████████████████████████▌           337
  mysql          ████████████████████████████████████████         359
```

**compacted MB** (lower is better)

```text
durable
  sqlite         █████▏                                          44.1
  wavedb/single  ███████▊                                        67.2
  wavedb/multi   ███████▉                                        68.5
  valkey         ███████████▍                                    97.8
  mongodb        ███████████████████████████████████████        337.4
  mysql          ████████████████████████████████████████       345.8

relaxed
  sqlite         █████▏                                          44.1
  wavedb/multi   ███████▉                                        67.9
  wavedb/single  ████████▌                                       73.7
  valkey         ███████████▍                                    97.8
  mongodb        ███████████████████████████████████████        337.3
  mysql          ████████████████████████████████████████       345.8
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-f947/`.

## `2026-11-26T18-35Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-f947 · `0b3d284` **(dirty tree)**

`micro` and `shop`, `small` tier (200 000 live records / 50.8 MB logical),
caged (500 MB, 4 CPUs), clock pinned at 2.3 GHz, `forced`, dirty tree, WaveDB
`single` and `multi` only (8 rows). Same `-f947` lane as above.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | update/s | KiB/insert | KiB/update | disk B/read_hot | disk B/read_cold | disk B/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/multi | durable | `0b3d284` | 2f6c86c1 | 577.6 | 455280.7 | 165408.9 | 331.7 | 7.7 | 19.7 | 123 | 168 | 706 | 2588 | 83.7 |
| wavedb/multi | relaxed | `0b3d284` | 5b2b1ad6 | 41293.8 | 2016909.2 | 754604.7 | 11100.2 | 0.1 | 1.3 | 0 | 0 | 0 | 83 | 16 |
| wavedb/single | durable | `0b3d284` | 12fb3290 | 269.6 | 185408 | 50520.2 | 183.1 | 6.4 | 17.9 | 127 | 475 | 332 | 2233 | 83 |
| wavedb/single | relaxed | `0b3d284` | e5aa4f50 | 11037.2 | 572379.9 | 238880 | 2686.8 | 0.1 | 3.2 | 0 | 0 | 0 | 184 | 31.2 |

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | disk B/profile | disk B/order_page | disk B/order_detail | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/multi | durable | `0b3d284` | 75b59225 | 303.8 | 265 | 1535800.1 | 47813.9 | 10658.1 | 13.9 | 0 | 0 | 0 | 63 | 68.9 |
| wavedb/multi | relaxed | `0b3d284` | b298e9bd | 143708.7 | 6063.3 | 1561756.5 | 29558.5 | 10567.6 | 9.3 | 0 | 0 | 0 | 61 | 67.9 |
| wavedb/single | durable | `0b3d284` | 8f80ce3e | 214.5 | 133.4 | 463321.2 | 15875.8 | 3872.9 | 12 | 0 | 0 | 0 | 62 | 67.2 |
| wavedb/single | relaxed | `0b3d284` | d521089c | 168812 | 3119.9 | 456282.6 | 17764.1 | 3851.2 | 9.1 | 0 | 0 | 0 | 61 | 67.4 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included).

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### micro charts

**insert/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       577.6
  wavedb/single  ██████████████████▋                            269.6

relaxed
  wavedb/multi   ████████████████████████████████████████    41 293.8
  wavedb/single  ██████████▊                                 11 037.2
```

**read_hot/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   455 280.7
  wavedb/single  ████████████████▎                            185 408

relaxed
  wavedb/multi   ████████████████████████████████████████ 2 016 909.2
  wavedb/single  ███████████▍                               572 379.9
```

**read_cold/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   165 408.9
  wavedb/single  ████████████▎                               50 520.2

relaxed
  wavedb/multi   ████████████████████████████████████████   754 604.7
  wavedb/single  ████████████▋                                238 880
```

**update/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       331.7
  wavedb/single  ██████████████████████▏                        183.1

relaxed
  wavedb/multi   ████████████████████████████████████████    11 100.2
  wavedb/single  █████████▋                                   2 686.8
```

**KiB/insert** (lower is better)

```text
durable
  wavedb/single  █████████████████████████████████▎               6.4
  wavedb/multi   ████████████████████████████████████████         7.7

relaxed
  wavedb/multi   ████████████████████████████████████████         0.1
  wavedb/single  ████████████████████████████████████████         0.1
```

**KiB/update** (lower is better)

```text
durable
  wavedb/single  ████████████████████████████████████▍           17.9
  wavedb/multi   ████████████████████████████████████████        19.7

relaxed
  wavedb/multi   ████████████████▎                                1.3
  wavedb/single  ████████████████████████████████████████         3.2
```

**disk B/read_hot** (lower is better)

```text
durable
  wavedb/multi   ██████████████████████████████████████▊          123
  wavedb/single  ████████████████████████████████████████         127

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_cold** (lower is better)

```text
durable
  wavedb/multi   ██████████████▏                                  168
  wavedb/single  ████████████████████████████████████████         475

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/update** (lower is better)

```text
durable
  wavedb/single  ██████████████████▊                              332
  wavedb/multi   ████████████████████████████████████████         706

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**peak MB** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████▌            2 233
  wavedb/multi   ████████████████████████████████████████       2 588

relaxed
  wavedb/multi   ██████████████████                                83
  wavedb/single  ████████████████████████████████████████         184
```

**compacted MB** (lower is better)

```text
durable
  wavedb/single  ███████████████████████████████████████▋          83
  wavedb/multi   ████████████████████████████████████████        83.7

relaxed
  wavedb/multi   ████████████████████▌                             16
  wavedb/single  ████████████████████████████████████████        31.2
```

#### shop charts

**signup/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       303.8
  wavedb/single  ████████████████████████████▎                  214.5

relaxed
  wavedb/single  ████████████████████████████████████████     168 812
  wavedb/multi   ██████████████████████████████████         143 708.7
```

**checkout/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████         265
  wavedb/single  ████████████████████▏                          133.4

relaxed
  wavedb/multi   ████████████████████████████████████████     6 063.3
  wavedb/single  ████████████████████▋                        3 119.9
```

**profile/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████ 1 535 800.1
  wavedb/single  ████████████▏                              463 321.2

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 561 756.5
  wavedb/single  ███████████▋                               456 282.6
```

**order_page/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    47 813.9
  wavedb/single  █████████████▎                              15 875.8

relaxed
  wavedb/multi   ████████████████████████████████████████    29 558.5
  wavedb/single  ████████████████████████                    17 764.1
```

**order_detail/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    10 658.1
  wavedb/single  ██████████████▌                              3 872.9

relaxed
  wavedb/multi   ████████████████████████████████████████    10 567.6
  wavedb/single  ██████████████▋                              3 851.2
```

**KiB/checkout** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████▌               12
  wavedb/multi   ████████████████████████████████████████        13.9

relaxed
  wavedb/single  ███████████████████████████████████████▏         9.1
  wavedb/multi   ████████████████████████████████████████         9.3
```

**disk B/profile** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/order_page** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/order_detail** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**peak MB** (lower is better)

```text
durable
  wavedb/single  ███████████████████████████████████████▍          62
  wavedb/multi   ████████████████████████████████████████          63

relaxed
  wavedb/multi   ████████████████████████████████████████          61
  wavedb/single  ████████████████████████████████████████          61
```

**compacted MB** (lower is better)

```text
durable
  wavedb/single  ███████████████████████████████████████         67.2
  wavedb/multi   ████████████████████████████████████████        68.9

relaxed
  wavedb/single  ███████████████████████████████████████▊        67.4
  wavedb/multi   ████████████████████████████████████████        67.9
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-f947/`.

## `2026-11-28T07-27Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c · `5da0ceb`

`micro`, `small` tier (200 000 live records / 50.8 MB logical), caged (500 MB, 4
CPUs), clock pinned at 2.3 GHz, `wavedb` (6 rows).

main5 after RFC 0087 phases 1, 2 and 4 (asserting writes, lane writes as
deltas, the cleaner folding them), RFC 0088 and the index fixes before it. A
new lane, `-e72c`: same machine, disk and kernel as `-f947`; likely the reboot
between them (the fingerprint holds `MemTotal`), not checked. The durable rows match the `d531f6f`
baseline below on this lane, so their drop against `-f947` is the lane's, not
the code's. The relaxed rows regressed: `single` insert 10 949 → 3 981/s and
update 2 922 → 1 108/s, `multi` 41 287 → 21 755 and 9 649 → 2 132. A bisect of
`single` relaxed alone (diagnostic rows, not recorded) puts it on `b12992b5`,
the deltas: 11 335 / 3 005 before it, 3 844 / 1 138 with it, and 10 898 /
2 659 on `5da0ceb` with `StoreOptions::deltas` off. The object rows write no
deltas and barely move.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | read_disk/s | update/s | KiB/insert | KiB/update | disk B/read_hot | disk B/read_cold | disk B/read_disk | disk B/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/multi | durable | `5da0ceb` | 40ff21e1 | 309.6 | 351127.5 | 116049.2 | 1037595.1 | 287.3 | 8.1 | 18.9 | 125 | 192 | 1 | 1192 | 2623 | 80.6 |
| wavedb/multi | relaxed | `5da0ceb` | 2016b807 | 21755.4 | 1875628.6 | 737041.6 | 1325192.9 | 2132.3 | 0.1 | 3.7 | 0 | 0 | 0 | 185 | 204 | 44.9 |
| wavedb/object | durable | `5da0ceb` | 5ac08770 | 165.1 | 156114.3 | 37351.7 | 326622.8 | 100 | 7 | 20 | — | — | — | — | 2467 | 85.3 |
| wavedb/object | relaxed | `5da0ceb` | 797b34a6 | 11170.3 | 526339.4 | 216223.8 | 342428.9 | 1216.2 | 0.1 | 3 | — | — | — | — | 170 | 25.9 |
| wavedb/single | durable | `5da0ceb` | 64285ad3 | 189.4 | 148046.6 | 38333.9 | 312732.7 | 171.4 | 6 | 17.3 | 105 | 437 | 2 | 1029 | 2122 | 80.1 |
| wavedb/single | relaxed | `5da0ceb` | 96b5eb4d | 3981 | 541295.3 | 217653.2 | 354751.2 | 1107.9 | 0.1 | 4 | 0 | 0 | 0 | 205 | 227 | 45 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included). A dash for
`wavedb/object`, whose reads go to the object store's own process.

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### micro charts

**insert/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       309.6
  wavedb/single  ████████████████████████▌                      189.4
  wavedb/object  █████████████████████▍                         165.1

relaxed
  wavedb/multi   ████████████████████████████████████████    21 755.4
  wavedb/object  ████████████████████▌                       11 170.3
  wavedb/single  ███████▍                                       3 981
```

**read_hot/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   351 127.5
  wavedb/object  █████████████████▊                         156 114.3
  wavedb/single  ████████████████▉                          148 046.6

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 875 628.6
  wavedb/single  ███████████▌                               541 295.3
  wavedb/object  ███████████▎                               526 339.4
```

**read_cold/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   116 049.2
  wavedb/single  █████████████▎                              38 333.9
  wavedb/object  ████████████▉                               37 351.7

relaxed
  wavedb/multi   ████████████████████████████████████████   737 041.6
  wavedb/single  ███████████▊                               217 653.2
  wavedb/object  ███████████▊                               216 223.8
```

**read_disk/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████ 1 037 595.1
  wavedb/object  ████████████▋                              326 622.8
  wavedb/single  ████████████                               312 732.7

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 325 192.9
  wavedb/single  ██████████▊                                354 751.2
  wavedb/object  ██████████▍                                342 428.9
```

**update/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       287.3
  wavedb/single  ███████████████████████▉                       171.4
  wavedb/object  █████████████▉                                   100

relaxed
  wavedb/multi   ████████████████████████████████████████     2 132.3
  wavedb/object  ██████████████████████▉                      1 216.2
  wavedb/single  ████████████████████▊                        1 107.9
```

**KiB/insert** (lower is better)

```text
durable
  wavedb/single  █████████████████████████████▋                     6
  wavedb/object  ██████████████████████████████████▋                7
  wavedb/multi   ████████████████████████████████████████         8.1

relaxed
  wavedb/multi   ████████████████████████████████████████         0.1
  wavedb/object  ████████████████████████████████████████         0.1
  wavedb/single  ████████████████████████████████████████         0.1
```

**KiB/update** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████▋             17.3
  wavedb/multi   █████████████████████████████████████▊          18.9
  wavedb/object  ████████████████████████████████████████          20

relaxed
  wavedb/object  ██████████████████████████████                     3
  wavedb/multi   █████████████████████████████████████            3.7
  wavedb/single  ████████████████████████████████████████           4
```

**disk B/read_hot** (lower is better)

```text
durable
  wavedb/single  █████████████████████████████████▋               105
  wavedb/multi   ████████████████████████████████████████         125

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_cold** (lower is better)

```text
durable
  wavedb/multi   █████████████████▋                               192
  wavedb/single  ████████████████████████████████████████         437

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_disk** (lower is better)

```text
durable
  wavedb/multi   ████████████████████                               1
  wavedb/single  ████████████████████████████████████████           2

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/update** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████▌            1 029
  wavedb/multi   ████████████████████████████████████████       1 192

relaxed
  wavedb/multi   ████████████████████████████████████▏            185
  wavedb/single  ████████████████████████████████████████         205
```

**peak MB** (lower is better)

```text
durable
  wavedb/single  ████████████████████████████████▍              2 122
  wavedb/object  █████████████████████████████████████▋         2 467
  wavedb/multi   ████████████████████████████████████████       2 623

relaxed
  wavedb/object  ██████████████████████████████                   170
  wavedb/multi   ████████████████████████████████████             204
  wavedb/single  ████████████████████████████████████████         227
```

**compacted MB** (lower is better)

```text
durable
  wavedb/single  █████████████████████████████████████▌          80.1
  wavedb/multi   █████████████████████████████████████▊          80.6
  wavedb/object  ████████████████████████████████████████        85.3

relaxed
  wavedb/object  ███████████████████████                         25.9
  wavedb/multi   ███████████████████████████████████████▉        44.9
  wavedb/single  ████████████████████████████████████████          45
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c/`.

## `2026-11-28T08-54Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c · `5da0ceb` **(dirty tree)**

`shop`, `small` tier (200 000 live records / 50.8 MB logical), caged (500 MB, 4
CPUs), clock pinned at 2.3 GHz, dirty tree, `wavedb` (4 rows).

The same code as the micro run above (dirty only by that run's rows). Against
`-f947`'s `0b3d284`, on another lane: relaxed checkout about halves (6 063 →
2 967/s `multi`, 3 120 → 1 420 `single`), as the deltas do to relaxed writes
in micro; durable `single` checkout rises 133 → 171/s; the store grows
(compacted 67 → 96 MB).

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | disk B/profile | disk B/order_page | disk B/order_detail | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/multi | durable | `5da0ceb` | 2cd68acd | 338.8 | 266.9 | 1483019.2 | 32225.6 | 10969.9 | 14.5 | 0 | 0 | 0 | 89 | 106.5 |
| wavedb/multi | relaxed | `5da0ceb` | ab06a1c4 | 150413.3 | 2967.2 | 1455084.5 | 28989.4 | 10486.1 | 3.6 | 0 | 0 | 0 | 86 | 102.5 |
| wavedb/single | durable | `5da0ceb` | 2c5d9b86 | 219.9 | 171.5 | 430633.6 | 10310.4 | 4128.5 | 11.7 | 0 | 0 | 0 | 87 | 95.8 |
| wavedb/single | relaxed | `5da0ceb` | 00abc28d | 162014.9 | 1420.5 | 417233 | 10222.1 | 3992.2 | 2.9 | 0 | 0 | 0 | 85 | 95.2 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included).

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### shop charts

**signup/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       338.8
  wavedb/single  ██████████████████████████                     219.9

relaxed
  wavedb/single  ████████████████████████████████████████   162 014.9
  wavedb/multi   █████████████████████████████████████▏     150 413.3
```

**checkout/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       266.9
  wavedb/single  █████████████████████████▊                     171.5

relaxed
  wavedb/multi   ████████████████████████████████████████     2 967.2
  wavedb/single  ███████████████████▏                         1 420.5
```

**profile/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████ 1 483 019.2
  wavedb/single  ███████████▋                               430 633.6

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 455 084.5
  wavedb/single  ███████████▌                                 417 233
```

**order_page/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    32 225.6
  wavedb/single  ████████████▊                               10 310.4

relaxed
  wavedb/multi   ████████████████████████████████████████    28 989.4
  wavedb/single  ██████████████▏                             10 222.1
```

**order_detail/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    10 969.9
  wavedb/single  ███████████████                              4 128.5

relaxed
  wavedb/multi   ████████████████████████████████████████    10 486.1
  wavedb/single  ███████████████▎                             3 992.2
```

**KiB/checkout** (lower is better)

```text
durable
  wavedb/single  ████████████████████████████████▎               11.7
  wavedb/multi   ████████████████████████████████████████        14.5

relaxed
  wavedb/single  ████████████████████████████████▎                2.9
  wavedb/multi   ████████████████████████████████████████         3.6
```

**disk B/profile** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/order_page** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/order_detail** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**peak MB** (lower is better)

```text
durable
  wavedb/single  ███████████████████████████████████████▏          87
  wavedb/multi   ████████████████████████████████████████          89

relaxed
  wavedb/single  ███████████████████████████████████████▌          85
  wavedb/multi   ████████████████████████████████████████          86
```

**compacted MB** (lower is better)

```text
durable
  wavedb/single  ████████████████████████████████████            95.8
  wavedb/multi   ████████████████████████████████████████       106.5

relaxed
  wavedb/single  █████████████████████████████████████▏          95.2
  wavedb/multi   ████████████████████████████████████████       102.5
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c/`.

## `2026-11-28T09-12Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c · `d531f6f`

`micro`, `small` tier (200 000 live records / 50.8 MB logical), caged (500 MB, 4
CPUs), clock pinned at 2.3 GHz, `wavedb` (6 rows).

The baseline for the `-e72c` lane: `d531f6f`, the last commit before RFC
0087's code, already with the `read_disk` phase.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | read_disk/s | update/s | KiB/insert | KiB/update | disk B/read_hot | disk B/read_cold | disk B/read_disk | disk B/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/multi | durable | `d531f6f` | fc880608 | 312.7 | 385442 | 132681.8 | 1267011 | 299 | 7.7 | 21.6 | 119 | 166 | 0 | 1002 | 2687 | 85.5 |
| wavedb/multi | relaxed | `d531f6f` | 2f0b5613 | 41286.7 | 1928152.3 | 770541.9 | 1440232.1 | 9648.6 | 0.1 | 1.5 | 0 | 0 | 0 | 125 | 93 | 17.2 |
| wavedb/object | durable | `d531f6f` | e5fda37f | 164.2 | 136839.4 | 38999.6 | 337594.3 | 99.6 | 6.9 | 19.8 | — | — | — | — | 2430 | 85.9 |
| wavedb/object | relaxed | `d531f6f` | b54013ab | 12804.5 | 545949.8 | 225587.6 | 368537.9 | 831.8 | 0.1 | 3.5 | — | — | — | — | 204 | 37.5 |
| wavedb/single | durable | `d531f6f` | ada4eb6e | 179.1 | 135227 | 40311.2 | 262983.5 | 171.7 | 6.7 | 18.9 | 126 | 476 | 24 | 919 | 2330 | 83.8 |
| wavedb/single | relaxed | `d531f6f` | 03484169 | 10949.2 | 548329.8 | 236088.3 | 395971.8 | 2921.8 | 0.1 | 3.1 | 0 | 0 | 0 | 236 | 179 | 24.2 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included). A dash for
`wavedb/object`, whose reads go to the object store's own process.

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### micro charts

**insert/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       312.7
  wavedb/single  ██████████████████████▉                        179.1
  wavedb/object  █████████████████████                          164.2

relaxed
  wavedb/multi   ████████████████████████████████████████    41 286.7
  wavedb/object  ████████████▍                               12 804.5
  wavedb/single  ██████████▋                                 10 949.2
```

**read_hot/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████     385 442
  wavedb/object  ██████████████▎                            136 839.4
  wavedb/single  ██████████████                               135 227

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 928 152.3
  wavedb/single  ███████████▍                               548 329.8
  wavedb/object  ███████████▍                               545 949.8
```

**read_cold/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   132 681.8
  wavedb/single  ████████████▏                               40 311.2
  wavedb/object  ███████████▊                                38 999.6

relaxed
  wavedb/multi   ████████████████████████████████████████   770 541.9
  wavedb/single  ████████████▎                              236 088.3
  wavedb/object  ███████████▊                               225 587.6
```

**read_disk/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   1 267 011
  wavedb/object  ██████████▋                                337 594.3
  wavedb/single  ████████▎                                  262 983.5

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 440 232.1
  wavedb/single  ███████████                                395 971.8
  wavedb/object  ██████████▎                                368 537.9
```

**update/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████         299
  wavedb/single  ███████████████████████                        171.7
  wavedb/object  █████████████▍                                  99.6

relaxed
  wavedb/multi   ████████████████████████████████████████     9 648.6
  wavedb/single  ████████████▏                                2 921.8
  wavedb/object  ███▌                                           831.8
```

**KiB/insert** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████▊              6.7
  wavedb/object  ███████████████████████████████████▉             6.9
  wavedb/multi   ████████████████████████████████████████         7.7

relaxed
  wavedb/multi   ████████████████████████████████████████         0.1
  wavedb/object  ████████████████████████████████████████         0.1
  wavedb/single  ████████████████████████████████████████         0.1
```

**KiB/update** (lower is better)

```text
durable
  wavedb/single  ███████████████████████████████████             18.9
  wavedb/object  ████████████████████████████████████▋           19.8
  wavedb/multi   ████████████████████████████████████████        21.6

relaxed
  wavedb/multi   █████████████████▏                               1.5
  wavedb/single  ███████████████████████████████████▍             3.1
  wavedb/object  ████████████████████████████████████████         3.5
```

**disk B/read_hot** (lower is better)

```text
durable
  wavedb/multi   █████████████████████████████████████▊           119
  wavedb/single  ████████████████████████████████████████         126

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_cold** (lower is better)

```text
durable
  wavedb/multi   ██████████████                                   166
  wavedb/single  ████████████████████████████████████████         476

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_disk** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single  ████████████████████████████████████████          24

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/update** (lower is better)

```text
durable
  wavedb/single  ████████████████████████████████████▋            919
  wavedb/multi   ████████████████████████████████████████       1 002

relaxed
  wavedb/multi   █████████████████████▏                           125
  wavedb/single  ████████████████████████████████████████         236
```

**peak MB** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████▋            2 330
  wavedb/object  ████████████████████████████████████▏          2 430
  wavedb/multi   ████████████████████████████████████████       2 687

relaxed
  wavedb/multi   ██████████████████▎                               93
  wavedb/single  ███████████████████████████████████▏             179
  wavedb/object  ████████████████████████████████████████         204
```

**compacted MB** (lower is better)

```text
durable
  wavedb/single  ███████████████████████████████████████         83.8
  wavedb/multi   ███████████████████████████████████████▉        85.5
  wavedb/object  ████████████████████████████████████████        85.9

relaxed
  wavedb/multi   ██████████████████▍                             17.2
  wavedb/single  █████████████████████████▉                      24.2
  wavedb/object  ████████████████████████████████████████        37.5
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c/`.

## `2026-11-28T12-12Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c · `ccb8ea8`

`micro`, `small` tier (200 000 live records / 50.8 MB logical), caged (500 MB, 4
CPUs), clock pinned at 2.3 GHz, `wavedb` (6 rows).

main5 with the deltas read by windows (`67f43ba7`, `ccb8ea8e`): a walk wanting a
few keys — the instant floor every insert, save and remove reads at the end
of the recency and dead lanes — had copied every delta of the tail entry. On
this lane, against the `d531f6f` baseline (no deltas): relaxed `single`
insert 10 949 → 22 762/s and update 2 922 → 8 145/s, `multi` 41 287 → 99 209
and 9 649 → 16 575 — what RFC 0087 expected of a relaxed write. The object
rows write no deltas but gain from the page window too (update 832 → 3 781).
Durable is about level (`single` insert 179 → 205, `multi` update 299 → 280),
with ~20% more `disk B/update`; durable `read_hot` is ~13% lower, to be
watched.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | read_disk/s | update/s | KiB/insert | KiB/update | disk B/read_hot | disk B/read_cold | disk B/read_disk | disk B/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/multi | durable | `ccb8ea8` | bea52ee5 | 319.8 | 336567.6 | 116703.6 | 943223.5 | 280.1 | 8 | 19.4 | 126 | 195 | 3 | 1186 | 2635 | 80.2 |
| wavedb/multi | relaxed | `ccb8ea8` | bb5b4707 | 99208.5 | 1959970.1 | 745917 | 1365337.4 | 16575.1 | 0.1 | 1.1 | 0 | 0 | 0 | 190 | 67 | 16.3 |
| wavedb/object | durable | `ccb8ea8` | a4787b8d | 158.3 | 152004.1 | 38301.4 | 325095.8 | 99.2 | 7.2 | 20 | — | — | — | — | 2504 | 85.3 |
| wavedb/object | relaxed | `ccb8ea8` | 7b6f3404 | 14625.4 | 518435.6 | 215909.1 | 340253.7 | 3780.8 | 0.1 | 1.2 | — | — | — | — | 83 | 18 |
| wavedb/single | durable | `ccb8ea8` | 249f6659 | 204.9 | 117447.8 | 43879.8 | 335007.2 | 174.4 | 6 | 17 | 148 | 425 | 2 | 1121 | 2103 | 80.2 |
| wavedb/single | relaxed | `ccb8ea8` | 0e7f9968 | 22761.7 | 567827.4 | 220518.2 | 362635.7 | 8145.4 | 0.1 | 1.5 | 0 | 0 | 0 | 227 | 92 | 21.3 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included). A dash for
`wavedb/object`, whose reads go to the object store's own process.

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### micro charts

**insert/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       319.8
  wavedb/single  █████████████████████████▋                     204.9
  wavedb/object  ███████████████████▊                           158.3

relaxed
  wavedb/multi   ████████████████████████████████████████    99 208.5
  wavedb/single  █████████▏                                  22 761.7
  wavedb/object  █████▉                                      14 625.4
```

**read_hot/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   336 567.6
  wavedb/object  ██████████████████▏                        152 004.1
  wavedb/single  ██████████████                             117 447.8

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 959 970.1
  wavedb/single  ███████████▋                               567 827.4
  wavedb/object  ██████████▋                                518 435.6
```

**read_cold/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   116 703.6
  wavedb/single  ███████████████                             43 879.8
  wavedb/object  █████████████▏                              38 301.4

relaxed
  wavedb/multi   ████████████████████████████████████████     745 917
  wavedb/single  ███████████▉                               220 518.2
  wavedb/object  ███████████▋                               215 909.1
```

**read_disk/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████   943 223.5
  wavedb/single  ██████████████▎                            335 007.2
  wavedb/object  █████████████▊                             325 095.8

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 365 337.4
  wavedb/single  ██████████▋                                362 635.7
  wavedb/object  ██████████                                 340 253.7
```

**update/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       280.1
  wavedb/single  ████████████████████████▉                      174.4
  wavedb/object  ██████████████▏                                 99.2

relaxed
  wavedb/multi   ████████████████████████████████████████    16 575.1
  wavedb/single  ███████████████████▋                         8 145.4
  wavedb/object  █████████▏                                   3 780.8
```

**KiB/insert** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████                     6
  wavedb/object  ████████████████████████████████████             7.2
  wavedb/multi   ████████████████████████████████████████           8

relaxed
  wavedb/multi   ████████████████████████████████████████         0.1
  wavedb/object  ████████████████████████████████████████         0.1
  wavedb/single  ████████████████████████████████████████         0.1
```

**KiB/update** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████                17
  wavedb/multi   ██████████████████████████████████████▊         19.4
  wavedb/object  ████████████████████████████████████████          20

relaxed
  wavedb/multi   █████████████████████████████▍                   1.1
  wavedb/object  ████████████████████████████████                 1.2
  wavedb/single  ████████████████████████████████████████         1.5
```

**disk B/read_hot** (lower is better)

```text
durable
  wavedb/multi   ██████████████████████████████████               126
  wavedb/single  ████████████████████████████████████████         148

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_cold** (lower is better)

```text
durable
  wavedb/multi   ██████████████████▍                              195
  wavedb/single  ████████████████████████████████████████         425

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_disk** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████▋                        2
  wavedb/multi   ████████████████████████████████████████           3

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/update** (lower is better)

```text
durable
  wavedb/single  █████████████████████████████████████▊         1 121
  wavedb/multi   ████████████████████████████████████████       1 186

relaxed
  wavedb/multi   █████████████████████████████████▌               190
  wavedb/single  ████████████████████████████████████████         227
```

**peak MB** (lower is better)

```text
durable
  wavedb/single  ███████████████████████████████▉               2 103
  wavedb/object  ██████████████████████████████████████         2 504
  wavedb/multi   ████████████████████████████████████████       2 635

relaxed
  wavedb/multi   █████████████████████████████▏                    67
  wavedb/object  ████████████████████████████████████▏             83
  wavedb/single  ████████████████████████████████████████          92
```

**compacted MB** (lower is better)

```text
durable
  wavedb/multi   █████████████████████████████████████▋          80.2
  wavedb/single  █████████████████████████████████████▋          80.2
  wavedb/object  ████████████████████████████████████████        85.3

relaxed
  wavedb/multi   ██████████████████████████████▋                 16.3
  wavedb/object  █████████████████████████████████▊                18
  wavedb/single  ████████████████████████████████████████        21.3
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c/`.

## `2026-11-28T13-33Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c · `ccb8ea8` **(dirty tree)**

`shop`, `small` tier (200 000 live records / 50.8 MB logical), caged (500 MB, 4
CPUs), clock pinned at 2.3 GHz, dirty tree, `wavedb` (4 rows).

The same code as the micro run above (dirty only by its rows). Against
`5da0ceb` on this lane: relaxed checkout 2 967 → 15 029/s `multi` and 1 420 →
5 453 `single` (`-f947`'s `0b3d284`, before the deltas: 6 063 and 3 120);
durable `single` checkout 186/s (`0b3d284`: 133). `order_page` stays below
`0b3d284` (13 203 against 15 876 `single` durable): a list page is read whole
for its count, a path that still copies every delta of the entry.

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | disk B/profile | disk B/order_page | disk B/order_detail | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wavedb/multi | durable | `ccb8ea8` | 44dd4d40 | 312.8 | 267.1 | 1498612.3 | 38147.8 | 12063.2 | 13.9 | 0 | 0 | 0 | 82 | 94.4 |
| wavedb/multi | relaxed | `ccb8ea8` | 85e3822d | 153002.3 | 15028.7 | 1491614.3 | 38085 | 12370.7 | 2.9 | 0 | 0 | 0 | 79 | 91.6 |
| wavedb/single | durable | `ccb8ea8` | c0b39b90 | 221.9 | 186.3 | 455946.9 | 13203.2 | 4430.5 | 11.3 | 0 | 0 | 0 | 79 | 87.6 |
| wavedb/single | relaxed | `ccb8ea8` | 9867c296 | 163803.9 | 5452.7 | 395334.7 | 13147.8 | 4469.3 | 2.3 | 0 | 0 | 0 | 77 | 85.3 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included).

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### shop charts

**signup/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       312.8
  wavedb/single  ████████████████████████████▍                  221.9

relaxed
  wavedb/single  ████████████████████████████████████████   163 803.9
  wavedb/multi   █████████████████████████████████████▍     153 002.3
```

**checkout/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████       267.1
  wavedb/single  ███████████████████████████▉                   186.3

relaxed
  wavedb/multi   ████████████████████████████████████████    15 028.7
  wavedb/single  ██████████████▌                              5 452.7
```

**profile/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████ 1 498 612.3
  wavedb/single  ████████████▏                              455 946.9

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 491 614.3
  wavedb/single  ██████████▋                                395 334.7
```

**order_page/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    38 147.8
  wavedb/single  █████████████▉                              13 203.2

relaxed
  wavedb/multi   ████████████████████████████████████████      38 085
  wavedb/single  █████████████▊                              13 147.8
```

**order_detail/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    12 063.2
  wavedb/single  ██████████████▊                              4 430.5

relaxed
  wavedb/multi   ████████████████████████████████████████    12 370.7
  wavedb/single  ██████████████▌                              4 469.3
```

**KiB/checkout** (lower is better)

```text
durable
  wavedb/single  ████████████████████████████████▌               11.3
  wavedb/multi   ████████████████████████████████████████        13.9

relaxed
  wavedb/single  ███████████████████████████████▊                 2.3
  wavedb/multi   ████████████████████████████████████████         2.9
```

**disk B/profile** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/order_page** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/order_detail** (lower is better)

```text
durable
  wavedb/multi                                                      0
  wavedb/single                                                     0

relaxed
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**peak MB** (lower is better)

```text
durable
  wavedb/single  ██████████████████████████████████████▌           79
  wavedb/multi   ████████████████████████████████████████          82

relaxed
  wavedb/single  ███████████████████████████████████████           77
  wavedb/multi   ████████████████████████████████████████          79
```

**compacted MB** (lower is better)

```text
durable
  wavedb/single  █████████████████████████████████████▏          87.6
  wavedb/multi   ████████████████████████████████████████        94.4

relaxed
  wavedb/single  █████████████████████████████████████▎          85.3
  wavedb/multi   ████████████████████████████████████████        91.6
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c/`.

## `2026-11-29T05-45Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c · `d99e494`

`micro` and `shop`, `small` tier (200 000 live records / 50.8 MB logical), caged
(500 MB, 4 CPUs), clock pinned at 2.3 GHz, `forced`, `mongodb`, `mysql`,
`postgres`, `sqlite`, `valkey` and `wavedb` (28 rows). No record for: `postgres
durable` `shop`, `postgres relaxed` `shop`. Peer versions: MongoDB `8.2.12`,
MySQL `8.4.11`, PostgreSQL `18.6`, SQLite `3.53.3`, Valkey `9.1.2`.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | read_disk/s | update/s | KiB/insert | KiB/update | disk B/read_hot | disk B/read_cold | disk B/read_disk | disk B/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | e738c0bd | 319.6 | 5440 | 5434.4 | 5066.3 | 262.2 | 4.6 | 853.7 | 0 | 0 | 453 | 1 | 296 | 240.9 |
| mongodb/- | relaxed | — | 1f1c8512 | 5401.3 | 5512 | 5416.9 | 5179.8 | 2136.2 | 0.5 | 11.6 | 0 | 0 | 448 | 0 | 268 | 240.1 |
| mysql/- | durable | — | a2a4773f | 368.5 | 14311 | 9427.8 | 9251.1 | 300.4 | 10.4 | 44 | 0 | 1094 | 1095 | 28 | 290 | 280.8 |
| mysql/- | relaxed | — | 1283dc03 | 6777.3 | 14249.5 | 10127.2 | 10113.3 | 5536 | 2 | 6.1 | 0 | 1055 | 1072 | 15 | 290 | 280.8 |
| postgres/- | durable | — | a880eea2 | 397.9 | 23323.7 | 21660.6 | 11018.4 | 397.8 | 899.2 | 9.9 | 0 | 0 | 1306 | 62 | 245 | 225 |
| postgres/- | relaxed | — | 21ac7918 | 14260.1 | 22642.3 | 21417.9 | 10644.3 | 13043.7 | 2 | 0.6 | 0 | 0 | 1306 | 41 | 245 | 243.8 |
| sqlite/- | durable | — | d43a6f8e | 422.5 | 110726.4 | 109714.1 | 22223.4 | 412.3 | 15.3 | 20.9 | 0 | 0 | 1124 | 4 | 68 | 56.8 |
| sqlite/- | relaxed | — | d9c83fcb | 4390.6 | 109054.8 | 108158.8 | 20777.1 | 6520.4 | 11.3 | 16.9 | 0 | 0 | 1124 | 4 | 68 | 56.8 |
| valkey/- | durable | — | fdade0a4 | 214.2 | 44195.8 | 44573.9 | 44744.2 | 205.5 | 4.4 | 4.5 | 0 | 0 | 0 | 0 | 226 | 45.4 |
| valkey/- | relaxed | — | c822bf12 | 18415.6 | 45242.7 | 45164.4 | 44349.5 | 14611.5 | 0.4 | 0.5 | 0 | 0 | 0 | 0 | 223 | 45.4 |
| wavedb/multi | durable | `d99e494` | 1587d7f1 | 301.7 | 329100 | 103467.6 | 1071128.6 | 277.3 | 8 | 19.2 | 126 | 186 | 1 | 1202 | 2628 | 81.5 |
| wavedb/multi | relaxed | `d99e494` | 846ec3ad | 101159.5 | 1924233.2 | 749858.6 | 1343279.8 | 16009.6 | 0.1 | 1.1 | 0 | 0 | 0 | 180 | 67 | 16 |
| wavedb/object | durable | `d99e494` | 1de3de13 | 159.8 | 132684.1 | 37013.3 | 329575.5 | 94.6 | 7.1 | 19.6 | — | — | — | — | 2469 | 82.7 |
| wavedb/object | relaxed | `d99e494` | 3703ef9e | 14813.7 | 521185.5 | 223406.6 | 355934.3 | 3252.7 | 0.1 | 1.5 | — | — | — | — | 95 | 20.2 |
| wavedb/single | durable | `d99e494` | d5ecff6d | 189 | 120472.8 | 36035.2 | 336162.1 | 173.6 | 6 | 17.1 | 146 | 486 | 2 | 1149 | 2105 | 80.5 |
| wavedb/single | relaxed | `d99e494` | 6929b2cc | 23174 | 569963.6 | 231667.2 | 365046.2 | 8417.4 | 0.1 | 1.5 | 0 | 0 | 0 | 231 | 92 | 20.3 |

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | disk B/profile | disk B/order_page | disk B/order_detail | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | dffec921 | 282.7 | 215.8 | 4435.4 | 1231.3 | 580.3 | 5.1 | 20 | 4338 | 23663 | 337 | 337.3 |
| mongodb/- | relaxed | — | 8c925854 | 2674.8 | 473.3 | 4515 | 1239.8 | 601.7 | 26.7 | 31 | 4665 | 24596 | 337 | 337.4 |
| mysql/- | durable | — | 69416864 | 452.6 | 334.9 | 12965.4 | 2445.6 | 1560.2 | 21.4 | 1375 | 5505 | 11108 | 359 | 345.8 |
| mysql/- | relaxed | — | 38411d52 | 8379.4 | 2537 | 13458.6 | 2734.5 | 1831.6 | 1.1 | 1799 | 5571 | 10977 | 359 | 345.8 |
| sqlite/- | durable | — | f569572c | 189.7 | 222.7 | 143057.8 | 23634 | 21134.1 | 25.9 | 0 | 0 | 0 | 47 | 44.1 |
| sqlite/- | relaxed | — | 1694cbbf | 4036 | 15707.7 | 146135.8 | 23917.1 | 21866.2 | 21.9 | 0 | 0 | 0 | 47 | 44.1 |
| valkey/- | durable | — | 3be9a4de | 226.6 | 227.8 | 39125.6 | 13747.1 | 11560.7 | 4.8 | 0 | 0 | 0 | 178 | 97.8 |
| valkey/- | relaxed | — | 17673fda | 405.8 | 12150 | 37572.5 | 13227.8 | 11139.6 | 0.8 | 0 | 0 | 0 | 178 | 97.8 |
| wavedb/multi | durable | `d99e494` | a0b4bf47 | 300 | 282.7 | 1531187.5 | 47480.3 | 12265.7 | 14 | 0 | 0 | 0 | 82 | 94.6 |
| wavedb/multi | relaxed | `d99e494` | 7a0f7e21 | 150725.9 | 15360.5 | 1527949.7 | 39329 | 12169.1 | 2.9 | 0 | 0 | 0 | 79 | 91.5 |
| wavedb/single | durable | `d99e494` | 8982c57d | 218 | 185.8 | 459964 | 13100.8 | 4599.3 | 11.3 | 0 | 0 | 0 | 80 | 87.8 |
| wavedb/single | relaxed | `d99e494` | 6ad266e7 | 176258.7 | 5539.3 | 462530.7 | 13419.9 | 4540.2 | 2.3 | 0 | 0 | 0 | 77 | 85.1 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included). A dash for
`wavedb/object`, whose reads go to the object store's own process.

Bars are linear and scaled to the largest value of their durability group,
so lengths compare within a group only.

#### micro charts

**insert/s** (higher is better)

```text
durable
  sqlite         ████████████████████████████████████████       422.5
  postgres       █████████████████████████████████████▋         397.9
  mysql          ██████████████████████████████████▉            368.5
  mongodb        ██████████████████████████████▎                319.6
  wavedb/multi   ████████████████████████████▋                  301.7
  valkey         ████████████████████▎                          214.2
  wavedb/single  █████████████████▉                               189
  wavedb/object  ███████████████▏                               159.8

relaxed
  wavedb/multi   ████████████████████████████████████████   101 159.5
  wavedb/single  █████████▏                                    23 174
  valkey         ███████▎                                    18 415.6
  wavedb/object  █████▉                                      14 813.7
  postgres       █████▋                                      14 260.1
  mysql          ██▋                                          6 777.3
  mongodb        ██▏                                          5 401.3
  sqlite         █▊                                           4 390.6
```

**read_hot/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████     329 100
  wavedb/object  ████████████████▏                          132 684.1
  wavedb/single  ██████████████▋                            120 472.8
  sqlite         █████████████▌                             110 726.4
  valkey         █████▍                                      44 195.8
  postgres       ██▉                                         23 323.7
  mysql          █▊                                            14 311
  mongodb        ▋                                              5 440

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 924 233.2
  wavedb/single  ███████████▉                               569 963.6
  wavedb/object  ██████████▉                                521 185.5
  sqlite         ██▎                                        109 054.8
  valkey         █                                           45 242.7
  postgres       ▌                                           22 642.3
  mysql          ▎                                           14 249.5
  mongodb        ▏                                              5 512
```

**read_cold/s** (higher is better)

```text
durable
  sqlite         ████████████████████████████████████████   109 714.1
  wavedb/multi   █████████████████████████████████████▊     103 467.6
  valkey         ████████████████▎                           44 573.9
  wavedb/object  █████████████▌                              37 013.3
  wavedb/single  █████████████▏                              36 035.2
  postgres       ███████▉                                    21 660.6
  mysql          ███▍                                         9 427.8
  mongodb        ██                                           5 434.4

relaxed
  wavedb/multi   ████████████████████████████████████████   749 858.6
  wavedb/single  ████████████▍                              231 667.2
  wavedb/object  ███████████▉                               223 406.6
  sqlite         █████▊                                     108 158.8
  valkey         ██▍                                         45 164.4
  postgres       █▏                                          21 417.9
  mysql          ▌                                           10 127.2
  mongodb        ▎                                            5 416.9
```

**read_disk/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████ 1 071 128.6
  wavedb/single  ████████████▌                              336 162.1
  wavedb/object  ████████████▎                              329 575.5
  valkey         █▋                                          44 744.2
  sqlite         ▉                                           22 223.4
  postgres       ▍                                           11 018.4
  mysql          ▍                                            9 251.1
  mongodb        ▎                                            5 066.3

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 343 279.8
  wavedb/single  ██████████▉                                365 046.2
  wavedb/object  ██████████▋                                355 934.3
  valkey         █▍                                          44 349.5
  sqlite         ▋                                           20 777.1
  postgres       ▍                                           10 644.3
  mysql          ▎                                           10 113.3
  mongodb        ▏                                            5 179.8
```

**update/s** (higher is better)

```text
durable
  sqlite         ████████████████████████████████████████       412.3
  postgres       ██████████████████████████████████████▋        397.8
  mysql          █████████████████████████████▏                 300.4
  wavedb/multi   ██████████████████████████▉                    277.3
  mongodb        █████████████████████████▌                     262.2
  valkey         ███████████████████▉                           205.5
  wavedb/single  ████████████████▉                              173.6
  wavedb/object  █████████▏                                      94.6

relaxed
  wavedb/multi   ████████████████████████████████████████    16 009.6
  valkey         ████████████████████████████████████▌       14 611.5
  postgres       ████████████████████████████████▋           13 043.7
  wavedb/single  █████████████████████                        8 417.4
  sqlite         ████████████████▎                            6 520.4
  mysql          █████████████▉                                 5 536
  wavedb/object  ████████▏                                    3 252.7
  mongodb        █████▍                                       2 136.2
```

**KiB/insert** (lower is better)

```text
durable
  valkey         ▎                                                4.4
  mongodb        ▎                                                4.6
  wavedb/single  ▎                                                  6
  wavedb/object  ▍                                                7.1
  wavedb/multi   ▍                                                  8
  mysql          ▌                                               10.4
  sqlite         ▋                                               15.3
  postgres       ████████████████████████████████████████       899.2

relaxed
  wavedb/multi   ▍                                                0.1
  wavedb/object  ▍                                                0.1
  wavedb/single  ▍                                                0.1
  valkey         █▍                                               0.4
  mongodb        █▊                                               0.5
  mysql          ███████▏                                           2
  postgres       ███████▏                                           2
  sqlite         ████████████████████████████████████████        11.3
```

**KiB/update** (lower is better)

```text
durable
  valkey         ▎                                                4.5
  postgres       ▌                                                9.9
  wavedb/single  ▊                                               17.1
  wavedb/multi   ▉                                               19.2
  wavedb/object  ▉                                               19.6
  sqlite         █                                               20.9
  mysql          ██                                                44
  mongodb        ████████████████████████████████████████       853.7

relaxed
  valkey         █▏                                               0.5
  postgres       █▍                                               0.6
  wavedb/multi   ██▋                                              1.1
  wavedb/object  ███▌                                             1.5
  wavedb/single  ███▌                                             1.5
  mysql          ██████████████▌                                  6.1
  mongodb        ███████████████████████████▌                    11.6
  sqlite         ████████████████████████████████████████        16.9
```

**disk B/read_hot** (lower is better)

```text
durable
  mongodb                                                           0
  mysql                                                             0
  postgres                                                          0
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi   ██████████████████████████████████▌              126
  wavedb/single  ████████████████████████████████████████         146

relaxed
  mongodb                                                           0
  mysql                                                             0
  postgres                                                          0
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
```

**disk B/read_cold** (lower is better)

```text
durable
  mongodb                                                           0
  postgres                                                          0
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi   ██████▊                                          186
  wavedb/single  █████████████████▊                               486
  mysql          ████████████████████████████████████████       1 094

relaxed
  mongodb                                                           0
  postgres                                                          0
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mysql          ████████████████████████████████████████       1 055
```

**disk B/read_disk** (lower is better)

```text
durable
  valkey                                                            0
  wavedb/multi   ▏                                                  1
  wavedb/single  ▏                                                  2
  mongodb        █████████████▉                                   453
  mysql          █████████████████████████████████▌             1 095
  sqlite         ██████████████████████████████████▍            1 124
  postgres       ████████████████████████████████████████       1 306

relaxed
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mongodb        █████████████▊                                   448
  mysql          ████████████████████████████████▉              1 072
  sqlite         ██████████████████████████████████▍            1 124
  postgres       ████████████████████████████████████████       1 306
```

**disk B/update** (lower is better)

```text
durable
  valkey                                                            0
  mongodb        ▏                                                  1
  sqlite         ▏                                                  4
  mysql          ▉                                                 28
  postgres       ██▏                                               62
  wavedb/single  ██████████████████████████████████████▎        1 149
  wavedb/multi   ████████████████████████████████████████       1 202

relaxed
  mongodb                                                           0
  valkey                                                            0
  sqlite         ▊                                                  4
  mysql          ██▋                                               15
  postgres       ███████▏                                          41
  wavedb/multi   ███████████████████████████████▏                 180
  wavedb/single  ████████████████████████████████████████         231
```

**peak MB** (lower is better)

```text
durable
  sqlite         █                                                 68
  valkey         ███▌                                             226
  postgres       ███▊                                             245
  mysql          ████▍                                            290
  mongodb        ████▌                                            296
  wavedb/single  ████████████████████████████████               2 105
  wavedb/object  █████████████████████████████████████▋         2 469
  wavedb/multi   ████████████████████████████████████████       2 628

relaxed
  wavedb/multi   █████████▎                                        67
  sqlite         █████████▍                                        68
  wavedb/single  ████████████▊                                     92
  wavedb/object  █████████████▏                                    95
  valkey         ██████████████████████████████▊                  223
  postgres       █████████████████████████████████▊               245
  mongodb        █████████████████████████████████████            268
  mysql          ████████████████████████████████████████         290
```

**compacted MB** (lower is better)

```text
durable
  valkey         ██████▌                                         45.4
  sqlite         ████████▏                                       56.8
  wavedb/single  ███████████▌                                    80.5
  wavedb/multi   ███████████▋                                    81.5
  wavedb/object  ███████████▊                                    82.7
  postgres       ████████████████████████████████                 225
  mongodb        ██████████████████████████████████▍            240.9
  mysql          ████████████████████████████████████████       280.8

relaxed
  wavedb/multi   ██▎                                               16
  wavedb/object  ██▉                                             20.2
  wavedb/single  ██▉                                             20.3
  valkey         ██████▌                                         45.4
  sqlite         ████████▏                                       56.8
  mongodb        ██████████████████████████████████▎            240.1
  postgres       ██████████████████████████████████▊            243.8
  mysql          ████████████████████████████████████████       280.8
```

#### shop charts

**signup/s** (higher is better)

```text
durable
  mysql          ████████████████████████████████████████       452.6
  wavedb/multi   ██████████████████████████▌                      300
  mongodb        █████████████████████████                      282.7
  valkey         ████████████████████                           226.6
  wavedb/single  ███████████████████▎                             218
  sqlite         ████████████████▊                              189.7

relaxed
  wavedb/single  ████████████████████████████████████████   176 258.7
  wavedb/multi   ██████████████████████████████████▎        150 725.9
  mysql          █▉                                           8 379.4
  sqlite         ▉                                              4 036
  mongodb        ▋                                            2 674.8
  valkey         ▏                                              405.8
```

**checkout/s** (higher is better)

```text
durable
  mysql          ████████████████████████████████████████       334.9
  wavedb/multi   █████████████████████████████████▊             282.7
  valkey         ███████████████████████████▎                   227.8
  sqlite         ██████████████████████████▋                    222.7
  mongodb        █████████████████████████▊                     215.8
  wavedb/single  ██████████████████████▎                        185.8

relaxed
  sqlite         ████████████████████████████████████████    15 707.7
  wavedb/multi   ███████████████████████████████████████▏    15 360.5
  valkey         ███████████████████████████████               12 150
  wavedb/single  ██████████████▏                              5 539.3
  mysql          ██████▌                                        2 537
  mongodb        █▎                                             473.3
```

**profile/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████ 1 531 187.5
  wavedb/single  ████████████                                 459 964
  sqlite         ███▊                                       143 057.8
  valkey         █                                           39 125.6
  mysql          ▍                                           12 965.4
  mongodb        ▏                                            4 435.4

relaxed
  wavedb/multi   ████████████████████████████████████████ 1 527 949.7
  wavedb/single  ████████████▏                              462 530.7
  sqlite         ███▉                                       146 135.8
  valkey         █                                           37 572.5
  mysql          ▍                                           13 458.6
  mongodb        ▏                                              4 515
```

**order_page/s** (higher is better)

```text
durable
  wavedb/multi   ████████████████████████████████████████    47 480.3
  sqlite         ███████████████████▉                          23 634
  valkey         ███████████▋                                13 747.1
  wavedb/single  ███████████                                 13 100.8
  mysql          ██                                           2 445.6
  mongodb        █                                            1 231.3

relaxed
  wavedb/multi   ████████████████████████████████████████      39 329
  sqlite         ████████████████████████▍                   23 917.1
  wavedb/single  █████████████▋                              13 419.9
  valkey         █████████████▌                              13 227.8
  mysql          ██▊                                          2 734.5
  mongodb        █▎                                           1 239.8
```

**order_detail/s** (higher is better)

```text
durable
  sqlite         ████████████████████████████████████████    21 134.1
  wavedb/multi   ███████████████████████▎                    12 265.7
  valkey         █████████████████████▉                      11 560.7
  wavedb/single  ████████▊                                    4 599.3
  mysql          ███                                          1 560.2
  mongodb        █▏                                             580.3

relaxed
  sqlite         ████████████████████████████████████████    21 866.2
  wavedb/multi   ██████████████████████▎                     12 169.1
  valkey         ████████████████████▍                       11 139.6
  wavedb/single  ████████▎                                    4 540.2
  mysql          ███▍                                         1 831.6
  mongodb        █▏                                             601.7
```

**KiB/checkout** (lower is better)

```text
durable
  valkey         ███████▍                                         4.8
  mongodb        ███████▉                                         5.1
  wavedb/single  █████████████████▌                              11.3
  wavedb/multi   █████████████████████▋                            14
  mysql          █████████████████████████████████               21.4
  sqlite         ████████████████████████████████████████        25.9

relaxed
  valkey         █▎                                               0.8
  mysql          █▋                                               1.1
  wavedb/single  ███▌                                             2.3
  wavedb/multi   ████▍                                            2.9
  sqlite         ████████████████████████████████▊               21.9
  mongodb        ████████████████████████████████████████        26.7
```

**disk B/profile** (lower is better)

```text
durable
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mongodb        ▋                                                 20
  mysql          ████████████████████████████████████████       1 375

relaxed
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mongodb        ▊                                                 31
  mysql          ████████████████████████████████████████       1 799
```

**disk B/order_page** (lower is better)

```text
durable
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mongodb        ███████████████████████████████▌               4 338
  mysql          ████████████████████████████████████████       5 505

relaxed
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mongodb        █████████████████████████████████▌             4 665
  mysql          ████████████████████████████████████████       5 571
```

**disk B/order_detail** (lower is better)

```text
durable
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mysql          ██████████████████▊                           11 108
  mongodb        ████████████████████████████████████████      23 663

relaxed
  sqlite                                                            0
  valkey                                                            0
  wavedb/multi                                                      0
  wavedb/single                                                     0
  mysql          █████████████████▉                            10 977
  mongodb        ████████████████████████████████████████      24 596
```

**peak MB** (lower is better)

```text
durable
  sqlite         █████▎                                            47
  wavedb/single  ████████▉                                         80
  wavedb/multi   █████████▏                                        82
  valkey         ███████████████████▉                             178
  mongodb        █████████████████████████████████████▌           337
  mysql          ████████████████████████████████████████         359

relaxed
  sqlite         █████▎                                            47
  wavedb/single  ████████▋                                         77
  wavedb/multi   ████████▊                                         79
  valkey         ███████████████████▉                             178
  mongodb        █████████████████████████████████████▌           337
  mysql          ████████████████████████████████████████         359
```

**compacted MB** (lower is better)

```text
durable
  sqlite         █████▏                                          44.1
  wavedb/single  ██████████▏                                     87.8
  wavedb/multi   ███████████                                     94.6
  valkey         ███████████▍                                    97.8
  mongodb        ███████████████████████████████████████        337.3
  mysql          ████████████████████████████████████████       345.8

relaxed
  sqlite         █████▏                                          44.1
  wavedb/single  █████████▉                                      85.1
  wavedb/multi   ██████████▋                                     91.5
  valkey         ███████████▍                                    97.8
  mongodb        ███████████████████████████████████████        337.4
  mysql          ████████████████████████████████████████       345.8
```

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-e72c/`.

## `2026-12-04T08-39Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8 · `8ef455e`

`micro` and `shop`, `small` tier (200 000 live records / 50.8 MB logical), caged
(500 MB, 4 CPUs), clock pinned at 2.3 GHz, `forced`, `mongodb`, `mysql`,
`postgres`, `sqlite`, `valkey` and `wavedb` (28 rows). No record for: `postgres
durable` `shop`, `postgres relaxed` `shop`. Peer versions: MongoDB `8.2.12`,
MySQL `8.4.11`, PostgreSQL `18.6`, SQLite `3.53.3`, Valkey `9.1.2`.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | read_disk/s | update/s | KiB/insert | KiB/update | disk B/read_hot | disk B/read_cold | disk B/read_disk | disk B/update | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | 524f66c7 | 321.4 | 5423.1 | 5362.9 | 5002.8 | 264.6 | 4.5 | 852.1 | 0 | 0 | 451 | 1 | 288 | 242.1 |
| mongodb/- | relaxed | — | ef9c4f0d | 5278.5 | 5404.9 | 5381.4 | 5193.3 | 2304.5 | 0.5 | 11.3 | 0 | 0 | 445 | 0 | 268 | 258.3 |
| mysql/- | durable | — | ad33575a | 373 | 14240.8 | 9480.1 | 9205.1 | 301.6 | 10.4 | 44.5 | 0 | 1112 | 1094 | 25 | 290 | 280.8 |
| mysql/- | relaxed | — | 486dcbdb | 7813.1 | 14101.4 | 10376.2 | 10112.2 | 5364.9 | 2 | 7.2 | 0 | 1037 | 1078 | 15 | 290 | 280.8 |
| postgres/- | durable | — | 4ed5835d | 410.8 | 23029.7 | 21843 | 11477.5 | 383.1 | 895.8 | 9.9 | 0 | 0 | 1306 | 63 | 244 | 225 |
| postgres/- | relaxed | — | 756351f2 | 13394.8 | 22504.7 | 21184.7 | 11685.5 | 15186 | 2 | 0.6 | 0 | 0 | 1306 | 41 | 248 | 243.8 |
| sqlite/- | durable | — | a2a20103 | 426.3 | 109875 | 110225.7 | 22296.5 | 415.6 | 15.3 | 20.9 | 0 | 0 | 1124 | 4 | 68 | 56.8 |
| sqlite/- | relaxed | — | b94e9448 | 4422.4 | 110510.4 | 110140 | 20384.1 | 6563.2 | 11.3 | 16.9 | 0 | 0 | 1124 | 4 | 68 | 56.8 |
| valkey/- | durable | — | 3dfe6224 | 215.2 | 43131.8 | 42493.1 | 43026.7 | 213.2 | 4.4 | 4.5 | 0 | 0 | 0 | 0 | 225 | 45.4 |
| valkey/- | relaxed | — | 09e8f923 | 22425.7 | 42721.7 | 43026.4 | 42912 | 14356.1 | 0.4 | 0.5 | 0 | 0 | 0 | 0 | 223 | 45.4 |
| wavedb/multi | durable | `8ef455e` | cddea4c9 | 323.8 | 333845.6 | 122639.2 | 90388.9 | 284.4 | 8.1 | 19.4 | 127 | 185 | 276 | 931 | 2647 | 81.7 |
| wavedb/multi | relaxed | `8ef455e` | 0fbffddc | 99283.2 | 1956197.1 | 748550.7 | 380069.6 | 16930.3 | 0.1 | 1.1 | 0 | 0 | 78 | 106 | 66 | 16.9 |
| wavedb/object | durable | `8ef455e` | 1a0ce146 | 163.3 | 134889.6 | 36506.8 | 29958.4 | 92 | 7.2 | 19.2 | — | — | — | — | 2449 | 85 |
| wavedb/object | relaxed | `8ef455e` | bc494ecd | 14769.8 | 457200.5 | 170451.3 | 118476.1 | 4598.2 | 0.1 | 1.9 | — | — | — | — | 115 | 24.9 |
| wavedb/single | durable | `8ef455e` | f82c75e6 | 187.8 | 116441.6 | 39317.4 | 28580.9 | 172.5 | 6 | 17.3 | 153 | 445 | 751 | 413 | 2103 | 80.8 |
| wavedb/single | relaxed | `8ef455e` | d452b4b9 | 23375.6 | 566276.3 | 230523.6 | 61771.6 | 8374.6 | 0.1 | 1.2 | 0 | 0 | 219 | 12 | 80 | 18.1 |

### shop

| system | durability | code | row | signup/s | checkout/s | profile/s | order_page/s | order_detail/s | KiB/checkout | disk B/profile | disk B/order_page | disk B/order_detail | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | f7e36d97 | 292.7 | 213.9 | 4315.3 | 1299.6 | 580.8 | 26.1 | 18 | 4059 | 22888 | 337 | 337.3 |
| mongodb/- | relaxed | — | 62aad568 | 2919.5 | 474.4 | 4273.9 | 1271.5 | 578.6 | 29.6 | 44 | 4829 | 27640 | 337 | 337.3 |
| mysql/- | durable | — | 56df0022 | 415 | 300 | 13205.1 | 2629.4 | 1760.3 | 27.1 | 1825 | 5669 | 11043 | 359 | 345.8 |
| mysql/- | relaxed | — | 86d975f0 | 9174.7 | 2431.6 | 13459.7 | 2847.8 | 1909.9 | 1.1 | 1445 | 5636 | 11010 | 359 | 345.8 |
| sqlite/- | durable | — | 38aec71e | 187.3 | 223.5 | 148047.8 | 23926 | 21961.8 | 25.9 | 0 | 0 | 0 | 47 | 44.1 |
| sqlite/- | relaxed | — | 6a4ba499 | 5028.8 | 15539.3 | 148326.8 | 23846.8 | 21961.8 | 21.9 | 0 | 0 | 0 | 47 | 44.1 |
| valkey/- | durable | — | 83b3316e | 222.3 | 223.8 | 36806.5 | 13350.6 | 10977.2 | 4.8 | 0 | 0 | 0 | 178 | 97.8 |
| valkey/- | relaxed | — | e7e42b97 | 27067.1 | 12879.6 | 36833.7 | 13262.2 | 11014.2 | 0.8 | 0 | 0 | 0 | 178 | 97.8 |
| wavedb/multi | durable | `8ef455e` | 4b4e26ec | 325.1 | 258.5 | 1519007.3 | 45460.3 | 11961.7 | 13.7 | 0 | 0 | 0 | 82 | 94.7 |
| wavedb/multi | relaxed | `8ef455e` | 7203afbb | 164397.4 | 15224.7 | 1264413 | 38497.7 | 12058 | 2.9 | 0 | 0 | 0 | 79 | 91.7 |
| wavedb/single | durable | `8ef455e` | e94f447a | 212 | 179.4 | 448117.3 | 13505.8 | 4473.6 | 11.4 | 0 | 0 | 0 | 79 | 87.2 |
| wavedb/single | relaxed | `8ef455e` | ca4bd112 | 164151.6 | 5501.7 | 447916.8 | 13523.7 | 4575.6 | 2.3 | 0 | 0 | 0 | 77 | 85.4 |

`disk B/<phase>`: what the block layer served per operation (`read_bytes`
of `/proc/<pid>/io`, a server's processes included). A dash for
`wavedb/object`, whose reads go to the object store's own process.

Charts: one per table column, relaxed on the left and durable on the right;
each panel is scaled linearly from zero on its own, so heights compare
within a panel only.

#### micro charts

![micro: insert/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-insert-per-s.svg)

![micro: read_hot/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-read-hot-per-s.svg)

![micro: read_cold/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-read-cold-per-s.svg)

![micro: read_disk/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-read-disk-per-s.svg)

![micro: update/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-update-per-s.svg)

![micro: KiB/insert](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-kib-insert.svg)

![micro: KiB/update](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-kib-update.svg)

![micro: disk B/read_hot](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-disk-b-read-hot.svg)

![micro: disk B/read_cold](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-disk-b-read-cold.svg)

![micro: disk B/read_disk](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-disk-b-read-disk.svg)

![micro: disk B/update](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-disk-b-update.svg)

![micro: peak MB](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-peak-mb.svg)

![micro: compacted MB](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/micro-small-compacted-mb.svg)

#### shop charts

![shop: signup/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-signup-per-s.svg)

![shop: checkout/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-checkout-per-s.svg)

![shop: profile/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-profile-per-s.svg)

![shop: order_page/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-order-page-per-s.svg)

![shop: order_detail/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-order-detail-per-s.svg)

![shop: KiB/checkout](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-kib-checkout.svg)

![shop: disk B/profile](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-disk-b-profile.svg)

![shop: disk B/order_page](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-disk-b-order-page.svg)

![shop: disk B/order_detail](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-disk-b-order-detail.svg)

![shop: peak MB](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-peak-mb.svg)

![shop: compacted MB](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T08-39Z/shop-small-compacted-mb.svg)

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/`.

## `2026-12-04T21-14Z` · intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8 · `640546e`

`micro`, `small` tier (200 000 live records / 50.8 MB logical), caged (500 MB, 4
CPUs), clock pinned at 2.3 GHz, `forced`, `mongodb`, `mysql`, `postgres`,
`sqlite`, `valkey` and `wavedb` (16 rows). Peer versions: MongoDB `8.2.12`,
MySQL `8.4.11`, PostgreSQL `18.6`, SQLite `3.53.3`, Valkey `9.1.2`.

### micro

| system | durability | code | row | insert/s | read_hot/s | read_cold/s | read_disk/s | update/s | KiB/insert | write IO/insert | KiB/update | write IO/update | disk B/read_hot | disk IO/read_hot | disk B/read_cold | disk IO/read_cold | disk B/read_disk | disk IO/read_disk | disk B/update | disk IO/update | reopen ms | reopen disk MB | reopen disk IO | peak MB | compacted MB |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| mongodb/- | durable | — | 524f66c7 | 324.1 | 5344.5 | 5405 | 4903.8 | 260.4 | 4.9 | 2.16 | 17.7 | 3.01 | 0 | 0 | 0 | 0 | 451 | 0.0165 | 1 | 0.00016 | 504 | 0.225 | 42 | 267 | 242.2 |
| mongodb/- | relaxed | — | ef9c4f0d | 5303.8 | 5411.5 | 5212.3 | 5161.5 | 2233.5 | 0.5 | 0.00983 | 3.1 | 0.111 | 0 | 0 | 0 | 0 | 446 | 0.0181 | 0 | 0 | 504 | 0.225 | 43 | 264 | 258.1 |
| mysql/- | durable | — | ad33575a | 366.4 | 13725.6 | 9287.4 | 9090.7 | 301.4 | 6.8 | 2.3 | 40.8 | 3.75 | 0 | 0 | 1084 | 0.0662 | 1120 | 0.0684 | 28 | 0.00172 | 1179 | 34.9 | 1221 | 290 | 280.8 |
| mysql/- | relaxed | — | 486dcbdb | 6569.3 | 14218.5 | 10639.7 | 10550 | 5228.1 | 2.1 | 0.0574 | 7.7 | 0.261 | 0 | 0 | 1084 | 0.0662 | 1086 | 0.0663 | 14 | 0.00086 | 1167 | 36.7 | 1332 | 290 | 280.8 |
| postgres/- | durable | — | 4ed5835d | 403.2 | 22698.8 | 21764.8 | 12541.1 | 381.9 | 9.8 | 2.01 | 9.7 | 2 | 0 | 0 | 0 | 0 | 1306 | 0.137 | 62 | 0.00514 | 208 | 1.17 | 60 | 240 | 225 |
| postgres/- | relaxed | — | 756351f2 | 11562.2 | 21866.7 | 21117.4 | 11080.9 | 15045.5 | 1.6 | 0.0212 | 0.6 | 0.005 | 0 | 0 | 0 | 0 | 1306 | 0.137 | 41 | 0.00414 | 214 | 1.17 | 60 | 249 | 243.9 |
| sqlite/- | durable | — | a2a20103 | 427.9 | 109038.7 | 110188.9 | 23958.6 | 417.1 | 15.4 | 2.46 | 20.8 | 3.76 | 0 | 0 | 0 | 0 | 1124 | 0.23 | 4 | 0.0009 | 2.26 | 0.0164 | 2 | 72 | 56.8 |
| sqlite/- | relaxed | — | b94e9448 | 4335.7 | 109747.2 | 110470.6 | 19614.2 | 6515.6 | 11.4 | 0.535 | 16.8 | 1.82 | 0 | 0 | 0 | 0 | 1124 | 0.23 | 4 | 0.0009 | 2.13 | 0.0164 | 2 | 68 | 56.8 |
| valkey/- | durable | — | 3dfe6224 | 215.5 | 42977.3 | 43027 | 42509.9 | 212.4 | 8.4 | 3.11 | 8.5 | 3.12 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1882 | 88.5 | 684 | 226 | 45.4 |
| valkey/- | relaxed | — | 09e8f923 | 22175.9 | 43080.6 | 43083.7 | 42095.7 | 14254.6 | 0.4 | 0.0036 | 0.4 | 0.00372 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0.00008 | 1999 | 88.5 | 683 | 223 | 45.4 |
| wavedb/multi | durable | `640546e` | 65eb55e6 | 311.8 | 319501.4 | 108675.6 | 83796.9 | 279.4 | 12.5 | 2 | 24.4 | 2.03 | 125 | 0.0153 | 192 | 0.0235 | 278 | 0.034 | 948 | 0.148 | 126 | 6.75 | 59 | 2666 | 82 |
| wavedb/multi | relaxed | `640546e` | e73518be | 93480.2 | 1955238.6 | 756466.8 | 293003.4 | 16523.7 | 0.1 | 0.00048 | 1.1 | 0.00902 | 0 | 0 | 0 | 0 | 81 | 0.00338 | 113 | 0.00256 | 289 | 11 | 416 | 65 | 17.2 |
| wavedb/object | durable | `640546e` | c28c8b3a | 160.2 | 134697.8 | 34100.2 | 29963.2 | 98 | 13.4 | 3.01 | 44.2 | 3.24 | 127 | 0.0155 | 550 | 0.0672 | 728 | 0.0889 | 6088 | 0.767 | 215 | 13.7 | 109 | 2624 | 81.5 |
| wavedb/object | relaxed | `640546e` | 5dfb236f | 15021.1 | 532678.6 | 212354.7 | 83720.9 | 4366.9 | 0.1 | 0.00167 | 2.5 | 0.0228 | 0 | 0 | 0 | 0 | 221 | 0.00876 | 30 | 0.00156 | 37.1 | 1.59 | 20 | 121 | 31.2 |
| wavedb/single | durable | `640546e` | 1d611429 | 190.5 | 131854.8 | 40372.2 | 27982 | 157.5 | 10 | 3 | 21.6 | 3.03 | 133 | 0.0163 | 450 | 0.0549 | 736 | 0.0898 | 424 | 0.087 | 93.9 | 4.15 | 36 | 2121 | 79.1 |
| wavedb/single | relaxed | `640546e` | 5e7574ce | 23158.4 | 561663.2 | 228482.1 | 110753.7 | 8478.1 | 0.1 | 0.000745 | 1.2 | 0.00964 | 0 | 0 | 0 | 0 | 222 | 0.00834 | 11 | 0.00048 | 455 | 17.1 | 1094 | 80 | 17.4 |

`KiB/<phase>` and `disk B/<phase>`: the bytes the disk wrote and read per
operation, from the same source as the IO columns beside them (so bytes and
requests describe the same reads and writes, partial pages and readahead
included): `wbytes`/`rbytes` of the cgroup's `io.stat`, or the sectors of
`/proc/diskstats` x 512, as the row's `io_source` says. Rows recorded before
2026-12-04 have no `io_source` and use the process counters instead
(`write_bytes` and `read_bytes` of `/proc/<pid>/io`, a server's processes
included).
`write IO/<phase>` and `disk IO/<phase>`: the write and read requests the
disk completed per operation (3 significant digits; often far below 1,
because one request carries many operations), from the row's cage:
`rios`/`wios` of the cgroup's `io.stat` for the device under the run
directory (counted once, not again for the disk beneath an encryption
layer), or, when the cage has no `io.stat`, the deltas of `/proc/diskstats`
for that device (noisier: it is machine-wide). The row's `io_source` names
which. The object store's process is in the cage, so `wavedb/object` is
counted too. A dash for a row recorded before these existed.

`reopen ms`, `reopen disk MB` and `reopen disk IO` (micro): what it cost to
bring the system back before `read_disk`, in total and not per operation.
At that boundary each system is stopped, its files are dropped from the OS
page cache and it is started again, outside every measured window; these
columns are that start, from the moment it begins until the system answers
reads with its data loaded (Valkey answers `-LOADING` while it replays its
AOF, and the window ends at the first `+PONG`; the SQL servers and MongoDB
when they accept a query; SQLite when the connection has read its header).
The stop (its shutdown checkpoint) and the page-cache drop are not in it, nor
the client's reconnect. Disk MB and IO are the reads the device served in
the window (the same source as `disk B` and `disk IO`: the cgroup's `io.stat`
or `/proc/diskstats`, as `io_source` says; a row without one shows the
process counters' bytes and no IO). Valkey pays here what the others pay per
read: its `read_disk` reads memory. WaveDB's `read_disk` does not restart the
store (it empties its caches), so its columns are the timed open of the
store's files as the workload left them, with the page cache dropped first,
from its disk (`opens`, `written`, cold); `wavedb/object` includes its
gateway's reads. A dash for a row recorded before this was measured.

Charts: one per table column, relaxed on the left and durable on the right;
each panel is scaled linearly from zero on its own, so heights compare
within a panel only.

#### micro charts

![micro: insert/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-insert-per-s.svg)

![micro: read_hot/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-read-hot-per-s.svg)

![micro: read_cold/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-read-cold-per-s.svg)

![micro: read_disk/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-read-disk-per-s.svg)

![micro: update/s](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-update-per-s.svg)

![micro: KiB/insert](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-kib-insert.svg)

![micro: write IO/insert](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-write-io-insert.svg)

![micro: KiB/update](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-kib-update.svg)

![micro: write IO/update](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-write-io-update.svg)

![micro: disk B/read_hot](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-b-read-hot.svg)

![micro: disk IO/read_hot](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-io-read-hot.svg)

![micro: disk B/read_cold](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-b-read-cold.svg)

![micro: disk IO/read_cold](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-io-read-cold.svg)

![micro: disk B/read_disk](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-b-read-disk.svg)

![micro: disk IO/read_disk](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-io-read-disk.svg)

![micro: disk B/update](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-b-update.svg)

![micro: disk IO/update](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-disk-io-update.svg)

![micro: reopen ms](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-reopen-ms.svg)

![micro: reopen disk MB](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-reopen-disk-mb.svg)

![micro: reopen disk IO](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-reopen-disk-io.svg)

![micro: peak MB](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-peak-mb.svg)

![micro: compacted MB](charts/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/2026-12-04T21-14Z/micro-small-compacted-mb.svg)

Rows: every digest in the tables above (`row`), under
`benches/results/rows/intel-r-core-tm-i5-8300h-cpu-2-30ghz-4c-2300mhz-500m-kingston-sa400s3-crypt4096-xfs-c0b8/`.

<!-- wavedb-history:start -->

## WaveDB history

Every `wavedb` row of every lane, oldest run first, rebuilt on each run of
`post-benchs`. Each chart has a panel for relaxed and one for durable; a
dashed line marks a change of lane (another disk, filesystem or clock).

### micro (small)

![micro (small) · insert/s](charts/history/micro-small-insert-per-s.svg)

![micro (small) · read_hot/s](charts/history/micro-small-read-hot-per-s.svg)

![micro (small) · read_cold/s](charts/history/micro-small-read-cold-per-s.svg)

![micro (small) · read_disk/s](charts/history/micro-small-read-disk-per-s.svg)

![micro (small) · update/s](charts/history/micro-small-update-per-s.svg)

![micro (small) · KiB/insert](charts/history/micro-small-kib-insert.svg)

![micro (small) · write IO/insert](charts/history/micro-small-write-io-insert.svg)

![micro (small) · KiB/update](charts/history/micro-small-kib-update.svg)

![micro (small) · write IO/update](charts/history/micro-small-write-io-update.svg)

![micro (small) · disk B/read_hot](charts/history/micro-small-disk-b-read-hot.svg)

![micro (small) · disk IO/read_hot](charts/history/micro-small-disk-io-read-hot.svg)

![micro (small) · disk B/read_cold](charts/history/micro-small-disk-b-read-cold.svg)

![micro (small) · disk IO/read_cold](charts/history/micro-small-disk-io-read-cold.svg)

![micro (small) · disk B/read_disk](charts/history/micro-small-disk-b-read-disk.svg)

![micro (small) · disk IO/read_disk](charts/history/micro-small-disk-io-read-disk.svg)

![micro (small) · disk B/update](charts/history/micro-small-disk-b-update.svg)

![micro (small) · disk IO/update](charts/history/micro-small-disk-io-update.svg)

![micro (small) · reopen ms](charts/history/micro-small-reopen-ms.svg)

![micro (small) · reopen disk MB](charts/history/micro-small-reopen-disk-mb.svg)

![micro (small) · reopen disk IO](charts/history/micro-small-reopen-disk-io.svg)

![micro (small) · peak MB](charts/history/micro-small-peak-mb.svg)

![micro (small) · compacted MB](charts/history/micro-small-compacted-mb.svg)

### micro (smoke)

![micro (smoke) · insert/s](charts/history/micro-smoke-insert-per-s.svg)

![micro (smoke) · read_hot/s](charts/history/micro-smoke-read-hot-per-s.svg)

![micro (smoke) · read_cold/s](charts/history/micro-smoke-read-cold-per-s.svg)

![micro (smoke) · update/s](charts/history/micro-smoke-update-per-s.svg)

![micro (smoke) · KiB/insert](charts/history/micro-smoke-kib-insert.svg)

![micro (smoke) · KiB/update](charts/history/micro-smoke-kib-update.svg)

![micro (smoke) · disk B/read_hot](charts/history/micro-smoke-disk-b-read-hot.svg)

![micro (smoke) · disk B/read_cold](charts/history/micro-smoke-disk-b-read-cold.svg)

![micro (smoke) · disk B/update](charts/history/micro-smoke-disk-b-update.svg)

![micro (smoke) · peak MB](charts/history/micro-smoke-peak-mb.svg)

![micro (smoke) · compacted MB](charts/history/micro-smoke-compacted-mb.svg)

### shop (small)

![shop (small) · signup/s](charts/history/shop-small-signup-per-s.svg)

![shop (small) · checkout/s](charts/history/shop-small-checkout-per-s.svg)

![shop (small) · profile/s](charts/history/shop-small-profile-per-s.svg)

![shop (small) · order_page/s](charts/history/shop-small-order-page-per-s.svg)

![shop (small) · order_detail/s](charts/history/shop-small-order-detail-per-s.svg)

![shop (small) · KiB/checkout](charts/history/shop-small-kib-checkout.svg)

![shop (small) · disk B/profile](charts/history/shop-small-disk-b-profile.svg)

![shop (small) · disk B/order_page](charts/history/shop-small-disk-b-order-page.svg)

![shop (small) · disk B/order_detail](charts/history/shop-small-disk-b-order-detail.svg)

![shop (small) · peak MB](charts/history/shop-small-peak-mb.svg)

![shop (small) · compacted MB](charts/history/shop-small-compacted-mb.svg)

### shop (smoke)

![shop (smoke) · signup/s](charts/history/shop-smoke-signup-per-s.svg)

![shop (smoke) · checkout/s](charts/history/shop-smoke-checkout-per-s.svg)

![shop (smoke) · profile/s](charts/history/shop-smoke-profile-per-s.svg)

![shop (smoke) · order_page/s](charts/history/shop-smoke-order-page-per-s.svg)

![shop (smoke) · order_detail/s](charts/history/shop-smoke-order-detail-per-s.svg)

![shop (smoke) · KiB/checkout](charts/history/shop-smoke-kib-checkout.svg)

![shop (smoke) · disk B/profile](charts/history/shop-smoke-disk-b-profile.svg)

![shop (smoke) · disk B/order_page](charts/history/shop-smoke-disk-b-order-page.svg)

![shop (smoke) · disk B/order_detail](charts/history/shop-smoke-disk-b-order-detail.svg)

![shop (smoke) · peak MB](charts/history/shop-smoke-peak-mb.svg)

![shop (smoke) · compacted MB](charts/history/shop-smoke-compacted-mb.svg)

<!-- wavedb-history:end -->
