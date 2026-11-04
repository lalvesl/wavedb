//! The contact book's inspect tool (RFC 0089): `wavedb-inspect` over this
//! schema's registry.
//!
//! ```text
//! cargo build -p contact-book --features inspection --bin contact-book-inspect
//! contact-book-inspect --dir <data dir> pages
//! ```

use std::process::ExitCode;

fn main() -> ExitCode {
    wavedb_inspect::run(contact_book::InspectRegistry)
}
