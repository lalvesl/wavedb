# RFC 0065 — Benchmark suite II: the row as the unit

- **Status:** Planned — opened 2026-09-04
- **Supersedes:** [RFC 0060](0060-comparative-benchmark-suite-DEPRECATED.md)
- **Crates:** the `benches/` package, **excluded** from the workspace; plus two
  new fields on `wavedb_storage::StoreOptions` (behaviour only — see §6)
- **Code (target):** `benches/nix/{params,gen,dataset,seeds,cage,runtime,apps}.nix`,
  `benches/src/bin/{bench,bench-row,bench-gen}.rs`,
  `benches/src/{plan,corpus,cage,metrics,report}/`,
  `benches/src/systems/`, `benches/results/rows/`
- **Related:** [RFC 0064](0064-pivot-owned-concurrency-PLANNED.md) (the sharded
  shape the multi-consumer row finally exercises),
  [RFC 0044](0044-page-cache.md) and
  [RFC 0061](0061-relaxed-durability-window-DEPRECATED.md) (the two knobs the fill turns up),
  [RFC 0041](0041-single-barrier-checkpoint.md) /
  [RFC 0047](0047-generational-journal-retirement-DEPRECATED.md) (the barrier accounting
  this measures)

## Summary

[RFC 0060](0060-comparative-benchmark-suite-DEPRECATED.md) built a working
comparison and proved the methodology — the cage, the footprint decomposition,
seeds as derivations — but it made **the run** the unit: one process, every
system in sequence, one JSON per run. Three consequences follow from that one
choice, and all three are now the binding constraints.

This RFC makes **the row** the unit. A row is one
`(system, variant, durability, workload, tier)` measurement. It has an
identity, it gets its own cage, it is measured by its own process, and it is
stored and reused on its own. From that single change:

- **peers stop being remeasured** — a `postgres/durable` row is a function of
  its inputs, and none of those inputs is the WaveDB commit;
- **WaveDB gets a real multi-threaded row** — a generator thread feeding
  N = 3 consumers is the first configuration in which `Shards::start(store, N)`
  has anything to route;
- **WaveDB against WaveDB across commits becomes the primary table**, because
  individually-addressable rows are what a trend line is made of.

## Motivation

### What 0060 established, and keeps

Nothing below revisits these. They were argued, built, and proven, and §9
records them as carried forward verbatim: the cage and why it is three tools;
the footprint decomposition at four points with payload split from log
capacity; why MongoDB is the reference peer; seeds as Nix derivations rather
than a `~/.cache` directory; the results corpus living in git so a regression
is bisectable; durability as a row dimension rather than a setting; and the
refusal to publish a headline ratio.

### The three things the run-as-unit cannot express

**1. Peers are remeasured every time, and the cost is the suite's adoption.**
A full pass is ~50 minutes, of which the overwhelming majority is
PostgreSQL, MySQL and MongoDB producing — by construction — the same numbers
they produced last time. Their inputs are the `flake.lock` version, the
workload parameters, the seed, the host, and the cage. The WaveDB commit is
not among them. A benchmark that costs an hour is a benchmark that gets run
before releases; a benchmark that costs four minutes is one that gets run
before commits, and only the second one catches a regression while its cause
is still on screen.

**2. There is no multi-threaded WaveDB row, and the code says so.**
`benches/src/systems/engine.rs:184` reads `Shards::start(store, 1)`, and its
comment is right about why:

> The count is 1 because it is the truth rather than a setting: this thread
> *is* the shard […] and `Shards::start` spawns only the disk actor. The
> per-shard worker threads are the node's `Router`'s, and a benchmark driving
> `Store` directly has no requests to route. Passing `N` here would spawn
> nothing and describe a configuration that is not running.

So today's `wavedb-sharded` row is *single thread plus a disk actor*, which is
a real configuration but not the one [0064](0064-pivot-owned-concurrency-PLANNED.md)
is about. The missing piece is not a parameter — it is a **source of
requests**. A harness that generates work on one thread and consumes it on
several is exactly that source, and it is the smallest change that makes the
sharded row mean what its name says.

**3. Nothing in the harness makes the systems compete for CPU on equal terms.**
Data generation sits outside `lat.time()` in all five adapters, which keeps it
out of the *stopwatch* — but it still runs, on the same CPUs, in the gaps
between timed windows, and it runs **serially with** the operation it feeds.
Meanwhile PostgreSQL's WAL writer, MySQL's page cleaners and WiredTiger's
eviction threads run *concurrently with* the timed window on CPUs the client
is not using. The measured gap between the durable and relaxed PostgreSQL rows
(274 → 9 500 insert/s) is largely that: the barrier leaving the critical path
onto threads the embedded pair does not have. Making the generator a
**thread** rather than a call in the loop puts every system in the same shape —
work is produced concurrently with its own consumption, inside one budget —
and the difference that remains is the systems, not the harness.

There is a fourth, smaller motivation that the corpus itself supplies: today
`benches/results/` contains **no MongoDB, PostgreSQL or MySQL numbers at all**.
The one recorded run that attempted them skipped all six server rows with
`spawn mongod: No such file or directory`, because it was not launched through
the Nix runtime. A row that can be measured, stored and reused independently
is also a row that can *fail* independently, instead of taking a fifty-minute
pass down with it.

## Design

### 1. The row, and its identity

