//! The `index` view as a tree (RFC 0089 phase 6), end to end: a database
//! large enough for several leaves a slot, read through the built
//! `contact-book-inspect` binary in each of its forms. Run with
//! `cargo test -p contact-book --features inspection --test inspect_index_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

mod index_support;

use std::collections::BTreeMap;

use index_support::{
    Counts, Slot, compare, database, drawn, from_leaf_rows, listing, stdout,
    walk,
};
use wavedb_core::wire::serde_json::{self, Value};
use wavedb_storage::inspection::{PageKind, Snapshot};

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
