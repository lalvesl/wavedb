//! Random lanes against the model: findability, cuts and removals.

use super::*;

#[test]
fn a_time_stream_keeps_every_key_findable() {
    let mut rng = Rng(7);
    let keys = time_keys(&mut rng, 4000);
    let mut lane = Lane::new(shape(15), 16, 3);
    lane.run(&keys, 1500);
}

#[test]
fn uniform_keys_keep_every_key_findable() {
    let mut rng = Rng(11);
    let keys: Vec<_> = (0..4000).map(|_| rng.bytes(16)).collect();
    let mut lane = Lane::new(Shape::DISK, 16, 3);
    lane.run(&keys, 1500);
}

#[test]
fn a_hot_value_goes_deeper_than_its_prefix() {
    let mut rng = Rng(13);
    let keys: Vec<_> = (0..3000u64)
        .map(|i| {
            let category: u8 = if rng.below(10) == 0 {
                rng.below(4) as u8
            } else {
                1
            };
            let mut k = vec![b'c', b'a', b't', category];
            k.extend(i.to_be_bytes());
            k.extend(rng.bytes(10));
            k
        })
        .collect();
    let mut lane = Lane::new(shape(8), 12, 2);
    lane.run(&keys, 1000);
    assert!(lane.ix.leaves().any(|(_, _, p)| p.bits >= 64));
}

#[test]
fn strings_with_an_anchor_keep_every_key_findable() {
    let mut rng = Rng(17);
    let keys: Vec<_> = (0..3000)
        .map(|_| {
            let len = 1 + rng.below(12) as usize;
            let mut k: Vec<u8> =
                (0..len).map(|_| b'a' + rng.below(4) as u8).collect();
            k.push(0);
            k.extend(rng.bytes(10));
            k
        })
        .collect();
    let mut lane = Lane::new(shape(2), 12, 2);
    lane.run(&keys, 1000);
}

#[test]
fn pages_larger_than_the_size_field_get_a_group_of_their_own() {
    let mut rng = Rng(19);
    let keys = time_keys(&mut rng, 2000);
    // One size bit: a page past two blocks needs a larger unit.
    let mut lane = Lane::new(shape(1), 16, 9);
    lane.run(&keys, 500);
    assert!(
        lane.ix
            .leaves()
            .flat_map(|(_, l, _)| l.all_groups())
            .any(|g| g.shape.size_factor() > 1)
    );
}

#[test]
fn equal_keys_are_inseparable() {
    let mut ix = PageIndex::new(shape(8));
    let at = ix.place(b"ab", page(0)).unwrap();
    let cut = Cut {
        first: b"ab",
        left_last: b"ab",
        right_first: b"ab\0",
        last: b"ab\0",
    };
    assert_eq!(ix.cut(at, &cut, page(1)), CutOutcome::Inseparable);
}

#[test]
fn removing_the_first_page_hands_its_keys_on() {
    let mut ix = PageIndex::new(shape(8));
    let key = |b: u8| [0, 0, 0, 0, 0, 0, 0, b];
    let at = ix.place(&key(0), page(0)).unwrap();
    let cut = Cut {
        first: &key(0),
        left_last: &key(0),
        right_first: &key(5),
        last: &key(5),
    };
    assert!(matches!(ix.cut(at, &cut, page(1)), CutOutcome::Cut(_)));
    check(&ix);
    let Found::Page { at, page } = ix.find(&key(0)) else {
        panic!("the first page is found");
    };
    assert_eq!(page.address, 0);
    ix.remove(at).unwrap();
    assert!(matches!(
        ix.find(&key(0)),
        Found::Page {
            page: Placed { address: 1, .. },
            ..
        }
    ));
    check(&ix);
}

/// A stream's pages fill their leaves: a leaf opened past the quanta of
/// the one before leaves room for ~1 000 pages like the one cut, not one.
#[test]
fn a_time_stream_fills_its_leaves() {
    let mut rng = Rng(41);
    let keys = time_keys(&mut rng, 30_000);
    let mut lane = Lane::new(Shape::DISK, 8, 1);
    for key in &keys {
        lane.insert(key.clone());
    }
    lane.ix.split_long();
    let pages = lane.ix.pages().count();
    let leaves = lane.ix.leaf_count();
    assert!(pages > 3_000, "{pages} pages");
    assert!(leaves * 100 < pages, "{leaves} leaves for {pages} pages");
    lane.verify();
}

/// A page holding a long stretch of a stream — a first settle's — cut down
/// to its pieces keeps them in few leaves: each piece, in one quantum of
/// the leaf before, gives that leaf finer quanta, not a leaf of its own.
#[test]
fn a_long_page_cut_down_keeps_its_pieces_in_few_leaves() {
    let mut rng = Rng(43);
    let keys = time_keys(&mut rng, 20_000);
    let mut lane = Lane::new(Shape::DISK, 32, 1);
    let first = lane.alloc();
    lane.ix.place(&keys[0], first).unwrap();
    lane.count(&keys[0], keys.len());
    lane.pages.insert(first.address, keys);
    loop {
        let cap = lane.cap;
        let over = lane.pages.iter().find(|(_, k)| k.len() > cap);
        let Some((&address, _)) = over else { break };
        let keys = lane.pages.remove(&address).unwrap();
        let Found::Page { at, .. } = lane.ix.find(&keys[0]) else {
            panic!("a page over the cap has its entry");
        };
        let left = lane.alloc();
        let at = lane.ix.retarget(at, left).unwrap();
        lane.split(at, left, &keys);
    }
    lane.ix.split_long();
    let pages = lane.ix.pages().count();
    let leaves = lane.ix.leaf_count();
    assert!(pages > 600, "{pages} pages");
    assert!(leaves * 50 < pages, "{leaves} leaves for {pages} pages");
    lane.verify();
}
