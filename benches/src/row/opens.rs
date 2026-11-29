//! A store's open, timed ([RFC 0079] phase 5).
//!
//! WaveDB replays nothing on open: it finds the newest header and walks back
//! along the headers to rebuild every index. What that costs depends on what
//! the files hold, so a row times it twice: `written`, the store as the
//! workload left it, and `compacted`, after the row's own compaction, which
//! restates every address and so leaves the shortest walk there is.
//!
//! ## Cold, then warm
//!
//! Each point is opened twice. The **cold** open comes after the OS page
//! cache was told to drop every file of the store (`posix_fadvise`,
//! `DONTNEED`: the files are synced by then, so their pages are clean and
//! go), so its reads reach the disk and its time is what a restart costs.
//! The **warm** open follows at once, over the pages the cold one brought
//! in: the reconstruction's CPU alone. Read calls are counted for both;
//! they are what the walk costs in IOps whichever cache serves them.
//!
//! ## Over an object store
//!
//! The `wavedb/object` row (`super::object`) opens its store cold only, from
//! its disk and in object mode, each on a fork of its own with a gateway of
//! its own ([`cold`]): the gateway's files are dropped from the page cache
//! too, and its requests are counted with the open's.
//!
//! ## The row's reopen (2026-12-04)
//!
//! WaveDB's `read_disk` boundary empties its caches and does not restart the
//! store, so there is no start there to time. The row's `reopen` record
//! ([RFC 0065] §16) is this module's cold `written` open from the disk — the
//! store as the workload left it, its files dropped from the page cache first
//! — (the shop's, which drops nothing, is the warm one). An open also records
//! the cage's requests and the device's bytes ([`Meter`]), like a phase.
//!
//! [RFC 0079]: ../../../rfcs/0079-headers-sized-to-their-change-WIP.md
//! [RFC 0065]: ../../../rfcs/0065-benchmark-suite-ii-the-row-as-the-unit.md

use std::path::Path;
use std::time::Instant;

use crate::corpus::OpenRecord;
use crate::io_counters::Meter;
use crate::systems::object_store::ObjectStore;

/// Open the store at `dir` cold and then warm, recording both under
/// `point` into `opens`; returns the warm open's store.
///
/// # Errors
/// The store could not be opened, or its files could not be walked.
pub fn timed<T>(
    point: &str,
    dir: &Path,
    opens: &mut Vec<OpenRecord>,
    open: impl Fn() -> Result<T, String>,
) -> Result<T, String> {
    let (first, record) = cold(point, "disk", &[dir], None, &open)?;
    opens.push(record);
    drop(first);
    let (warm, record) = once(point, "warm", "disk", None, &open)?;
    opens.push(record);
    Ok(warm)
}

/// One open from `from`, after every file under `dirs` was dropped from the
/// page cache, measured — `server`'s requests counted with it.
///
/// # Errors
/// The store could not be opened, or the files could not be walked.
pub fn cold<T>(
    point: &str,
    from: &str,
    dirs: &[&Path],
    server: Option<&ObjectStore>,
    open: impl Fn() -> Result<T, String>,
) -> Result<(T, OpenRecord), String> {
    for dir in dirs {
        crate::page_cache::drop_dir(dir)?;
    }
    once(point, "cold", from, server, open)
}

/// One open, measured.
fn once<T>(
    point: &str,
    cache: &str,
    from: &str,
    server: Option<&ObjectStore>,
    open: impl Fn() -> Result<T, String>,
) -> Result<(T, OpenRecord), String> {
    let asked = server.map(ObjectStore::requests).unwrap_or_default();
    let before = Meter::Current.io();
    let start = Instant::now();
    let store = open()?;
    let wall_ns = start.elapsed().as_nanos() as u64;
    let io = Meter::Current.io().since(before);
    let r = server
        .map(ObjectStore::requests)
        .unwrap_or_default()
        .since(asked);
    Ok((
        store,
        OpenRecord {
            point: point.into(),
            cache: cache.into(),
            from: from.into(),
            wall_ns,
            read_bytes: io.read_bytes,
            rchar: io.rchar,
            read_calls: io.read_calls,
            gets: r.gets,
            puts: r.puts,
            lists: r.lists,
            deletes: r.deletes,
            read_ios: io.read_ios,
            write_ios: io.write_ios,
            device_read_bytes: io.device_read_bytes,
            device_write_bytes: io.device_write_bytes,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::timed;

    /// Both opens are recorded under the point, cold first, and the warm
    /// one's value is what the caller keeps.
    #[test]
    fn a_point_records_a_cold_then_a_warm_open() {
        let dir = std::env::temp_dir()
            .join(format!("wavedb-bench-opens-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("storage")).expect("mkdir");
        std::fs::write(dir.join("storage").join("f"), [7u8; 8192])
            .expect("write");
        let mut opens = Vec::new();
        let kept = timed("written", &dir, &mut opens, || {
            std::fs::read(dir.join("storage").join("f"))
                .map_err(|e| e.to_string())
        })
        .expect("timed");
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(kept.len(), 8192);
        let seen: Vec<_> = opens
            .iter()
            .map(|o| (o.point.as_str(), o.cache.as_str()))
            .collect();
        assert_eq!(seen, [("written", "cold"), ("written", "warm")]);
        assert!(opens.iter().all(|o| o.rchar >= 8192 && o.read_calls >= 1));
    }
}
