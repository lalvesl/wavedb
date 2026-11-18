//! The `layout` view (RFC 0089 phase 5), end to end: a database the example's
//! own types wrote, read through the built `contact-book-inspect` binary.
//! Every live page's records are laid out, and the parts of each tile its
//! value. Run with
//! `cargo test -p contact-book --features inspection --test inspect_layout_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use contact_book::{Contact, REGISTRY};
use futures::executor::block_on;
use wavedb_core::wire::serde_json::{self, Value};
use wavedb_core::{LocalHandle, U48};
use wavedb_storage::{PageStore, StorageRegistry};

const TENANT: u64 = 7;

fn contact(n: u32) -> Contact {
    Contact {
        name: format!("Name {n:03}"),
        phone: format!("555-{n:04}"),
        city: ["Lisbon", "Porto", "Faro"][n as usize % 3].to_owned(),
    }
}

/// Inserts, saves that move a record in the list and the index, a removal,
/// several batches, over a store left open.
fn write_database(dir: &Path) -> PageStore {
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

fn tool(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
        .arg("--dir")
        .arg(dir)
        .args(args)
        .output()
        .expect("run the tool")
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let out = tool(dir, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn listing(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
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
struct Part {
    path: String,
    stack: Option<(usize, usize)>,
    heap: Option<(usize, usize)>,
}

fn range(at: &str, len: &str) -> Option<(usize, usize)> {
    (at != "-").then(|| (at.parse().unwrap(), len.parse().unwrap()))
}

/// The parts of every record a `layout` listing holds, by slot and `at`.
fn records(text: &str) -> BTreeMap<(String, usize), Vec<Part>> {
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

fn inside(range: Option<(usize, usize)>, byte: usize) -> bool {
    range.is_some_and(|(at, len)| (at..at + len).contains(&byte))
}

fn under(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
}

/// Every byte of `0..len` is in some part, the parts over one byte are a
/// chain (each under the one before it), and none lies past `len`.
fn assert_tiles(parts: &[Part], len: usize, label: &str) {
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
fn page_records(dir: &Path, addr: &str) -> Vec<(String, usize, usize)> {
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

fn paths(parts: &[Part]) -> Vec<&str> {
    parts.iter().map(|p| p.path.as_str()).collect()
}

#[test]
fn the_parts_of_every_live_records_tile_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (header, pages) = listing(&stdout(dir, &["pages"]));
    let addr = header.iter().position(|c| c == "addr").unwrap();
    let kind = header.iter().position(|c| c == "kind").unwrap();

    let mut seen = 0;
    let mut slots = std::collections::BTreeSet::new();
    for row in &pages {
        if ["header", "roots"].contains(&row[kind].as_str()) {
            continue;
        }
        let want = page_records(dir, &row[addr]);
        let got =
            records(&stdout(dir, &["layout", &row[addr], "--elements", "all"]));
        for (slot, at, len) in want {
            // An id-only entry (a recency chain) has no part.
            let Some(parts) = got.get(&(slot.clone(), at)) else {
                assert!(
                    slot.contains("recency")
                        || slot.contains("removals")
                        || slot.contains("pivot")
                        || len <= 1,
                    "{slot} at {at} has no part"
                );
                continue;
            };
            assert_tiles(parts, len, &format!("{slot} at {at}"));
            slots.insert(slot);
            seen += 1;
        }
    }
    assert!(seen > 10, "records laid out: {seen}");
    for slot in ["Contact", "Contact.list", "ContactPivot"] {
        assert!(slots.contains(slot), "{slot}: {slots:?}");
    }
}

#[test]
fn an_anchor_lists_its_envelope_then_its_body_by_field_name() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (header, pages) =
        listing(&stdout(dir, &["pages", "--type", "Contact"]));
    let addr = header.iter().position(|c| c == "addr").unwrap();

    let mut checked = [false; 3];
    for row in &pages {
        for ((slot, _), parts) in records(&stdout(dir, &["layout", &row[addr]]))
        {
            let p = paths(&parts);
            match slot.as_str() {
                "Contact" if !checked[0] => {
                    assert_eq!(
                        &p[..3],
                        ["struct_hash", "meta_len", "metadata"],
                        "{p:?}"
                    );
                    assert!(p.contains(&"metadata.succession.tag"));
                    let body = p.iter().position(|x| *x == "body").unwrap();
                    assert_eq!(
                        p[body..],
                        ["body", "body.name", "body.phone", "body.city"]
                    );
                    // The head is 8 bytes of stack, the metadata length 4.
                    assert_eq!(parts[0].stack, Some((0, 8)));
                    assert_eq!(parts[1].stack, Some((8, 4)));
                    assert_eq!(parts[0].heap, None);
                    // The body's strings are in its heap, after its stack.
                    let name = &parts[body + 1];
                    let city = &parts[body + 3];
                    assert_eq!(name.stack.unwrap().1, 4);
                    assert!(name.heap.unwrap().0 > name.stack.unwrap().0);
                    assert!(city.heap.unwrap().0 > name.heap.unwrap().0);
                    checked[0] = true;
                }
                "Contact.list" if !checked[1] => {
                    assert_eq!(&p[..2], ["len", "struct_hash"], "{p:?}");
                    assert_eq!(parts[0].stack, Some((0, 4)));
                    assert_eq!(parts[1].stack, Some((4, 8)));
                    checked[1] = true;
                }
                "ContactPivot" if !checked[2] => {
                    assert_eq!(&p[..2], ["struct_hash", "body"], "{p:?}");
                    checked[2] = true;
                }
                _ => {}
            }
        }
    }
    assert_eq!(checked, [true; 3], "an anchor, a list entry and a pivot");
}

#[test]
fn a_delta_lists_its_op_then_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (header, pages) = listing(&stdout(dir, &["pages"]));
    let addr = header.iter().position(|c| c == "addr").unwrap();
    let mut ops = 0;
    for row in &pages {
        for ((slot, _), parts) in records(&stdout(dir, &["layout", &row[addr]]))
        {
            if slot.rsplit('.').next() == Some("delta") {
                assert_eq!(parts[0].path, "op", "{slot}");
                assert_eq!(parts[0].stack, Some((0, 1)));
                ops += 1;
            }
        }
    }
    assert_ne!(ops, 0, "deltas in the database");
}

#[test]
fn record_keeps_one_record_by_the_at_page_gives_it() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (header, pages) =
        listing(&stdout(dir, &["pages", "--type", "Contact"]));
    let addr = header.iter().position(|c| c == "addr").unwrap();
    let row = &pages[0][addr];
    let all = records(&stdout(dir, &["layout", row]));
    let ((slot, at), parts) = all.iter().next_back().unwrap();
    // Decimal and hex both name it.
    for spelling in [at.to_string(), format!("{at:#x}")] {
        let one =
            records(&stdout(dir, &["layout", row, "--record", &spelling]));
        assert_eq!(one.len(), 1);
        assert_eq!(one[&(slot.clone(), *at)].len(), parts.len());
    }
    let out = tool(dir, &["layout", row, "--record", "999999999"]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty() && !out.stderr.is_empty());
}

#[test]
fn elements_takes_a_count_or_all_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (header, pages) =
        listing(&stdout(dir, &["pages", "--type", "Contact"]));
    let row = &pages[0][header.iter().position(|c| c == "addr").unwrap()];
    for limit in ["0", "1", "16", "all"] {
        let _ = stdout(dir, &["layout", row, "--elements", limit]);
    }
    let out = tool(dir, &["layout", row, "--elements", "some"]);
    assert!(!out.status.success());
}

#[test]
fn json_is_one_object_a_part_with_absent_ranges_null() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (header, pages) =
        listing(&stdout(dir, &["pages", "--type", "Contact"]));
    let row = &pages[0][header.iter().position(|c| c == "addr").unwrap()];
    let text = stdout(dir, &["layout", row, "--json"]);
    let lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_ne!(lines.len(), 0);
    for line in &lines {
        for field in [
            "slot",
            "record",
            "path",
            "stack_at",
            "stack_len",
            "heap_at",
            "heap_len",
            "error",
        ] {
            assert!(line.get(field).is_some(), "{field}: {line}");
        }
        assert!(line["error"].is_null(), "{line}");
    }
    let meta_len = lines.iter().find(|l| l["path"] == "meta_len").unwrap();
    assert_eq!(meta_len["stack_len"], 4);
    assert!(meta_len["heap_at"].is_null() && meta_len["heap_len"].is_null());
    let name = lines.iter().find(|l| l["path"] == "body.name").unwrap();
    assert!(name["heap_at"].is_u64());
}

#[test]
fn a_bad_request_is_a_nonzero_exit_and_a_message_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    for args in [
        vec!["layout", "zz"],
        vec!["layout", "0xfffffff"],
        vec!["layout"],
    ] {
        let out = tool(dir.path(), &args);
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty(), "stdout holds data only: {args:?}");
        assert!(!out.stderr.is_empty(), "{args:?}");
    }
}
