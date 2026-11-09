//! The inspect tool (RFC 0089 phase 3), end to end: a database the example's
//! own types wrote — a few batches, a list, a secondary index, saves and
//! removals — read through the built `contact-book-inspect` binary, view by
//! view. Run with
//! `cargo test -p contact-book --features inspection --test inspect_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

use std::path::Path;
use std::process::{Command, Output};

use contact_book::{Contact, REGISTRY};
use futures::executor::block_on;
use wavedb_core::wire::serde_json::{self, Value};
use wavedb_core::{LocalHandle, U48};
use wavedb_storage::inspection::{PageState, Snapshot};
use wavedb_storage::{PageStore, StorageRegistry};

const TENANT: u64 = 7;

fn contact(n: u32) -> Contact {
    Contact {
        name: format!("Name {n:03}"),
        phone: format!("555-{n:04}"),
        city: ["Lisbon", "Porto", "Faro"][n as usize % 3].to_owned(),
    }
}

/// Several batches over a store left open: inserts, saves that move a
/// record in the list and the index, removals, more inserts.
fn write_database(dir: &Path) -> PageStore {
    let store = PageStore::open(dir, &REGISTRY.storage_entries()).unwrap();
    block_on(async {
        let db = LocalHandle::new(&store, U48::new(TENANT).unwrap());
        let col =
            Contact::collection(Contact::create_pivot(&db).await.unwrap());
        let mut ids = Vec::new();
        for n in 0..40 {
            ids.push(col.insert(&db, &contact(n)).await.unwrap());
        }
        store.drain().unwrap();
        for (i, id) in ids.iter().enumerate().take(12) {
            let mut moved = contact(u32::try_from(i).unwrap());
            moved.name = format!("Moved {i:03}");
            moved.city = "Braga".into();
            col.save(&db, *id, &moved).await.unwrap();
        }
        for id in ids.iter().skip(20).take(6) {
            assert!(col.remove(&db, *id).await.unwrap());
        }
        store.drain().unwrap();
        for n in 100..110 {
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

/// The rows of a listing: header columns, then each line split on TABs.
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

fn column(header: &[String], name: &str) -> usize {
    header.iter().position(|c| *c == name).expect(name)
}

fn json_lines(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect()
}

#[test]
fn every_listing_reads_the_database_the_example_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();

    // manifest
    let (header, rows) = listing(&stdout(dir, &["manifest"]));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][column(&header, "data_shards")], "1");

    // roots, headers, alloc: header line and rows
    let (_, roots) = listing(&stdout(dir, &["roots"]));
    assert_eq!(roots.len(), 1, "one live root");
    let (header, headers) = listing(&stdout(dir, &["headers"]));
    assert!(headers.len() >= 3, "a batch each: {}", headers.len());
    assert!(
        headers
            .iter()
            .any(|r| r[column(&header, "batch_end")] == "yes")
    );
    let (header, diffs) = listing(&stdout(dir, &["headers", "--diffs"]));
    assert_ne!(diffs.len(), 0);
    assert!(
        diffs
            .iter()
            .any(|r| r[column(&header, "slot")].starts_with("Contact"))
    );
    let (_, files) = listing(&stdout(dir, &["alloc"]));
    assert_ne!(files.len(), 0);
    let (header, ranges) = listing(&stdout(dir, &["alloc", "--ranges"]));
    assert!(ranges.iter().any(|r| r[column(&header, "state")] == "live"));

    // pages: as many rows as the snapshot has live pages
    let snap = Snapshot::open(dir).unwrap();
    let live = snap
        .storage_shards
        .iter()
        .flat_map(wavedb_storage::inspection::StorageShard::pages)
        .filter(|p| p.state == PageState::Live)
        .count();
    let (header, pages) = listing(&stdout(dir, &["pages"]));
    assert_eq!(pages.len(), live);
    assert!(pages.iter().all(|r| r[column(&header, "state")] == "live"));
    let (_, all) = listing(&stdout(dir, &["pages", "--all"]));
    assert!(all.len() >= pages.len());

    // pages --type narrows to a type's slots, by name
    let (header, contacts) =
        listing(&stdout(dir, &["pages", "--type", "Contact"]));
    let slot = column(&header, "slot");
    assert_ne!(contacts.len(), 0);
    assert!(contacts.iter().all(|r| r[slot].starts_with("Contact")));
    let (_, none) = listing(&stdout(
        dir,
        &["pages", "--type", "Contact.list(name)", "--kind", "header"],
    ));
    assert_eq!(none.len(), 0);
}

#[test]
fn every_live_page_decodes_by_field_name() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (_, pages) = listing(&stdout(dir, &["pages"]));

    // every live page decoded; a small database keeps its slots in
    // packs, a bigger one in pages — the sections come out the same.
    let mut sections: Vec<Value> = Vec::new();
    for row in &pages {
        let json = stdout(dir, &["page", &row[1]]);
        let page: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(page["addr"], row[1].as_str());
        assert_eq!(page["state"], "live");
        match page["sections"].as_array() {
            Some(each) => sections.extend(each.iter().cloned()),
            None if page["records"].is_array() => sections.push(page),
            None => assert!(["header", "roots"].contains(&row[3].as_str())),
        }
    }
    let named = |name: &str| -> Vec<&Value> {
        sections
            .iter()
            .filter(|s| s["slot"]["name"] == name)
            .collect()
    };
    assert!(sections.iter().all(|s| s["envelope"]["crc"] == "ok"));

    // a list entry, by the field's name and its declaration's
    let list = named("Contact.list");
    let record = &list[0]["records"][0];
    assert_eq!(record["declaration"], "list(name)");
    assert!(record["key"]["pivot"]["tenant"].is_string());
    assert!(record["value"]["metadata"].is_object());
    assert!(
        record["value"]["body"]["name"]
            .as_str()
            .is_some_and(|n| n.starts_with("Moved") || n.starts_with("Name")),
        "{record}"
    );

    // an anchor: the same record at its id
    let anchors = named("Contact");
    let record = &anchors[0]["records"][0];
    assert!(record["key"]["tenant"].is_string());
    assert!(record["value"]["body"]["phone"].is_string());
    assert!(record["error"].is_null());

    // the pivot record, the id-only chains and the deltas beside them
    let pivot = &named("ContactPivot")[0]["records"][0]["value"];
    assert!(pivot["struct_hash"].is_string() && pivot["body"].is_object());
    let recency = named("Contact.recency");
    assert!(recency[0]["records"][0]["value"].is_null());
    let deltas: Vec<&Value> = sections
        .iter()
        .filter(|s| s["slot"]["delta"] == true)
        .flat_map(|s| s["records"].as_array().unwrap())
        .collect();
    assert!(deltas.iter().any(|r| r["value"]["op"] == "set"));
    assert!(deltas.iter().any(|r| r["value"]["op"] == "tombstone"));
    assert!(deltas.iter().all(|r| r["error"].is_null()));
    let set_in_list = named("Contact.list.delta")
        .into_iter()
        .flat_map(|s| s["records"].as_array().unwrap())
        .find(|r| r["value"]["op"] == "set")
        .expect("a list entry set in a delta");
    assert!(set_in_list["value"]["value"]["body"]["city"].is_string());
}

