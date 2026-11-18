//! Where each part of a value lies in its bytes (RFC 0089 §6): reference
//! rows for every kind of field and the element limit.
#![cfg(feature = "inspection")]

mod common;

use std::collections::BTreeMap;

use common::{
    Colour, Inner, Named, Outer, Pair, Rows, Shape, Unit, person, rows,
};
use tools::ThinSlice;
use wavedb_wire::{Wire, encode, walk};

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
