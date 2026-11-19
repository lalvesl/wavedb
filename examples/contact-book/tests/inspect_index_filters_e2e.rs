//! The `index` view's `--leaf` and `--depth`, its help and its bad requests
//! (RFC 0089 phase 6), end to end. Run with
//! `cargo test -p contact-book --features inspection --test inspect_index_filters_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

mod index_support;

use std::collections::BTreeMap;

use index_support::{bare, column, listing, stdout, tool};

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