A **row** is one measurement:

```
row = (system, variant, durability, workload, tier)
```

`system` ∈ {wavedb, sqlite, postgres, mysql, mongodb}; `variant` is
`single` | `multi` for WaveDB and `-` elsewhere; `durability` ∈
{durable, relaxed}; `workload` ∈ {micro, shop}; `tier` names the dataset size
(§5).

Its **identity** is a digest over everything that can change the number:

```
digest = fnv1a(
    system, system_version, variant, durability,
    workload, tier, dataset_revision, generator_seed,
    consumers,                       // N
    host_key,                        // cpu model · cpu budget · clock · mem budget · fs
    cage_revision,                   // the cgroup/affinity/namespace recipe
    wavedb_git_sha,                  // ← only present for system == wavedb
)
```

The last field is the whole mechanism. For a peer it is absent, so the digest
is stable across WaveDB commits and the stored row is reused. For WaveDB it is
present, so every commit is a new row and nothing stale is ever served. There
is no cache-invalidation policy to get wrong; the identity is the policy.

Rows are stored one per file:

```
benches/results/rows/<host-key>/<digest>.json
```

committed to git, exactly as 0060's per-run records were, and for the same
reason: a number that names a commit *in this history* is bisectable with the
tools already at hand.

The digest is **FNV-1a**, the same function the host fingerprint already uses
(`benches/src/json`), rather than a second hash to keep consistent — this is a
lane identity, not a security hash. Fields are folded with a `\x1f` separator
so neighbouring values cannot trade characters and collide, and `None` for the
SHA folds as an empty field rather than being skipped.

**Why the store, and not a Nix derivation.** The datasets are derivations
because a filled data directory is a pure function of its inputs. A *timing* is
not. A Nix builder runs under `nix-daemon`'s sandbox, which chooses its own
cgroup and CPU affinity — a duration measured inside one was not measured in
the cage this suite defines, and could not be made to be. So the division of
labour is: **Nix owns what is pure (the data), git owns what is observed (the
measurement).** Attempting otherwise would produce numbers that look
reproducible and are not, which is the failure mode the whole suite exists
against.

`--refresh <selector>` remeasures matching rows regardless of what is stored;
`--refresh-all` is the blunt form. Nothing else discards a stored row.

### 2. One cage per row

The runner splits in two:

- **`bench`** — the supervisor. Resolves the plan (which rows are wanted, which
  are already stored), materialises seeds, spawns one caged child per row it
  must measure, then renders the corpus.
- **`bench-row`** — measures exactly one row and writes exactly one JSON. It
  runs *inside* the cage; it is what `bench` execs.

```
bench                                    (uncaged supervisor)
 └── systemd-run --user --scope
       -p MemoryMax=500M -p MemorySwapMax=0 -p Delegate=yes --
     taskset -c 0-3
     bwrap --dev-bind / / --unshare-pid --proc /proc --
       bench-row --system postgres --durability durable --tier large …
         ├── generator thread
         ├── consumer thread × N
         └── postgres  (child process — same cgroup, same mask, same PID ns)
```

Four things this buys, none cosmetic:

- **A row fails alone.** An OOM kill, a startup timeout or a panic costs one
  row, not the pass. 0060 lost a fifty-minute run to a single `mysqld` startup
  timeout, which is why `STARTUP_SECS` is 300.
- **Clean accounting per row.** A fresh cgroup means the memory budget starts
  empty. Today row *k* inherits whatever page cache row *k−1* left behind, and
  since `MemoryMax` bounds page cache, that inheritance is not neutral.
- **The one-store-per-process rule stops shaping the plan.**
  `StructStorage`'s statics are process-global and a second open is
  `EngineBusy`; with one process per row the constraint is satisfied by
  construction rather than by ordering the run carefully.
- **No leaked servers.** A private PID namespace per row means a killed row
  cannot leave a `mongod` behind — 0060 records this happening twice.

The supervisor is deliberately *outside* the cage: it builds nothing and
measures nothing, and putting the orchestration inside the budget would charge
the row for work that is not the row's.

### 3. The producer/consumer harness

Inside one row's cage:

```
   ┌──────────────── bwrap · 500 MB · cpus 0-3 ─────────────────┐
   │                                                            │
   │   [generator] ──── bounded channel ────► [consumer 0] ──►  │
   │        │                                 [consumer 1] ──►  engine / driver
   │        └── routes by owner (user)          [consumer 2] ──►  │
   │                                                            │
   └────────────────────────────────────────────────────────────┘
```
| system | workload | generators | consumers | database |
|---|---|--:|--:|---|
| `wavedb/single` | both | 1 | 1 | same binary, `PageStore` in the consumer thread |
| `wavedb/multi` | both (micro since 2026-10-18) | 1 | **3** | same binary, one data shard per consumer, each owning its `PageStore` (§11) |
| `sqlite` | both | 1 | 1 | same binary, one `Connection` |
| `postgres` / `mysql` / `mongodb` | both | 1 | 1 | child process, **same cage** |

**`wavedb/multi` is a `shop` row only, and the reason is structural.** The
`micro` workload lives in exactly one collection (`systems/wavedb.rs` mints a
single `Thing::create_pivot`), and a collection is **indivisible**: its B+tree
nodes and chain segments carry ids of their own and belong to the *Pivot's*
owner, not to any record's — so two consumers writing disjoint records would
still contend on shared structure. That is silent index loss, not a cache miss.
`wavedb-quick-node/src/shard/route.rs` states the rule, and
[RFC 0064](0064-pivot-owned-concurrency-PLANNED.md) is built on it: the Pivot
instance *is* the unit of concurrency, so a workload with one Pivot has no
concurrency to measure.

