//! The leaf against a model through random edits.

use super::*;

fn run_model(layout: Layout, seed: u64) {
    let base = 1000;
    let mut rng = Rng(seed);
    let mut leaf = empty(layout, base);
    let mut model: Vec<Ent> = Vec::new();
    for step in 0..600 {
        let what = format!("{layout:?} seed {seed} step {step}");
        let op = rng.below(10);
        if op < 4 && model.len() < 60 || model.is_empty() {
            let i = rng.below(model.len() as u64 + 1) as usize;
            let run = rng.below(4) == 0;
            let flags =
                if run { RUN } else { 0 } | (rng.below(3) as u8 & CALLER_FLAGS);
            let q = rng.below(1 << 16) as u16;
            let count = rng.below(4000) as u16;
            let tail = run.then(|| {
                (0..rng.below(9))
                    .map(|_| rng.next() as u8)
                    .collect::<Vec<u8>>()
            });
            let g = leaf.group(if i == 0 { 0 } else { leaf.group_of(i - 1) });
            let word = layout.word(q, flags, count, g.hole(layout));
            leaf.insert_entry(i, word, tail.as_deref());
            let page = random_page(&mut rng, base);
            if page.is_some() {
                assert!(leaf.point(i, page).is_some(), "{what}: point refused");
            }
            model.insert(
                i,
                Ent {
                    q,
                    flags,
                    count,
                    page,
                    tail,
                },
            );
        } else if op < 6 {
            let i = rng.below(model.len() as u64) as usize;
            leaf.remove_entry(i);
            model.remove(i);
        } else if op < 8 {
            let i = rng.below(model.len() as u64) as usize;
            let word = leaf.entry(i);
            let q = rng.below(1 << 16) as u16;
            let flags =
                (rng.below(4) as u8 & CALLER_FLAGS) | (model[i].flags & RUN);
            let count = rng.below(4000) as u16;
            let word = layout.with_count(
                layout.with_flags(layout.with_q(word, q), flags),
                count,
            );
            leaf.set_entry(i, word);
            model[i].q = q;
            model[i].flags = flags;
            model[i].count = count;
        } else {
            let i = rng.below(model.len() as u64) as usize;
            let page = random_page(&mut rng, base);
            assert!(leaf.point(i, page).is_some(), "{what}: point refused");
            model[i].page = page;
        }
        check(&leaf, &model, &what);
    }
}

#[test]
fn a_plain_leaf_follows_its_model_through_random_edits() {
    for seed in [1, 0x9E37_79B9_7F4A_7C15, 42, 7_777_777] {
        run_model(Layout::PLAIN, seed);
    }
}

#[test]
fn a_counted_leaf_follows_its_model_through_random_edits() {
    for seed in [3, 0xDEAD_BEEF_CAFE_F00D, 99, 123_456_789] {
        run_model(Layout::COUNTED, seed);
    }
}
