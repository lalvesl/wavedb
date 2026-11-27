//! The start before `read_disk`, timed ([RFC 0065] §16).
//!
//! A boundary hook stops a system, may drop its files from the OS page cache
//! and starts it again. The stop is a different cost (the shutdown
//! checkpoint) and the page-cache drop is the harness's own, so the window
//! opens **after** both, at the moment the start begins, and closes when the
//! system is ready to answer reads with its dataset loaded: the `start`
//! closure given to [`around`] returns only then (each server's readiness
//! probe is a query that fails while the server is still loading, and a
//! driver's reconnect is inside the closure).
//!
//! What it records is a phase's own counters: wall time, the cage's requests
//! and the device's bytes, and `/proc/<pid>/io` of the new server's tree. A
//! restarted server's counters start at zero, so its tree *is* the start's;
//! an in-process system's are the difference of two snapshots.
//!
//! [RFC 0065]: ../../../rfcs/0065-benchmark-suite-ii-the-row-as-the-unit.md

use std::time::Instant;

use crate::io_counters::{Io, Meter};

/// One reopen, measured: the hook's own report, handed to the harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reopen {
    /// `cold` when the files were dropped from the page cache first.
    pub cache: &'static str,
    /// `restart`: a process or connection stopped and started again.
    pub kind: &'static str,
    pub wall_ns: u64,
    pub io: Io,
}

/// Time `start`, which must return only once the system answers reads with
/// its data loaded, and attribute the IO to the process `meter` names (the
/// new server's tree, read from what `start` made; `Meter::Current` for a
/// system in this process).
///
/// The caller stops the system **before** calling, so the stop is never in the
/// window.
///
/// # Errors
/// Whatever `start` failed with.
pub fn around<T>(
    cache: &'static str,
    start: impl FnOnce() -> Result<T, String>,
    meter: impl FnOnce(&T) -> Meter,
) -> Result<(T, Reopen), String> {
    // A new process has no counters before it exists; only the cage's
    // requests are older than the window.
    let before = Meter::Current.io();
    let began = Instant::now();
    let started = start()?;
    let wall_ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    let m = meter(&started);
    let after = m.io();
    let before = match m {
        Meter::Current => before,
        Meter::Pid(_) => requests_only(before),
    };
    Ok((
        started,
        Reopen {
            cache,
            kind: "restart",
            wall_ns,
            io: after.since(before),
        },
    ))
}

/// Only the cage's requests: a restarted server's own counters start at 0.
fn requests_only(io: Io) -> Io {
    Io {
        read_ios: io.read_ios,
        write_ios: io.write_ios,
        device_read_bytes: io.device_read_bytes,
        device_write_bytes: io.device_write_bytes,
        ..Io::default()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::around;
    use crate::io_counters::Meter;

    /// The stop is the caller's, before the call: a slow stop is not in the
    /// window, a slow start is.
    #[test]
    fn the_window_holds_the_start_and_not_the_stop() {
        let stop = Instant::now();
        std::thread::sleep(Duration::from_millis(300));
        let stopped = stop.elapsed();
        let ((), reopen) = around(
            "cold",
            || {
                std::thread::sleep(Duration::from_millis(40));
                Ok(())
            },
            |()| Meter::Current,
        )
        .expect("started");
        let wall = Duration::from_nanos(reopen.wall_ns);
        assert!(wall >= Duration::from_millis(40), "{wall:?}");
        assert!(wall < stopped / 2, "{wall:?} against a stop of {stopped:?}");
        assert_eq!((reopen.cache, reopen.kind), ("cold", "restart"));
    }

    /// An in-process start is the difference of two snapshots of this
    /// process, so what it read is in the record.
    #[test]
    fn an_in_process_start_counts_its_own_reads() {
        let dir = std::env::temp_dir()
            .join(format!("wavedb-bench-reopen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let file = dir.join("data");
        std::fs::write(&file, vec![1u8; 1 << 16]).expect("write");
        let (bytes, reopen) = around(
            "warm",
            || std::fs::read(&file).map_err(|e| e.to_string()),
            |_| Meter::Current,
        )
        .expect("started");
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(bytes.len(), 1 << 16);
        assert!(reopen.io.rchar >= 1 << 16, "{:?}", reopen.io);
        assert!(reopen.wall_ns > 0);
    }

    /// A failed start is the row's failure, not a zero.
    #[test]
    fn a_failed_start_is_an_error() {
        let failed =
            around::<()>("cold", || Err("no".into()), |()| Meter::Current);
        assert_eq!(failed.map(|_| ()), Err("no".to_string()));
    }
}
