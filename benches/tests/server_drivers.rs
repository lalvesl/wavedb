//! The server bracket, against **live servers**.
//!
//! These are integration tests rather than unit tests for one reason: they
//! start a real `postgres`, drive it through the RFC 0065 harness, and stop
//! it. Nothing about that is mockable, and a driver that only compiles is a
//! driver nobody has run.
//!
//! They **skip** when the binaries are not on `PATH` rather than failing. The
//! peers come from `flake.lock` (`nix develop`, or `nix run .#bench`), so a
//! bare `cargo test` outside the shell has no `initdb` — and turning that into
//! a red suite would teach everyone to ignore it. The skip prints, so a run
//! that proved nothing says so.
//!
//! The whole file needs the `servers` feature: without it the drivers it
//! imports are not compiled. A file-level `cfg` rather than one per import,
//! because there is nothing here that is not about a server.
#![cfg(feature = "servers")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use wavedb_bench::harness::micro::MicroWorkload;
use wavedb_bench::harness::{DriverFactory, run};

/// Is `binary` on `PATH`?
fn available(binary: &str) -> bool {
    std::process::Command::new(binary)
        .arg("--version")
        .output()
        .is_ok()
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(what: &str) -> Self {
        let dir = std::env::temp_dir()
            .join(format!("wavedb-bench-live-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        // PostgreSQL refuses to start on a data directory readable by group
        // or other.
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workload() -> MicroWorkload {
    MicroWorkload {
        rows: 300,
        reads: 150,
        updates: 150,
        seed: 42,
        seeded: false,
    }
}

/// The two restarts of a server row (before `read_cold`, warm; before
/// `read_disk`, files dropped) each produced a timed reopen, and nothing else
/// did. A start takes time, and reading the new server's process tree gives
/// it counters of its own.
fn assert_restarted(phases: &[wavedb_bench::harness::PhaseResult]) {
    let warm = phases[2].reopen.expect("a reopen before read_cold");
    let cold = phases[3].reopen.expect("a reopen before read_disk");
    assert_eq!((warm.cache, cold.cache), ("warm", "cold"));
    assert!(warm.wall_ns > 0 && cold.wall_ns > 0, "{warm:?} {cold:?}");
    assert!(
        cold.io.rchar > 0 || cold.io.read_calls > 0,
        "a server that starts reads its files: {cold:?}"
    );
    assert!(phases[0].reopen.is_none() && phases[1].reopen.is_none());
    assert!(phases[4].reopen.is_none());
}

/// A full micro row against a real PostgreSQL: initdb, start, four phases
/// (including the **server restart** that makes `read_cold` cold), stop.
#[test]
fn a_postgres_micro_row_runs_against_a_live_server() {
    if !available("initdb") {
        eprintln!("SKIP: initdb is not on PATH (run under `nix develop`)");
        return;
    }
    use wavedb_bench::systems::drivers::postgres::{
        Factory, init, start, stop,
    };
    use wavedb_bench::systems::socket::SocketDir;

    let scratch = Scratch::new("pg");
    init(&scratch.0).expect("initdb");
    let socket_dir = Arc::new(SocketDir::create().expect("socket dir"));
    let server = start(&scratch.0, socket_dir.path(), "off").expect("start");
    let shared = Arc::new(Mutex::new(Some(server)));

    let factory = Factory {
        dir: scratch.0.clone(),
        socket_dir: Arc::clone(&socket_dir),
        create: true,
        sync: "off",
        server: Arc::clone(&shared),
    };
    assert_eq!(factory.consumers(), 1);

    let phases = run(&factory, workload()).expect("run");
    assert_restarted(&phases);

    assert_eq!(phases.len(), 5);
    assert_eq!(phases[0].name, "insert");
    assert_eq!(phases[0].samples.len(), 300, "insert");
    assert_eq!(phases[1].samples.len(), 150, "read_hot");
    assert_eq!(phases[2].samples.len(), 150, "read_cold");
    assert_eq!(phases[3].samples.len(), 150, "read_disk");
    assert_eq!(phases[4].samples.len(), 150, "update");
    assert!(phases.iter().all(|p| p.wall_ns > 0));

    // The restart happened and left a usable server: the row would have died
    // in `read_cold` otherwise, and this is the process that is now running.
    let left = shared.lock().expect("lock").take().expect("a server");
    stop(left, &scratch.0).expect("stop");
}

/// A full micro row against a real MySQL, restart and all.
#[test]
fn a_mysql_micro_row_runs_against_a_live_server() {
    if !available("mysqld") {
        eprintln!("SKIP: mysqld is not on PATH (peers come from flake.lock)");
        return;
    }
    use wavedb_bench::systems::drivers::mysql::Factory;
    use wavedb_bench::systems::drivers::mysql_server::{init, start, stop};

    let scratch = Scratch::new("my");
    init(&scratch.0).expect("initialize");
    let server = start(&scratch.0, "2").expect("start");
    let shared = Arc::new(Mutex::new(Some(server)));

    let factory = Factory {
        dir: scratch.0.clone(),
        database: "bench".into(),
        create: true,
        flush: "2",
        server: Arc::clone(&shared),
    };
    let phases = run(&factory, workload()).expect("run");
    assert_restarted(&phases);

    assert_eq!(phases.len(), 5);
    assert_eq!(phases[0].samples.len(), 300, "insert");
    assert_eq!(phases[2].samples.len(), 150, "read_cold");
    assert!(phases.iter().all(|p| p.wall_ns > 0));

    let left = shared.lock().expect("lock").take().expect("a server");
    stop(left, &scratch.0).expect("stop");
}

/// A full micro row against a real MongoDB — the reference peer.
#[test]
fn a_mongodb_micro_row_runs_against_a_live_server() {
    if !available("mongod") {
        eprintln!("SKIP: mongod is not on PATH (peers come from flake.lock)");
        return;
    }
    use wavedb_bench::systems::drivers::mongodb::{Factory, port, start, stop};

    let scratch = Scratch::new("mg");
    std::fs::create_dir_all(scratch.0.join("data")).expect("dbpath");
    let p = port();
    let server = start(&scratch.0, p).expect("start");
    let shared = Arc::new(Mutex::new(Some(server)));

    let factory = Factory {
        dir: scratch.0.clone(),
        port: p,
        journal: false,
        create: true,
        server: Arc::clone(&shared),
    };
    let phases = run(&factory, workload()).expect("run");
    assert_restarted(&phases);

    assert_eq!(phases.len(), 5);
    assert_eq!(phases[0].samples.len(), 300, "insert");
    assert_eq!(phases[2].samples.len(), 150, "read_cold");

    let left = shared.lock().expect("lock").take().expect("a server");
    stop(left, &scratch.0).expect("stop");
}

/// A full micro row against a real Valkey: the restart replays the AOF, and
/// the reopen's window ends only once `PING` is `+PONG` — so it holds the
/// replay, and the read that follows finds the data (a `-LOADING` server
/// would have failed it).
#[test]
fn a_valkey_micro_row_runs_against_a_live_server() {
    if !available("valkey-server") {
        eprintln!(
            "SKIP: valkey-server is not on PATH (peers come from flake.lock)"
        );
        return;
    }
    use wavedb_bench::systems::Durability;
    use wavedb_bench::systems::drivers::valkey::Factory;
    use wavedb_bench::systems::drivers::valkey_server::{start, stop};

    let scratch = Scratch::new("vk");
    let server = start(&scratch.0, Durability::Relaxed).expect("start");
    let shared = Arc::new(Mutex::new(Some(server)));

    let factory = Factory {
        dir: scratch.0.clone(),
        durability: Durability::Relaxed,
        server: Arc::clone(&shared),
    };
    let phases = run(&factory, workload()).expect("run");
    assert_restarted(&phases);

    let left = shared.lock().expect("lock").take().expect("a server");
    stop(left, &scratch.0).expect("stop");
}
