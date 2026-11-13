//! A map orders its keys as views (RFC 0086 §5): the check on a view and the
//! search compare `K::Ref` with `Ord`, never decoding a key.

use std::cell::Cell;
use std::collections::BTreeMap;

use wavedb_wire::{
    Cursor, Error, ListRef, Out, Result, WaveWire, decode, encode,
};

thread_local! {
    /// How many keys were turned back into owned values.
    static OWNED: Cell<usize> = const { Cell::new(0) };
}

/// A `String` by another name, counting each time a view of it becomes an
/// owned value (`from_ref`): what a key check that allocated would do.
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone)]
struct Name(String);

impl WaveWire for Name {
    const STACK_SIZE: usize = String::STACK_SIZE;
    type Ref<'a> = &'a str;
    type SliceRef<'a> = ListRef<'a, Self>;
    fn heap_size(&self) -> usize {
        self.0.heap_size()
    }
    fn encode_stack(&self, stack: &mut Out) {
        self.0.encode_stack(stack);
    }
    fn encode_heap(&self, heap: &mut Out) {
        self.0.encode_heap(heap);
    }
    fn decode(stack: &mut Cursor<'_>, heap: &mut Cursor<'_>) -> Result<Self> {
        String::decode(stack, heap).map(Self)
    }
    fn view<'a>(
        stack: &mut Cursor<'_>,
        heap: &mut Cursor<'a>,
    ) -> Result<&'a str> {
        String::view(stack, heap)
    }
    fn from_ref(r: &str) -> Self {
        OWNED.with(|n| n.set(n.get() + 1));
        Self(r.to_owned())
    }
    fn view_slice(count: usize, region: &[u8]) -> Result<ListRef<'_, Self>> {
        ListRef::view(count, region)
    }
    fn from_slice_ref(r: ListRef<'_, Self>) -> Vec<Self> {
        r.to_vec()
    }
}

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

fn owned() -> usize {
    OWNED.with(Cell::get)
}

#[test]
fn a_map_is_viewed_without_turning_a_key_into_an_owned_value() {
    let map: BTreeMap<Name, u64> = (0..200u64)
        .map(|i| (Name(format!("key-{i:04}")), i))
        .collect();
    let bytes = encode(&map).to_bytes();
    let before = owned();
    let view = decode(&bytes).view::<BTreeMap<Name, u64>>().expect("view");
    assert_eq!(view.len(), 200);
    assert_eq!(view.get("key-0123"), Some(123));
    assert_eq!(owned(), before, "the check and a lookup decoded no key");
    // The owned decode reads keys by `decode`, not `from_ref`, either.
    assert_eq!(decode(&bytes).value::<BTreeMap<Name, u64>>(), Ok(map));
    assert_eq!(owned(), before);
}

#[test]
fn keys_out_of_order_are_found_on_the_views_alone() {
    let pairs = vec![(Name("b".into()), 1u64), (Name("a".into()), 2)];
    let before = owned();
    assert_eq!(
        decode(&columns(&pairs))
            .view::<BTreeMap<Name, u64>>()
            .map(|_| ()),
        Err(Error::Unordered)
    );
    assert_eq!(owned(), before);
}

/// A view orders as the owned key does, so any map the owned keys sort is
/// one the views accept: strings (by bytes, not by length), byte vectors
/// (lexicographic, a prefix before its extension), arrays, signed numbers.
#[test]
fn the_order_of_views_agrees_with_the_order_of_keys() {
    let strings: BTreeMap<String, u8> =
        ["", "a", "b", "aa", "é", "z", "ab", "Z"]
            .into_iter()
            .map(|s| (s.to_string(), 0))
            .collect();
    let bytes_keys: BTreeMap<Vec<u8>, u8> = [
        vec![],
        vec![0],
        vec![0, 0],
        vec![0, 1],
        vec![1],
        vec![255],
        vec![1, 0],
    ]
    .into_iter()
    .map(|k| (k, 0))
    .collect();
    let arrays: BTreeMap<[u8; 4], u8> =
        [[0, 0, 0, 1], [0, 0, 1, 0], [255; 4], [0; 4]]
            .into_iter()
            .map(|k| (k, 0))
            .collect();
    let signed: BTreeMap<i64, u8> = [i64::MIN, -1, 0, 1, i64::MAX]
        .into_iter()
        .map(|k| (k, 0))
        .collect();
    let pairs: BTreeMap<(u8, String), u8> = [(1, "b"), (1, "a"), (0, "z")]
        .into_iter()
        .map(|(a, b)| ((a, b.to_string()), 0))
        .collect();
    for (name, ok) in [
        ("strings", check(&strings)),
        ("bytes", check(&bytes_keys)),
        ("arrays", check(&arrays)),
        ("signed", check(&signed)),
        ("pairs", check(&pairs)),
    ] {
        assert!(ok, "{name}");
    }
}

/// `map` encodes and views, and its keys come back from the view in the
/// owned order, with every key found by binary search.
fn check<K, V>(map: &BTreeMap<K, V>) -> bool
where
    K: WaveWire + Ord,
    for<'k> K::Ref<'k>: Ord,
    V: WaveWire,
{
    let bytes = encode(map).to_bytes();
    let Ok(view) = decode(&bytes).view::<BTreeMap<K, V>>() else {
        return false;
    };
    let in_order = view.iter().map(|(k, _)| k).is_sorted();
    let found = (0..view.len()).all(|i| {
        let key = view.key(i);
        key.is_some_and(|k| view.search_by(|probe| probe.cmp(&k)) == Ok(i))
    });
    in_order && found && view.len() == map.len()
}

#[test]
fn byte_keys_are_viewed_found_and_checked() {
    let map: BTreeMap<Vec<u8>, u32> =
        [(vec![1, 2], 7), (vec![1, 2, 3], 8), (vec![9], 9)]
            .into_iter()
            .collect();
    let bytes = encode(&map).to_bytes();
    let view = decode(&bytes)
        .view::<BTreeMap<Vec<u8>, u32>>()
        .expect("view");
    assert_eq!(view.get(&[1u8, 2][..]), Some(7));
    assert_eq!(view.get(&[1u8, 2, 3][..]), Some(8));
    assert_eq!(view.get(&[1u8][..]), None);
    let out_of_order = vec![(vec![2u8], 1u32), (vec![1u8], 2)];
    assert_eq!(
        decode(&columns(&out_of_order))
            .view::<BTreeMap<Vec<u8>, u32>>()
            .map(|_| ()),
        Err(Error::Unordered)
    );
}
