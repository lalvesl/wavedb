//! The bit reads against a model: a key as a vector of bits.

use super::*;

/// xorshift64: deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn key(&mut self) -> Vec<u8> {
        let len = self.below(80) as usize;
        // Mostly few distinct bytes, so keys share long prefixes.
        (0..len)
            .map(|_| {
                [0, 0xFF, 0x80, 1, self.next() as u8][self.below(5) as usize]
            })
            .collect()
    }
}

/// Bit `i` of `key`, padded: the model.
fn bit(key: &[u8], i: usize) -> bool {
    key.get(i / 8).is_some_and(|b| b & (0x80 >> (i % 8)) != 0)
}

/// The model's number of `n` bits from `at`, `n` at most 128.
fn model(key: &[u8], at: usize, n: usize) -> u128 {
    (0..n).fold(0, |v, k| (v << 1) | u128::from(bit(key, at + k)))
}

#[test]
fn a_window_reads_any_bits_at_any_offset() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let key = rng.key();
        let at = rng.below(700) as usize;
        let n = rng.below(65) as u32;
        assert_eq!(
            u128::from(window(&key, at, n)),
            model(&key, at, n as usize),
            "{key:?} at {at} n {n}"
        );
    }
}

#[test]
fn a_wide_number_is_the_bits_it_reads() {
    let mut rng = Rng(7);
    for _ in 0..5_000 {
        let key = rng.key();
        let at = rng.below(300) as usize;
        let width = rng.below(129) as usize;
        let wide = Wide::of(&key, at, width);
        let be = wide.be();
        assert_eq!(be.len(), width.div_ceil(8));
        let value = be.iter().fold(0u128, |v, &b| (v << 8) | u128::from(b));
        assert_eq!(value, model(&key, at, width), "{key:?} at {at} w {width}");
        assert_eq!(Wide::from_be(be, width), wide);
        if width <= 64 {
            assert_eq!(wide.to_u64().map(u128::from), Some(value));
            assert_eq!(Wide::small(value as u64, width), wide);
        }
    }
}

#[test]
fn a_difference_is_counted_in_quanta() {
    let mut rng = Rng(11);
    for _ in 0..20_000 {
        let width = rng.below(121) as usize;
        let a = rng.key();
        // Often near `a`, to land within the quanta.
        let b = if rng.below(2) == 0 {
            rng.key()
        } else {
            let mut b = a.clone();
            if let Some(last) = b.last_mut() {
                *last = last.wrapping_sub(rng.below(4) as u8);
            }
            b
        };
        let at = rng.below(64) as usize;
        let (ma, mb) = (model(&a, at, width), model(&b, at, width));
        let want = if ma < mb {
            Diff::Before
        } else if ma - mb <= 0xFFFF {
            Diff::At((ma - mb) as u16)
        } else {
            Diff::Past
        };
        let got = Wide::of(&a, at, width).diff(&Wide::of(&b, at, width));
        assert_eq!(got, want, "{a:?} - {b:?} at {at} w {width}");
        assert_eq!(Diff::of(ma.cast_signed() - mb.cast_signed()), want);
    }
}

#[test]
fn the_quanta_order_before_inside_past() {
    assert!(Diff::Before < Diff::At(0));
    assert!(Diff::At(0xFFFF) < Diff::Past);
    assert_eq!(Diff::of(-1), Diff::Before);
    assert_eq!(Diff::of(0x1_0000), Diff::Past);
}

#[test]
fn a_wide_number_grows_within_its_width_only() {
    let w = Wide::small(0xFFFE, 16);
    assert_eq!(w.plus(1), Some(Wide::small(0xFFFF, 16)));
    assert_eq!(w.plus(2), None, "a carry out of the width");
    let w = Wide::small(0b101, 3);
    assert_eq!(w.plus(2), Some(Wide::small(0b111, 3)));
    assert_eq!(w.plus(3), None);
    let big = Wide::of(&[0xFF; 20], 0, 150);
    assert_eq!(big.plus(1), None);
    let below = Wide::of(&[0x7F, 0xFF, 0xFF], 0, 24);
    assert_eq!(below.plus(1), Some(Wide::of(&[0x80, 0, 0], 0, 24)));
}

#[test]
fn a_start_keeps_its_bits_and_moves_by_quanta() {
    let mut rng = Rng(3);
    for _ in 0..5_000 {
        let key = rng.key();
        let bits = rng.below(DEPTH as u64 + 1) as usize;
        let start = Bits::of(&key, bits);
        for i in 0..DEPTH {
            assert_eq!(
                bit(start.bytes(), i),
                i < bits && bit(&key, i),
                "bit {i}"
            );
        }
        let trimmed = start.trimmed();
        assert!(trimmed.last().copied().unwrap_or(1) != 0);
        assert_eq!(Bits::of(&trimmed, DEPTH), start);
        // A part put back where it was read gives the start back.
        let at = rng.below(bits as u64 + 1) as usize;
        let width = (bits - at).min(rng.below(200) as usize);
        let mut rebuilt = Bits::of(&key, at);
        rebuilt.put(at, &start.wide(at, width));
        assert_eq!(rebuilt, Bits::of(&key, at + width));
        if bits >= 16 {
            let q = rng.below(70_000) as u32;
            let moved = start.plus(bits, q);
            let sum = model(start.bytes(), bits - 16, 16) + u128::from(q);
            let high_full = (0..bits - 16).all(|i| bit(start.bytes(), i));
            if sum < 1 << 16 {
                let moved = moved.unwrap();
                assert_eq!(model(moved.bytes(), bits - 16, 16), sum);
                assert!(
                    moved.first_difference(&start).is_none_or(|d| d < bits)
                );
            } else if high_full && bits == 16 {
                assert!(moved.is_none());
            }
        }
    }
}

#[test]
fn the_first_difference_is_a_bit_padded_keys_part_at() {
    assert_eq!(first_difference(b"ab", b"ab\0\0"), None);
    assert_eq!(first_difference(b"", b"\x01"), Some(7));
    assert_eq!(first_difference(&[0x80], &[0]), Some(0));
    assert_eq!(first_difference(&[1, 2, 3], &[1, 2, 2]), Some(23));
    let mut rng = Rng(5);
    for _ in 0..5_000 {
        let (a, b) = (rng.key(), rng.key());
        let want =
            (0..8 * a.len().max(b.len())).find(|&i| bit(&a, i) != bit(&b, i));
        assert_eq!(first_difference(&a, &b), want);
    }
}
