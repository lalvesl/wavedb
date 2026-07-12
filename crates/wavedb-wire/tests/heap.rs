//! Whether a type has heap bytes (RFC 0086 §3): the constant a list reads to
//! know whether its elements keep an ends column.

use wavedb_wire::WaveWire;

/// Numbers only: no heap.
#[derive(WaveWire)]
struct Plain {
    _a: u8,
    _b: u32,
    _c: [u16; 2],
}

#[derive(WaveWire)]
struct Named {
    _a: u8,
    _b: String,
}

#[derive(WaveWire)]
struct Nothing;

#[derive(WaveWire)]
enum Tags {
    _A,
    _B,
}

#[derive(WaveWire)]
enum Payload {
    _A,
    _B(u8),
}

/// Whether `T` has heap bytes (the constant, read at run time).
const fn heap<T: WaveWire>() -> bool {
    T::HEAP
}

#[test]
fn the_numbers_and_what_is_built_of_them_have_no_heap() {
    assert!(!heap::<u8>());
    assert!(!heap::<i128>());
    assert!(!heap::<f64>());
    assert!(!heap::<bool>());
    assert!(!heap::<char>());
    assert!(!heap::<()>());
    assert!(!heap::<[u32; 4]>());
    assert!(!heap::<(u8, u64)>());
    assert!(!heap::<Plain>());
    assert!(!heap::<Nothing>());
    assert!(!heap::<Tags>());
}

#[test]
fn a_string_a_list_or_what_holds_one_has_heap() {
    assert!(heap::<String>());
    assert!(heap::<Vec<u8>>());
    assert!(heap::<[String; 2]>());
    assert!(heap::<(u8, String)>());
    assert!(heap::<Named>());
}

/// An enum's payload length is heap, so any variant with a field makes it so.
#[test]
fn an_enum_with_a_field_in_any_variant_has_heap() {
    assert!(heap::<Payload>());
}

#[test]
fn an_empty_array_has_no_heap_whatever_it_holds() {
    assert!(!heap::<[String; 0]>());
}
