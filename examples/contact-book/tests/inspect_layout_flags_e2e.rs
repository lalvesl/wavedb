//! The `layout` view's arguments (RFC 0089 phase 5), end to end: `--record`,
//! `--elements`, `--json` and what a bad request does. Run with
//! `cargo test -p contact-book --features inspection --test inspect_layout_flags_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

mod layout_support;

use layout_support::{listing, records, stdout, tool, write_database};
use wavedb_core::wire::serde_json::{self, Value};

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
