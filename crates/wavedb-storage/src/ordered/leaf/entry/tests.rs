//! Entry words, shapes and groups, against their definitions.

use super::super::group::{GROUP_BYTES, Group, Shape};
use super::*;

const LAYOUTS: [Layout; 2] = [Layout::PLAIN, Layout::COUNTED];

fn group(base_block: u64, shape: Shape) -> Group {
    Group {
        first: 0,
        base_block,
        shape,
    }
}

#[test]
fn an_entry_takes_five_bytes_plain_and_six_counted() {
    assert_eq!(Layout::PLAIN.bytes(), 5);
    assert_eq!(Layout::COUNTED.bytes(), 6);
    assert!(!Layout::PLAIN.counted());
    assert!(Layout::COUNTED.counted());
    assert_eq!(Layout::PLAIN.field_bits(), 21);
    assert_eq!(Layout::COUNTED.field_bits(), 17);
}

#[test]
fn a_word_gives_back_its_quantum_flags_count_and_field() {
    for layout in LAYOUTS {
        let field = (1 << layout.field_bits()) - 3;
        let word = layout.word(0xABCD, 5, 1234, field);
        assert_eq!(layout.q(word), 0xABCD);
        assert_eq!(layout.flags(word), 5);
        assert_eq!(layout.field(word), field);
        let count = if layout.counted() { 1234 } else { 0 };
        assert_eq!(layout.count(word), count);
    }
}

#[test]
fn the_quantum_sits_in_the_highest_sixteen_bits() {
    assert_eq!(Layout::PLAIN.word(0xABCD, 0, 0, 0) >> 24, 0xABCD);
    assert_eq!(Layout::COUNTED.word(0xABCD, 0, 0, 0) >> 32, 0xABCD);
    for layout in LAYOUTS {
        assert!(layout.word(1, 7, 4000, u32::MAX) < layout.word(2, 0, 0, 0));
        assert!(layout.word(2, 0, 0, 0) < layout.word(2, 1, 0, 0));
    }
}

#[test]
fn a_word_leaves_nothing_above_its_width() {
    for layout in LAYOUTS {
        let word = layout.word(u16::MAX, 7, u16::MAX, u32::MAX);
        assert_eq!(word >> layout.bits(), 0);
        assert_eq!(layout.field(word), (1 << layout.field_bits()) - 1);
    }
}

#[test]
fn a_field_wider_than_the_layout_is_cut() {
    for layout in LAYOUTS {
        let word = layout.word(9, 2, 0, u32::MAX);
        assert_eq!(layout.q(word), 9);
        assert_eq!(layout.flags(word), 2);
    }
}

#[test]
fn a_count_saturates_in_a_counted_layout() {
    let c = Layout::COUNTED;
    let word = c.word(1, 0, COUNT_SATURATED + 500, 7);
    assert_eq!(c.count(word), COUNT_SATURATED);
    let word = c.word(1, 0, u16::MAX, 7);
    assert_eq!(c.count(word), COUNT_SATURATED);
    assert_eq!(c.count(c.with_count(word, 17)), 17);
    assert_eq!(c.count(c.with_count(word, u16::MAX)), COUNT_SATURATED);
    assert_eq!(c.field(word), 7);
}

#[test]
fn a_plain_layout_has_no_count() {
    let p = Layout::PLAIN;
    let word = p.word(4, 1, 999, 12);
    assert_eq!(p.count(word), 0);
    assert_eq!(p.with_count(word, 55), word);
    assert_eq!(p.word(4, 1, 0, 12), word);
}

#[test]
fn a_count_below_saturation_is_kept() {
    let c = Layout::COUNTED;
    let word = c.word(1, 0, COUNT_SATURATED - 1, 0);
    assert_eq!(c.count(word), COUNT_SATURATED - 1);
}

#[test]
fn with_q_changes_only_the_quantum() {
    for layout in LAYOUTS {
        let word = layout.word(10, 5, 300, 77);
        let next = layout.with_q(word, 0xFFFF);
        assert_eq!(layout.q(next), 0xFFFF);
        assert_eq!(layout.flags(next), 5);
        assert_eq!(layout.count(next), layout.count(word));
        assert_eq!(layout.field(next), 77);
        assert_eq!(layout.with_q(next, 10), word);
    }
}

#[test]
fn with_flags_changes_only_the_flags() {
    for layout in LAYOUTS {
        let word = layout.word(10, 5, 300, 77);
        let next = layout.with_flags(word, 2);
        assert_eq!(layout.flags(next), 2);
        assert_eq!(layout.q(next), 10);
        assert_eq!(layout.count(next), layout.count(word));
        assert_eq!(layout.field(next), 77);
        assert_eq!(layout.with_flags(next, 5), word);
    }
}

#[test]
fn with_flags_ignores_bits_above_the_three() {
    for layout in LAYOUTS {
        let word = layout.word(10, 0, 0, 77);
        let next = layout.with_flags(word, 0xFF);
        assert_eq!(layout.flags(next), 7);
        assert_eq!(layout.q(next), 10);
        assert_eq!(layout.field(next), 77);
    }
}

#[test]
fn with_field_changes_only_the_field() {
    for layout in LAYOUTS {
        let word = layout.word(10, 5, 300, 77);
        let next = layout.with_field(word, 1000);
        assert_eq!(layout.field(next), 1000);
        assert_eq!(layout.q(next), 10);
        assert_eq!(layout.flags(next), 5);
        assert_eq!(layout.count(next), layout.count(word));
        assert_eq!(layout.with_field(next, 77), word);
    }
}

#[test]
fn with_field_cuts_a_field_wider_than_the_layout() {
    for layout in LAYOUTS {
        let word = layout.word(10, 5, 300, 0);
        let next = layout.with_field(word, u32::MAX);
        assert_eq!(layout.field(next), (1 << layout.field_bits()) - 1);
        assert_eq!(layout.q(next), 10);
        assert_eq!(layout.flags(next), 5);
        assert_eq!(layout.count(next), layout.count(word));
    }
}

#[test]
fn a_word_is_written_little_endian_over_exactly_its_bytes() {
    for layout in LAYOUTS {
        let word = layout.word(0x1234, 3, 0x0ABC, 0x1_2345);
        let mut out = [0xFFu8; 8];
        layout.write(word, &mut out);
        let n = layout.bytes();
        assert_eq!(out[..n], word.to_le_bytes()[..n]);
        assert!(out[n..].iter().all(|&b| b == 0xFF));
        assert_eq!(layout.read(&out), word);
    }
}

#[test]
fn a_read_takes_only_the_bytes_of_its_layout() {
    let bytes = [1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(Layout::PLAIN.read(&bytes), 0x05_0403_0201);
    assert_eq!(Layout::COUNTED.read(&bytes), 0x0605_0403_0201);
}

mod group;
mod shape;
