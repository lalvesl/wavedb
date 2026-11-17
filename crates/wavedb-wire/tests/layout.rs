//! Where each part of a value lies in its bytes (RFC 0089 §6): reference
//! rows for every kind of field, the element limit, the tiling of a value
//! by its parts, and a value that does not decode.
#![cfg(feature = "inspection")]

use std::collections::BTreeMap;

use tools::ThinSlice;
use wavedb_wire::{
    Error, Layout, Part, Sink, Span, WaveWire, Wire, encode, walk,
};

/// Every part reported, as `path stack heap` with `at+len` or `-`, and the
/// fault if the walk met one.
#[derive(Default)]
struct Rows {
    lines: Vec<String>,
    parts: Vec<(String, Option<Span>, Option<Span>)>,
    fault: Option<(String, Error)>,
}

fn range(span: Option<Span>) -> String {
    span.map_or_else(|| "-".into(), |s| format!("{}+{}", s.at, s.len))
}

impl Sink for Rows {
    fn part(&mut self, part: &Part<'_>) {
        self.lines.push(format!(
            "{} {} {}",
            part.path,
            range(part.stack),
            range(part.heap)
        ));
        self.parts
            .push((part.path.to_owned(), part.stack, part.heap));
    }
    fn fault(&mut self, path: &str, error: &Error) {
        self.fault = Some((path.to_owned(), error.clone()));
    }
}

fn walk_bytes<T: Layout>(bytes: &[u8], limit: Option<usize>) -> Rows {
    let mut rows = Rows::default();
    let _ = walk::<T, _>(bytes, 0, "v", limit, &mut rows);
    rows
}

