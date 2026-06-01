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

#[test]
fn a_shape_with_zero_or_too_many_size_bits_is_refused() {
    assert!(Shape::new(0, 1, 1).is_none());
    assert!(Shape::new(17, 1, 1).is_none());
    assert!(Shape::new(1, 1, 1).is_some());
    assert!(Shape::new(16, 1, 1).is_some());
}

#[test]
fn a_shape_with_a_zero_factor_is_refused() {
    assert!(Shape::new(5, 0, 1).is_none());
    assert!(Shape::new(5, 1, 0).is_none());
    assert!(Shape::new(5, 255, 255).is_some());
}

#[test]
fn a_shape_keeps_what_it_was_given() {
    let s = Shape::new(7, 3, 9).unwrap();
    assert_eq!(
        (s.size_bits(), s.address_factor(), s.size_factor()),
        (7, 3, 9)
    );
}

#[test]
fn a_shape_round_trips_through_its_bytes() {
    for s in [Shape::DISK, Shape::REMOTE, Shape::new(16, 255, 3).unwrap()] {
        assert_eq!(Shape::from_bytes(s.to_bytes()), Some(s));
    }
    assert_eq!(Shape::DISK.to_bytes(), [5, 1, 1]);
}

#[test]
fn bytes_that_are_not_a_shape_are_refused() {
    assert!(Shape::from_bytes([0, 1, 1]).is_none());
    assert!(Shape::from_bytes([17, 1, 1]).is_none());
    assert!(Shape::from_bytes([5, 0, 1]).is_none());
    assert!(Shape::from_bytes([5, 1, 0]).is_none());
}

#[test]
fn a_size_unit_is_one_block_while_the_size_field_counts_the_page() {
    let s = Shape::DISK;
    assert_eq!(s.unit_for(0), 1);
    assert_eq!(s.unit_for(1), 1);
    assert_eq!(s.unit_for(32), 1);
}

#[test]
fn a_size_unit_grows_to_bring_a_larger_page_within_the_size_field() {
    let s = Shape::DISK;
    assert_eq!(s.unit_for(33), 2);
    assert_eq!(s.unit_for(64), 2);
    assert_eq!(s.unit_for(65), 3);
    assert_eq!(s.unit_for(32 * 255), 255);
    assert_eq!(Shape::REMOTE.unit_for(64), 1);
    assert_eq!(Shape::REMOTE.unit_for(65), 2);
}

#[test]
fn a_page_is_given_whole_size_units() {
    let s = Shape::DISK;
    assert_eq!(s.canonical(1), 1);
    assert_eq!(s.canonical(32), 32);
    assert_eq!(s.canonical(33), 34);
    assert_eq!(s.canonical(64), 64);
    assert_eq!(s.canonical(65), 66);
    assert_eq!(s.canonical(97), 100);
    for blocks in 1..2000 {
        let c = s.canonical(blocks);
        assert!(c >= blocks);
        assert_eq!(c % s.unit_for(blocks), 0);
        assert_eq!(s.canonical(c), c);
    }
}

#[test]
fn a_shape_sized_for_a_page_takes_its_unit_and_keeps_the_rest() {
    let s = Shape::new(5, 3, 1).unwrap().sized_for(100).unwrap();
    assert_eq!(s.size_factor(), 4);
    assert_eq!(s.size_bits(), 5);
    assert_eq!(s.address_factor(), 3);
    assert_eq!(Shape::DISK.sized_for(10), Some(Shape::DISK));
}

#[test]
fn a_page_needing_a_unit_past_a_byte_has_no_shape() {
    assert!(Shape::DISK.sized_for(32 * 255).is_some());
    assert!(Shape::DISK.sized_for(32 * 255 + 1).is_none());
}

#[test]
fn a_disk_group_reaches_65535_blocks_plain_and_4095_counted() {
    assert_eq!(Shape::DISK.window(Layout::PLAIN), (1 << 16) - 1);
    assert_eq!(Shape::DISK.window(Layout::COUNTED), (1 << 12) - 1);
    let s = Shape::new(5, 4, 1).unwrap();
    assert_eq!(s.window(Layout::PLAIN), ((1 << 16) - 1) * 4);
}

#[test]
fn a_group_round_trips_through_its_ten_bytes() {
    let shapes = [
        Shape::DISK,
        Shape::REMOTE,
        Shape::new(16, 255, 200).unwrap(),
    ];
    for shape in shapes {
        for base_block in [0, 1, 4096, (1 << 43) - 1] {
            for first in [0, 1, 300, u16::MAX] {
                let g = Group {
                    first,
                    base_block,
                    shape,
                };
                let mut out = [0xEEu8; GROUP_BYTES + 2];
                g.write(&mut out);
                assert_eq!(out[GROUP_BYTES..], [0xEE, 0xEE]);
                assert_eq!(Group::read(&out), g);
            }
        }
    }
}

