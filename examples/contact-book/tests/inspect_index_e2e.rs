//! The `index` view as a tree (RFC 0089 phase 6), end to end: a database
//! large enough for several leaves a slot, read through the built
//! `contact-book-inspect` binary in each of its forms. Run with
//! `cargo test -p contact-book --features inspection --test inspect_index_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::OnceLock;

use contact_book::{Contact, REGISTRY};
use futures::executor::block_on;
use wavedb_core::wire::serde_json::{self, Value};
use wavedb_core::{LocalHandle, U48};
use wavedb_storage::inspection::{PageKind, Snapshot};
use wavedb_storage::{PageStore, StorageRegistry};

/// A name of `len` hex digits no compressor shrinks: pages fill and cut.
fn blob(n: u32, len: usize) -> String {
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
fn database() -> &'static Path {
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

fn tool(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
        .arg("--dir")
        .arg(database())
        .args(args)
        .output()
        .expect("run the tool")
}

fn stdout(args: &[&str]) -> String {
    let out = tool(args);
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

fn column(header: &[String], name: &str) -> usize {
    header.iter().position(|c| c == name).expect(name)
}

/// What a slot index of a data shard counts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Counts {
    nodes: usize,
    leaves: usize,
    groups: usize,
    entries: usize,
}

type Slot = (String, String, String);

/// A tree line without its drawing characters.
fn bare(line: &str) -> &str {
    line.trim_start_matches(|c| "│├└─ ".contains(c))
}

/// The counts the headings of a drawing say, and the counts of the lines
/// drawn under each.
fn drawn(text: &str) -> (BTreeMap<Slot, Counts>, BTreeMap<Slot, Counts>) {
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
fn from_leaf_rows(text: &str) -> BTreeMap<Slot, Counts> {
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

#[test]
fn the_four_forms_count_the_same_entries_leaves_and_groups() {
    let tree = stdout(&["index", "--tree"]);
    let (said, seen) = drawn(&tree);
    // A heading counts nodes, leaves and entries; groups it leaves out.
    let ungrouped: BTreeMap<Slot, Counts> = seen
        .iter()
        .map(|(k, c)| (k.clone(), Counts { groups: 0, ..*c }))
        .collect();
    assert_eq!(said, ungrouped, "a heading counts what is drawn under it");

    let plain = from_leaf_rows(&stdout(&["index"]));
    for (slot, counts) in &plain {
        let tree = &seen[slot];
        assert_eq!(counts.leaves, tree.leaves, "{slot:?}");
        assert_eq!(counts.entries, tree.entries, "{slot:?}");
        assert_eq!(counts.groups, tree.groups, "{slot:?}");
    }
    assert_eq!(plain.len(), seen.len());
    assert!(
        plain.values().any(|c| c.leaves > 1),
        "a slot of several leaves: {plain:?}"
    );

    // --entries: a row an entry.
    let (header, rows) = listing(&stdout(&["index", "--entries"]));
    assert_eq!(
        header,
        [
            "sshard", "dshard", "slot", "leaf", "entry", "quantum", "key",
            "flags", "count", "group", "base", "page", "blocks", "tail"
        ]
    );
    let mut entries: BTreeMap<Slot, usize> = BTreeMap::new();
    for r in &rows {
        let key = (r[2].clone(), r[0].clone(), r[1].clone());
        *entries.entry(key).or_default() += 1;
    }
    for (slot, counts) in &plain {
        assert_eq!(entries[slot], counts.entries, "{slot:?}");
    }

    // --json: lines of the rows, and nested documents with --tree.
    let lines = stdout(&["index", "--entries", "--json"]);
    assert!(lines.lines().all(|l| {
        serde_json::from_str::<Value>(l)
            .is_ok_and(|v| v["page"].is_string() || v["page"].is_null())
    }));
    assert_eq!(lines.lines().count(), rows.len());
    let docs: Vec<Value> = stdout(&["index", "--tree", "--json"])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(docs.len(), seen.len());
    for doc in &docs {
        let slot = (
            doc["slot"].as_str().unwrap().to_owned(),
            doc["sshard"].to_string(),
            doc["dshard"].to_string(),
        );
        let mut found = Counts::default();
        walk(&doc["root"], &mut found);
        assert_eq!(found.leaves, seen[&slot].leaves, "{slot:?}");
        assert_eq!(found.entries, seen[&slot].entries, "{slot:?}");
        assert_eq!(found.groups, seen[&slot].groups, "{slot:?}");
        assert_eq!(found.nodes, seen[&slot].nodes, "{slot:?}");
    }
}

fn walk(node: &Value, into: &mut Counts) {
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
fn compare(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let n = a.len().max(b.len());
    let pad = |k: &[u8]| {
        let mut v = k.to_vec();
        v.resize(n, 0);
        v
    };
    pad(a).cmp(&pad(b))
}

#[test]
fn the_key_a_quantum_stands_for_is_at_or_before_its_pages_keys() {
    let snap = Snapshot::open(database()).unwrap();
    let mut checked = 0;
    for shard in &snap.storage_shards {
        let pages = shard.pages();
        for ds in &shard.data_shards {
            for index in &ds.indexes {
                for leaf in &index.leaves {
                    for (i, entry) in leaf.entries.iter().enumerate() {
                        let Some((addr, _)) = entry.page else {
                            continue;
                        };
                        let Some(page) = pages.iter().find(|p| {
                            p.addr == addr && p.data_shard == Some(ds.shard)
                        }) else {
                            continue;
                        };
                        let (first, last) = match page.kind {
                            PageKind::Pack => {
                                let Some(s) = page.sections.iter().find(|s| {
                                    s.slot == Some(index.struct_hash)
                                }) else {
                                    continue;
                                };
                                (s.first_key.clone(), s.last_key.clone())
                            }
                            PageKind::Page => {
                                (page.first_key.clone(), page.last_key.clone())
                            }
                            // A delta page holds a lane's changes, not its keys.
                            _ => continue,
                        };
                        let (Some(first), Some(last)) = (first, last) else {
                            continue;
                        };
                        let key = &leaf.keys[i];
                        // The page's keys are at or after the key its
                        // quantum stands for, and before the next entry's.
                        assert_ne!(
                            compare(&first, key),
                            std::cmp::Ordering::Less,
                            "{:?} entry {i}: first key before its quantum's",
                            index.struct_hash
                        );
                        if let Some(next) = leaf.keys.get(i + 1) {
                            assert_eq!(
                                compare(&last, next),
                                std::cmp::Ordering::Less,
                                "{:?} entry {i}: last key past the next quantum's",
                                index.struct_hash
                            );
                        }
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 100, "entries checked: {checked}");
}

#[test]
fn leaf_keeps_the_matching_leaves_and_the_nodes_above_them() {
    let (header, rows) = listing(&stdout(&["index", "--type", "Contact"]));
    let start = &rows[rows.len() / 2][column(&header, "start")];
    let prefix = &start[..start.len().min(8)];
    let wanted = rows
        .iter()
        .filter(|r| r[column(&header, "start")].starts_with(prefix))
        .count();
    assert_ne!(wanted, 0);

    let (_, kept) =
        listing(&stdout(&["index", "--type", "Contact", "--leaf", prefix]));
    assert_eq!(kept.len(), wanted);
    let (_, kept_entries) = listing(&stdout(&[
        "index",
        "--entries",
        "--type",
        "Contact",
        "--leaf",
        prefix,
    ]));
    assert!(
        kept_entries
            .iter()
            .all(|r| r[3].starts_with(prefix) && r[2].starts_with("Contact"))
    );

    let tree =
        stdout(&["index", "--tree", "--type", "Contact", "--leaf", prefix]);
    let lines: Vec<&str> = tree.lines().collect();
    let leaves = lines
        .iter()
        .filter(|l| bare(l).starts_with("leaf "))
        .count();
    assert_eq!(leaves, wanted);
    assert!(
        lines.iter().any(|l| bare(l).starts_with("node ")),
        "the nodes above"
    );
    assert!(
        lines
            .iter()
            .filter(|l| bare(l).starts_with("leaf "))
            .all(|l| {
                bare(l).trim_start_matches("leaf ").starts_with(prefix)
            })
    );
    // 0x is accepted, and a start nothing begins with keeps nothing.
    let hex = format!("0x{prefix}");
    assert_eq!(
        stdout(&["index", "--type", "Contact", "--leaf", &hex])
            .lines()
            .count(),
        wanted + 1
    );
    assert_eq!(
        stdout(&["index", "--type", "Contact", "--leaf", "zz"])
            .lines()
            .count(),
        1
    );
}

#[test]
fn depth_stops_the_tree_at_its_level() {
    let kinds = |depth: &str| -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for line in
            stdout(&["index", "--tree", "--type", "Contact", "--depth", depth])
                .lines()
        {
            if let Some(word) = bare(line).split_whitespace().next()
                && ["node", "leaf", "group", "entry"].contains(&word)
            {
                *out.entry(word.to_owned()).or_default() += 1;
            }
        }
        out
    };
    let nodes = kinds("nodes");
    assert!(nodes.contains_key("node") && !nodes.contains_key("leaf"));
    let leaves = kinds("leaves");
    assert!(leaves.contains_key("leaf") && !leaves.contains_key("group"));
    let groups = kinds("groups");
    assert!(groups.contains_key("group") && !groups.contains_key("entry"));
    let entries = kinds("entries");
    assert!(entries.contains_key("entry"));
    assert_eq!(entries, kinds("entries"));
    let default = stdout(&["index", "--tree", "--type", "Contact"]);
    assert_eq!(
        default,
        stdout(&["index", "--tree", "--type", "Contact", "--depth", "entries"])
    );
}

#[test]
fn a_tree_line_carries_what_the_help_documents() {
    let tree = stdout(&["index", "--tree", "--type", "Contact"]);
    let heading = tree.lines().next().unwrap();
    assert!(
        heading.contains("nodes ") && heading.contains(" B)"),
        "{heading}"
    );
    let leaf = tree.lines().find(|l| bare(l).starts_with("leaf ")).unwrap();
    assert!(
        leaf.contains("bits ")
            && leaf.contains("entries ")
            && leaf.contains("groups ")
    );
    let group = tree
        .lines()
        .find(|l| bare(l).starts_with("group "))
        .unwrap();
    assert!(
        group.contains("first ")
            && group.contains("base 0x")
            && group.contains("addr ×")
    );
    let entry = tree
        .lines()
        .find(|l| bare(l).starts_with("entry "))
        .unwrap();
    assert!(
        entry.contains(" q ")
            && entry.contains(" key ")
            && entry.contains("→ 0x")
    );
    // Every column and level is in the subcommand's --help.
    let help = stdout(&["index", "--help"]);
    for word in [
        "--tree",
        "--entries",
        "--leaf",
        "--depth",
        "heading",
        "node",
        "leaf",
        "group",
        "entry",
        "quantum",
        "flags",
        "base",
        "blocks",
        "tail",
    ] {
        assert!(help.contains(word), "{word}");
    }
}

#[test]
fn bad_requests_are_a_nonzero_exit_and_a_message_on_stderr() {
    for args in [
        vec!["index", "--depth", "leaves"],
        vec!["index", "--tree", "--entries"],
        vec!["index", "--tree", "--depth", "roots"],
        vec!["index", "--type", "NoSuchType", "--tree"],
    ] {
        let out = tool(&args);
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty() && !out.stderr.is_empty(), "{args:?}");
    }
}
