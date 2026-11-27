//! How many requests the disk served a phase, beside the bytes
//! ([`io_counters`](crate::io_counters), [RFC 0065] §8).
//!
//! ## Why requests and not only bytes
//!
//! `write_bytes` and `read_bytes` say how much moved. They do not say in how
//! many pieces, and the piece is what a disk is scarce in: an SSD or a SATA
//! disk is bounded by the requests it can complete a second long before a
//! sequential stream saturates its bandwidth, and every one of those requests
//! is also a syscall, a queue slot and a wake-up. Two engines that write the
//! same 40 KiB an operation are not the same cost if one writes it as ten
//! 4 KiB requests and the other as one 40 KiB request. This is the number the
//! project optimises (the user's stance: RAM and disk IOPS are the scarce
//! resources), and `/proc/<pid>/io` cannot give it: `syscr` counts the reads
//! a process *asked* for, cache hits included, and there is no write-side
//! counterpart that survives the page cache.
//!
//! ## Two sources
//!
//! 1. **The cage's cgroup** (`io.stat`, cgroup v2): `rios` and `wios` per
//!    device, for exactly the processes of the row — the harness, the server
//!    it spawned and the object-store gateway — and nobody else, so the
//!    numbers are the row's own however busy the machine is. Writeback is
//!    charged to the cgroup that dirtied the page, so a deferred flush lands
//!    in the right place. Needs the `io` controller in the cage's cgroup,
//!    which `systemd-run --user --scope` has here.
//! 2. **`/proc/diskstats`**: reads and writes *completed* by the device,
//!    machine-wide. Used only when the cgroup has no `io.stat`; the bench
//!    disk is dedicated, so what else moves on it is small, but it is not
//!    zero, and the row says which source it used (`io_source`).
//!
//! ## Which device
//!
//! The one the run directory's mount names (`/proc/mounts`, resolved to its
//! device number: a btrfs file's own `st_dev` is an anonymous per-subvolume
//! number, no device at all). Under dm-crypt the kernel charges **both** the
//! dm device and the disk beneath it, identically (observed on the bench
//! disk: `254:1` and `8:0` carried the same `rios` and `wios`), so the dm
//! line alone is counted: once, not twice. A partition's requests are
//! charged to its whole disk (`8:0`, never `8:1`), so when the mount's own
//! device has no line the whole disk's is the fallback.
//!
//! [RFC 0065]: ../../../rfcs/0065-benchmark-suite-ii-the-row-as-the-unit.md

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::host::mount_of;
use crate::host_disk::{major, minor};

/// Requests completed, cumulative: a phase is the difference between two
/// snapshots ([`since`](Self::since)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Requests {
    pub reads: u64,
    pub writes: u64,
    /// Bytes the device read and wrote: `rbytes`/`wbytes`, or sectors × 512.
    pub read_bytes: u64,
    pub write_bytes: u64,
}

impl Requests {
    /// What happened between `before` and this snapshot, saturating: a
    /// counter that restarted must read as zero, not wrap.
    #[must_use]
    pub fn since(self, before: Self) -> Self {
        Self {
            reads: self.reads.saturating_sub(before.reads),
            writes: self.writes.saturating_sub(before.writes),
            read_bytes: self.read_bytes.saturating_sub(before.read_bytes),
            write_bytes: self.write_bytes.saturating_sub(before.write_bytes),
        }
    }
}

/// Where the requests were read from, and what the row records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Cgroup,
    Diskstats,
}

impl Source {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cgroup => "cgroup",
            Self::Diskstats => "diskstats",
        }
    }
}

/// Bytes in a `/proc/diskstats` sector, whatever the device's own sector.
const SECTOR: u64 = 512;

/// A device number, `(major, minor)`.
type Dev = (u64, u64);

/// The devices a row's requests may be charged to, most specific first.
struct Sampler {
    /// `io.stat` of this process's cgroup, when it has one.
    io_stat: Option<PathBuf>,
    /// The mount's device, then its whole disk if it is a partition.
    devices: Vec<Dev>,
}

static SAMPLER: OnceLock<Sampler> = OnceLock::new();

/// Resolve the source and the device for runs under `dir`. Idempotent: the
/// first call decides, as the first row's directory is every row's.
pub fn init(dir: &Path) {
    let _ = SAMPLER.get_or_init(|| Sampler::open(dir));
}

/// The requests so far, or zero before [`init`] or on a device nothing has
/// touched yet.
#[must_use]
pub fn sample() -> Requests {
    SAMPLER.get().map(Sampler::sample).unwrap_or_default()
}

/// The source [`sample`] reads, or `None` when it measures nothing (before
/// [`init`], or no device found).
#[must_use]
pub fn source() -> Option<Source> {
    SAMPLER.get().and_then(Sampler::source)
}

