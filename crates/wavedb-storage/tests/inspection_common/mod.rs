//! What the inspection tests share: reading what a slot's index names back
//! through a snapshot.

// Each test binary uses its own subset.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use wavedb_storage::inspection::{DataShard, Snapshot, StorageShard};

pub type Records = BTreeMap<Vec<u8>, Vec<u8>>;

/// The pages `slot`'s index of `shard` names: `(address, blocks)`, once each.
pub fn indexed(shard: &DataShard, slot: u64) -> BTreeSet<(u64, u64)> {
    shard
        .indexes
        .iter()
        .filter(|i| i.struct_hash == slot)
        .flat_map(|i| i.leaves.iter())
        .flat_map(|l| l.entries.iter())
        .filter(|e| !e.evicted)
        .filter_map(|e| e.page)
        .collect()
}

/// Every record the pages `slot`'s indexes name hold, read through the
/// snapshot; a key twice must hold the same bytes.
pub fn records_of(storage: &StorageShard, slot: u64) -> Records {
    let mut out = Records::new();
    for data in &storage.data_shards {
        for (addr, blocks) in indexed(data, slot) {
            let view = storage.page(addr, Some(blocks)).expect("read");
            for section in view.sections.iter().filter(|s| s.slot == Some(slot))
            {
                assert!(section.crc_ok, "page {addr:#x}");
                for r in &section.records {
                    let was = out.insert(r.key.clone(), r.value.clone());
                    assert!(was.is_none_or(|w| w == r.value), "key twice");
                }
            }
        }
    }
    out
}

/// [`records_of`] over every storage shard.
pub fn all_records_of(snap: &Snapshot, slot: u64) -> Records {
    snap.storage_shards
        .iter()
        .flat_map(|s| records_of(s, slot))
        .collect()
}
