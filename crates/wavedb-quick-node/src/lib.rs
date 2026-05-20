//! `wavedb-quick-node` — the serving + storage node.
//!
//! **Server and database are the same binary.** A node links a schema
//! crate's `expose_server!` output (`REGISTRY`) — which carries both halves
//! it needs: the dispatch surface ([`Exposure`]) and the storage surface
//! ([`StorageRegistry`], the [`StructStorage`] slots to open the engine with)
//! — binds an HTTP POST socket, and serves records out of its sharded
//! database (`MANIFEST` + `storage/xx`, one `PageStore` per data shard — RFCs 0067, 0073).
//!
//! ```no_run
//! # async fn run<E>(registry: E) -> wavedb_quick_node::Result<()>
//! # where E: wavedb_quick_node::NodeTasks + wavedb_storage::StorageRegistry {
//! wavedb_quick_node::Server::new(registry)
//!     .data_dir("./data")
//!     .serve("0.0.0.0:7700")
//!     .await
//! # }
//! ```
//!
//! **Single node for now.** A write is durable once the settle carrying it
//! is (RFC 0072): within a tick, or before it returns for a durable one. The ring / gossip / replication / failover machinery the
//! README describes is the target design, deferred.
//!
//! [`Exposure`]: wavedb_core::expose::Exposure
//! [`StorageRegistry`]: wavedb_storage::StorageRegistry
//! [`StructStorage`]: wavedb_storage::StructStorage

// No unsafe code in this crate: `unsafe` lives in `crates/tools` alone
// (and the storage probe's counting allocator, under its `probe` feature).
#![forbid(unsafe_code)]
// The node runs each thread on one Embassy executor (see `serve`, RFC 0066),
// so the `Store`-generic engine futures are deliberately non-`Send` — an
// internal node seam, not a public `Send`-bounded API. Same stance
// `wavedb-core` and `wavedb-storage` take with their engine seams.
#![allow(clippy::future_not_send)]

#[doc(hidden)]
#[path = "rt.rs"]
pub mod __rt;
pub mod dispatch;
pub mod edge;
pub mod error;
mod serve;
mod serve_ws;
pub mod shard;
mod storage_config;
mod subscribe;
pub mod upkeep;
mod ws_read;

use std::future::{Future, pending};
use std::net::SocketAddr;
use std::path::PathBuf;

use embassy_futures::select::{Either, select};
use wavedb_platform::io::Listener;
use wavedb_storage::{StorageRegistry, StoreOptions};

pub use error::{Result, ServerError};

/// Implemented for a schema's `ServerRegistry` by `expose_server!` — the
/// node's tasks, made concrete for that registry (RFC 0066).
pub use __rt::NodeTasks;
pub use upkeep::{Compaction, Maintenance, UtcTime};

/// A node, configured but not yet bound.
///
/// `E` is a schema crate's `expose_server!` registry: it is the
/// [`Exposure`](wavedb_core::expose::Exposure) dispatch surface, the
/// [`StorageRegistry`] that names the engine's per-type slots, and — through
/// [`NodeTasks`] — the node's tasks made concrete for it.
#[derive(Debug, Clone)]
pub struct Server<E> {
    registry: E,
    data_dir: PathBuf,
    maintenance: Maintenance,
    secret: Option<[u8; 32]>,
    store: StoreOptions,
    /// No disk at all: the database lives in the object store alone
    /// ([`Server::object_mode`]).
    diskless: bool,
    /// Workers to serve on — see [`Server::threads`].
    threads: usize,
}

/// A node that has opened its engine and bound its socket — ready to
/// [`run`](Bound::run). Splitting bind from run lets a caller read the
/// [`local_addr`](Bound::local_addr) first (tests bind port 0).
pub struct Bound<E> {
    registry: E,
    /// One per worker, on one address (fewer where the platform cannot
    /// spread connections — `Listener::bind_many`).
    listeners: Vec<Listener>,
    /// The database's data shards, in shard order — opened here, and handed
    /// to the workers that will own them when serving starts (RFC 0067
    /// step 4). Until then [`route`](Bound::route) may seed through them.
    stores: Vec<wavedb_storage::PageStore>,
    /// Workers to serve on — see [`Server::threads`].
    threads: usize,
    maintenance: Maintenance,
    secret: [u8; 32],
}

