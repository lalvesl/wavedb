//! The registry of every WaveDB type the benchmark stores (RFC 0089 §1): the
//! micro workload's `Thing` and the shop's three, from `expose_server!` — the
//! only place the match over their hashes is written. Compiled under
//! `inspection` alone; nothing here is reachable from a row.

use crate::schema::Thing;
use crate::shop::{Product, Shopping, User};

wavedb_macros::expose_server! {
    Thing,
    User,
    Shopping,
    Product,
}