Giving `micro` N collections was considered and rejected: it would stop being
the micro workload (`all()` would no longer be one recency order, and the row
would no longer be comparable with the existing corpus), and it would be
measuring a partition invented for the benchmark rather than one an application
has. `shop` partitions for free and for a real reason — a user *is* a tenant
*is* one `Shopping` collection, and every shop phase already picks its user
first — so it is where a sharded engine gets priced.

**Revised 2026-10-18 (user decision): `wavedb/multi` runs `micro` too.** It
does so the only way a collection allows: **one `Thing` collection per
consumer**, each on that consumer's own data shard and thread, row `n`
going to consumer `n % N` (`MicroOp::partition_key()` is now `n`). The
structural rule above still holds — no collection is ever shared — and the
objections stand as caveats rather than vetoes: the multi micro row is a
partition chosen by the benchmark, its `all()` is N recency orders, and it
is comparable with `wavedb/single` only as "the same dataset, split by
owner", which is what a node does with many owners. `wavedb/single` stays
the micro row the corpus compares across commits. The multi row is never
seeded (a seed is one collection on one store). It takes every footprint
point the single row does, as the shop's rows do: compacting a sharded
database is each data shard's `compact`, one after another, the storage
shard directing the evacuation (RFC 0073) and cutting its files with the
durable write over each shard's moves — nothing written to get the space
back. Both time their opens written and compacted.

The generator builds `thing(n, seed)` / the shop's operation stream and pushes
descriptors down a bounded channel; consumers pop, execute, and time only the
execution. The channel is bounded so the generator cannot run arbitrarily far
ahead and turn into a memory experiment — one that must fit inside the row's
500 MB alongside the engine.

**Everything in that box shares the budget**, and that is the standardisation
the shape is for. The generator competes for the same four CPUs everywhere;
the server, when there is one, competes for them too. That a `sqlite` row
leaves two CPUs idle while a `postgres` row saturates four is a **result**, not
an imbalance: the budget is identical, and what a system does with it is the
thing being measured.

#### Why N = 3

Four CPUs, one generator thread, three consumers. `N = 4` oversubscribes and
measures the scheduler; `N = 2` leaves a core to the background threads the
embedded pair does not have, which quietly hands it to the servers. Three is
the number that spends the budget exactly once. It is a **row-identity field**
(§1), so a sweep over `--consumers` produces different rows rather than
overwriting one, and `N` is reported in every table — a throughput without its
consumer count is not a result.

#### The generator is the router

Multi-consumer WaveDB inherits a correctness condition from `ShardStore`,
recorded at `engine.rs`:

> `ShardStore` remembers absence, which holds only while a record is reached
> by exactly one holder.

So the consumers may not share keys. The generator therefore **partitions the
key space** and routes each descriptor to the consumer that owns it — which is
precisely the node's `Router`, and the reason this shape is worth building
rather than approximating with a thread pool over a shared queue. The harness
ends up mirroring the deployed architecture instead of inventing a
benchmark-only one.

