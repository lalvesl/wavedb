//! A list of length-only elements is its ends and its bytes (RFC 0086 §1):
//! a string, a byte string, a list of fixed elements has a stack that is only
//! its heap's length, so the list drops its stacks and the ends say it.

use wavedb_wire::{Error, ListRef, WaveWire, from_wire, to_wire, view_wire};

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// Whether `T` is length-only (the constant, read at run time).
const fn length_only<T: WaveWire>() -> bool {
    T::LENGTH_ONLY
}

/// A string in a struct: derived types are never length-only.
#[derive(WaveWire, PartialEq, Eq, Debug)]
struct Text(String);

#[test]
fn only_a_string_or_a_list_of_fixed_elements_is_length_only() {
    assert!(length_only::<String>());
    assert!(length_only::<Vec<u8>>());
    assert!(length_only::<Vec<u32>>());
    assert!(length_only::<Vec<(u8, u16)>>());
    assert!(length_only::<Vec<[u8; 4]>>());
    // Elements with heap bytes keep their own ends: not length-only.
    assert!(!length_only::<Vec<String>>());
    assert!(!length_only::<Vec<Vec<u8>>>());
    assert!(!length_only::<Vec<Option<u8>>>());
    // Elements of no bytes cannot say their count by length.
    assert!(!length_only::<Vec<()>>());
    // A derive leaves it false, whatever the type holds.
    assert!(!length_only::<Text>());
    assert!(!length_only::<u64>());
    assert!(!length_only::<Option<String>>());
}

/// `["a", "bc", ""]`: the count, the ends, the bytes; no lengths in stacks.
#[test]
fn a_list_of_strings_is_its_ends_and_its_bytes() {
    let strings = vec!["a".to_string(), "bc".to_string(), String::new()];
    let bytes = to_wire(&strings);
    assert_eq!(
        bytes,
        concat(&[&le32(3), &le32(1), &le32(3), &le32(3), b"abc"])
    );
    // The byte count of the layout before the RFC: a slot, then each
    // string's length and bytes (here the ends replace the lengths).
    let before: usize = 4 + strings.iter().map(|s| 4 + s.len()).sum::<usize>();
    assert_eq!(bytes.len(), before);
    assert_eq!(from_wire::<Vec<String>>(&bytes), Ok(strings));
}

#[test]
fn a_list_of_byte_strings_is_its_ends_and_its_bytes() {
    let list = vec![vec![1u8], vec![], vec![2, 3]];
    let bytes = to_wire(&list);
    assert_eq!(
        bytes,
        concat(&[&le32(3), &le32(1), &le32(1), &le32(3), &[1, 2, 3]])
    );
    assert_eq!(from_wire::<Vec<Vec<u8>>>(&bytes), Ok(list));
}

/// Ends count bytes, and the list of numbers' stack is rebuilt as the bytes
/// divided by the number's width.
#[test]
fn a_list_of_lists_of_numbers_is_its_ends_and_its_bytes() {
    let list = vec![vec![7u32], vec![], vec![1, 2]];
    let bytes = to_wire(&list);
    assert_eq!(
        bytes,
        concat(&[
            &le32(3),
            &le32(4),
            &le32(4),
            &le32(12), // ends, in bytes
            &le32(7),
            &le32(1),
            &le32(2),
        ])
    );
    assert_eq!(from_wire::<Vec<Vec<u32>>>(&bytes), Ok(list));
    let view = view_wire::<Vec<Vec<u32>>>(&bytes).expect("view");
    assert_eq!(view.get(2).map(|l| l.to_vec()), Some(vec![1, 2]));
    assert_eq!(view.get(1).map(|l| l.len()), Some(0));
}

/// A list of lists of strings is not length-only: its inner list has its own
/// ends, so the outer keeps its stacks (the inner counts) beside its ends.
#[test]
fn a_list_of_lists_of_strings_keeps_its_stacks() {
    let list = vec![vec!["a".to_string()], vec![]];
    let bytes = to_wire(&list);
    assert_eq!(
        bytes,
        concat(&[
            &le32(2),
            &le32(1),
            &le32(0), // the stacks: each inner list's count
            &le32(5),
            &le32(5), // the ends: ["a"] is its end (1) and its byte
            &le32(1),
            b"a",
        ])
    );
    assert_eq!(from_wire::<Vec<Vec<String>>>(&bytes), Ok(list));
}

#[test]
fn any_string_of_a_long_list_reads_by_index() {
    let strings: Vec<String> = (0..1000).map(|i| "x".repeat(i % 13)).collect();
    let bytes = to_wire(&strings);
    let list = view_wire::<Vec<String>>(&bytes).expect("view");
    for i in [999, 0, 500, 1, 998, 7] {
        assert_eq!(list.get(i), Some(strings[i].as_str()), "{i}");
    }
    assert_eq!(list.get(1000), None);
    assert!(list.iter().eq(strings.iter().map(String::as_str)));
    assert_eq!(list.to_vec(), strings);
}

