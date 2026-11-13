//! The fault each corruption of a list raises (RFC 0086 §2): a view and a
//! decode refuse the same bytes with the same error.

use wavedb_wire::{Error, ListRef, WaveWire, decode, encode};

#[derive(WaveWire, PartialEq, Eq, Debug, Clone)]
struct Row {
    id: u64,
    name: String,
}

/// A string in a struct: not length-only (a derived type never is), so a
/// list of it keeps its stacks beside its ends.
#[derive(WaveWire, PartialEq, Eq, Debug)]
struct Text(String);

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

// ---- corruption --------------------------------------------------------------

/// `["a", "bc"]` as a `Vec<Text>`: count, stacks (lengths), ends, heaps.
fn strings() -> Vec<u8> {
    let bytes = encode(&vec![Text("a".into()), Text("bc".into())]).to_bytes();
    assert_eq!(
        bytes,
        concat(&[&le32(2), &le32(1), &le32(2), &le32(1), &le32(3), b"abc"])
    );
    bytes.to_vec()
}

/// The region of `strings()` with its ends replaced.
fn strings_with_ends(a: u32, b: u32, heaps: &[u8]) -> Vec<u8> {
    concat(&[&le32(1), &le32(2), &le32(a), &le32(b), heaps])
}

#[test]
fn an_end_past_the_region_is_eof() {
    // The first end names 5 bytes of heaps, there are 3.
    let region = strings_with_ends(5, 3, b"abc");
    assert_eq!(
        ListRef::<Text>::view(2, &region).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        wavedb_wire::decode(&concat(&[&le32(2), &region])).value::<Vec<Text>>(),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn ends_that_decrease_are_eof() {
    // Ends 2, 1, 3 over heaps of 3: each within the region and the last at
    // its end, but the second below the first.
    let region = concat(&[&[0; 12], &le32(2), &le32(1), &le32(3), b"abc"]);
    assert_eq!(
        ListRef::<Text>::view(3, &region).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn a_heap_the_last_end_does_not_reach_is_eof() {
    // Ends say 3, the heaps are 4: a byte belongs to no element.
    let region = strings_with_ends(1, 3, b"abcd");
    assert_eq!(
        ListRef::<Text>::view(2, &region).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn an_element_that_does_not_use_up_its_heap_is_eof() {
    // "a" has length 1 in its stack, and its heap is two bytes.
    let region = strings_with_ends(2, 3, b"abc");
    assert_eq!(
        ListRef::<Text>::view(2, &region).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        decode(&concat(&[&le32(2), &region])).value::<Vec<Text>>(),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn an_element_that_needs_more_than_its_heap_is_eof() {
    // Both elements say 2 bytes in their stacks; the ends cut the heaps
    // 2 | 1, so the second finds one byte of the two it needs.
    let mut region = strings_with_ends(2, 3, b"abc");
    region[..4].copy_from_slice(&le32(2));
    assert_eq!(
        decode(&concat(&[&le32(2), &region])).value::<Vec<Text>>(),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn a_region_that_holds_no_room_for_its_count_is_eof() {
    // Count 1000, a few bytes.
    assert_eq!(
        decode(&le32(1000)).value::<Vec<Text>>(),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        decode(&concat(&[&le32(1000), &[0; 16]]))
            .view::<Vec<u64>>()
            .map(|_| ()),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        decode(&concat(&[&le32(u32::MAX), &[0; 40]])).value::<Vec<Row>>(),
        Err(Error::UnexpectedEof)
    );
    // Whole stacks but no ends.
    assert_eq!(
        decode(&concat(&[&le32(2), &[0; 8]])).value::<Vec<Text>>(),
        Err(Error::UnexpectedEof)
    );
    // A cut-off buffer.
    let bytes = strings();
    for cut in 4..bytes.len() {
        assert_eq!(
            decode(&bytes[..cut]).value::<Vec<Text>>(),
            Err(Error::UnexpectedEof),
            "cut at {cut}"
        );
    }
}

#[test]
fn a_bad_element_deep_in_a_list_keeps_its_own_fault() {
    let mut bytes = strings();
    let last = bytes.len() - 1;
    bytes[last] = 0xFF;
    assert_eq!(decode(&bytes).value::<Vec<Text>>(), Err(Error::Utf8));
    assert_eq!(
        decode(&bytes).view::<Vec<Text>>().map(|_| ()),
        Err(Error::Utf8)
    );
    // A bad bool in a list of fixed elements.
    assert_eq!(
        decode(&concat(&[&le32(2), &[1, 5]])).value::<Vec<bool>>(),
        Err(Error::InvalidBool(5))
    );
    assert_eq!(
        decode(&concat(&[&le32(2), &[1, 5]]))
            .view::<Vec<bool>>()
            .map(|_| ()),
        Err(Error::InvalidBool(5))
    );
}

#[test]
fn a_parent_takes_only_the_region_its_count_derives() {
    // A parent takes exactly the region its slot derives; what follows is its own.
    let bytes = concat(&[&le32(2), &[1, 2], &[9, 9]]);
    assert_eq!(decode(&bytes).value::<Vec<u8>>(), Ok(vec![1, 2]));
    // But a list handed a region of another size refuses it.
    assert_eq!(
        ListRef::<u16>::view(2, &[1, 2, 3, 4, 5]).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
}

#[derive(WaveWire, PartialEq, Eq, Debug)]
struct Marker;

/// A list of units takes no bytes, so its count alone could make a walk of
/// up to `u32::MAX` steps: a count past 65 536 is refused, view and decode.
#[test]
fn a_list_of_units_past_its_bound_is_eof() {
    let past = le32(65_537);
    assert_eq!(decode(&past).value::<Vec<()>>(), Err(Error::UnexpectedEof));
    assert_eq!(
        decode(&past).view::<Vec<()>>().map(|_| ()),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        decode(&le32(u32::MAX)).value::<Vec<Marker>>(),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        decode(&le32(u32::MAX)).view::<Vec<Marker>>().map(|_| ()),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        ListRef::<()>::view(65_537, &[]).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn a_list_of_units_at_its_bound_reads() {
    let at = le32(65_536);
    assert_eq!(decode(&at).value::<Vec<()>>().map(|v| v.len()), Ok(65_536));
    assert_eq!(decode(&at).view::<Vec<()>>().map(|v| v.len()), Ok(65_536));
    assert_eq!(decode(&le32(0)).value::<Vec<Marker>>(), Ok(vec![]));
}

/// The bound is for units alone: a list of numbers is bounded by its bytes.
#[test]
fn a_long_list_of_numbers_is_not_bounded_by_the_unit_cap() {
    let numbers = vec![1u8; 70_000];
    assert_eq!(
        decode(&encode(&numbers).to_bytes()).value::<Vec<u8>>(),
        Ok(numbers)
    );
}