The `shop` workload survives, and it is the workload where this is natural
rather than imposed: a `Product` collection is already one per `Shopping`
holder, so the Pivot instance *is* the partition
([0064](0064-pivot-owned-concurrency-PLANNED.md)'s unit of concurrency), and a
user is a tenant is one collection. It is also the only workload that can be
partitioned at all — see the table above.

### 4. What concurrency does to the metric, and why it has to break

`metrics.rs:71` computes

```rust
ops_per_sec = count as f64 * 1e9 / total_ns as f64
```

where `total_ns` is the **sum of the timed windows**. With one consumer that is
exactly right, and it was chosen deliberately: it excludes the untimed gaps
between operations, so generation and maintenance never inflate a rate. With
three consumers it is wrong by roughly 3×, because it sums windows that
overlapped in wall time as though they had been taken in sequence.

So the phase result splits into two numbers that stop pretending to be one:

- **throughput** = `count / wall_elapsed(phase)` — the only form that survives
  concurrency, and the number a comparison quotes;
- **latency** = p50 / p95 / p99 / max over the per-operation windows, pooled
  across consumers — unchanged in meaning, and still the column that exposes
  checkpoint and settle pauses, which is why 0060 keeps every sample rather
  than bucketing.

Under `N = 1` the two agree to within the untimed gap, and reporting both is
what makes that gap visible instead of assumed. Every existing recorded row was
measured at `N = 1`; the change does not retro-falsify them, but it does mean
throughput and latency stop being derivable from each other, which they never
honestly were.

### 5. Datasets: tiers, and a hash you control

`benches/nix/params.nix` gains explicit tiers, each with its own revision:

```nix
tiers = {
  smoke = { rows =     1000; rev = 1; };  # correctness of the harness
  small = { rows =   200000; rev = 1; };  # today's size
  large = { rows =  5000000; rev = 1; };  # the working size
  huge  = { rows = 50000000; rev = 1; };  # exceeds RAM under the cage
};
```

One dataset serves every row at its tier. In particular **one WaveDB seed
serves all four WaveDB rows** — `(durable | relaxed) × (single | multi)` differ
in how they are *driven*, never in what they are driven against — and each row
materialises its own writable copy with `cp --reflink=auto` (near-free on
btrfs), so a row may mutate or destroy its copy freely while the store path
stays pristine.

**The rebuild is yours to trigger.** Today it is not: `benches/nix/gen.nix`
builds `bench-gen` with `src = repoSrc`, the whole repository, so editing any
file — `benches/src/systems/mysql.rs`, a crate README — rebuilds `bench-gen`
and invalidates **every seed** downstream. At the `huge` tier that discards
hours. Two changes fix it in the two directions that matter:

- `bench-gen`'s source is **filtered** to what it actually compiles from
  (`benches/src/{schema,seed}.rs`, `benches/src/bin/bench-gen.rs`,
  `benches/Cargo.{toml,lock}`, and the WaveDB crates it links). Unrelated edits
  stop invalidating anything.
- each tier's `rev` is a declared input. Bumping the integer — **and nothing
  else** — forces that tier's derivations to rebuild.

Stable by default, forced on demand. The pairing is deliberate: filtering alone
would still rebuild on a genuine `schema.rs` change, which is correct in
principle and unaffordable in practice at 50 million rows; the revision is the
override that keeps the decision human.

`nix build --out-link .bench-seeds/<name>` (gitignored) pins them as GC roots,
as 0060 §6 already requires.

### 6. The fill profile: uncaged, and as much RAM as we can give it

Filling `huge` through an engine whose default is one barrier per batch is the
suite's largest single cost — at the ~228 inserts/s the small tier measured,
50 million rows is days. But **a fill is a build, not a measurement**, and the
constraints that make a measurement honest do not apply to it:

- it runs **outside the cage** (it is a derivation; `nix-daemon` sandboxes it,
  and no timing is recorded from it);
- it runs at the maximum relax window
  ([0061](0061-relaxed-durability-window-DEPRECATED.md)) — already the case via
  `benches/src/lib.rs`'s `FILL_WINDOW`;
- and it gets **both** in-memory layers turned up, which is the part that does
  not exist yet.

WaveDB holds two distinct caches, and only one of them is reachable today:

| layer | what it holds | where | today |
|---|---|---|---|
| record cache | decoded records, per `StructStorage` slot | `settle.rs:150` `evict_settled(budget)` | caller-driven; the bench passes 96 MB, a fill that never calls it grows unbounded |
| page cache | whole block runs, still compressed, `Arc<[u8]>` | `page_cache.rs:49`, built at `block_file.rs:142,153` | **hardcoded** `DEFAULT_BUDGET_BYTES = 64 MiB`; not reachable from `StoreOptions` |

So `StoreOptions` gains the two budgets:

```rust
pub struct StoreOptions {
    pub relax_window: Duration,
    pub page_cache_bytes: usize,    // was: 64 MiB, hardcoded in block_file.rs
    pub record_cache_bytes: usize,  // was: whatever the caller remembered to evict to
}
```

Two properties make this a safe change rather than a knob to be suspicious of.
Neither field **ever reaches stored bytes**, so neither folds into the
`STRUCT_HASH` — the rule is "behaviour that never reaches disk doesn't fold",
and a cache budget is the cleanest possible example. And `Default` keeps
today's numbers exactly, so every existing caller is unchanged.

The fill then runs at roughly:

| knob | measured row | fill |
|---|--:|--:|
| `relax_window` | `0` (durable) / window (relaxed) | `FILL_WINDOW` |
| `page_cache_bytes` | 64 MiB | ~6 GiB |
| `record_cache_bytes` | 96 MiB | ~4 GiB |
| cage | 500 MB · 4 cpu | none |

Both numbers live in `params.nix` and sum to a declared total, because ~10 GiB
on a 16.6 GiB machine with a desktop running is tight enough that it should be
one edit to change, not a hunt through builders.

`record_cache_bytes` also closes a real hazard rather than only buying speed: a
fill that simply never evicts is not "using memory well", it is unbounded, and
the difference between 10 GiB and OOM is currently nothing but the row count.

### 7. The corpus: three tables, and WaveDB against itself

Because rows are addressable, the report stops being a transcript of a run and
becomes three queries over the corpus. All three filter on
`host_key + cage_revision + tier + workload + consumers`, so nothing
incomparable is ever placed in one table.

**A — the variant table** (one commit, WaveDB only). `single` vs `multi` ×
`durable` vs `relaxed`, four rows. What the sharding and the window each buy,
in isolation.

**B — the evolution table** (one variant, many commits). One line per recorded
WaveDB commit, oldest first, with the delta against the previous. This is the
table the whole restructure is for: it is where a regression shows up as a
number next to the SHA that caused it, and it is only possible because a row
survives the run that produced it.

**C — the comparison table** (one commit, everybody). WaveDB's rows beside the
peers', peers served from the corpus without being remeasured. Embedded and
server brackets stay separate, as 0060 §2 requires — a server row carries a
socket round trip inside its timed window that no embedded row pays.

`benches/results/index.md` is regenerated from the corpus rather than appended
to. 0060 rejected regeneration ("churn in the diff, and a rewritten past"), and
that rejection was right *when the file was the record*. It no longer is: the
rows are the record, `index.md` is a rendering, and a rendering that cannot be
rebuilt from its source is a liability. The past is not rewritten, because the
row files are append-only and immutable.

### 8. Read counters

The suite records `bytes_written` per phase (`metrics.rs`, and
`server.rs::write_bytes` summing the process tree, since PostgreSQL is
process-per-connection). It records **no read counter at all**, and that gap
has already cost an investigation: a `mongod` observed reading ~1 TB against a
27.5 MB dataset could not be classified from the corpus, because the corpus had
nothing to say about reads.

Both counters are added in the same two functions, and both forms are kept:

- `read_bytes` — what reached the block layer;
- `rchar` — what the process asked for, page-cache hits included.

Their **ratio is the finding**. `read_bytes ≈ rchar` is genuine thrashing —
under a 500 MB cgroup that also bounds page cache, the plausible failure. `
read_bytes ≪ rchar` is a working cache and costs no IOps. A `read amp` column
joins `amp` in the tables. This is the smallest change in the RFC and probably
the highest information per line of it.

**Deferred writes are the phase's (2026-11-08).** The counters bracket the
phase, and the untimed hooks after it — the boundary, and after the last
phase the drivers' close — ran outside every bracket. A relaxed WaveDB row
settles there for the last time, so up to a window of its inserts' and
updates' bytes (about one round in 18 at `small`) was in no phase. What a
hook **writes** is now charged to the newest phase that wrote: the
deferred work of that phase (a relaxed store's last settle, a checkpoint
at shutdown), never of the read phases in between. What a hook reads stays
uncounted — a server restart's replay is the next phase's setup. Neither
enters `wall_ns`. Rows recorded before this, including every stored peer
row, carry the old bracket: their `bytes_written` can be short by what
their hooks wrote, until refreshed.

### 9. Carried over from 0060 unchanged

Stated explicitly so the deprecation does not read as a repudiation:

- **The cage recipe** — `systemd-run` for the memory bound (page cache
  included), `taskset` for the CPU budget (`cpuset` is not delegated to user
  scopes), `bwrap` for the PID namespace and nothing else; `--dev-bind / /` so
  the databases write to a real disk. Now applied per row rather than per run.
- **Pinned server caches** — 256 MB each, MongoDB's floor setting the number
  for all three, because each server otherwise sizes its cache from the
  machine's RAM rather than the cgroup's.
- **The cage is part of the lane identity**, and a run may not record outside
  it (`--force` marks the record). The recipe now carries an explicit
  `revision` (`benches/nix/cage.nix`) that is a field of every row's digest,
  so changing the cgroup, affinity or namespace retires the rows measured
  under the old one instead of silently comparing across them.
- **Footprint at four points** — baseline / hot / settled / compacted — with
  payload split from log capacity, and compression stated per system.
- **Seeds as derivations**, with clean shutdown inside the builder, reflink
  materialisation reported outside the measurement window, and the `mongod`
  tcmalloc `/sys` workaround.
- **Why MongoDB is the reference peer**, and why FerretDB is not.
- **Durability as a row dimension**, whole-record updates on every system, the
  typed WaveDB path, and the retention annotation beside every update column.
- **No headline number, no CI gate, no fairness certificate.**
- **The predictions of 0060 §9** stand unamended and unre-scored; the
  concurrency prediction ("the gap should open with the client count") is the
  one this RFC finally makes testable.

### 10. Valkey, the in-memory peer (added 2026-10-09)

A fourth server row, for the question "what does a key-value store answer a
point read in". It has **no cache budget** — every key is resident, so the
256 MB pin does not apply and the 500 MB cage is its only bound — and its only
copy on disk is the AOF (`appendfsync always` durable, `everysec` relaxed, RDB
snapshots off, rewritten only by the row's compaction). A restart replays the
AOF, so `read_cold` reads a resident dataset; the restart still happens, so
the phase boundary is the one every row crosses. The tag index (micro) and
the two shop indexes are sets / sorted sets the client keeps, and a checkout
is one pipelined `MULTI … EXEC`. The client is hand-rolled RESP2. The matrix
grows to 26 rows.

### 11. `wavedb/multi` after RFC 0067 step 4 (2026-10-09)

The disk actor and `ShardStore` are gone from the node, and the row follows:
the shop database is opened as **one data shard per consumer**
(`open_shards`, N = 3), the preload puts user `u` in shard `u % N`, and
consumer `i` takes shard `i`'s `PageStore` onto its own thread — a node
worker's shape, without the network. The correctness condition moved with
it: it is no longer "absence is cached by one holder" but "a user's records
are in its consumer's shard", which `Factory::route` (`u % N`) and the
driver's `debug_assert` both still state. The `micro` sharded engine is
gone; `micro` never had a `multi` row. The single row opens one data shard,
so its directory gains a `MANIFEST`.

### 12. Timed opens (added 2026-11-08)

A WaveDB store replays nothing on open: it walks its headers back from the
newest to rebuild every index (RFC 0072, RFC 0079), so what a restart costs
depends on what the files hold. WaveDB's `micro` rows time it
(`row/opens.rs`) and record each open under `opens` — `point`, `cache`,
`wall_ns`, `read_bytes`, `rchar` and `read_calls` (`/proc` `syscr`, a fourth
counter beside §8's):

- **`written`** — the store as the workload left it, the reopen that takes
  `settled`, before anything else touches it;
- **`compacted`** — after the row's compaction, which restates every
  address and so leaves the shortest walk. The multi row has no
  compaction (§11), so it has `written` only.

Each point is opened **cold**, after `posix_fadvise(DONTNEED)` dropped the
store's files from the OS page cache (they are synced, so their pages are
clean and go), and then **warm**, over the pages the cold open brought in:
the first is a restart's cost, the second the reconstruction's CPU. Older
rows have no `opens`, and every peer's is empty.

**Over an object store: the `wavedb/object` row.** A third WaveDB variant,
`micro` only, durable and relaxed: the single row's store kept in an object
store, its disk caching it (RFC 0070 phase 3). The object store is a local
versitygw over the row's scratch disk (`systems/object_store.rs`), and the
driver uploads as a node's upkeep does (8 MiB held back, or the oldest write
10 s old), so its phases are the single row's with the uploads in them, and
the object store fills as a node's does. Its two points are `written`
(everything committed uploaded) and `compacted` (the disk's compaction, then
`compact_remote`), and at each it is opened cold twice — `from` its `disk`,
the object store beside it (a node's restart), and from the `object store`
alone, in object mode (a node whose disk is gone). Each open runs on a
**fork** of the point's state — the data directory and the gateway's,
copied (a reflink on btrfs) — with a gateway of its own, so both start from
the same files, neither changes what the next sees, and the gateway's access
log holds that open's requests alone: `gets` (`GetObject`, `HeadObject`),
`puts`, `lists` and `deletes` join the record. The requests are what S3
would be asked; the times are a local disk's, a floor for a real object
store, and the gateway's own reads are its process's, outside `read_bytes`.

Sixteen opens a run, then: the single row's eight (two points, cold and
warm, two durabilities) and the object row's eight (two points, two
sources, two durabilities), with the multi row's `written` beside them.
(Since the multi and shop rows took their compacted point, they time
their opens compacted too.)