#[test]
fn the_index_view_and_json_lines_read_any_view() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    let dir = dir.path();
    let (_, pages) = listing(&stdout(dir, &["pages"]));
    let addr = pages[0][1].as_str();

    // index
    let (header, leaves) =
        listing(&stdout(dir, &["index", "--type", "Contact"]));
    assert_ne!(leaves.len(), 0);
    assert!(
        leaves
            .iter()
            .all(|r| r[column(&header, "slot")].starts_with("Contact"))
    );

    // --json: JSON Lines for any view
    for view in [
        vec!["manifest"],
        vec!["roots", "--all"],
        vec!["headers"],
        vec!["headers", "--diffs"],
        vec!["pages", "--all"],
        vec!["index"],
        vec!["alloc"],
        vec!["alloc", "--ranges"],
    ] {
        let mut args = view.clone();
        args.push("--json");
        let lines = json_lines(&stdout(dir, &args));
        assert!(!lines.is_empty(), "{view:?}");
        assert!(lines.iter().all(Value::is_object), "{view:?}");
    }
    let one = json_lines(&stdout(dir, &["page", addr, "--json"]));
    assert_eq!(one.len(), 1, "a page is one line under --json");
}

#[test]
fn a_bad_request_is_a_nonzero_exit_and_a_message_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let _store = write_database(dir.path());
    for args in [
        vec!["page", "zz"],
        vec!["pages", "--type", "NoSuchType"],
        vec!["page", "0xfffffff"],
    ] {
        let out = tool(dir.path(), &args);
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty(), "stdout holds data only: {args:?}");
        assert!(!out.stderr.is_empty(), "{args:?}");
    }
    let empty = tempfile::tempdir().unwrap();
    let out = tool(empty.path(), &["manifest"]);
    assert!(!out.status.success());
    assert_ne!(out.stderr.len(), 0);
    // The two sources are exclusive, and an s3 one wants its endpoint.
    for args in [
        vec![
            "--dir",
            "x",
            "--s3",
            "s3://b/p",
            "--endpoint",
            "http://h",
            "manifest",
        ],
        vec!["--s3", "s3://b/p", "manifest"],
        vec!["manifest"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
            .args(&args)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty() && !out.stderr.is_empty(), "{args:?}");
    }
}
