//! The `layout` view (RFC 0089 phase 5), end to end: a database the example's
//! own types wrote, read through the built `contact-book-inspect` binary.
//! Every live page's records are laid out, and the parts of each tile its
//! value. Run with
//! `cargo test -p contact-book --features inspection --test inspect_layout_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

mod layout_support;

use layout_support::{
    assert_tiles, listing, page_records, paths, records, stdout, write_database,
};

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
