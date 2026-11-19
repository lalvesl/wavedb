//! What the `index` end-to-end tests share: a database of several leaves a
//! slot, the built tool, and the counts a drawing, a listing and a document
//! give.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::OnceLock;

use contact_book::{Contact, REGISTRY};
use futures::executor::block_on;
use wavedb_core::wire::serde_json::Value;
use wavedb_core::{LocalHandle, U48};
use wavedb_storage::{PageStore, StorageRegistry};

/// A name of `len` hex digits no compressor shrinks: pages fill and cut.
pub fn blob(n: u32, len: usize) -> String {
    let mut x = u64::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut s = String::new();
    while s.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let _ = write!(s, "{x:016x}");
    }
    s
}

/// A database of several batches whose slots hold several leaves: written
/// once, closed (a store dropped settles what it holds), read by every test.
pub fn database() -> &'static Path {
    static DB: OnceLock<tempfile::TempDir> = OnceLock::new();
    DB.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let store =
            PageStore::open(dir.path(), &REGISTRY.storage_entries()).unwrap();
        block_on(async {
            let db = LocalHandle::new(&store, U48::new(7).unwrap());
            let col =
                Contact::collection(Contact::create_pivot(&db).await.unwrap());
            for n in 0..1200 {
                let contact = Contact {
                    name: blob(n, 5000),
                    phone: format!("555-{n:04}"),
                    city: format!("City {}", n % 40),
                };
                col.insert(&db, &contact).await.unwrap();
                if n % 400 == 399 {
                    store.drain().unwrap();
                }
            }
            store.drain().unwrap();
        });
        drop(store);
        dir
    })
    .path()
}

pub fn tool(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
        .arg("--dir")
        .arg(database())
        .args(args)
        .output()
        .expect("run the tool")
}

pub fn stdout(args: &[&str]) -> String {
    let out = tool(args);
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

pub fn column(header: &[String], name: &str) -> usize {
    header.iter().position(|c| c == name).expect(name)
}

/// What a slot index of a data shard counts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub nodes: usize,
    pub leaves: usize,
    pub groups: usize,
    pub entries: usize,
}

pub type Slot = (String, String, String);

/// A tree line without its drawing characters.
pub fn bare(line: &str) -> &str {
    line.trim_start_matches(|c| "│├└─ ".contains(c))
}

/// The counts the headings of a drawing say, and the counts of the lines
/// drawn under each.
pub fn drawn(text: &str) -> (BTreeMap<Slot, Counts>, BTreeMap<Slot, Counts>) {
    let (mut said, mut seen) = (BTreeMap::new(), BTreeMap::new());
    let mut current = None;
    for line in text.lines() {
        if !line.starts_with(['└', '├', '│', ' ']) {
            let words: Vec<&str> = line.split_whitespace().collect();
            let after = |w: &str| {
                let at = words.iter().position(|x| *x == w).unwrap();
                words[at + 1].parse::<usize>().unwrap()
            };
            let slot = (
                words[0].to_owned(),
                words[2].to_owned(),
                words[4].to_owned(),
            );
            said.insert(
                slot.clone(),
                Counts {
                    nodes: after("nodes"),
                    leaves: after("leaves"),
                    groups: 0,
                    entries: after("entries"),
                },
            );
            current = Some(slot.clone());
            seen.insert(slot, Counts::default());
            continue;
        }
        let counts = seen.get_mut(current.as_ref().unwrap()).unwrap();
        match bare(line).split_whitespace().next() {
            Some("node") => counts.nodes += 1,
            Some("leaf") => counts.leaves += 1,
            Some("group") => counts.groups += 1,
            Some("entry") => counts.entries += 1,
            other => panic!("a line of {other:?}: {line}"),
        }
    }
    (said, seen)
}

/// The same counts from the leaf rows of plain `index`.
pub fn from_leaf_rows(text: &str) -> BTreeMap<Slot, Counts> {
    let (header, rows) = listing(text);
    let mut out: BTreeMap<Slot, Counts> = BTreeMap::new();
    for r in rows {
        let key = (
            r[column(&header, "slot")].clone(),
            r[column(&header, "sshard")].clone(),
            r[column(&header, "dshard")].clone(),
        );
        let counts = out.entry(key).or_default();
        counts.leaves += 1;
        counts.groups += r[column(&header, "groups")].parse::<usize>().unwrap();
        counts.entries +=
            r[column(&header, "entries")].parse::<usize>().unwrap();
    }
    out
}

pub fn walk(node: &Value, into: &mut Counts) {
    if node["kind"].as_str().unwrap() == "node" {
        into.nodes += 1;
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, into);
        }
    } else {
        into.leaves += 1;
        into.groups += node["groups"].as_array().unwrap().len();
        into.entries += node["entries"].as_array().unwrap().len();
    }
}

/// `a` against `b` as keys are: padded with zeros to the longer.
pub fn compare(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let n = a.len().max(b.len());
    let pad = |k: &[u8]| {
        let mut v = k.to_vec();
        v.resize(n, 0);
        v
    };
    pad(a).cmp(&pad(b))
}
