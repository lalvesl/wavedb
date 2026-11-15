//! The JSON shape of a derived type (RFC 0089), every kind of field.
#![cfg(feature = "inspection")]

use std::collections::BTreeMap;

use serde_json::json;
use tools::ThinSlice;
use wavedb_wire::{Json, WaveWire, Wire, encode, serde_json};

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Inner {
    id: u32,
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
enum Shape {
    Empty,
    Circle(u16),
    Pair(u8, bool),
    Rect { w: u32, h: u32 },
}

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Wrapped(u64);

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Pair(u8, String);

#[derive(Debug, Clone, PartialEq, WaveWire)]
struct Everything {
    small: u8,
    big: u64,
    signed: i32,
    ratio: f64,
    flag: bool,
    name: String,
    blob: Vec<u8>,
    empty: Vec<u8>,
    quad: [u8; 4],
    words: Vec<String>,
    some: Option<u16>,
    none: Option<u16>,
    named: BTreeMap<String, u32>,
    numbered: BTreeMap<u32, String>,
    inner: Inner,
    shape: Shape,
    thin_bytes: ThinSlice<u8>,
    thin_nums: ThinSlice<u32>,
    tuple: (u8, String),
    wrapped: Wrapped,
    pair: Pair,
}

fn sample() -> Everything {
    Everything {
        small: 7,
        big: u64::MAX,
        signed: -5,
        ratio: 0.5,
        flag: true,
        name: "wave".into(),
        blob: vec![0, 1, 0xab, 0xff],
        empty: vec![],
        quad: [0xde, 0xad, 0xbe, 0xef],
        words: vec!["a".into(), "b".into()],
        some: Some(9),
        none: None,
        named: BTreeMap::from([("x".into(), 1), ("y".into(), 2)]),
        numbered: BTreeMap::from([(3, "c".into()), (1, "a".into())]),
        inner: Inner { id: 42 },
        shape: Shape::Rect { w: 2, h: 3 },
        thin_bytes: ThinSlice::from_vec(vec![1, 2, 3]),
        thin_nums: ThinSlice::from_vec(vec![10, 20]),
        tuple: (1, "t".into()),
        wrapped: Wrapped(77),
        pair: Pair(2, "p".into()),
    }
}

#[test]
fn a_derived_struct_is_an_object_of_every_kind_of_field() {
    let value = serde_json::to_value(sample()).unwrap();
    assert_eq!(
        value,
        json!({
            "small": 7,
            "big": u64::MAX,
            "signed": -5,
            "ratio": 0.5,
            "flag": true,
            "name": "wave",
            "blob": "0x0001abff",
            "empty": "0x",
            "quad": "0xdeadbeef",
            "words": ["a", "b"],
            "some": 9,
            "none": null,
            "named": {"x": 1, "y": 2},
            "numbered": [[1, "a"], [3, "c"]],
            "inner": {"id": 42},
            "shape": {"Rect": {"w": 2, "h": 3}},
            "thin_bytes": "0x010203",
            "thin_nums": [10, 20],
            "tuple": [1, "t"],
            "wrapped": 77,
            "pair": [2, "p"],
        })
    );
}

#[test]
fn enum_variants_take_serdes_external_tag() {
    let of = |s: Shape| serde_json::to_value(s).unwrap();
    assert_eq!(of(Shape::Empty), json!("Empty"));
    assert_eq!(of(Shape::Circle(4)), json!({"Circle": 4}));
    assert_eq!(of(Shape::Pair(1, true)), json!({"Pair": [1, true]}));
    assert_eq!(
        of(Shape::Rect { w: 1, h: 2 }),
        json!({"Rect": {"w": 1, "h": 2}})
    );
}

#[test]
fn a_wire_buffer_prints_as_its_decoded_value() {
    let wire: Wire<Inner> = encode(&Inner { id: 5 }).wire();
    assert_eq!(serde_json::to_value(Json(&wire)).unwrap(), json!({"id": 5}));
}