impl Sampler {
    fn open(dir: &Path) -> Self {
        let io_stat = std::fs::read_to_string("/proc/self/cgroup")
            .ok()
            .and_then(|t| cgroup_dir(&t))
            .map(|rel| {
                Path::new("/sys/fs/cgroup")
                    .join(rel.trim_start_matches('/'))
                    .join("io.stat")
            })
            .filter(|p| p.is_file());
        Self {
            io_stat,
            devices: devices_of(dir),
        }
    }

    fn source(&self) -> Option<Source> {
        if self.devices.is_empty() {
            None
        } else if self.io_stat.is_some() {
            Some(Source::Cgroup)
        } else {
            Some(Source::Diskstats)
        }
    }

    fn sample(&self) -> Requests {
        let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
        match &self.io_stat {
            Some(path) => parse_io_stat(&read(path), &self.devices),
            None => parse_diskstats(
                &read(Path::new("/proc/diskstats")),
                &self.devices,
            ),
        }
    }
}

/// The unified hierarchy's line of `/proc/<pid>/cgroup`, `0::/path`.
fn cgroup_dir(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("0::").map(str::to_string))
}

/// The mount's device and, for a partition, the disk holding it.
fn devices_of(dir: &Path) -> Vec<Dev> {
    let Some((dev, _)) = mount_of(dir) else {
        return Vec::new();
    };
    let Some(rdev) = Path::new(&dev)
        .canonicalize()
        .ok()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.rdev())
    else {
        return Vec::new();
    };
    let own = (major(rdev), minor(rdev));
    let mut devices = vec![own];
    if let Some(disk) = whole_disk(own) {
        devices.push(disk);
    }
    devices
}

/// The disk a partition sits on, from sysfs: `/sys/dev/block/8:1` is
/// `.../sda/sda1` and has a `partition` file, whose parent directory's `dev`
/// names `8:0`.
fn whole_disk((maj, min): Dev) -> Option<Dev> {
    let node = Path::new("/sys/dev/block").join(format!("{maj}:{min}"));
    if !node.join("partition").exists() {
        return None;
    }
    let parent = node.canonicalize().ok()?.parent()?.join("dev");
    let text = std::fs::read_to_string(parent).ok()?;
    let (a, b) = text.trim().split_once(':')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// `rios` and `wios` of the first of `devices` with a line in a cgroup's
/// `io.stat`: `8:0 rbytes=… wbytes=… rios=… wios=… dbytes=… dios=…`, one line
/// per device the cgroup touched. A device it has not touched has no line,
/// which is zero requests, not an error. Only one device is counted, so a
/// dm device and the disk under it are not added together.
fn parse_io_stat(text: &str, devices: &[Dev]) -> Requests {
    for dev in devices {
        let want = format!("{}:{}", dev.0, dev.1);
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            if fields.next() != Some(want.as_str()) {
                continue;
            }
            let mut found = Requests::default();
            for field in fields {
                if let Some(v) = field.strip_prefix("rbytes=") {
                    found.read_bytes = v.parse().unwrap_or(0);
                } else if let Some(v) = field.strip_prefix("wbytes=") {
                    found.write_bytes = v.parse().unwrap_or(0);
                } else if let Some(v) = field.strip_prefix("rios=") {
                    found.reads = v.parse().unwrap_or(0);
                } else if let Some(v) = field.strip_prefix("wios=") {
                    found.writes = v.parse().unwrap_or(0);
                }
            }
            return found;
        }
    }
    Requests::default()
}

