//! What the `layout` end-to-end tests share: a database the example's own
//! types write, the built tool, and the parts of a record as it lists them.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use contact_book::{Contact, REGISTRY};
use futures::executor::block_on;
use wavedb_core::wire::serde_json::{self, Value};
use wavedb_core::{LocalHandle, U48};
use wavedb_storage::{PageStore, StorageRegistry};

const TENANT: u64 = 7;

pub fn contact(n: u32) -> Contact {
    Contact {
        name: format!("Name {n:03}"),
        phone: format!("555-{n:04}"),
        city: ["Lisbon", "Porto", "Faro"][n as usize % 3].to_owned(),
    }
}

/// Inserts, saves that move a record in the list and the index, a removal,
/// several batches, over a store left open.
pub fn write_database(dir: &Path) -> PageStore {
    let store = PageStore::open(dir, &REGISTRY.storage_entries()).unwrap();
    block_on(async {
        let db = LocalHandle::new(&store, U48::new(TENANT).unwrap());
        let col =
            Contact::collection(Contact::create_pivot(&db).await.unwrap());
        let mut ids = Vec::new();
        for n in 0..24 {
            ids.push(col.insert(&db, &contact(n)).await.unwrap());
        }
        store.drain().unwrap();
        for (i, id) in ids.iter().enumerate().take(8) {
            let mut moved = contact(u32::try_from(i).unwrap());
            moved.name = format!("Moved {i:03}");
            col.save(&db, *id, &moved).await.unwrap();
        }
        for id in ids.iter().skip(12).take(3) {
            assert!(col.remove(&db, *id).await.unwrap());
        }
        store.drain().unwrap();
        for n in 100..104 {
            col.insert(&db, &contact(n)).await.unwrap();
        }
        store.drain().unwrap();
    });
    store
}

pub fn tool(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
        .arg("--dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("run the tool")
}

pub fn stdout(dir: &Path, args: &[&str]) -> String {
    let out = tool(dir, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

pub fn listing(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let split = |l: &str| l.split('\t').map(str::to_owned).collect::<Vec<_>>();
    let mut lines = text.lines();
    let header = split(lines.next().expect("a header line"));
    let rows: Vec<Vec<String>> = lines.map(split).collect();
    assert!(
        rows.iter().all(|r| r.len() == header.len()),
        "a cell a column"
    );
    (header, rows)
}

/// One part of a record: its path and its two ranges.
#[derive(Debug, Clone)]
pub struct Part {
    pub path: String,
    pub stack: Option<(usize, usize)>,
    pub heap: Option<(usize, usize)>,
}

pub fn range(at: &str, len: &str) -> Option<(usize, usize)> {
    (at != "-").then(|| (at.parse().unwrap(), len.parse().unwrap()))
}

/// The parts of every record a `layout` listing holds, by slot and `at`.
pub fn records(text: &str) -> BTreeMap<(String, usize), Vec<Part>> {
    let (header, rows) = listing(text);
    assert_eq!(
        header,
        [
            "slot",
            "record",
            "path",
            "stack_at",
            "stack_len",
            "heap_at",
            "heap_len"
        ]
    );
    let mut records: BTreeMap<_, Vec<Part>> = BTreeMap::new();
    for r in rows {
        records
            .entry((r[0].clone(), r[1].parse().unwrap()))
            .or_default()
            .push(Part {
                path: r[2].clone(),
                stack: range(&r[3], &r[4]),
                heap: range(&r[5], &r[6]),
            });
    }
    records
}

pub fn inside(range: Option<(usize, usize)>, byte: usize) -> bool {
    range.is_some_and(|(at, len)| (at..at + len).contains(&byte))
}

pub fn under(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
}

/// Every byte of `0..len` is in some part, the parts over one byte are a
/// chain (each under the one before it), and none lies past `len`.
pub fn assert_tiles(parts: &[Part], len: usize, label: &str) {
    for p in parts {
        for (at, n) in [p.stack, p.heap].into_iter().flatten() {
            assert!(at + n <= len, "{label}: {} past the value", p.path);
        }
    }
    for byte in 0..len {
        let mut over: Vec<&Part> = parts
            .iter()
            .filter(|p| inside(p.stack, byte) || inside(p.heap, byte))
            .collect();
        assert!(!over.is_empty(), "{label}: byte {byte} in no part");
        over.sort_by_key(|p| p.path.len());
        for pair in over.windows(2) {
            assert!(
                under(&pair[1].path, &pair[0].path),
                "{label}: byte {byte} in {} and {}",
                pair[0].path,
                pair[1].path
            );
        }
    }
}

/// `page`'s records of an address: `(slot name, at, len)`.
pub fn page_records(dir: &Path, addr: &str) -> Vec<(String, usize, usize)> {
    let page: Value =
        serde_json::from_str(&stdout(dir, &["page", addr])).unwrap();
    let sections = page["sections"]
        .as_array()
        .map_or_else(|| vec![page.clone()], Clone::clone);
    let mut out = Vec::new();
    for s in &sections {
        let name = s["slot"]["name"].as_str().unwrap_or("-").to_owned();
        for r in s["records"].as_array().into_iter().flatten() {
            out.push((
                name.clone(),
                usize::try_from(r["at"].as_u64().unwrap()).unwrap(),
                usize::try_from(r["len"].as_u64().unwrap()).unwrap(),
            ));
        }
    }
    out
}

pub fn paths(parts: &[Part]) -> Vec<&str> {
    parts.iter().map(|p| p.path.as_str()).collect()
}
