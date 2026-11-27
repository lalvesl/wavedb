//! Which rows a run must measure, and which it already has
//! ([RFC 0065] §1).
//!
//! ## Why this is pure
//!
//! Resolving takes no filesystem decision of its own beyond reading the
//! corpus, and in particular it does **not** probe versions. A row's identity
//! includes `system_version`, and a server's version is knowable only by
//! asking the binary — which is a plan-time `--version` call, milliseconds and
//! no server start, but still an effect. It belongs to the supervisor, which
//! fills [`Request::versions`] before calling here. Keeping the split means
//! the interesting logic — what gets reused — is testable without a database
//! on the machine.
//!
//! Asking the *binary* rather than the running server is also what keeps the
//! reuse correct: `flake.lock` pins the package, so a nixpkgs bump changes the
//! version string, which changes the digest, which retires every peer row that
//! was measured against the old one. That invalidation is the property a
//! `~/.cache` directory could never have.
//!
//! [RFC 0065]: ../../../rfcs/0065-benchmark-suite-ii-the-row-as-the-unit.md

use std::collections::BTreeMap;

use crate::corpus::{Corpus, RowKey, RowRecord, Unreadable};

/// The systems in report order. `wavedb` three times, because its two engine
/// seams are two rows rather than one row with a footnote, and its store
/// kept in an object store (`object`, `micro` only — [`runs`]) a third.
pub const SYSTEMS: [(&str, &str); 8] = [
    ("wavedb", "single"),
    ("wavedb", "multi"),
    ("wavedb", "object"),
    ("sqlite", "-"),
    ("postgres", "-"),
    ("mysql", "-"),
    ("mongodb", "-"),
    ("valkey", "-"),
];

pub const DURABILITIES: [&str; 2] = ["durable", "relaxed"];
pub const WORKLOADS: [&str; 2] = ["micro", "shop"];

/// What a run was asked to produce.
pub struct Request {
    /// Empty means every system; otherwise only these.
    pub systems: Vec<String>,
    /// Empty means both workloads.
    pub workloads: Vec<String>,
    pub tier: String,
    /// Consumers for the one configuration that can use more than one.
    pub consumers: u32,
    pub refresh: Refresh,
    pub host_key: String,
    pub cage_revision: u32,
    pub dataset_revision: u64,
    pub generator_seed: u64,
    /// The commit being measured. Folded into WaveDB rows only.
    pub wavedb_git_sha: String,
    /// `system → version`, probed by the supervisor before planning.
    pub versions: BTreeMap<String, String>,
    /// Systems this run has a prebuilt seed for.
    pub seeded_systems: Vec<String>,
}

/// Whether a row starts from a prebuilt seed, which is part of its identity
/// ([`RowKey::seeded`]).
///
/// One predicate for both sides of the seam — the supervisor, which plans a
/// digest, and `bench-row`, which files under one. If they disagreed, a
/// planned row would never find its stored self and every run would
/// remeasure it. Only `micro` takes a seed: `shop` builds its own world.
#[must_use]
pub fn seeded(workload: &str, seed_available: bool) -> bool {
    seed_available && workload == "micro"
}

/// How much of the corpus a run is willing to ignore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refresh {
    /// Reuse everything that is stored. The default, and the reason a pass
    /// costs minutes rather than an hour.
    None,
    /// Remeasure everything, stored or not.
    All,
    /// Remeasure only these systems.
    Systems(Vec<String>),
}

impl Refresh {
    fn covers(&self, system: &str) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Systems(names) => names.iter().any(|n| n == system),
        }
    }
}

/// The answer: what to run, what to read, and what is wrong.
pub struct Plan {
    /// Rows to measure, in the order they should run.
    pub measure: Vec<RowKey>,
    /// Rows served from the corpus. Never remeasured.
    pub reuse: Vec<RowRecord>,
    /// Stored rows that could not be read. **Reported, and also scheduled for
    /// measurement** — a corrupt row must not block a run, and must not be
    /// silently replaced either.
    pub broken: Vec<Unreadable>,
}

impl Plan {
    /// Minutes saved, roughly: how much of the matrix came from the corpus.
    #[must_use]
    pub fn reused(&self) -> usize {
        self.reuse.len()
    }
}

