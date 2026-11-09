//! The benchmark databases' inspect tool (RFC 0089): `wavedb-inspect` over the
//! benchmark schema's registry (`Thing` and the shop types).
//!
//! ```text
//! cargo build --release --features inspection --bin bench-inspect
//! bench-inspect --dir <kept database> pages
//! ```

use std::process::ExitCode;

fn main() -> ExitCode {
    wavedb_inspect::run(wavedb_bench::inspect_registry::InspectRegistry)
}
