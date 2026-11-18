//! Where each part of a value lies in its bytes (RFC 0089 §6): the tiling of
//! a value by its parts, and a value that does not decode.
#![cfg(feature = "inspection")]

mod common;

use std::collections::BTreeMap;

use common::{
    Colour, Email, Inner, Named, Outer, Pair, Person, Shape, person, walk_bytes,
};
use tools::ThinSlice;
use wavedb_wire::{Error, Layout, Span, encode};

// ---- tiling ---------------------------------------------------------------

fn inside(span: Option<Span>, byte: usize) -> bool {
    span.is_some_and(|s| (s.at..s.at + s.len).contains(&byte))
}

/// `path` is under `parent`: the same part or one of its descendants.
fn under(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
}

/// Every byte of the value is in some part, the parts over one byte are a
/// chain (each under the one before it, so none overlaps another that is
/// not its parent or child), and a part with parts under it holds in its
/// heap range nothing they do not: only its own slot in its stack.
fn assert_tiles<T: Layout>(value: &T, label: &str) {
    let bytes = encode(value).to_bytes();
    let walked = walk_bytes::<T>(&bytes, None);
    assert!(walked.fault.is_none(), "{label}: fault");
    for byte in 0..bytes.len() {
        let mut over: Vec<&(String, _, _)> = walked
            .parts
            .iter()
            .filter(|(_, s, h)| inside(*s, byte) || inside(*h, byte))
            .collect();
        assert!(!over.is_empty(), "{label}: byte {byte} in no part");
        over.sort_by_key(|(path, ..)| path.len());
        for pair in over.windows(2) {
            assert!(
                under(&pair[1].0, &pair[0].0),
                "{label}: byte {byte} in {} and {}",
                pair[0].0,
                pair[1].0,
            );
        }
        let (deepest, _, heap) = over[over.len() - 1];
        let has_children = walked
            .parts
            .iter()
            .any(|(p, ..)| p != deepest && under(p, deepest));
        assert!(
            !(has_children && inside(*heap, byte)),
            "{label}: byte {byte} left by the parts under {deepest}"
        );
    }
}

#[test]
fn the_leaf_parts_of_a_value_cover_its_bytes_exactly() {
    assert_tiles(&person(), "person");
    assert_tiles(
        &Outer {
            first: 1,
            inner: Inner {
                a: 2,
                b: "xy".into(),
            },
            last: 3,
        },
        "outer",
    );
    for shape in [
        Shape::Empty,
        Shape::Circle(4),
        Shape::Rect {
            w: 5,
            label: "lbl".into(),
        },
    ] {
        assert_tiles(&shape, "shape");
    }
    assert_tiles(&Colour::Red, "colour");
    assert_tiles(&Some("hi".to_string()), "some");
    assert_tiles(&None::<String>, "none");
    assert_tiles(&Some(Some(7u32)), "some some");
    assert_tiles(&(1u8, "ab".to_string(), vec![1u16, 2]), "tuple");
    assert_tiles(&["a".to_string(), String::new()], "array");
    assert_tiles(
        &vec![vec!["a".to_string()], vec![], vec!["b".into()]],
        "nested",
    );
    assert_tiles(&vec![Some(person()), None], "options");
    assert_tiles(&ThinSlice::from_vec(vec![Pair(1, "p".into())]), "thin");
    assert_tiles(&Vec::<Person>::new(), "empty list");
    let mut map = BTreeMap::new();
    map.insert("a".to_string(), vec![Some("x".to_string())]);
    map.insert("b".to_string(), vec![]);
    assert_tiles(&map, "map");
    let mut numbers = BTreeMap::new();
    numbers.insert(1u32, person());
    numbers.insert(9u32, person());
    assert_tiles(&numbers, "map of structs");
}

// ---- a value that does not decode ----------------------------------------

#[test]
fn a_truncated_value_yields_its_lines_up_to_the_fault_then_the_error() {
    let bytes = encode(&Named {
        id: 7,
        name: "abcd".into(),
    })
    .to_bytes();
    let walked = walk_bytes::<Named>(&bytes[..10], None);
    assert_eq!(walked.lines, ["v 0+8 -", "v.id 0+4 -", "v.name 4+4 -"]);
    assert_eq!(
        walked.fault,
        Some(("v.name".to_owned(), Error::UnexpectedEof))
    );
    // Not even the stack.
    let walked = walk_bytes::<Named>(&bytes[..3], None);
    assert_eq!(walked.lines.len(), 0);
    assert_eq!(walked.fault, Some(("v".to_owned(), Error::UnexpectedEof)));
}

#[test]
fn a_list_cut_short_faults_at_the_list_after_its_own_line() {
    let bytes = encode(&person()).to_bytes();
    let walked = walk_bytes::<Person>(&bytes[..20], None);
    assert_eq!(
        walked.lines,
        ["v 0+8 8+3", "v.name 0+4 8+3", "v.emails 4+4 -"]
    );
    assert_eq!(
        walked.fault,
        Some(("v.emails".to_owned(), Error::UnexpectedEof))
    );
}

#[test]
fn a_bad_enum_tag_is_invalid_tag_after_the_enum_line() {
    let walked = walk_bytes::<Shape>(&[9, 0, 0, 0, 0], None);
    assert_eq!(walked.lines, ["v 0+5 -"]);
    assert_eq!(walked.fault, Some(("v".to_owned(), Error::InvalidTag(9))));
}

#[test]
fn invalid_utf8_in_a_string_is_utf8_at_that_field() {
    let mut bytes = encode(&Named {
        id: 7,
        name: "a".into(),
    })
    .to_bytes()
    .to_vec();
    bytes[8] = 0xff;
    let walked = walk_bytes::<Named>(&bytes, None);
    assert_eq!(walked.lines, ["v 0+8 8+1", "v.id 0+4 -", "v.name 4+4 8+1"]);
    assert_eq!(walked.fault, Some(("v.name".to_owned(), Error::Utf8)));
}

#[test]
fn a_fault_in_an_element_past_the_limit_is_still_found() {
    let emails: Vec<Email> = (0..3)
        .map(|i| Email {
            address: format!("e{i}"),
            primary: false,
        })
        .collect();
    let mut bytes = encode(&emails).to_bytes().to_vec();
    // The last element's bool: its stack byte is the region's third slot.
    bytes[4 + 2 * 5 + 4] = 7;
    let walked = walk_bytes::<Vec<Email>>(&bytes, Some(1));
    assert!(walked.lines.contains(&"v[1..3] - -".to_owned()));
    assert_eq!(
        walked.fault,
        Some(("v[2]".to_owned(), Error::InvalidBool(7)))
    );
}

#[test]
fn a_map_out_of_order_is_unordered_after_its_columns() {
    let mut map = BTreeMap::new();
    map.insert(1u32, 10u32);
    map.insert(2u32, 20u32);
    let mut bytes = encode(&map).to_bytes().to_vec();
    bytes[4..8].copy_from_slice(&2u32.to_le_bytes());
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    let walked = walk_bytes::<BTreeMap<u32, u32>>(&bytes, None);
    assert_eq!(walked.lines.len(), 3);
    assert_eq!(walked.fault, Some(("v".to_owned(), Error::Unordered)));
}