/// How many consumers a given configuration runs with.
///
/// One, except for sharded WaveDB — the shape of [RFC 0065] §3. A collection
/// is indivisible (its chains are key ranges under the Pivot's id, and
/// belong to the Pivot's owner), so `wavedb/multi` splits by owner: on `shop` a user is a tenant is
/// a collection, and on `micro` each consumer gets a `Thing` collection of
/// its own, on its own data shard, row `n` going to `n % N`. The clamp is
/// here, at the point the matrix is built, so no row can be *created* with a
/// count it may not have.
///
/// [RFC 0065]: ../../../rfcs/0065-benchmark-suite-ii-the-row-as-the-unit.md
#[must_use]
pub const fn consumers_for(
    system: &str,
    variant: &str,
    workload: &str,
    asked: u32,
) -> u32 {
    // `const fn` has no string equality, so compare bytes.
    let sharded = matches!(system.as_bytes(), b"wavedb")
        && matches!(variant.as_bytes(), b"multi");
    let partitioned = matches!(workload.as_bytes(), b"shop" | b"micro");
    if sharded && partitioned { asked } else { 1 }
}

/// Build the requested matrix and split it against the corpus.
///
/// # Errors
/// The corpus root exists but cannot be listed or read.
pub fn resolve(req: &Request, corpus: &Corpus) -> Result<Plan, String> {
    let mut plan = Plan {
        measure: Vec::new(),
        reuse: Vec::new(),
        broken: Vec::new(),
    };

    for (system, variant) in SYSTEMS {
        if !req.systems.is_empty() && !req.systems.iter().any(|s| s == system) {
            continue;
        }
        for workload in WORKLOADS {
            if !req.workloads.is_empty()
                && !req.workloads.iter().any(|w| w == workload)
            {
                continue;
            }
            if !runs(variant, workload) {
                continue;
            }
            for durability in DURABILITIES {
                let key = req.key(system, variant, workload, durability);
                classify(req, corpus, key, system, &mut plan)?;
            }
        }
    }
    Ok(plan)
}

/// Whether `variant` has a `workload` row: the object-store row measures
/// `micro` alone (RFC 0065 §12).
#[must_use]
pub fn runs(variant: &str, workload: &str) -> bool {
    variant != "object" || workload == "micro"
}

fn classify(
    req: &Request,
    corpus: &Corpus,
    key: RowKey,
    system: &str,
    plan: &mut Plan,
) -> Result<(), String> {
    if req.refresh.covers(system) {
        plan.measure.push(key);
        return Ok(());
    }
    match corpus.load(&key) {
        Ok(Some(row)) => plan.reuse.push(row),
        Ok(None) => plan.measure.push(key),
        // Present and unusable: say so, then measure it anyway. Refusing the
        // whole run over one bad file would make a corrupt row a blocker; not
        // reporting it would make the replacement look routine.
        Err(why) => {
            plan.broken.push(Unreadable {
                path: corpus.path_of(&key),
                why,
            });
            plan.measure.push(key);
        }
    }
    Ok(())
}