/// Reads and writes completed (fields 4 and 8) of the first of `devices` in
/// `/proc/diskstats`: `major minor name reads merged sectors ms writes …`.
/// The merged counts are not requests the device saw, so they are not used.
fn parse_diskstats(text: &str, devices: &[Dev]) -> Requests {
    for dev in devices {
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            let at = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
            if at(0) == Some(dev.0) && at(1) == Some(dev.1) {
                return Requests {
                    reads: at(3).unwrap_or(0),
                    writes: at(7).unwrap_or(0),
                    read_bytes: at(5).unwrap_or(0).saturating_mul(SECTOR),
                    write_bytes: at(9).unwrap_or(0).saturating_mul(SECTOR),
                };
            }
        }
    }
    Requests::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bench disk as the cgroup reported it: the nvme root, then the
    /// dm-crypt device and its disk with the same requests.
    const IO_STAT: &str = "\
259:0 rbytes=1589248 wbytes=13217792 rios=97 wios=810 dbytes=0 dios=0
254:0 rbytes=1589248 wbytes=13217792 rios=97 wios=810 dbytes=0 dios=0
8:0 rbytes=4096 wbytes=2416640 rios=1 wios=600 dbytes=0 dios=0
254:1 rbytes=4096 wbytes=2416640 rios=1 wios=600 dbytes=0 dios=0
";

    #[test]
    fn io_stat_takes_the_mounts_device_once_not_its_disk_too() {
        // dm and the disk beneath carry the same requests: counted once.
        let got = parse_io_stat(IO_STAT, &[(254, 1), (8, 0)]);
        assert_eq!(
            got,
            Requests {
                reads: 1,
                writes: 600,
                read_bytes: 4096,
                write_bytes: 2_416_640
            }
        );
    }

    #[test]
    fn io_stat_ignores_other_devices_and_prefix_lookalikes() {
        let got = parse_io_stat(IO_STAT, &[(25, 4)]);
        assert_eq!(got, Requests::default(), "25:4 is not 254:1 nor 259:0");
        let got = parse_io_stat(IO_STAT, &[(259, 0)]);
        assert_eq!(
            got,
            Requests {
                reads: 97,
                writes: 810,
                read_bytes: 1_589_248,
                write_bytes: 13_217_792
            }
        );
    }

    #[test]
    fn a_partition_falls_back_to_its_whole_disk() {
        // Requests on a partition are charged to 8:0, there is no 8:1 line.
        let text = "8:0 rbytes=0 wbytes=8192 rios=0 wios=2 dbytes=0 dios=0\n";
        let got = parse_io_stat(text, &[(8, 1), (8, 0)]);
        assert_eq!((got.writes, got.write_bytes), (2, 8192));
    }

    #[test]
    fn an_untouched_device_has_no_line_and_zero_requests() {
        assert_eq!(parse_io_stat("", &[(8, 0)]), Requests::default());
    }

    #[test]
    fn io_stat_reads_fields_by_name_not_position() {
        let text = "8:0 wios=5 rios=3 rbytes=1 wbytes=2\n";
        assert_eq!(
            parse_io_stat(text, &[(8, 0)]),
            Requests {
                reads: 3,
                writes: 5,
                read_bytes: 1,
                write_bytes: 2
            }
        );
    }

    /// Lines of a real `/proc/diskstats`: the dm device, its partition and
    /// the whole disk each have their own, with their own counts.
    const DISKSTATS: &str = "\
   8       0 sda 300286 3129 7615112 117507 5524678 158058 72980764 6797397 0 6409600 12777017 0 0 0 0 3978527 5862112
   8       1 sda1 300210 3129 7612080 117495 5524678 158058 72980764 6797397 0 6409359 6914892 0 0 0 0 0 0
 254       1 dm-1 303305 0 7611232 158092 5682726 0 72980728 8908234 0 6444825 9066326 0 0 0 0 0 0
";

    #[test]
    fn diskstats_takes_completed_reads_and_writes_of_the_exact_device() {
        let got = parse_diskstats(DISKSTATS, &[(254, 1), (8, 0)]);
        assert_eq!(
            got,
            Requests {
                reads: 303_305,
                writes: 5_682_726,
                read_bytes: 7_611_232 * 512,
                write_bytes: 72_980_728 * 512
            }
        );
        let got = parse_diskstats(DISKSTATS, &[(8, 1)]);
        assert_eq!(
            got,
            Requests {
                reads: 300_210,
                writes: 5_524_678,
                read_bytes: 7_612_080 * 512,
                write_bytes: 72_980_764 * 512
            }
        );
    }

    #[test]
    fn diskstats_of_an_unknown_device_is_zero() {
        assert_eq!(parse_diskstats(DISKSTATS, &[(9, 9)]), Requests::default());
        assert_eq!(
            parse_diskstats("garbage\n\n", &[(8, 0)]),
            Requests::default()
        );
    }

    #[test]
    fn a_phase_is_the_difference_and_a_restart_saturates() {
        let before = Requests {
            reads: 10,
            writes: 100,
            read_bytes: 40_960,
            write_bytes: 1_000_000,
        };
        let after = Requests {
            reads: 14,
            writes: 160,
            read_bytes: 65_536,
            write_bytes: 1_500_000,
        };
        assert_eq!(
            after.since(before),
            Requests {
                reads: 4,
                writes: 60,
                read_bytes: 24_576,
                write_bytes: 500_000
            }
        );
        assert_eq!(before.since(after), Requests::default());
    }

    #[test]
    fn the_cgroup_line_is_the_unified_hierarchy() {
        let text = "12:cpu:/old\n0::/user.slice/run-p1.scope\n";
        assert_eq!(
            cgroup_dir(text).as_deref(),
            Some("/user.slice/run-p1.scope")
        );
        assert_eq!(cgroup_dir("1:name=x:/a\n"), None, "v1 has no `0::` line");
    }

    #[test]
    fn the_mount_of_this_tree_resolves_to_a_device() {
        let dir = std::env::temp_dir();
        // Not every sandbox has a block device behind /tmp (tmpfs has none):
        // when it does, the source is chosen, and when not, it is `None`.
        let sampler = Sampler::open(&dir);
        if sampler.devices.is_empty() {
            assert_eq!(sampler.source(), None);
        } else {
            assert!(sampler.source().is_some());
        }
    }
}
