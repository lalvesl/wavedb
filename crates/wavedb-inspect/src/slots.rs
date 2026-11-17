//! Slot names: what the registry knows of the hashes a page is filed under.
//!
//! A type owns up to seven slots, each its own ordered index: its anchors
//! (`STRUCT_HASH`), its generated pivot, and the lanes `list`, `recency`,
//! `removals`, `pivot` (secondary indexes) and `fuzzy` — each derived from
//! the type's hash — and every one has a delta slot beside it. A Unique type
//! owns the anchors only.
//!
//! Names: `Thing`, `ThingPivot`, `Thing.list`, `Thing.recency`,
//! `Thing.removals`, `Thing.pivot`, `Thing.fuzzy`, and `.delta` after any of
//! them. A hash no listed type owns prints as `0x…`.

use std::collections::{BTreeMap, BTreeSet};

use wavedb_core::index::Lane;
use wavedb_core::inspect::{Registry, TypeInfo};
use wavedb_storage::struct_storage::delta_hash;

/// Which of a type's slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The records, at their anchors.
    Anchors,
    /// The generated pivot record.
    Pivot,
    /// Declared lists: whole records inline.
    List,
    /// The recency chain: ids only.
    Recency,
    /// The removal log: ids only.
    Removals,
    /// Secondary indexes: `[field][anchor]`.
    Secondary,
    /// Fuzzy posting chains.
    Fuzzy,
}

impl Kind {
    /// The lane's name in a listing and in `--type`.
    #[must_use]
    pub const fn lane(self) -> &'static str {
        match self {
            Self::Anchors => "anchors",
            Self::Pivot => "pivot_record",
            Self::List => "list",
            Self::Recency => "recency",
            Self::Removals => "removals",
            Self::Secondary => "pivot",
            Self::Fuzzy => "fuzzy",
        }
    }
}

/// One slot of a listed type.
#[derive(Debug, Clone, Copy)]
pub struct Slot {
    /// The type's description.
    pub info: TypeInfo,
    pub kind: Kind,
    /// The delta slot beside it, not the slot itself.
    pub delta: bool,
}

impl Slot {
    /// The slot's name: `Thing.recency.delta`.
    #[must_use]
    pub fn name(&self) -> String {
        let base = match self.kind {
            Kind::Anchors => self.info.name.to_owned(),
            Kind::Pivot => format!("{}Pivot", self.info.name),
            other => format!("{}.{}", self.info.name, other.lane()),
        };
        if self.delta {
            format!("{base}.delta")
        } else {
            base
        }
    }

    /// The name of declaration `decl` of a lane: `list(name)`, `recency`.
    #[must_use]
    pub fn declaration(&self, decl: u8) -> Option<String> {
        let names = match self.kind {
            Kind::List => self.info.lists,
            Kind::Secondary => self.info.pivots,
            Kind::Fuzzy => self.info.fuzzy,
            Kind::Recency => return Some("recency".into()),
            Kind::Removals => return Some("removals".into()),
            Kind::Anchors | Kind::Pivot => return None,
        };
        let name = names.get(usize::from(decl))?;
        Some(format!("{}({name})", self.kind.lane()))
    }
}

/// Every slot the registry's types own, by hash.
#[derive(Debug, Default)]
pub struct Slots {
    by_hash: BTreeMap<u64, Slot>,
}

impl Slots {
    /// The slots of every type `registry` lists.
    #[must_use]
    pub fn new<R: Registry>(registry: &R) -> Self {
        let mut by_hash = BTreeMap::new();
        for info in registry.types() {
            let mut add = |hash: u64, kind: Kind| {
                by_hash.insert(
                    hash,
                    Slot {
                        info,
                        kind,
                        delta: false,
                    },
                );
                by_hash.insert(
                    delta_hash(hash),
                    Slot {
                        info,
                        kind,
                        delta: true,
                    },
                );
            };
            add(info.struct_hash, Kind::Anchors);
            if let Some(pivot) = info.pivot_hash {
                add(pivot, Kind::Pivot);
                add(Lane::Records.hash(info.struct_hash), Kind::List);
                add(Lane::Recency.hash(info.struct_hash), Kind::Recency);
                add(Lane::Dead.hash(info.struct_hash), Kind::Removals);
                add(Lane::Secondary.hash(info.struct_hash), Kind::Secondary);
                add(Lane::Fuzzy.hash(info.struct_hash), Kind::Fuzzy);
            }
        }
        Self { by_hash }
    }

    /// The slot filed under `hash`.
    #[must_use]
    pub fn get(&self, hash: u64) -> Option<&Slot> {
        self.by_hash.get(&hash)
    }

    /// The slot's name, or its hash as `0x…` when no listed type owns it.
    #[must_use]
    pub fn label(&self, hash: u64) -> String {
        self.get(hash)
            .map_or_else(|| crate::fmt::addr(hash), Slot::name)
    }