### 13. The census (added 2026-11-12, RFC 0081 phase 0)

At the compacted point every embedded WaveDB row — micro single and
multi, shop single and multi — records a census of its stores under
`census`, one entry per slot (its `STRUCT_HASH`, summed over a sharded
row's data shards), from `PageStore::census`:
- `leaves`, `groups` (these replaced `ranges`, RFC 0082), `pages`,
  `holes`, `evicted` — the index: leaves, groups, and
  entries naming a page, none, or one the object store holds;
- `runs`, `shared_runs`, `blocks` — the distinct runs the pages take, how
  many more than one entry names (a pack's, a page either side of a span),
  and their blocks;
- `records`, `record_bytes` — what the pages hold through their entries,
  decoded: against `blocks` it is how full they are, against the target
  how far from it;
- `index_bytes` — the index's RAM, estimated from its parts.

It reads every page once, after the footprint is taken, so it costs the
point nothing. The object row and every peer's row have none.

### 14. `read_disk`, a fourth micro phase (added 2026-11-27)

`read_cold` empties each engine's **own** cache (WaveDB `evict(0)`, SQLite a
reopened connection, a server restarted) and leaves the OS page cache warm:
it models a database restarted on the same machine. At the small tier the
dataset (~50 MB) fits in the 500 MB cage, so every file it reads is still in
the fs cache and `read_cold` came out equal to `read_hot` for every system.
`read_cold` stays exactly as it was — its numbers stay comparable with every
past row — and the micro phases become
`insert, read_hot, read_cold, read_disk, update`.

`read_disk` is the same read after the engine's cache **and** the page cache
of the system's data files are empty, so the reads reach the disk. The
boundary after `read_cold` quiesces the system (WaveDB drains; SQLite
checkpoints and closes; the servers stop), asks the OS to drop every file of
its data directory (`posix_fadvise(DONTNEED)`, `page_cache::drop_dir`, the
call a cold open already uses — it needs no root and drops clean pages only,
which is why the quiescing comes first) and brings it back. The phase draws
its own key sequence (its own salt) and its read counters are recorded like
any phase's. Valkey keeps the whole dataset resident, so its `read_disk`,
like its `read_cold`, reads memory, and the row's notes say so. A row filed
before this section has no `read_disk` phase and renders it as `—`.

### 15. Requests, beside bytes (added 2026-12-04)

§8's counters say how much the disk moved, not in how many pieces, and the
piece is what the project optimises: disk IOPS are the scarce resource, and
`syscr` counts calls asked for (cache hits included), not requests the disk
completed. Every phase therefore also records `read_ios` and `write_ios`, and
the row records `io_source`:

- **`cgroup`** (preferred): `rios` and `wios` of the row's cage — cgroup v2
  `io.stat`, which `systemd-run --user --scope` provides — for the device the
  work directory's mount names. Measured on the bench disk (LUKS2 dm-crypt over
  SATA): the cage's `io.stat` carries both the dm device (`254:1`) and the disk
  beneath it (`8:0`) with **identical** counts, so the mount's device alone is
  counted, once; a partition's requests are charged to its whole disk, which is
  the fallback line. The cage holds the harness, the server and the object-store
  gateway (all children of the row), so `wavedb/object`'s requests are counted
  whole, where its `disk B` stays a dash. A check of 100 fsynced 8 KiB files:
  cgroup `wios` 300, `/proc/diskstats` of the dm device 302.
