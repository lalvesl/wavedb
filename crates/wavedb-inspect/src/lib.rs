//! `wavedb-inspect` — a read-only view of a WaveDB database (RFC 0089).
//!
//! A page knows its keys and its bytes, not its types; the schema does. So
//! the tool is a library, and an application builds a binary of its own
//! around the registry `expose_server!` emits (`InspectRegistry`):
//!
//! ```ignore
//! fn main() -> std::process::ExitCode {
//!     wavedb_inspect::run(my_schema::InspectRegistry)
//! }
//! ```
//!
//! Listings are text (a header line, then a line an item, columns separated
//! by tabs), `page` is indented JSON, `--json` gives JSON Lines for any view.
//! Errors go to stderr with a nonzero exit; stdout holds data only. See
//! `README.md` for the views.
//!
//! **Off by default.** The crate is empty unless its feature `inspection` is
//! on, which turns on `wavedb-wire/inspection` (serde) and
//! `wavedb-storage/inspection` for the whole build — so an application's
//! workspace builds its inspect binary on its own and keeps the feature out
//! of its server, client and wasm builds.

#![cfg(feature = "inspection")]
#![forbid(unsafe_code)]

mod cli;
mod ctx;
mod error;
mod fmt;
mod node;
mod parse;
mod pretty;
mod slots;
mod value;
mod views;

use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use clap::Parser;
pub use wavedb_core::inspect::{Registry, TypeInfo, WriteError};
use wavedb_storage::inspection::Snapshot;

use crate::cli::Cli;
use crate::ctx::Ctx;
pub use crate::error::Error;
use crate::slots::Slots;

/// Run the tool over `args` (the program name first), writing data to `out`.
///
/// # Errors
/// The command line cannot be answered ([`Error::Usage`]), the database
/// cannot be read, or `out` fails.
pub fn run_with<R, I, W>(
    registry: &R,
    args: I,
    out: &mut W,
) -> Result<(), Error>
where
    R: Registry,
    I: IntoIterator<Item = std::ffi::OsString>,
    W: Write,
{
    let cli =
        Cli::try_parse_from(args).map_err(|e| Error::Usage(e.to_string()))?;
    run_cli(registry, &cli, out)
}

fn run_cli<R: Registry, W: Write>(
    registry: &R,
    cli: &Cli,
    out: &mut W,
) -> Result<(), Error> {
    if cli.s3.is_some() {
        return Err(Error::Usage(
            "--s3 is not built yet (RFC 0089 phase 4): use --dir".into(),
        ));
    }
    let dir = cli.dir.as_deref().ok_or_else(|| {
        Error::Usage("give the database: --dir <PATH>".into())
    })?;
    let snap = Snapshot::open(dir)?;
    let ctx = Ctx {
        snap: &snap,
        registry,
        slots: Slots::new(registry),
        storage: cli.storage_shard,
        data: cli.data_shard,
    };
    views::run(&ctx, &cli.view)?.write(cli.json, out)?;
    out.flush()?;
    Ok(())
}

/// The program: parse `std::env::args`, print to stdout, exit 0, or print
/// the error on stderr and exit 1 (2 for a command line clap refuses).
/// A closed pipe (`| head`) ends quietly.
#[must_use]
#[allow(clippy::needless_pass_by_value)] // the binary hands its registry over
pub fn run<R: Registry>(registry: R) -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(if e.use_stderr() { 2 } else { 0 });
        }
    };
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    match run_cli(&registry, &cli, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.is_broken_pipe() => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wavedb-inspect: {e}");
            ExitCode::FAILURE
        }
    }
}