#[test]
fn a_base_holds_below_two_to_the_forty_third() {
    assert!(Group::holds_base(0));
    assert!(Group::holds_base((1 << 43) - 1));
    assert!(!Group::holds_base(1 << 43));
    assert!(!Group::holds_base(u64::MAX));
}

#[test]
fn a_page_in_reach_round_trips_through_encode_and_decode() {
    for layout in LAYOUTS {
        let g = group(5000, Shape::DISK);
        for (address, blocks) in [(5000, 1), (5123, 7), (5000, 32), (9000, 32)]
        {
            let field = g.encode(layout, address, blocks).unwrap();
            assert_eq!(g.decode(layout, field), Some((address, blocks)));
        }
    }
}

#[test]
fn a_page_round_trips_through_a_group_of_larger_units() {
    for layout in LAYOUTS {
        let shape = Shape::new(5, 4, 3).unwrap();
        let g = group(1000, shape);
        let field = g.encode(layout, 1040, 27).unwrap();
        assert_eq!(g.decode(layout, field), Some((1040, 27)));
        let field = g.encode(layout, 1000, 96).unwrap();
        assert_eq!(g.decode(layout, field), Some((1000, 96)));
    }
}

#[test]
fn a_page_below_the_base_is_refused() {
    let g = group(100, Shape::DISK);
    assert!(g.encode(Layout::PLAIN, 99, 1).is_none());
    assert!(g.encode(Layout::PLAIN, 0, 1).is_none());
    assert!(g.encode(Layout::PLAIN, 100, 1).is_some());
}

#[test]
fn a_page_off_the_address_factor_is_refused() {
    let g = group(100, Shape::new(5, 4, 1).unwrap());
    assert!(g.encode(Layout::PLAIN, 102, 1).is_none());
    assert!(g.encode(Layout::PLAIN, 104, 1).is_some());
}

#[test]
fn a_page_of_blocks_that_are_not_whole_size_units_is_refused() {
    let g = group(100, Shape::new(5, 1, 2).unwrap());
    assert!(g.encode(Layout::PLAIN, 100, 3).is_none());
    assert!(g.encode(Layout::PLAIN, 100, 4).is_some());
}

#[test]
fn a_page_of_no_blocks_is_refused() {
    let g = group(100, Shape::DISK);
    assert!(g.encode(Layout::PLAIN, 100, 0).is_none());
}

#[test]
fn a_page_at_the_hole_marker_unit_is_refused() {
    for layout in LAYOUTS {
        let g = group(100, Shape::DISK);
        let marker = Shape::DISK.window(layout);
        assert!(g.encode(layout, 100 + marker, 1).is_none());
        assert!(g.encode(layout, 100 + marker + 50, 1).is_none());
        let field = g.encode(layout, 100 + marker - 1, 1).unwrap();
        assert_eq!(g.decode(layout, field), Some((100 + marker - 1, 1)));
    }
}

#[test]
fn a_page_of_more_size_units_than_the_size_field_counts_is_refused() {
    let g = group(100, Shape::DISK);
    assert!(g.encode(Layout::PLAIN, 100, 32).is_some());
    assert!(g.encode(Layout::PLAIN, 100, 33).is_none());
    let g = group(100, Shape::new(5, 1, 2).unwrap());
    assert!(g.encode(Layout::PLAIN, 100, 64).is_some());
    assert!(g.encode(Layout::PLAIN, 100, 66).is_none());
}

#[test]
fn a_hole_decodes_to_no_page() {
    for layout in LAYOUTS {
        for shape in [Shape::DISK, Shape::REMOTE, Shape::new(8, 2, 3).unwrap()]
        {
            let g = group(77, shape);
            assert_eq!(g.decode(layout, g.hole(layout)), None);
            assert!(g.hole(layout) < 1 << layout.field_bits());
        }
    }
}

#[test]
fn a_hole_fits_the_field_of_its_layout() {
    for layout in LAYOUTS {
        let g = group(0, Shape::DISK);
        let word = layout.with_field(layout.word(3, 1, 0, 0), g.hole(layout));
        assert_eq!(layout.field(word), g.hole(layout));
        assert_eq!(g.decode(layout, layout.field(word)), None);
    }
}

#[test]
fn a_stand_in_is_always_encodable() {
    let shapes = [
        Shape::DISK,
        Shape::REMOTE,
        Shape::new(5, 3, 7).unwrap(),
        Shape::new(16, 255, 255).unwrap(),
        Shape::new(1, 1, 1).unwrap(),
    ];
    for layout in LAYOUTS {
        for shape in shapes {
            for base_block in [0, 1, 123_456, (1 << 43) - 1] {
                let g = group(base_block, shape);
                let (address, blocks) = g.stand_in();
                assert_eq!(blocks, u64::from(shape.size_factor()));
                let field = g.encode(layout, address, blocks).unwrap();
                assert_eq!(g.decode(layout, field), Some((address, blocks)));
            }
        }
    }
}