- **`diskstats`**: completed reads and writes of that device, machine-wide;
  used only when the cage has no `io.stat`.

Counted by `benches/src/io_requests.rs`, carried in `Io` like the byte counters
(a hook's deferred writes are charged the same way, §8). **Schema: no bump.**
The fields are additive, the decoder reads absent ones as empty and zero, and
an empty `io_source` is how "not measured" differs from a measured zero; rows
filed before this section show a dash in `post-benchs`' `write IO/<phase>` and
`disk IO/<phase>` columns, each placed right after its byte column.

**Bytes from the same source (2026-12-04).** The byte columns used the process
counters of `/proc/<pid>/io`, which are not the requests' bytes (partial-page
reads and readahead fall between them). Every phase now also records
`device_read_bytes` and `device_write_bytes`: `rbytes`/`wbytes` of the cgroup
`io.stat`, or `/proc/diskstats` sectors x 512, taken in the same sample as
`read_ios`/`write_ios`. The process fields are untouched and the schema still
no bump (absent fields read as zero). `post-benchs` takes `KiB/<phase>` and
`disk B/<phase>` from the device fields when the row has an `io_source`, else
from the process counters (rows before 2026-12-04); `wavedb/object`'s `disk B`
is no longer a dash when the row has a source, since its gateway is in the cage.
A check of 100 fsynced 8 KiB files (800 KiB of data): cgroup `wbytes` 1 699 840
(about 1.66 MiB: the filesystem's journal and metadata, around three requests
per file), `rbytes` 24 576.