impl Request {
    /// The identity of one row of this request.
    #[must_use]
    pub fn key(
        &self,
        system: &str,
        variant: &str,
        workload: &str,
        durability: &str,
    ) -> RowKey {
        RowKey {
            system: system.to_string(),
            system_version: self
                .versions
                .get(system)
                .cloned()
                .unwrap_or_default(),
            variant: variant.to_string(),
            durability: durability.to_string(),
            workload: workload.to_string(),
            tier: self.tier.clone(),
            dataset_revision: self.dataset_revision,
            generator_seed: self.generator_seed,
            consumers: consumers_for(system, variant, workload, self.consumers),
            host_key: self.host_key.clone(),
            cage_revision: self.cage_revision,
            // The one field that decides reuse: present for WaveDB, absent for
            // everyone else.
            wavedb_git_sha: (system == "wavedb")
                .then(|| self.wavedb_git_sha.clone()),
            // A seed is one collection on one store, so the multi row
            // fills itself, and the object row fills its object store as it
            // goes.
            seeded: variant == "single"
                && seeded(
                    workload,
                    self.seeded_systems.iter().any(|s| s == system),
                ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::{Plan, Refresh, Request, consumers_for, resolve, seeded};
    use crate::corpus::{Corpus, RowKey, RowRecord};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "wavedb-bench-plan-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).expect("scratch");
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn request() -> Request {
        let mut versions = BTreeMap::new();
        for (s, v) in [
            ("wavedb", "0.1.0"),
            ("sqlite", "3.50.0"),
            ("postgres", "18.1"),
            ("mysql", "8.4.0"),
            ("mongodb", "8.0.4"),
            ("valkey", "9.1.2"),
        ] {
            versions.insert(s.to_string(), v.to_string());
        }
        Request {
            systems: Vec::new(),
            workloads: Vec::new(),
            tier: "large".into(),
            consumers: 3,
            refresh: Refresh::None,
            host_key: "i5-8300h-4c-500m-btrfs-e636".into(),
            cage_revision: 1,
            dataset_revision: 1,
            generator_seed: 42,
            wavedb_git_sha: "04085ec".into(),
            versions,
            seeded_systems: Vec::new(),
        }
    }

    fn record(key: RowKey) -> RowRecord {
        RowRecord {
            key,
            timestamp: "2026-09-04T05-22Z".into(),
            dirty: false,
            caged: true,
            forced: false,
            bracket: "server".into(),
            io_source: String::new(),
            compression: "none".into(),
            retains_history: false,
            settings: Vec::new(),
            phases: Vec::new(),
            footprints: Vec::new(),
            opens: Vec::new(),
            reopen: None,
            census: Vec::new(),
            live_records: 0,
            logical_bytes: 0,
            notes: Vec::new(),
            seed_path: None,
            materialise_ms: 0,
        }
    }

    fn plan_of(req: &Request, scratch: &Scratch) -> Plan {
        resolve(req, &Corpus::at(&scratch.0)).expect("resolve")
    }

    /// 16 micro rows + 14 shop rows: every system on both workloads, WaveDB
    /// single and multi, and its object row on `micro` alone.
    #[test]
    fn the_full_matrix_is_thirty_rows() {
        let scratch = Scratch::new();
        let plan = plan_of(&request(), &scratch);
        assert_eq!(plan.measure.len(), 30);
        assert!(plan.reuse.is_empty());

        let micro = plan.measure.iter().filter(|k| k.workload == "micro");
        assert_eq!(micro.count(), 16);
    }

    /// Only sharded WaveDB gets three consumers — on both workloads, since
    /// each splits by owner — and nothing else ever does.
    #[test]
    fn only_sharded_wavedb_gets_three_consumers() {
        let scratch = Scratch::new();
        let three: Vec<_> = plan_of(&request(), &scratch)
            .measure
            .into_iter()
            .filter(|k| k.consumers == 3)
            .collect();
        assert_eq!(three.len(), 4, "durable and relaxed, on each workload");
        for key in three {
            assert_eq!(
                (key.system.as_str(), key.variant.as_str()),
                ("wavedb", "multi")
            );
        }
    }

    /// The object row measures `micro` alone, durable and relaxed, on one
    /// consumer.
    #[test]
    fn the_object_row_is_micro_only() {
        let scratch = Scratch::new();
        let object: Vec<_> = plan_of(&request(), &scratch)
            .measure
            .into_iter()
            .filter(|k| k.variant == "object")
            .collect();
        assert_eq!(object.len(), 2);
        assert!(object.iter().all(|k| k.workload == "micro"));
        assert!(object.iter().all(|k| k.consumers == 1 && !k.seeded));
    }

    /// A seed is one collection on one store: the multi micro row fills
    /// itself even when a seed is offered.
    #[test]
    fn the_multi_micro_row_is_never_seeded() {
        let scratch = Scratch::new();
        let mut req = request();
        req.seeded_systems = vec!["wavedb".into()];
        for key in plan_of(&req, &scratch).measure {
            if key.system == "wavedb" && key.workload == "micro" {
                assert_eq!(key.seeded, key.variant == "single", "{key:?}");
            }
        }
    }

    /// The point of the whole restructure: a stored peer row is served, not
    /// remeasured, **even though the WaveDB commit moved**.
    #[test]
    fn a_stored_peer_row_survives_a_new_wavedb_commit() {
        let scratch = Scratch::new();
        let corpus = Corpus::at(&scratch.0);
        let req = request();
        for workload in ["micro", "shop"] {
            for durability in ["durable", "relaxed"] {
                let key = req.key("postgres", "-", workload, durability);
                corpus.store(&record(key)).expect("store");
            }
        }

        let mut later = request();
        later.wavedb_git_sha = "deadbee".into();
        let plan = plan_of(&later, &scratch);

        assert_eq!(plan.reused(), 4, "postgres should have been reused");
        assert!(!plan.measure.iter().any(|k| k.system == "postgres"));
        assert_eq!(plan.measure.len(), 26);
    }

    /// And the other half: a WaveDB row is *not* reusable across commits.
    #[test]
    fn a_stored_wavedb_row_is_remeasured_on_a_new_commit() {
        let scratch = Scratch::new();
        let corpus = Corpus::at(&scratch.0);
        let req = request();
        corpus
            .store(&record(req.key("wavedb", "single", "micro", "durable")))
            .expect("store");

        // Same commit: served.
        assert_eq!(plan_of(&req, &scratch).reused(), 1);

        // Moved commit: measured again.
        let mut later = request();
        later.wavedb_git_sha = "deadbee".into();
        assert_eq!(plan_of(&later, &scratch).reused(), 0);
    }

    /// A nixpkgs bump must retire the peer rows measured against the old
    /// server — the invalidation an ad-hoc cache could not have.
    #[test]
    fn a_version_bump_retires_the_rows_it_invalidates() {
        let scratch = Scratch::new();
        let corpus = Corpus::at(&scratch.0);
        let req = request();
        corpus
            .store(&record(req.key("postgres", "-", "micro", "durable")))
            .expect("store");
        assert_eq!(plan_of(&req, &scratch).reused(), 1);

        let mut bumped = request();
        bumped.versions.insert("postgres".into(), "19.0".into());
        assert_eq!(plan_of(&bumped, &scratch).reused(), 0);
    }

    #[test]
    fn refresh_all_ignores_a_full_corpus() {
        let scratch = Scratch::new();
        let corpus = Corpus::at(&scratch.0);
        let req = request();
        for key in plan_of(&req, &scratch).measure {
            corpus.store(&record(key)).expect("store");
        }
        assert_eq!(plan_of(&req, &scratch).measure.len(), 0);

        let mut forced = request();
        forced.refresh = Refresh::All;
        let plan = plan_of(&forced, &scratch);
        assert_eq!(plan.measure.len(), 30);
        assert_eq!(plan.reused(), 0);
    }

    #[test]
    fn refresh_by_system_leaves_the_others_reused() {
        let scratch = Scratch::new();
        let corpus = Corpus::at(&scratch.0);
        let req = request();
        for key in plan_of(&req, &scratch).measure {
            corpus.store(&record(key)).expect("store");
        }
        let mut some = request();
        some.refresh = Refresh::Systems(vec!["mysql".into()]);
        let plan = plan_of(&some, &scratch);

        assert_eq!(plan.measure.len(), 4, "mysql: 2 workloads × 2 rows");
        assert!(plan.measure.iter().all(|k| k.system == "mysql"));
        assert_eq!(plan.reused(), 26);
    }

    #[test]
    fn a_system_filter_narrows_the_matrix() {
        let scratch = Scratch::new();
        let mut req = request();
        req.systems = vec!["sqlite".into()];
        req.workloads = vec!["micro".into()];
        let plan = plan_of(&req, &scratch);
        assert_eq!(plan.measure.len(), 2);
        assert!(plan.measure.iter().all(|k| k.system == "sqlite"));
    }

    /// A corrupt row is reported **and** scheduled: it must not block the run,
    /// and it must not be replaced quietly either.
    #[test]
    fn a_broken_row_is_reported_and_also_measured() {
        let scratch = Scratch::new();
        let corpus = Corpus::at(&scratch.0);
        let req = request();
        let key = req.key("mongodb", "-", "micro", "durable");
        let path = corpus.store(&record(key.clone())).expect("store");
        std::fs::write(&path, "{ truncated").expect("corrupt");

        let plan = plan_of(&req, &scratch);
        assert_eq!(plan.broken.len(), 1);
        assert_eq!(plan.broken[0].path, path);
        assert!(plan.measure.contains(&key), "must still be measured");
    }

    /// The clamp itself, at its edges.
    #[test]
    fn the_consumer_clamp_only_opens_for_one_configuration() {
        assert_eq!(consumers_for("wavedb", "multi", "shop", 3), 3);
        assert_eq!(consumers_for("wavedb", "multi", "micro", 3), 3);
        assert_eq!(consumers_for("wavedb", "single", "shop", 3), 1);
        assert_eq!(consumers_for("postgres", "-", "shop", 3), 1);
    }

    #[test]
    fn only_a_micro_row_with_a_seed_is_seeded() {
        assert!(seeded("micro", true));
        assert!(!seeded("micro", false));
        assert!(!seeded("shop", true), "shop builds its own world");
    }

    /// The two phase lists cannot share a file: a seeded run must neither
    /// serve nor overwrite the in-run row at the same coordinates.
    #[test]
    fn a_seed_is_a_different_row_only_where_it_is_used() {
        let filled = request();
        let mut with_seed = request();
        with_seed.seeded_systems = vec!["wavedb".into()];

        let micro = |r: &Request| r.key("wavedb", "single", "micro", "durable");
        assert!(micro(&with_seed).seeded);
        assert_ne!(micro(&filled).digest(), micro(&with_seed).digest());

        let shop = |r: &Request| r.key("wavedb", "single", "shop", "durable");
        assert_eq!(shop(&filled).digest(), shop(&with_seed).digest());
        let peer = |r: &Request| r.key("postgres", "-", "micro", "durable");
        assert_eq!(peer(&filled).digest(), peer(&with_seed).digest());
    }
}
