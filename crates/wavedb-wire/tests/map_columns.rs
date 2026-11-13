//! A map is two columns (RFC 0086 §5): the keys' list region, then the
//! values', each laid out for its type, the count in the slot.

use std::collections::BTreeMap;

use wavedb_wire::{Error, WaveWire, decode, encode};

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// A map's bytes built by hand from entries in the order given: the count,
/// the keys' list region, then the values'.
fn columns<K: WaveWire + Clone, V: WaveWire + Clone>(
    pairs: &[(K, V)],
) -> Vec<u8> {
    let keys: Vec<K> = pairs.iter().map(|(k, _)| k.clone()).collect();
    let values: Vec<V> = pairs.iter().map(|(_, v)| v.clone()).collect();
    [
        encode(&keys).to_bytes().to_vec(),
        encode(&values).to_bytes()[4..].to_vec(),
    ]
    .concat()
}

const fn anchor(n: u8) -> [u8; 16] {
    let mut key = [0u8; 16];
    key[15] = n;
    key[0] = 0xA0;
    key
}

/// A page's entries: fixed-width keys, byte-string values. The bytes are the
/// page body's columns (the keys back to back, the values' ends, the values),
/// less the slots the hand-written columns spend on their lengths.
#[test]
fn a_map_of_fixed_keys_to_byte_strings_is_its_page_body_columns() {
    let map: BTreeMap<[u8; 16], Vec<u8>> = [
        (anchor(1), vec![1u8, 2, 3]),
        (anchor(2), vec![]),
        (anchor(9), vec![7, 7]),
    ]
    .into_iter()
    .collect();
    let bytes = encode(&map).to_bytes();
    let keys = concat(&[&anchor(1), &anchor(2), &anchor(9)]);
    let ends = concat(&[&le32(3), &le32(3), &le32(5)]);
    let data = [1u8, 2, 3, 7, 7];
    assert_eq!(bytes, concat(&[&le32(3), &keys, &ends, &data]));
    // The columns' own bytes, as the page body spends them: 16 a key, 4 an
    // end, and the data; the map adds only its count.
    assert_eq!(bytes.len(), 4 + 16 * 3 + 4 * 3 + data.len());
    assert_eq!(
        decode(&bytes).value::<BTreeMap<[u8; 16], Vec<u8>>>(),
        Ok(map)
    );
}

#[test]
fn a_map_of_byte_strings_to_byte_strings_is_two_ends_and_two_byte_runs() {
    let map: BTreeMap<Vec<u8>, Vec<u8>> = [
        (vec![1u8], vec![9u8, 9]),
        (vec![1, 0], vec![]),
        (vec![2], vec![5]),
    ]
    .into_iter()
    .collect();
    let bytes = encode(&map).to_bytes();
    assert_eq!(
        bytes,
        concat(&[
            &le32(3), // count
            &le32(1),
            &le32(3),
            &le32(4),      // key ends
            &[1, 1, 0, 2], // key bytes
            &le32(2),
            &le32(2),
            &le32(3),   // value ends
            &[9, 9, 5], // value bytes
        ])
    );
    assert_eq!(
        decode(&bytes).value::<BTreeMap<Vec<u8>, Vec<u8>>>(),
        Ok(map)
    );
}

fn pages() -> BTreeMap<[u8; 16], Vec<u8>> {
    (0..50u8)
        .map(|i| (anchor(i * 2), vec![i; usize::from(i % 5)]))
        .collect()
}

#[test]
fn a_map_is_read_by_key_and_a_miss_is_none() {
    let map = pages();
    let bytes = encode(&map).to_bytes();
    let view = decode(&bytes)
        .view::<BTreeMap<[u8; 16], Vec<u8>>>()
        .expect("view");
    assert_eq!(view.len(), 50);
    for (k, v) in &map {
        assert_eq!(view.get(k), Some(v.as_slice()));
    }
    assert_eq!(view.get(&anchor(1)), None, "between two keys");
    assert_eq!(view.get(&anchor(255)), None, "past the last");
    assert_eq!(view.get(&[0u8; 16]), None, "before the first");
    assert_eq!(view.key(3), Some(anchor(6)));
    assert_eq!(view.value(3), Some(&[3u8, 3, 3][..]));
    assert!(view.key(50).is_none() && view.value(50).is_none());
    assert_eq!(view.search_by(|k| k.cmp(&anchor(5))), Err(3));
}