### 16. The reopen before `read_disk`, timed (added 2026-12-04)

§14's boundary stops each system, drops its files from the OS page cache and
starts it again, **outside every measured window**, so what the start costs
was invisible. It is not the same everywhere: Valkey replays its whole AOF
into RAM there (its `read_disk` then reads memory and shows ~0 disk bytes, and
`read_cold`'s too), PostgreSQL, MySQL and MongoDB run their recovery and open
their files, SQLite reads a header. A system that loads at startup what
another pays per read looked cheaper than it is.

Each driver now times the start and hands it to the harness
(`Driver::take_reopen`, `harness/reopen.rs`; the reply of the boundary carries
it, and the next phase's `PhaseResult` holds it). The **window** opens after the
stop (the shutdown checkpoint is a different cost) and after the page-cache
drop, at the moment the start begins, and closes when the system is **ready
to answer reads with its dataset loaded**:

| system | ready when |
|---|---|
| Valkey | `PING` returns `+PONG`. While the AOF replays it answers `-LOADING`, an error reply, which the readiness probe does not accept (checked by hand against a live Valkey 9.1.3 with `--key-load-delay`: `LOADING` until the replay ends, then `PONG`; 60 000 keys of a 16 MB AOF, `DBSIZE` right after the window: 60 000) |
| PostgreSQL | a client connects (a server does not accept connections before its startup recovery ends) |
| MySQL | a client connects on the socket (the InnoDB buffer pool's background reload, if any, is not waited) |
| MongoDB | `ping` answers (the shop's restart waits for a writable primary) |
| SQLite | the connection is open and its `journal_mode` query has read the header |
| WaveDB | see below: the timed cold open |

The reconnect and statement preparation of the client are outside the window.
The readiness poll backs off from 5 ms to 100 ms (it was a flat 100 ms, which
would round every reopen to a multiple of it).

**Schema (no bump: additive, `wavedb-bench/2`).** A row-level `reopen` object,
absent from older rows: `at` (the phase it precedes), `cache` (`cold`: files
dropped first; `warm`), `kind` (`restart`, or `open` for a store opened in
process), `wall_ns`, the process counters (`read_bytes`, `rchar`,
`read_calls`) and the cage's `read_ios`, `write_ios`, `device_read_bytes`,
`device_write_bytes`, sampled like a phase's (§8, §15; a restarted server's
`/proc/<pid>/io` tree starts at zero, so the new tree is the start's). Each
entry of `opens` gained the same four request/device fields. The server's
resident memory after the reopen is **not** recorded: footprints are bytes on
disk and nothing in the suite samples a process's RSS.

**WaveDB.** Its `read_disk` boundary does not restart the store (it drains,
evicts and drops the page cache), so there is no start to time there. Its
`reopen` is the row's timed open of the store's files as the workload left
them, the page cache dropped first, from the disk (`opens`, §12 `written`,
cold): the single, multi and object rows alike (the object row's gateway is
started before the window and its reads are in the cage's counters). That
store state is the end of the run, not the instant of the boundary.

**Shop.** Its restart after the write phases does not drop the page cache and
is left as it is; it is timed the same way and recorded flagged `warm`
(`at: profile`). WaveDB's shop row, which evicts instead of restarting, takes
the warm second open of its `opens`. The shop's `reopen` is stored but not in
the tables.

`post-benchs` adds `reopen ms`, `reopen disk MB` and `reopen disk IO` at the
end of the micro table (before `peak MB`), with a chart per run and in the
WaveDB history, lower is better; a row without the record shows a dash. Bytes
and requests are the reads, from the same source as `disk B` and `disk IO`.

**A bug found on the way.** `socket::release` removed the socket's parent
whenever it lay under `/tmp`, which for a near socket is the run directory: a
row run with `TMPDIR=/tmp` lost the server's data at its first restart (the
bench disk's `TMPDIR` is elsewhere, so recorded rows were unaffected). It now
removes only `/tmp/wdb-<16 hex>`.

## Alternatives

- **Keep the run as the unit and add a peer-result cache beside it.** Rejected:
  the cache key would have to be derived from a run record that mixes every
  system's inputs together, so it would either over-invalidate (and buy
  nothing) or under-invalidate (and serve a MySQL row measured under a
  different cage). The identity has to live on the row because the inputs do.
- **Peer results as Nix derivations.** Rejected — see §1. A duration measured
  inside `nix-daemon`'s sandbox was not measured in this suite's cage, and
  presenting it as reproducible because it came from a derivation is worse than
  not caching at all.
- **A thread pool over one shared queue instead of key-partitioned
  consumers.** Rejected: `ShardStore` remembers absence, which is only sound
  while a record has exactly one holder. A shared queue would be measuring an
  engine configuration that is not merely untuned but incorrect.
- **`N = 4` consumers (one per CPU), with the generator sharing a core.**
  Rejected: it makes the generator's scheduling latency part of every timed
  window, and the phase then measures the harness under contention.
- **Drop the `shop` workload to halve the matrix.** Rejected explicitly by
  decision: `shop` is the workload with a natural partition (one `Product`
  collection per `Shopping`) and therefore the one where the multi-consumer row
  is meaningful rather than synthetic.
- **Generate the whole dataset into RAM before each phase, instead of a
  generator thread.** Rejected: ~25 MB at the small tier is affordable and
  ~600 MB at `large` is not — it would not fit the 500 MB budget, so the
  technique does not survive the sizes the suite exists to reach.
- **Let the fill run inside the cage for consistency.** Rejected on evidence:
  0060 measured a fill as *faster* at 500 MB than at 10 G, because a fill is
  write-bound and extra RAM only defers writeback into one cliff. But that
  finding was taken with a 64 MiB page cache and a caller-driven record cache;
  §6 changes both, and the fill is a build either way. The honest statement is
  that the fill's configuration is chosen for build throughput and is
  deliberately **not** a measured configuration.

## A measurement bug this restructure found

RFC 0060.s update phase drew keys uniformly **with replacement** and built each
new value as `thing_v2(n, seed)` — a pure function of the row and the seed. So
the second update of a row wrote byte-identical values, and InnoDB turns an
all-columns-unchanged `UPDATE` into a no-op. At 50 000 updates over 100 000
rows about **21%** of MySQL.s update phase was work it skipped and its peers
did, and the recorded `mysql` update numbers are flattered by exactly that
much.

It surfaced because the RFC 0065 driver checks that an update touched a row,
where the old adapter did not look. The fix is in the generator: values are
salted by the draw ordinal (`schema::thing_v2_at`), so every update is a real
write on every system. Update columns measured before and after this change
are not comparable, which is one more thing `dataset_revision` exists to say.

## Open questions

1. **How long does `huge` actually take to fill, and does it fit a derivation
   at all?** This is 0060's open question 4, unanswered and now load-bearing.
   §6's caches should move it by a large factor; if a `huge` WaveDB fill still
   runs into days, the tier needs a build-outside-and-import path rather than a
   builder.
2. **Does `page_cache_bytes` at ~6 GiB actually help a fill?** The page cache
   holds *settled* images and a fill is almost pure write; the record cache is
   the layer that should dominate. Worth measuring at `small` before either
   number is cast into `params.nix`.
3. **What is the right `record_cache_bytes` for the measured rows?** The bench
   currently passes 96 MB against a 500 MB cage. Once it is a `StoreOptions`
   field rather than a call site, the question "is 96 the right number" becomes
   answerable by sweeping it — and a sweep produces rows, which is exactly what
   §1 is for.
4. **Should the corpus be pruned?** Table B grows one row per commit per
   configuration forever. Probably not for a long time (a row file is ~2 KB),
   but the answer should be "no, and here is the arithmetic" rather than
   silence.
5. **Is one sharded workload enough?** `shop` is now the only workload that
   can produce a `wavedb/multi` row (§3), so the sharded engine is priced
   against exactly one access pattern — a realistic one, but one. A second
   multi-collection workload would triangulate; whether that is worth a third
   adapter set is not decided here.
6. **The off-standard `8c-15835m` lane** (uncaged, 8 CPUs, 16.6 GB, `--force`)
   is now irreproducible and holds no peer numbers. Keep it as history or drop
   it? Not decided here.

## Phasing

| Phase | Content | Priority |
|---|---|---|
| **1** | The split: `bench` supervisor + `bench-row`, one cage per row, row identity and the `results/rows/` corpus. Peers reused. Existing adapters unchanged, `N = 1` throughout. This alone delivers the adoption win. | **first** |
| **2** | The producer/consumer harness, `N = 3`, the generator-as-router, and the throughput/latency split in `metrics.rs`. The first genuine `wavedb/multi` row. | **first** |
| **3** | `StoreOptions.{page_cache_bytes, record_cache_bytes}`, the filtered `bench-gen` source, tier revisions, and the `large` tier built. | high |
| **4** | Read counters (`read_bytes` + `rchar`) and the `read amp` column. Small; can land with any phase. | high |
| **5** | The `huge` tier, gated on open question 1. | later |
| **6** | The three rendered tables, with B (evolution) as the headline. Needs a few commits' worth of rows to be worth looking at. | after 1–3 |
