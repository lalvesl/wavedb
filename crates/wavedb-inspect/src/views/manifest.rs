//! `manifest`: the MANIFEST as one row.

use wavedb_core::inspect::Registry;
use wavedb_storage::inspection::ManifestOrigin;

use super::Output;
use crate::ctx::Ctx;
use crate::fmt::number;
use crate::node::{Cell, Table};

pub fn view<R: Registry>(ctx: &Ctx<'_, R>) -> Output {
    let m = &ctx.snap.manifest;
    let mut table = Table::new(&[
        "version",
        "data_shards",
        "storage_shards",
        "per_storage",
        "object_backed",
        "source",
        "seed",
    ]);
    let seed = m
        .seed
        .iter()
        .map(|w| number(u128::from(*w)))
        .collect::<Vec<_>>()
        .join(".");
    table.push(vec![
        Cell::num(u64::from(m.version)),
        Cell::count(m.data_shards),
        Cell::count(m.storage_shards),
        Cell::count(m.per_storage),
        Cell::flag(m.object_backed),
        Cell::text(match m.origin {
            ManifestOrigin::Dir => "dir",
            ManifestOrigin::Bucket => "bucket",
            ManifestOrigin::Files => "files",
        }),
        Cell::text(seed),
    ]);
    Output::Table(table)
}