#[test]
fn a_sorted_list_of_strings_is_binary_searched() {
    let strings: Vec<String> = (0..100).map(|i| format!("k{i:03}")).collect();
    let bytes = to_wire(&strings);
    let list = view_wire::<Vec<String>>(&bytes).expect("view");
    assert_eq!(list.binary_search_by(|s| s.cmp("k042")), Ok(42));
    assert_eq!(list.binary_search_by(|s| s.cmp("k042x")), Err(43));
    assert_eq!(list.binary_search_by(|s| s.cmp("a")), Err(0));
}

/// An element out is its own encoding: the rebuilt stack, then its heap.
#[test]
fn an_element_out_of_a_length_only_list_is_its_own_encoding() {
    let strings = vec!["a".to_string(), "bcd".to_string(), String::new()];
    let bytes = to_wire(&strings);
    let list = view_wire::<Vec<String>>(&bytes).expect("view");
    for (i, s) in strings.iter().enumerate() {
        let out = list.wire(i).expect("in range");
        assert_eq!(out.bytes(), to_wire(s).as_slice(), "{i}");
        assert_eq!(out.decode().as_ref(), Ok(s));
    }
    assert!(list.wire(3).is_none());

    let numbers = vec![vec![1u32, 2], vec![], vec![9]];
    let bytes = to_wire(&numbers);
    let list = view_wire::<Vec<Vec<u32>>>(&bytes).expect("view");
    for (i, n) in numbers.iter().enumerate() {
        assert_eq!(list.wire(i).expect("in range").bytes(), to_wire(n));
    }

    // And at depth: a string out of the lists of strings of a struct.
    let nested = vec![vec!["x".to_string(), "yz".to_string()], vec![]];
    let bytes = to_wire(&nested);
    let outer = view_wire::<Vec<Vec<String>>>(&bytes).expect("view");
    assert_eq!(outer.wire(0).expect("0").bytes(), to_wire(&nested[0]));
    let inner = outer.get(0).expect("0");
    assert_eq!(
        inner.wire(1).expect("1").bytes(),
        to_wire(&"yz".to_string())
    );
}

// ---- corruption --------------------------------------------------------------

#[test]
fn an_end_past_the_region_is_eof() {
    // The first end names 5 bytes, there are 3.
    let region = concat(&[&le32(5), &le32(3), b"abc"]);
    assert_eq!(
        ListRef::<String>::view(2, &region).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        from_wire::<Vec<String>>(&concat(&[&le32(2), &region])),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn ends_that_decrease_are_eof() {
    let region = concat(&[&le32(2), &le32(1), &le32(3), b"abc"]);
    assert_eq!(
        ListRef::<String>::view(3, &region).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn bytes_after_the_last_end_are_eof() {
    let region = concat(&[&le32(1), &le32(2), b"abcd"]);
    assert_eq!(
        ListRef::<String>::view(2, &region).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
}

/// An end that is not a whole number of the inner list's elements cannot
/// rebuild a count.
#[test]
fn an_end_not_divisible_by_the_inner_stride_is_eof() {
    // One `Vec<u32>` of 3 bytes.
    let bytes = concat(&[&le32(1), &le32(3), &[1, 2, 3]]);
    assert_eq!(
        from_wire::<Vec<Vec<u32>>>(&bytes),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        view_wire::<Vec<Vec<u32>>>(&bytes).map(|_| ()),
        Err(Error::UnexpectedEof)
    );
    // The first of two: 4 bytes, then 5 more (an element of 5).
    let bytes = concat(&[&le32(2), &le32(4), &le32(9), &[0; 9]]);
    assert_eq!(
        from_wire::<Vec<Vec<u32>>>(&bytes),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn a_count_the_buffer_cannot_hold_is_eof() {
    assert_eq!(
        from_wire::<Vec<String>>(&le32(1000)),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        from_wire::<Vec<Vec<u8>>>(&concat(&[&le32(u32::MAX), &[0; 16]])),
        Err(Error::UnexpectedEof)
    );
    let bytes = to_wire(&vec!["a".to_string(), "bc".to_string()]);
    for cut in 4..bytes.len() {
        assert_eq!(
            from_wire::<Vec<String>>(&bytes[..cut]),
            Err(Error::UnexpectedEof),
            "cut at {cut}"
        );
    }
}

#[test]
fn a_bad_string_in_a_list_keeps_its_own_fault() {
    let mut bytes = to_wire(&vec!["ok".to_string(), "no".to_string()]);
    let last = bytes.len() - 1;
    bytes[last] = 0xFF;
    assert_eq!(from_wire::<Vec<String>>(&bytes), Err(Error::Utf8));
    assert_eq!(
        view_wire::<Vec<String>>(&bytes).map(|_| ()),
        Err(Error::Utf8)
    );
}
