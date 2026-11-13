//! A map is a list of pairs in key order, read by key (RFC 0086 §5).

use std::collections::BTreeMap;

use wavedb_wire::{Error, MapRef, WaveWire, decode, encode};

/// A map's bytes built by hand from entries in the order given (sorted or
/// not): the count, the keys' list region, then the values'.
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

const fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

/// Whether `T` has heap bytes (the constant, read at run time).
const fn heap<T: WaveWire>() -> bool {
    T::HEAP
}

#[derive(WaveWire, PartialEq, Eq, Debug, Clone)]
struct Row {
    id: u64,
    name: String,
}

fn row(id: u64, name: &str) -> Row {
    Row {
        id,
        name: name.into(),
    }
}

fn map() -> BTreeMap<u64, String> {
    [(10, "ten"), (20, ""), (30, "thirty"), (40, "forty")]
        .into_iter()
        .map(|(k, v)| (k, v.to_string()))
        .collect()
}

#[test]
fn a_map_has_heap_bytes_whatever_it_holds() {
    assert!(heap::<BTreeMap<u8, u8>>());
}

#[test]
fn a_map_is_its_keys_then_its_values() {
    let m = map();
    let bytes = encode(&m).to_bytes();
    assert_eq!(
        bytes,
        [
            &le32(4)[..], // the count
            // the keys: a fixed stride
            &10u64.to_le_bytes(),
            &20u64.to_le_bytes(),
            &30u64.to_le_bytes(),
            &40u64.to_le_bytes(),
            // the values: strings, their ends then their bytes
            &le32(3),
            &le32(3),
            &le32(9),
            &le32(14),
            b"tenthirtyforty",
        ]
        .concat()
    );
    assert_eq!(
        decode(&bytes).value::<BTreeMap<u64, String>>(),
        Ok(m.clone())
    );
    assert_eq!(m.heap_size(), bytes.len() - 4);
}

#[test]
fn a_map_is_read_by_key() {
    let bytes = encode(&map()).to_bytes();
    let v: MapRef<'_, u64, String> = decode(&bytes)
        .view::<BTreeMap<u64, String>>()
        .expect("view");
    assert_eq!(v.len(), 4);
    assert_eq!(v.get(&30), Some("thirty"));
    assert_eq!(v.get(&20), Some(""));
    assert_eq!(v.get(&10), Some("ten"));
    assert_eq!(v.get(&25), None, "a miss");
    assert_eq!(v.get(&0), None);
    assert_eq!(v.get(&99), None);
    assert_eq!(v.get_by(|k| k.cmp(&40)), Some("forty"));
    assert_eq!(
        v.iter().map(|(k, _)| k).collect::<Vec<_>>(),
        [10, 20, 30, 40]
    );
    assert_eq!(v.key(2), Some(30));
    assert_eq!(v.value(2), Some("thirty"));
    assert_eq!(v.search_by(|k| k.cmp(&25)), Err(2));
    // A value out as its own buffer.
    let out = v.wire(2).expect("entry 2");
    assert_eq!(
        out.bytes(),
        encode(&"thirty".to_string()).to_bytes().as_slice()
    );
    assert_eq!(out.value(), Ok("thirty".to_string()));
    assert!(v.wire(4).is_none());
    assert_eq!(BTreeMap::from_ref(v), map());
    assert_eq!(
        format!("{v:?}"),
        r#"{10: "ten", 20: "", 30: "thirty", 40: "forty"}"#
    );
}

#[test]
fn a_map_is_read_by_a_range_of_keys() {
    let bytes = encode(&map()).to_bytes();
    let v = decode(&bytes)
        .view::<BTreeMap<u64, String>>()
        .expect("view");
    let keys = |it: wavedb_wire::MapIter<'_, u64, String>| {
        it.map(|(k, _)| k).collect::<Vec<_>>()
    };
    assert_eq!(keys(v.range(20..40)), [20, 30]);
    assert_eq!(keys(v.range(20..=40)), [20, 30, 40]);
    assert_eq!(keys(v.range(..=20)), [10, 20]);
    assert_eq!(keys(v.range(25..)), [30, 40]);
    assert_eq!(keys(v.range(..)), [10, 20, 30, 40]);
    assert_eq!(keys(v.range(31..32)), Vec::<u64>::new());
    assert_eq!(keys(v.range(100..)), Vec::<u64>::new());
}

#[test]
fn a_map_of_strings_to_rows_is_read_by_str() {
    let m: BTreeMap<String, Row> = ["b", "a", "d", "c"]
        .into_iter()
        .enumerate()
        .map(|(i, k)| (k.to_string(), row(i as u64, k)))
        .collect();
    let bytes = encode(&m).to_bytes();
    let v = decode(&bytes)
        .view::<BTreeMap<String, Row>>()
        .expect("view");
    assert_eq!(v.get("c").map(|r| (r.id, r.name)), Some((3, "c")));
    assert_eq!(v.get("z").map(|r| r.id), None);
    assert_eq!(decode(&bytes).value::<BTreeMap<String, Row>>(), Ok(m));
}

#[test]
fn an_empty_map_is_a_zero_count() {
    let bytes = encode(&BTreeMap::<u64, String>::new()).to_bytes();
    assert_eq!(bytes, le32(0));
    let v = decode(&bytes)
        .view::<BTreeMap<u64, String>>()
        .expect("view");
    assert!(v.is_empty());
    assert_eq!(v.get(&1), None);
}

#[test]
fn keys_out_of_order_or_repeated_are_unordered() {
    for pairs in [
        vec![(2u64, "b".to_string()), (1, "a".to_string())],
        vec![(1u64, "a".to_string()), (1, "b".to_string())],
        vec![
            (1u64, "a".to_string()),
            (3, "c".to_string()),
            (2, "b".to_string()),
        ],
    ] {
        let bytes = columns(&pairs);
        assert_eq!(
            decode(&bytes).value::<BTreeMap<u64, String>>(),
            Err(Error::Unordered)
        );
        assert_eq!(
            decode(&bytes).view::<BTreeMap<u64, String>>().map(|_| ()),
            Err(Error::Unordered)
        );
    }
}
