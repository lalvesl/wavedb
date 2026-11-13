//! An `Option` is a flag byte in the stack and, when `Some`, the value's
//! whole encoding in the heap, whatever the value is; and the `NonZero`
//! numbers are plain fixed-width types.

use std::num::NonZeroU64;

use wavedb_wire::{Error, WaveWire, decode, encode};

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

const fn le64(n: u64) -> [u8; 8] {
    n.to_le_bytes()
}

/// Whether `T` has heap bytes (the constant, read at run time).
const fn heap<T: WaveWire>() -> bool {
    T::HEAP
}

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

#[test]
fn an_option_has_heap_whatever_its_type_is() {
    assert!(heap::<Option<u64>>());
    assert!(heap::<Option<(u8, u16)>>());
    assert!(heap::<Option<NonZeroU64>>());
    assert!(heap::<Option<String>>());
    assert!(heap::<Option<Vec<u8>>>());
    assert_eq!(<Option<u64> as WaveWire>::STACK_SIZE, 1);
    assert_eq!(<Option<String> as WaveWire>::STACK_SIZE, 1);
}

#[test]
fn an_option_is_a_flag_and_the_values_encoding_in_the_heap() {
    assert_eq!(encode(&None::<u64>).to_bytes(), [0]);
    assert_eq!(encode(&Some(5u64)).to_bytes(), concat(&[&[1], &le64(5)]));
    assert_eq!(
        encode(&Some("hi".to_string())).to_bytes(),
        concat(&[&[1], &le32(2), b"hi"])
    );
    assert_eq!(encode(&None::<String>).to_bytes(), [0]);
}

/// A list of options keeps an ends column, and reads any element in O(1).
#[test]
fn a_list_of_options_has_ends_and_reads_by_index() {
    let list = vec![Some(1u64), None, Some(3)];
    let bytes = encode(&list).to_bytes();
    assert_eq!(
        bytes,
        concat(&[
            &le32(3),
            &[1, 0, 1], // the flags, side by side
            &le32(8),
            &le32(8),
            &le32(16), // the ends
            &le64(1),
            &le64(3), // the heaps
        ])
    );
    assert_eq!(decode(&bytes).value::<Vec<Option<u64>>>(), Ok(list));
    let view = decode(&bytes).view::<Vec<Option<u64>>>().expect("view");
    assert_eq!(
        (view.get(2), view.get(1), view.get(0)),
        (Some(Some(3)), Some(None), Some(Some(1)))
    );
    let strings = vec![Some("a".to_string()), None, Some(String::new())];
    assert_eq!(
        decode(&encode(&strings).to_bytes()).value::<Vec<Option<String>>>(),
        Ok(strings)
    );
}

#[test]
fn an_option_of_a_non_zero_follows_the_general_rule() {
    let five = NonZeroU64::new(5);
    assert_eq!(encode(&five).to_bytes(), concat(&[&[1], &le64(5)]));
    assert_eq!(encode(&None::<NonZeroU64>).to_bytes(), [0]);
    assert_eq!(decode(&[0]).value::<Option<NonZeroU64>>(), Ok(None));
    assert_eq!(
        decode(&concat(&[&[1], &le64(5)])).value::<Option<NonZeroU64>>(),
        Ok(five)
    );
    // A zero under a `Some` flag is the number's fault.
    assert_eq!(
        decode(&concat(&[&[1], &[0; 8]])).value::<Option<NonZeroU64>>(),
        Err(Error::Zero)
    );
}

#[test]
fn a_non_zero_is_a_fixed_width_number() {
    assert!(!heap::<NonZeroU64>());
    assert_eq!(<NonZeroU64 as WaveWire>::STACK_SIZE, 8);
    assert_eq!(
        encode(&NonZeroU64::new(9)).to_bytes(),
        concat(&[&[1], &le64(9)])
    );
    let nine = NonZeroU64::new(9).expect("9");
    assert_eq!(encode(&nine).to_bytes(), le64(9));
    assert_eq!(decode(&le64(9)).value::<NonZeroU64>(), Ok(nine));
}

#[test]
fn a_zero_non_zero_is_zero_fault() {
    assert_eq!(decode(&[0; 8]).value::<NonZeroU64>(), Err(Error::Zero));
    assert_eq!(decode(&[0; 8]).view::<NonZeroU64>(), Err(Error::Zero));
    assert_eq!(
        decode(&concat(&[&le32(1), &[0; 8]])).value::<Vec<NonZeroU64>>(),
        Err(Error::Zero)
    );
}

#[test]
fn a_flag_that_is_neither_zero_nor_one_is_an_invalid_bool() {
    assert_eq!(
        decode(&[2, 7]).value::<Option<u8>>(),
        Err(Error::InvalidBool(2))
    );
    assert_eq!(
        decode(&[9]).view::<Option<String>>(),
        Err(Error::InvalidBool(9))
    );
}