#[test]
fn a_map_is_read_by_a_range_of_keys() {
    let bytes = encode(&pages()).to_bytes();
    let view = decode(&bytes)
        .view::<BTreeMap<[u8; 16], Vec<u8>>>()
        .expect("view");
    let from = anchor(10);
    let to = anchor(20);
    let keys: Vec<_> = view.range(from..to).map(|(k, _)| k[15]).collect();
    assert_eq!(keys, [10, 12, 14, 16, 18]);
    assert_eq!(view.range::<[u8; 16]>(..).count(), 50);
    assert_eq!(view.range(anchor(98)..).count(), 1);
}

/// A value out is its own encoding, the rebuilt length stack first.
#[test]
fn a_value_out_of_a_map_is_its_own_encoding() {
    let map = pages();
    let bytes = encode(&map).to_bytes();
    let view = decode(&bytes)
        .view::<BTreeMap<[u8; 16], Vec<u8>>>()
        .expect("view");
    for (i, v) in map.values().enumerate() {
        let out = view.wire(i).expect("in range");
        assert_eq!(out.bytes(), encode(v).to_bytes().as_slice(), "{i}");
    }
    assert!(view.wire(50).is_none());
    // A value with heap of its own (a list of strings) too.
    let nested: BTreeMap<u64, Vec<String>> = [
        (1, vec!["a".to_string(), "bc".to_string()]),
        (2, vec![]),
        (3, vec![String::new()]),
    ]
    .into_iter()
    .collect();
    let bytes = encode(&nested).to_bytes();
    let view = decode(&bytes)
        .view::<BTreeMap<u64, Vec<String>>>()
        .expect("view");
    for (i, v) in nested.values().enumerate() {
        assert_eq!(
            view.wire(i).expect("in range").bytes(),
            encode(v).to_bytes()
        );
    }
    assert_eq!(
        decode(&bytes).value::<BTreeMap<u64, Vec<String>>>(),
        Ok(nested)
    );
}

#[test]
fn keys_out_of_order_or_repeated_are_unordered() {
    for pairs in [
        vec![(anchor(2), vec![1u8]), (anchor(1), vec![2])],
        vec![(anchor(1), vec![1u8]), (anchor(1), vec![2])],
    ] {
        let bytes = columns(&pairs);
        assert_eq!(
            decode(&bytes).value::<BTreeMap<[u8; 16], Vec<u8>>>(),
            Err(Error::Unordered)
        );
        assert_eq!(
            decode(&bytes)
                .view::<BTreeMap<[u8; 16], Vec<u8>>>()
                .map(|_| ()),
            Err(Error::Unordered)
        );
    }
    let strings = vec![("b".to_string(), 1u8), ("a".to_string(), 2)];
    assert_eq!(
        decode(&columns(&strings)).value::<BTreeMap<String, u8>>(),
        Err(Error::Unordered)
    );
}

#[test]
fn a_cut_or_inflated_map_is_eof() {
    let bytes = encode(&pages()).to_bytes();
    for cut in [0, 3, 4, 40, bytes.len() - 1] {
        assert_eq!(
            decode(&bytes[..cut]).value::<BTreeMap<[u8; 16], Vec<u8>>>(),
            Err(Error::UnexpectedEof),
            "cut at {cut}"
        );
    }
    // A count the columns cannot hold.
    let inflated = concat(&[&le32(1_000_000), &bytes[4..]]);
    assert_eq!(
        decode(&inflated).value::<BTreeMap<[u8; 16], Vec<u8>>>(),
        Err(Error::UnexpectedEof)
    );
}

#[test]
fn an_empty_map_is_its_count() {
    let map = BTreeMap::<[u8; 16], Vec<u8>>::new();
    assert_eq!(encode(&map).to_bytes(), le32(0));
    let bytes = encode(&map).to_bytes();
    let view = decode(&bytes)
        .view::<BTreeMap<[u8; 16], Vec<u8>>>()
        .expect("view");
    assert!(view.is_empty());
    assert_eq!(view.get(&anchor(1)), None);
}
