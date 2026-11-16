//! The inspect tool's listings are ordered by storage shard, then address
//! (RFC 0089), over a database of several data shards. Run with
//! `cargo test -p contact-book --features inspection --test inspect_order_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

use std::path::Path;
use std::process::Command;

use contact_book::{Contact, REGISTRY};
use futures::executor::block_on;
use wavedb_core::wire::serde_json::{self, Value};
use wavedb_core::{LocalHandle, U48};
use wavedb_storage::{
    PageStore, StorageRegistry, StoreOptions, open_shards_with,
};

const TENANT: u64 = 7;

fn contact(n: u32) -> Contact {
    Contact {
        name: format!("Name {n:03}"),
        phone: format!("555-{n:04}"),
        city: ["Lisbon", "Porto", "Faro"][n as usize % 3].to_owned(),
    }
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
        .arg("--dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("run the tool");
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn listing(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let split = |l: &str| l.split('\t').map(str::to_owned).collect::<Vec<_>>();
    let mut lines = text.lines();
    let header = split(lines.next().expect("a header line"));
    (header, lines.map(split).collect())
}

fn column(header: &[String], name: &str) -> usize {
    header.iter().position(|c| *c == name).expect(name)
}

fn json_lines(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect()
}

/// Four data shards through two storage shards, each written in several
/// rounds so every one has a chain of headers.
fn write_sharded(dir: &Path) -> Vec<PageStore> {
    let options = StoreOptions {
        storage_shards: 2,
        ..StoreOptions::default()
    };
    let stores =
        open_shards_with(dir, &REGISTRY.storage_entries(), options, 4, 2)
            .unwrap();
    block_on(async {
        for round in 0..4_u32 {
            for store in &stores {
                let db = LocalHandle::new(store, U48::new(TENANT).unwrap());
                let col = Contact::collection(
                    Contact::create_pivot(&db).await.unwrap(),
                );
                for n in 0..5 {
                    col.insert(&db, &contact(round * 100 + n)).await.unwrap();
                }
                store.drain().unwrap();
            }
        }
    });
    stores
}

fn hex(cell: &str) -> u64 {
    u64::from_str_radix(cell.trim_start_matches("0x"), 16).unwrap()
}

/// The (sshard, addr) of each row, as numbers.
fn keys(text: &str) -> Vec<(u64, u64)> {
    let (header, rows) = listing(text);
    let (s, a) = (column(&header, "sshard"), column(&header, "addr"));
    rows.iter()
        .map(|r| (r[s].parse().unwrap(), hex(&r[a])))
        .collect()
}

#[test]
fn listings_come_by_storage_shard_then_address() {
    let dir = tempfile::tempdir().unwrap();
    let _stores = write_sharded(dir.path());
    let dir = dir.path();

    let headers = keys(&stdout(dir, &["headers"]));
    assert!(headers.iter().any(|k| k.0 == 1), "both storage shards");
    assert!(headers.len() > 4);
    let mut want = headers.clone();
    want.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    assert_eq!(headers, want, "sshard, then address newest first");

    let pages = keys(&stdout(dir, &["pages", "--all"]));
    let mut want = pages.clone();
    want.sort_unstable();
    assert_eq!(pages, want, "sshard, then address in file order");

    let ranges = keys(&stdout(dir, &["alloc", "--ranges"]));
    let mut want = ranges.clone();
    want.sort_unstable();
    assert_eq!(ranges, want);

    // JSON Lines come in the text's order
    let json: Vec<(u64, u64)> =
        json_lines(&stdout(dir, &["--json", "headers"]))
            .iter()
            .map(|v| {
                (
                    v["sshard"].as_u64().unwrap(),
                    hex(v["addr"].as_str().unwrap()),
                )
            })
            .collect();
    assert_eq!(json, headers);
}