    /// The hashes `--type spec` selects: a hash in hex (exactly it), a type
    /// name (all of the type's slots), `Type.lane` or `Type.list(field)`
    /// (that lane and its delta), `Type.lane.delta` (the delta alone).
    ///
    /// # Errors
    /// A message naming what did not resolve.
    pub fn select(&self, spec: &str) -> Result<BTreeSet<u64>, String> {
        if let Some(hex) = spec.strip_prefix("0x") {
            let hash = u64::from_str_radix(hex, 16)
                .map_err(|_| format!("`{spec}` is not a hash"))?;
            return Ok(BTreeSet::from([hash]));
        }
        let (name, rest) = spec.split_once('.').unwrap_or((spec, ""));
        let (lane, delta_only) = match rest.strip_suffix(".delta") {
            Some(lane) => (lane, true),
            None if rest == "delta" => ("", true),
            None => (rest, false),
        };
        let (lane, arg) = lane
            .split_once('(')
            .map_or((lane, None), |(l, a)| (l, Some(a.trim_end_matches(')'))));
        let chosen: BTreeSet<u64> = self
            .by_hash
            .iter()
            .filter(|(_, s)| s.info.name == name)
            .filter(|(_, s)| lane.is_empty() || s.kind.lane() == lane)
            .filter(|(_, s)| !delta_only || s.delta)
            .map(|(&h, _)| h)
            .collect();
        if chosen.is_empty() {
            return Err(format!("`{spec}` names no slot of a listed type"));
        }
        if let (Some(arg), Some(slot)) =
            (arg, chosen.iter().next().and_then(|h| self.get(*h)))
        {
            let known = match slot.kind {
                Kind::List => slot.info.lists,
                Kind::Secondary => slot.info.pivots,
                Kind::Fuzzy => slot.info.fuzzy,
                _ => &[],
            };
            if !known.contains(&arg) {
                return Err(format!(
                    "`{name}` declares no {lane}({arg}); it has {known:?}"
                ));
            }
        }
        Ok(chosen)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use wavedb_core::index::Lane;
    use wavedb_core::inspect::{Registry, TypeInfo, WriteError};
    use wavedb_storage::struct_storage::delta_hash;

    use super::Slots;

    const THING: TypeInfo = TypeInfo {
        name: "Thing",
        struct_hash: 0x10,
        pivot_hash: Some(0x20),
        lists: &["name", "a,b"],
        pivots: &["city"],
        fuzzy: &[],
    };
    const SOLO: TypeInfo = TypeInfo {
        name: "Solo",
        struct_hash: 0x30,
        pivot_hash: None,
        lists: &[],
        pivots: &[],
        fuzzy: &[],
    };

    struct Fake;

    impl Registry for Fake {
        fn types(&self) -> Vec<TypeInfo> {
            vec![THING, SOLO]
        }

        fn write_body<W: Write>(
            &self,
            _: u64,
            _: &[u8],
            _: &mut W,
        ) -> Result<(), WriteError> {
            Err(WriteError::Decode("not needed".into()))
        }

        fn write_layout<S: wavedb_wire::Sink>(
            &self,
            _: u64,
            _: &[u8],
            _: usize,
            _: &str,
            _: Option<usize>,
            _: &mut S,
        ) -> Result<(), WriteError> {
            Err(WriteError::Decode("not needed".into()))
        }
    }

    #[test]
    fn slots_are_named_by_type_lane_and_delta() {
        let slots = Slots::new(&Fake);
        assert_eq!(slots.label(0x10), "Thing");
        assert_eq!(slots.label(0x20), "ThingPivot");
        assert_eq!(slots.label(Lane::Records.hash(0x10)), "Thing.list");
        assert_eq!(slots.label(Lane::Dead.hash(0x10)), "Thing.removals");
        assert_eq!(
            slots.label(delta_hash(Lane::Recency.hash(0x10))),
            "Thing.recency.delta"
        );
        assert_eq!(slots.label(delta_hash(0x30)), "Solo.delta");
        assert_eq!(slots.label(0xbeef), "0xbeef");
    }

    #[test]
    fn a_unique_type_owns_no_lanes() {
        let slots = Slots::new(&Fake);
        assert_eq!(slots.select("Solo").unwrap().len(), 2);
        assert!(slots.select("Solo.recency").is_err());
    }

    #[test]
    fn a_declaration_of_a_lane_is_named_by_its_index() {
        let slots = Slots::new(&Fake);
        let list = slots.get(Lane::Records.hash(0x10)).unwrap();
        assert_eq!(list.declaration(1).unwrap(), "list(a,b)");
        assert_eq!(list.declaration(2), None);
        let sec = slots.get(Lane::Secondary.hash(0x10)).unwrap();
        assert_eq!(sec.declaration(0).unwrap(), "pivot(city)");
    }

    #[test]
    fn type_selects_resolve_a_name_a_lane_a_delta_and_a_hash() {
        let slots = Slots::new(&Fake);
        assert_eq!(slots.select("Thing").unwrap().len(), 14);
        let rec = slots.select("Thing.recency").unwrap();
        assert_eq!(rec.len(), 2, "the lane and its delta");
        let delta = slots.select("Thing.recency.delta").unwrap();
        assert_eq!(delta.len(), 1);
        assert!(slots.select("Thing.list(name)").is_ok());
        assert!(slots.select("Thing.list(nope)").is_err());
        assert!(slots.select("Nope").is_err());
        assert_eq!(slots.select("0x10").unwrap().len(), 1);
        assert!(slots.select("0xzz").is_err());
    }
}