/// Storage shards a node's new database is created with (RFC 0073): its 64
/// data shards write through four sets of data files, four `fsync`s per
/// tick at most.
pub const DEFAULT_STORAGE_SHARDS: usize = 4;

impl<E> Server<E>
where
    E: NodeTasks + StorageRegistry,
{
    /// Configure a node around a schema registry. Data goes to `./data`
    /// until [`data_dir`](Self::data_dir) says otherwise.
    #[must_use]
    pub fn new(registry: E) -> Self {
        Self {
            registry,
            data_dir: PathBuf::from("data"),
            maintenance: Maintenance::default(),
            secret: None,
            store: StoreOptions {
                storage_shards: DEFAULT_STORAGE_SHARDS,
                ..StoreOptions::default()
            },
            diskless: false,
            threads: 1,
        }
    }

    /// The token-signing secret (HMAC key). Without one, a fresh random
    /// secret is drawn at [`bind`](Self::bind) — fine for a single node
    /// (tokens simply die on restart); set it explicitly to survive
    /// restarts or share across processes.
    #[must_use]
    pub const fn secret(mut self, secret: [u8; 32]) -> Self {
        self.secret = Some(secret);
        self
    }

    /// How many worker threads serve the database's shards (RFC 0067).
    /// Default 1.
    ///
    /// The database has a fixed number of data shards — 64, recorded in its
    /// `MANIFEST` at creation — and each worker serves a contiguous range of
    /// them, so the thread count can change between runs without touching a
    /// byte. **Raising this only buys throughput where the owners differ**:
    /// two operations on one owner serialise on the brake wherever they land
    /// (`CONCURRENCY_BRAKE.md`), and the brake's key is the owner — one
    /// collection, or one Unique type under one tenant. Each worker costs a
    /// thread, and owns the stores of its shards outright.
    ///
    /// Clamped to `1..=` the shard count: no worker is not a degraded node, it
    /// is a node that serves nothing.
    #[must_use]
    pub const fn threads(mut self, count: usize) -> Self {
        self.threads = count;
        self
    }

    /// Open the engine and bind a listener per worker, without yet
    /// accepting.
    ///
    /// # Errors
    /// [`ServerError::Storage`] if the engine can't open (busy, corruption),
    /// [`ServerError::Io`] if the socket can't bind.
    // Nothing awaits here since the socket moved to `async-io`, whose bind is
    // synchronous. It stays `async` because bringing a network up is not
    // synchronous everywhere — on `embassy-net` it waits for the link — and
    // callers should not change signature twice (RFC 0066).
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
    pub async fn bind(self, addr: &str) -> Result<Bound<E>> {
        // Recovery runs on as many threads as will serve, each replaying the
        // range of shards its worker will own (RFC 0067 §3).
        // A data file per shard at least, and one per closed file still live
        // (RFC 0071 §9): the soft limit a process starts with is often far
        // below them. Best effort — a system that refuses leaves the limit
        // where it was, and a file past it fails to open as an I/O fault.
        let _ = wavedb_platform::limits::raise_open_files();
        let entries = self.registry.storage_entries();
        let shards = wavedb_core::placement::DEFAULT_SHARDS;
        let stores = if self.diskless {
            wavedb_storage::open_object_shards(
                &entries,
                self.store,
                shards,
                self.threads.max(1),
            )?
        } else {
            wavedb_storage::open_shards_with(
                &self.data_dir,
                &entries,
                self.store,
                shards,
                self.threads.max(1),
            )?
        };
        let threads = self.threads.clamp(1, stores.len().max(1));
        let listeners = Listener::bind_many(addr, threads)?;
        // Publish for the token-minting helpers (`wavedb::auth`) — one node
        // per process, like the engine's storage slots. The secret is
        // whatever the *first* open installed: an in-process reopen keeps
        // verifying the tokens it already issued.
        wavedb_net::auth::set_node_secret(
            self.secret.unwrap_or_else(random_secret),
        );
        let secret = *wavedb_net::auth::node_secret()
            .unwrap_or_else(|| unreachable!("just installed"));
        Ok(Bound {
            registry: self.registry,
            listeners,
            stores,
            threads,
            maintenance: self.maintenance,
            secret,
        })
    }

    /// Open, bind, and serve until the listener faults — the one-call path.
    ///
    /// # Errors
    /// As [`bind`](Self::bind), plus a fatal accept fault while serving.
    pub async fn serve(self, addr: &str) -> Result<()> {
        self.bind(addr).await?.run().await
    }
}

