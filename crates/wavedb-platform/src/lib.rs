//! `wavedb-platform` — the native ⇄ browser seam.
//!
//! Everything above this crate is target-independent: core mints ids, net
//! frames requests, the client streams replies — none of them may name
//! `SystemTime`, a socket, or `fetch`. This crate owns the per-target
//! facts behind one API compiled two ways:
//!
//! - [`time`] — the wall clock (`SystemTime` / `Date.now()`). On
//!   wasm32-unknown-unknown `SystemTime::now()` **panics at runtime**, so
//!   this seam is correctness, not style;
//! - [`rand`] — entropy (`RandomState` hasher keys / `crypto.getRandomValues`);
//! - [`http`] — the **client half** of the dumb tunnel (hand-rolled HTTP/1.1
//!   POST over `TcpStream` / browser `fetch` + `Request` with a streamed
//!   response body);
//! - [`ws`] — the **client half** of the WebSocket transport (hand-rolled
//!   RFC 6455 over `TcpStream` / the browser's own `WebSocket` object);
//! - `task` — browser only: background tasks for the connection manager
//!   (`wasm_bindgen_futures::spawn_local`); natively that is [`carrier`];
//! - [`io`] — sockets, native only (RFC 0066): the one place a TCP socket is
//!   named; every protocol above is generic over `embedded-io-async`;
//! - [`carrier`] — native only (RFC 0066): an OS thread running one Embassy
//!   executor, whose tasks come from static pools;
//! - [`s3`] — native only (RFC 0070): the client half of an S3-compatible
//!   bucket — ranged GET, conditional PUT, DELETE, a one-key LIST, all
//!   signed (SigV4);
//! - [`cpu`] — usable parallelism (the affinity mask and container quota this
//!   process actually has / a constant 1, the browser having no threads).
//!
//! Same module paths, same signatures, two implementations — conditional
//! compilation is the dispatch (no traits, no `dyn`). The server halves of
//! both transports stay in `wavedb-net`: a node is never a browser.

// No unsafe code in this crate: `unsafe` lives in `crates/tools` alone
// (and the storage probe's counting allocator, under its `probe` feature).
#![forbid(unsafe_code)]
// Browser futures hold `JsValue`s, which are never `Send`; the native client
// path runs on the same current-thread model as the engine. Established
// stance across the workspace.
#![allow(clippy::future_not_send)]

#[cfg(not(target_arch = "wasm32"))]
pub mod carrier;
pub mod cpu;
pub mod error;
pub mod http;
#[cfg(not(target_arch = "wasm32"))]
pub mod io;
#[cfg(not(target_arch = "wasm32"))]
pub mod limits;
#[cfg(not(target_arch = "wasm32"))]
mod listen;
pub mod rand;
#[cfg(not(target_arch = "wasm32"))]
pub mod s3;
#[cfg(target_arch = "wasm32")]
pub mod task;
pub mod time;
pub mod ws;

pub use error::{Error, Result};
