//! What it cost to bring a system back before `read_disk` ([RFC 0065] §16).
//!
//! The boundary between `read_cold` and `read_disk` stops a system, drops its
//! files from the OS page cache and starts it again. That start sits outside
//! every measured window, so a system that reloads its dataset there (Valkey
//! replays its whole AOF into RAM) paid at startup what the others pay per
//! read. The row's `reopen` record is that start, measured: from the moment it
//! begins to the moment the system answers reads with its data loaded. The
//! stop and the page-cache drop are not in it.
//!
//! One record a row, additive: older rows have none and decode without it.
//!
//! [RFC 0065]: ../../../rfcs/0065-benchmark-suite-ii-the-row-as-the-unit.md

use super::record::OpenRecord;
use crate::json::{Json, Value};

/// One reopen, measured. `cache` is `cold` when the files were dropped from
/// the OS page cache first (the `read_disk` boundary) and `warm` when they
/// were not (the shop's restart); `kind` is `restart` for a process or
/// connection that was stopped and started, `open` for a store opened in
/// process (WaveDB, which `read_disk` does not restart: the row times the
/// open of its files as the workload left them).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReopenRecord {
    pub at: String,
    pub cache: String,
    pub kind: String,
    pub wall_ns: u64,
    /// The process (tree) counters of `/proc/<pid>/io`.
    pub read_bytes: u64,
    pub rchar: u64,
    pub read_calls: u64,
    /// The cage's requests and the device's bytes, from the row's
    /// `io_source`, like a phase's.
    pub read_ios: u64,
    pub write_ios: u64,
    pub device_read_bytes: u64,
    pub device_write_bytes: u64,
}

impl ReopenRecord {
    /// A timed store open as the row's reopen: WaveDB's `written` open.
    #[must_use]
    pub fn from_open(at: &str, o: &OpenRecord) -> Self {
        Self {
            at: at.into(),
            cache: o.cache.clone(),
            kind: "open".into(),
            wall_ns: o.wall_ns,
            read_bytes: o.read_bytes,
            rchar: o.rchar,
            read_calls: o.read_calls,
            read_ios: o.read_ios,
            write_ios: o.write_ios,
            device_read_bytes: o.device_read_bytes,
            device_write_bytes: o.device_write_bytes,
        }
    }

    /// WaveDB's reopen out of the row's timed opens: the store as the
    /// workload left it, opened `cache` (`cold`: files dropped first), from
    /// its disk.
    #[must_use]
    pub fn from_opens(
        at: &str,
        cache: &str,
        opens: &[OpenRecord],
    ) -> Option<Self> {
        opens
            .iter()
            .find(|o| {
                o.point == "written" && o.cache == cache && o.from == "disk"
            })
            .map(|o| Self::from_open(at, o))
    }

    pub(super) fn write(&self, j: &mut Json) {
        j.obj(Some("reopen"), |j| {
            j.str("at", &self.at);
            j.str("cache", &self.cache);
            j.str("kind", &self.kind);
            j.num("wall_ns", self.wall_ns);
            j.num("read_bytes", self.read_bytes);
            j.num("rchar", self.rchar);
            j.num("read_calls", self.read_calls);
            j.num("read_ios", self.read_ios);
            j.num("write_ios", self.write_ios);
            j.num("device_read_bytes", self.device_read_bytes);
            j.num("device_write_bytes", self.device_write_bytes);
        });
    }

    pub(super) fn read(v: &Value) -> Self {
        let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        let text = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_default()
        };
        Self {
            at: text("at"),
            cache: text("cache"),
            kind: text("kind"),
            wall_ns: num("wall_ns"),
            read_bytes: num("read_bytes"),
            rchar: num("rchar"),
            read_calls: num("read_calls"),
            read_ios: num("read_ios"),
            write_ios: num("write_ios"),
            device_read_bytes: num("device_read_bytes"),
            device_write_bytes: num("device_write_bytes"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ReopenRecord;
    use crate::corpus::OpenRecord;

    fn open(cache: &str, from: &str, point: &str) -> OpenRecord {
        OpenRecord {
            point: point.into(),
            cache: cache.into(),
            from: from.into(),
            wall_ns: 7,
            read_ios: 3,
            device_read_bytes: 4096,
            ..OpenRecord::default()
        }
    }

    #[test]
    fn the_reopen_is_the_cold_written_open_from_disk() {
        let opens = [
            open("warm", "disk", "written"),
            open("cold", "object store", "written"),
            open("cold", "disk", "compacted"),
            open("cold", "disk", "written"),
        ];
        let r = ReopenRecord::from_opens("read_disk", "cold", &opens)
            .expect("a cold written open");
        assert_eq!((r.cache.as_str(), r.kind.as_str()), ("cold", "open"));
        assert_eq!((r.read_ios, r.device_read_bytes), (3, 4096));
        assert!(
            ReopenRecord::from_opens("read_disk", "cold", &opens[..3])
                .is_none()
        );
    }
}