impl<E> Bound<E>
where
    E: NodeTasks,
{
    /// The address the listener actually bound (resolves an `:0` request).
    ///
    /// # Errors
    /// [`ServerError::Io`] if the socket address can't be read.
    pub fn local_addr(&self) -> Result<SocketAddr> {
        let first = self.listeners.first().ok_or_else(|| {
            ServerError::Io(std::io::Error::other("no listener bound"))
        })?;
        Ok(first.local_addr()?)
    }

    /// A route onto the opened database for node-side seeding (e.g. creating
    /// a collection `Pivot` before serving, or admin tooling): wrap it in a
    /// [`RouteHandle`](wavedb_core::RouteHandle) and each typed operation
    /// runs on its owner's data shard. Ordinary requests never touch this;
    /// they route through [`run`](Self::run). Seeding writes bypass the
    /// notify wrapper, so they raise no live events — subscriptions predate
    /// serving anyway.
    #[must_use]
    pub fn route(&self) -> shard::Seeder<'_, E> {
        shard::Seeder::new(self.registry, &self.stores)
    }

    /// Accept and serve connections until the listener faults (runs forever
    /// under normal operation). A background maintenance task settles
    /// queued writes into durable batches every tick, and holds the caches
    /// to budget.
    ///
    /// # Errors
    /// [`ServerError::Net`] on a fatal accept fault.
    pub async fn run(self) -> Result<()> {
        self.run_with_shutdown(pending()).await
    }

    /// Accept and serve connections until `shutdown` resolves, then settle
    /// everything into a durable batch and return —
    /// dropping the engine, which releases every data shard's lock.
    ///
    /// # Errors
    /// [`ServerError::Net`] or [`ServerError::Io`] on a fatal accept fault;
    /// [`ServerError::Storage`] if the final settle fails.
    pub async fn run_with_shutdown(
        self,
        shutdown: impl Future<Output = ()>,
    ) -> Result<()> {
        let (stop, stopped) = async_channel::bounded::<()>(1);
        let (fault, faulted) =
            async_channel::bounded::<ServerError>(self.threads.max(1));
        let ingress = serve::Ingress {
            listeners: self.listeners,
            stop: stopped,
            fault,
        };
        // Each worker takes its stores and a listener (RFC 0067 steps 4–5),
        // and serves on its own carrier; this future only waits for them, so
        // the caller may await it under any executor.
        let (router, closing) = shard::start(
            self.registry,
            self.stores,
            self.secret,
            self.threads,
            self.maintenance,
            Some(ingress),
        )
        .map_err(|e| ServerError::Io(std::io::Error::other(e.to_string())))?;
        // Ours goes: the workers' accept loops and connections hold the live
        // clones, so the queues close once the last of those has ended.
        drop(router);
        let served =
            match select(std::pin::pin!(shutdown), faulted.recv()).await {
                Either::First(()) | Either::Second(Err(_)) => Ok(()),
                Either::Second(Ok(fault)) => Err(fault),
            };
        // Every accept loop stops, then its connections; once none is left
        // anywhere, each worker finishes its last job and closes its stores.
        stop.close();
        // Clean shutdown: everything settled into a durable batch, and every
        // store dropped before its worker answers, so a restart can reopen
        // at once.
        let closed = shard::closed_all(closing).await;
        served?;
        closed.map_err(ServerError::Storage)
    }
}

/// A fresh random 32-byte secret from platform entropy
/// (`wavedb_platform::rand`, infallible natively — and a node is always
/// native). Default for a node given no explicit secret.
fn random_secret() -> [u8; 32] {
    wavedb_platform::rand::secret32()
        .unwrap_or_else(|_| unreachable!("native entropy is infallible"))
}