fn rows<T: Layout>(value: &T, limit: Option<usize>) -> Vec<String> {
    walk_bytes::<T>(&encode(value).to_bytes(), limit).lines
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Named {
    id: u32,
    name: String,
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Email {
    address: String,
    primary: bool,
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Person {
    name: String,
    emails: Vec<Email>,
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Inner {
    a: u16,
    b: String,
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Outer {
    first: u8,
    inner: Inner,
    last: u8,
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
enum Shape {
    Empty,
    Circle(u16),
    Rect { w: u32, label: String },
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
enum Colour {
    Red,
    Green,
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Unit;

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Pair(u8, String);

fn person() -> Person {
    Person {
        name: "ann".into(),
        emails: vec![
            Email {
                address: "a@x".into(),
                primary: true,
            },
            Email {
                address: "bb@x".into(),
                primary: false,
            },
        ],
    }
}

#[test]
fn a_struct_with_a_string_has_its_length_in_the_stack_and_its_bytes_in_the_heap()
 {
    let named = Named {
        id: 7,
        name: "abc".into(),
    };
    assert_eq!(
        rows(&named, None),
        ["v 0+8 8+3", "v.id 0+4 -", "v.name 4+4 8+3"]
    );
}

#[test]
fn a_list_of_structs_with_heap_has_an_ends_column_and_a_line_an_element() {
    assert_eq!(
        rows(&person(), None),
        [
            "v 0+8 8+28",
            "v.name 0+4 8+3",
            "v.emails 4+4 11+25",
            "v.emails.ends - 21+8",
            "v.emails[0] 11+5 29+3",
            "v.emails[0].address 11+4 29+3",
            "v.emails[0].primary 15+1 -",
            "v.emails[1] 16+5 32+4",
            "v.emails[1].address 16+4 32+4",
            "v.emails[1].primary 20+1 -",
        ]
    );
}

#[test]
fn an_option_keeps_its_flag_in_the_stack_and_its_value_in_the_heap() {
    assert_eq!(
        rows(&Some("hi".to_string()), None),
        ["v 0+1 1+6", "v.some 1+4 5+2"]
    );
    assert_eq!(rows(&None::<String>, None), ["v 0+1 -"]);
}

#[test]
fn an_enum_variant_is_a_part_by_its_name_over_the_payload_in_the_heap() {
    assert_eq!(rows(&Shape::Empty, None), ["v 0+5 -", "v.Empty - -"]);
    assert_eq!(
        rows(&Shape::Circle(9), None),
        ["v 0+5 5+2", "v.Circle 5+2 -", "v.Circle.0 5+2 -"]
    );
    let rect = Shape::Rect {
        w: 1,
        label: "ab".into(),
    };
    assert_eq!(
        rows(&rect, None),
        [
            "v 0+5 5+10",
            "v.Rect 5+8 13+2",
            "v.Rect.w 5+4 -",
            "v.Rect.label 9+4 13+2",
        ]
    );
    // No variant has a field: one tag byte, nothing in the heap.
    assert_eq!(rows(&Colour::Green, None), ["v 0+1 -", "v.Green - -"]);
}

#[test]
fn a_nested_struct_lies_inside_its_parents_stack_and_heap() {
    let outer = Outer {
        first: 1,
        inner: Inner {
            a: 2,
            b: "xy".into(),
        },
        last: 3,
    };
    assert_eq!(
        rows(&outer, None),
        [
            "v 0+8 8+2",
            "v.first 0+1 -",
            "v.inner 1+6 8+2",
            "v.inner.a 1+2 -",
            "v.inner.b 3+4 8+2",
            "v.last 7+1 -",
        ]
    );
}

#[test]
fn tuples_and_tuple_structs_name_their_members_by_position() {
    assert_eq!(
        rows(&(1u8, "ab".to_string(), 3u16), None),
        ["v 0+7 7+2", "v.0 0+1 -", "v.1 1+4 7+2", "v.2 5+2 -"]
    );
    assert_eq!(
        rows(&Pair(1, "q".into()), None),
        ["v 0+5 5+1", "v.0 0+1 -", "v.1 1+4 5+1"]
    );
    assert_eq!(rows(&Unit, None), ["v - -"]);
}

#[test]
fn an_array_of_heap_elements_is_a_line_an_element_and_of_bytes_one_line() {
    assert_eq!(
        rows(&["a".to_string(), "bc".to_string()], None),
        ["v 0+8 8+3", "v[0] 0+4 8+1", "v[1] 4+4 9+2"]
    );
    assert_eq!(rows(&[1u8, 2, 3, 4], None), ["v 0+4 -"]);
}

#[test]
fn a_map_is_two_columns_a_keys_list_and_a_values_list() {
    let mut map = BTreeMap::new();
    map.insert("a".to_string(), vec![1u32, 2]);
    map.insert("bb".to_string(), vec![]);
    assert_eq!(
        rows(&map, None),
        [
            "v 0+4 4+27",
            "v.keys - 4+11",
            "v.keys.ends - 4+8",
            "v.keys[0] - 12+1",
            "v.keys[1] - 13+2",
            "v.values - 15+16",
            "v.values.ends - 15+8",
            "v.values[0] - 23+8",
            "v.values[1] - -",
        ]
    );
}

#[test]
fn bytes_and_strings_and_length_only_lists_are_one_line_with_no_elements() {
    assert_eq!(rows(&vec![1u8, 2, 3], None), ["v 0+4 4+3"]);
    assert_eq!(rows(&"hello".to_string(), None), ["v 0+4 4+5"]);
    assert_eq!(rows(&vec![1u32, 2, 3], None), ["v 0+4 4+12"]);
    assert_eq!(
        rows(&vec!["a".to_string(), "bc".to_string()], None),
        ["v 0+4 4+11", "v.ends - 4+8", "v[0] - 12+1", "v[1] - 13+2"]
    );
    assert_eq!(
        rows(&ThinSlice::from_vec(vec!["a".to_string()]), None),
        ["v 0+4 4+5", "v.ends - 4+4", "v[0] - 8+1"]
    );
}

#[test]
fn a_wire_is_walked_as_the_type_it_holds() {
    let named = Named {
        id: 1,
        name: "z".into(),
    };
    let wire = Wire::<Named>::new(encode(&named).to_bytes(), 0);
    assert_eq!(rows(&wire, None), rows(&named, None));
}

#[test]
fn elements_past_the_limit_are_one_line_with_no_ranges() {
    let list: Vec<Option<u8>> = (0..5).map(Some).collect();
    assert_eq!(
        rows(&list, Some(2)),
        [
            "v 0+4 4+30",
            "v.ends - 9+20",
            "v[0] 4+1 29+1",
            "v[0].some 29+1 -",
            "v[1] 5+1 30+1",
            "v[1].some 30+1 -",
            "v[2..5] - -",
        ]
    );
    // All of them: no such line.
    let all = rows(&list, None);
    assert_eq!(all.len(), 2 + 5 * 2);
    assert!(all.iter().all(|row| !row.contains("..")));
}

#[test]
fn the_default_limit_of_sixteen_lists_sixteen_elements() {
    let list: Vec<Option<u8>> = (0..20).map(Some).collect();
    let got = rows(&list, Some(16));
    assert!(got.iter().any(|row| row.starts_with("v[15] ")));
    assert!(!got.iter().any(|row| row.starts_with("v[16] ")));
    assert!(got.contains(&"v[16..20] - -".to_owned()));
}

#[test]
fn offsets_start_where_the_value_does_in_its_record() {
    let named = Named {
        id: 7,
        name: "abc".into(),
    };
    let mut rows = Rows::default();
    let bytes = encode(&named).to_bytes();
    walk::<Named, _>(&bytes, 100, "body", None, &mut rows).expect("walk");
    assert_eq!(
        rows.lines,
        [
            "body 100+8 108+3",
            "body.id 100+4 -",
            "body.name 104+4 108+3"
        ]
    );
}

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
