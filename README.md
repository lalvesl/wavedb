<div align="center">

# 🌊 WaveDB

**The database you compile into your app.**

Key-value, queue, semi-relational, history and sync in one Rust crate. The same
schema runs in the browser, in the app and on the server.

[![Rust 1.99](https://img.shields.io/badge/rust-1.99-orange?logo=rust)](rust-toolchain.toml)
[![Edition 2024](https://img.shields.io/badge/edition-2024-orange)](Cargo.toml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](Cargo.toml)
[![unsafe: forbidden](https://img.shields.io/badge/unsafe-forbidden-success)](docs/development_standards.md)
[![Status: research](https://img.shields.io/badge/status-research%20%2F%20pre--release-yellow)](#status)

[Why](#why) · [Show me the code](#show-me-the-code) · [Numbers](#numbers) ·
[How it works](#how-it-works) · [Run it](#run-it) · [Roadmap](#roadmap) ·
[Docs](#documentation)

</div>

---

> _Technology moves like ocean waves. HTML left the server for the browser
> and came back with Next.js. Languages went from compiled to interpreted
> and are going back to compiled. Each wave comes back carrying what the
> last one learned._
>
> WaveDB catches the database on that return: the engine goes back inside
> the application, and it keeps what the last wave taught us. It still has
> a server, durability, object storage and live sync.

## Why

Application reads nearly always ask the same thing: *this user's data*, and
often *this one parent's children*. SQL stores rows **by table**, so every
tenant's orders share the same pages, and the tenant comes back as a filter
in every query:

```sql
SELECT * FROM orders WHERE user_id = 42 AND amount > 100;  -- one tenant, many joins later…
```

The bytes you asked for are scattered among bytes nobody asked for. You pay
for it in cache misses, IOPS and a buffer pool sized in gigabytes.

WaveDB starts from the read. **Data is partitioned by owner from the first
byte.** The tenant is bound once, when you connect, and is never a predicate
again. A collection's records are reached through their own key range.
There is no ORM, no DTO layer and no query DSL, because **your Rust schema
crate is the protocol**.

## Highlights

|  |  |
|---|---|
| 🦀 **Embedded, typed by your code** | `#[wavedb]` on a struct gives it storage, wire codec, identity and client stubs. Nothing to keep in sync. |
| 🌐 **Full stack, one schema** | Native apps, the browser (WASM + IndexedDB) and the node all compile the same crate. Feature flags keep server code out of client binaries at compile time. |
| ⚡ **Near-zero-cost writes** | Inserts, updates and removes go to a RAM log and return. A settle every 200 ms writes them in place, *in the middle* of ordered pages, without reading the disk first. |
| 💾 **Durability per call** | Relaxed by default. Every write has a `_durable` twin (`save_durable`, `insert_durable`, …) that returns once its batch is behind one `fsync`. There is no journal, and a reopen replays nothing. |
| 🕰️ **History built in** | A save never destroys bytes. Every version is chained by instant (who, when, which permission), and a record's timeline can be walked. |
| ☁️ **Disk or S3** | Pages can live in an S3-compatible object store, with the disk as a cache, or in object mode with no disk at all. A lost disk reopens from the bucket alone. |
| 🔄 **Live sync** | `watch_unique` / `watch_collection` over one WebSocket per identity, or over plain HTTP polls. Reconnects catch up by navigation and keep no session state on the node. |
| 🔒 **Exposure is an allowlist** | `expose_server!` *is* the registry. An unlisted type or function is refused exactly like an unknown one. |
| 🧱 **No `dyn`, no serde, no `unsafe`** | Dispatch is a generated `match` on a 64-bit `STRUCT_HASH`, bytes are the hand-designed `WaveWire` format, and `unsafe` lives in one small audited crate. |

## Show me the code

**1. The schema crate.** Your schema compiles into both the client and the node.

```rust
use wavedb::prelude::*;

/// Unique: exactly one live record per tenant, at a computable address.
#[wavedb]
pub struct ContactBook {
    pub owner: String,
    pub contacts: <Contact as WaveDbStruct>::PivotId, // a handle to a collection
}

/// NonUnique: many per tenant.
#[wavedb(NonUnique)]
#[wavedb::pivot(city)]            // secondary index → `by_city`
pub struct Contact {
    #[wavedb::list]               // a declared, ordered copy → `listed_by_name`, paging, length
    pub name: String,
    pub phone: String,
    pub city: String,
}

/// Filtered reads are server functions. They run on the node and are called like local fns.
#[server]
pub async fn contacts_in(db: &Db, city: String) -> Result<Vec<Wire<Contact>>> {
    let book = ContactBook::get(db).await?.ok_or_else(|| Error::not_found("no book"))?;
    Contact::collection(book.view()?.contacts).by_city(db, &city).try_collect().await
}

// The allowlist IS the registry: only these are reachable over the wire.
wavedb::expose_server! { fn contacts_in, ContactBook, Contact }
wavedb::expose_client! { fn contacts_in, ContactBook, Contact }
```

**2. The node.** Each worker owns its shards and accepts its own connections.

```rust
Server::new(REGISTRY).data_dir("./data").serve("0.0.0.0:4780").await?;
```

**3. The client.** It connects, attaches a local write-through cache and starts working.

```rust
let db = Db::open(CLIENT_REGISTRY, "127.0.0.1:4780", user, tenant, "my-app").await?;

let book = ContactBook::get(&db).await?;                    // one lookup, no index walk
let contacts = Contact::collection(pivot);
let id = contacts.insert(&db, &ada).await?;                  // node-minted id, stable for life
contacts.insert_durable(&db, &grace).await?;                 // answered once it is on disk
let porto = contacts_in(&db, "Porto".into()).await?;         // runs on the node
let mut live = db.watch_collection::<Contact>(pivot).await?; // pushed as it changes
```

The [`showcase`](examples/showcase/README.md) example runs the whole surface
as two processes: nested collections, indexes, server functions, watches,
version history, conflict-safe saves and offline reads.

## Numbers

These come from the micro bench (`benches/`): 200,000 records in relaxed
mode, with every system on the same SATA SSD and in the same 500 MB cgroup
cage. Run `2026-12-04T21-14Z`, commit `640546e`.

| ops / second | **wavedb / multi** | **wavedb / single** | SQLite | PostgreSQL | MySQL |
|---|---:|---:|---:|---:|---:|
| insert | **93,480** | **23,158** | 4,336 | 11,562 | 6,569 |
| read (hot) | **1,955,239** | **561,663** | 109,747 | 21,867 | 14,219 |
| read (disk) | **293,003** | **110,754** | 19,614 | 11,081 | 10,550 |
| update | **16,524** | 8,478 | 6,516 | 15,046 | 5,228 |

- **single** is embedded on one thread, like SQLite. **multi** is a node
  with 4 workers in the same process. PostgreSQL and MySQL are servers
  reached over a unix socket, so they pay a round trip that an embedded
  engine does not. Compare like with like: [`benches/`](benches/README.md)
  explains the brackets.
- Disk write requests per 1,000 relaxed inserts: wavedb/multi **0.48**,
  wavedb/single **0.75**, Valkey 3.6, PostgreSQL 21, MySQL 57.
- Index RAM needed to serve a lookup in one disk read: roughly **20 KB** for
  WaveDB against about 4.5 MB for PostgreSQL (an estimate, worked out in the
  [talk](docs/presentation)).

**Where it still loses.** The durable single insert runs at 190/s against
SQLite's 428/s. On the shop workload, checkout runs at 5.5k/s against
SQLite's 15.5k/s and order detail at 4.6k/s against 22k/s. Updates still
rewrite the page under their anchor. Each of these has an entry in
[`docs/improvements.md`](docs/improvements.md).

## How it works

```mermaid
flowchart LR
  subgraph app["Your app: native, or the browser through WASM"]
    schema["schema crate<br/>(structs + server fns)"]
    client["wavedb client<br/>local write-through cache"]
  end
  client -- "one CommandFrame<br/>HTTP POST or WebSocket" --> workers
  subgraph node["wavedb node"]
    workers["workers<br/>(Embassy executors)"] --> data["64 data shards<br/>record cache + page index"]
    data --> storage["4 storage shards<br/>settle every 200 ms · one fsync"]
  end
  storage --> disk[("append-only<br/>data files")]
  storage --> s3[("S3-compatible<br/>object store")]
```

**Identity.** Every record has a 128-bit `Id`. A type's identity is a
compile-time SeaHash of its name, shape, fields and index declarations, so
changing a struct makes a *new type*. There are no migrations and no
version fields.

```
[ KEY u64 | TENANT u48 | FLAG 1 | SALT 15 ]
```

**The wire.** Values are `[STACK fixed][HEAP variable]`, little-endian. List
elements can be reached in O(1), and every type has a borrowed *view* that
reads in place: a 64 KiB `Vec<u8>` views in 2.7 ns and decodes in 2.68 µs.
Encoding is one pipeline:
`encode(&v).checked().compress().encrypt()`.

**The write path.** `apply` commits a batch to a RAM log per type and
returns. Every 200 ms a settle writes the changed pages and a header naming
their addresses at the end of the active file. One barrier then makes the
whole batch durable. A reopen finds the newest header and walks back along
its links.

**The page index** ([RFC 0082](rfcs/0082-the-page-index-as-a-tree-of-bit-windows-WIP.md)):

- Pages hold contiguous key ranges. They are found through a radix tree of
  **16-byte nodes** that read windows of the key's bits.
- Each leaf is one block of up to 1,024 quantized 40-bit entries, grouped by
  base block. A leaf costs about 40 B and 1 allocation, where a range used
  to cost about 200 B and 3–4.
- Pointers carry a tag in their top byte, and slices are 8-byte
  `ThinSlice`s.

**The data model.** Records come in two shapes:

- `Unique` has one record per tenant at a computable address.
- `NonUnique` has many records, reached through a `Pivot` that you create
  and hold.

Indexes are `#[wavedb::pivot]` chains. `#[wavedb::list]` is the *only*
opt-in to duplication: it keeps whole records inline, sorted, and can be
paged.

There is a lot more, and each piece has an RFC: object storage, compaction,
deltas, live sync and the client cache. Start at
[`rfcs/README.md`](rfcs/README.md).

### Crates

| Crate | Role |
|---|---|
| [`wavedb`](crates/wavedb/README.md) | Client `Db`, typed calls, write-through cache, watches |
| [`wavedb-macros`](crates/wavedb-macros/README.md) | `#[wavedb]`, `#[server]`, `expose_server!` / `expose_client!` |
| [`wavedb-core`](crates/wavedb-core/README.md) | `Id`, `Metadata`, `Store`, ordered lanes, chains, collections |
| [`wavedb-storage`](crates/wavedb-storage/README.md) | The page engine: settle, page index, compaction, S3 |
| [`wavedb-quick-node`](crates/wavedb-quick-node/README.md) | The node: workers, shard ownership, routing, durability |
| [`wavedb-net`](crates/wavedb-net/README.md) | HTTP/1.1 dumb tunnel, WebSocket, connection manager, sync |
| [`wavedb-wire`](crates/wavedb-wire/README.md) | The `WaveWire` codec, views and pipelines |
| [`wavedb-platform`](crates/wavedb-platform) | Native ⇄ browser seam: time, rand, sockets, S3 client, carriers |
| [`wavedb-wasm`](crates/wavedb-wasm/README.md) | Browser client over IndexedDB |
| [`wavedb-inspect`](crates/wavedb-inspect/README.md) | Read-only inspector for a database directory |
| [`tools`](crates/tools) | `TaggedBox`, `ThinSlice`: the one crate allowed `unsafe` |

## Run it

Everything runs inside the Nix dev shell, with the toolchain pinned to Rust
1.99:

```sh
nix develop

# the tour: a node in one terminal, the client in another
cargo run -p showcase --example node
cargo run -p showcase --example client            # then: -- --poll, or -- --offline

cargo test --workspace                            # the whole suite
nix build .#wasm                                  # the size-optimised browser build
cargo run --manifest-path slides/Cargo.toml       # the talk → http://127.0.0.1:8080/pt-BR/
```

## Roadmap

- [x] Wire codec, identity, data model, history, natural keys, lists
- [x] Page engine without a journal, durability per call, sharded node
- [x] S3-compatible object store: cache, object mode, recovery from the bucket
- [x] Live sync over WebSocket and HTTP, client write-through cache, WASM target
- [ ] **User-parted indexes**: a per-tenant index root loaded on demand, so
      RAM holds only the tenants in use
- [ ] **Disk and S3 on the same pages**, or nearly
- [ ] **Embassy all the way**: a stack known at compile time, for
      predictable cache hits *(in progress)*
- [ ] **Distributed**: ownership per tenant through a conditional write on
      the object store, with requests forwarded to the owner

## Status

🔬 **Research and pre-release.** The engine builds and is tested end to end,
and it is benchmarked on a dedicated machine. It is not released:

- The on-disk format changes freely between commits, with
  `FORMAT_VERSION` pinned at 1.
- An older database is simply unsupported.
- Some READMEs describe the *target* design and carry `> Status:` blocks
  where a mechanism is not built yet.

The RFCs are the source of truth for what has landed.

**Non-goals.** WaveDB is not OLAP, not a general consensus system and not an
ad-hoc SQL engine. Reads are `get`, collection walks and server functions.

## Documentation

- [`rfcs/`](rfcs/README.md): one numbered document per idea, each with its
  status and the alternatives that lost
- [`docs/wire_format.md`](docs/wire_format.md): the byte layout
- [`docs/development_standards.md`](docs/development_standards.md): the
  rules (no `dyn`, no serde, no locks, 350-line files)
- [`docs/improvements.md`](docs/improvements.md): known deferrals, rated by
  difficulty and gain
- [`docs/presentation/`](docs/presentation): the technical talk (pt-BR),
  served by [`slides/`](slides/README.md)
- [`AGENTS.md`](AGENTS.md): the architecture in one page, for humans and
  coding agents

## License

Dual-licensed under **MIT or Apache-2.0**, at your option.

---

<div align="center">

Made by **Lucas Alves de Lima** · [lalvesl.com](https://lalvesl.com)

</div>
