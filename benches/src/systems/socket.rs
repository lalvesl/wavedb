//! Where a server's unix socket lives.
//!
//! A `sockaddr_un` path holds at most 107 bytes, and a run directory under the
//! bench disk's `TMPDIR` (`…/bench/tmp/<hash>/<row>`) is already ~96 of them.
//! PostgreSQL names its socket `.s.PGSQL.5432` inside the directory it is
//! given, so the **directory** has to be short; this module owns that.
//!
//! The cage (`bwrap --dev-bind / /`) shares the real `/tmp`, so a directory
//! there is the same one inside and outside it.

use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The longest path a unix socket may be bound to, terminator excluded.
pub const MAX_SOCKET_PATH: usize = 107;

/// The literal `/tmp`, not `std::env::temp_dir()`: `TMPDIR` is the long path.
const ROOT: &str = "/tmp";

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A directory of the server's own for its socket, apart from its data.
///
/// Created `0700` under `/tmp` and named by pid and a process-wide counter, so two rows in
/// one process, or two processes, never share one. It outlives the server's
/// restarts and is removed when the value is dropped.
#[derive(Debug)]
pub struct SocketDir {
    path: PathBuf,
}

impl SocketDir {
    /// # Errors
    /// The directory could not be created.
    pub fn create() -> Result<Self, String> {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            Path::new(ROOT).join(format!("wdb-{}-{n}", std::process::id()));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| format!("socket dir {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// `dir/name` when that fits a unix socket with room to spare, else a name in
/// a short directory under `/tmp` derived from `dir` — the same answer every
/// call, so no state is carried. [`prepare`] creates the directory,
/// [`release`] removes it.
#[must_use]
pub fn path_for(dir: &Path, name: &str) -> PathBuf {
    let near = dir.join(name);
    if near.as_os_str().len() <= MAX_SOCKET_PATH - 8 {
        return near;
    }
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut h = DefaultHasher::new();
    dir.hash(&mut h);
    Path::new(ROOT)
        .join(format!("wdb-{:016x}", h.finish()))
        .join(name)
}

/// Whether `dir` is one [`path_for`] made: `/tmp/wdb-<16 hex digits>`, and
/// nothing else under `/tmp`. A run directory may itself live under `/tmp`
/// (any test with `TMPDIR` there), and a near socket sits in it: removing
/// *that* on release would delete the server's data.
fn is_relocated(dir: &Path) -> bool {
    dir.parent() == Some(Path::new(ROOT))
        && dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("wdb-"))
            .is_some_and(|h| {
                h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit())
            })
}

/// Create the directory of a socket [`path_for`] placed away from its run.
///
/// # Errors
/// The directory could not be created.
pub fn prepare(sock: &Path) -> Result<(), String> {
    let Some(parent) = sock.parent().filter(|p| is_relocated(p)) else {
        return Ok(());
    };
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .map_err(|e| format!("socket dir {}: {e}", parent.display()))
}

/// Remove what [`prepare`] made. A socket next to its run is left alone.
pub fn release(sock: &Path) {
    if let Some(parent) = sock.parent().filter(|p| is_relocated(p)) {
        let _ = std::fs::remove_dir_all(parent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deep() -> PathBuf {
        PathBuf::from(format!("/{}/shop-postgres-durable", "d".repeat(210)))
    }

    #[test]
    fn a_postgres_socket_stays_short_for_a_run_dir_over_200_bytes() {
        let run = deep();
        assert!(run.as_os_str().len() > 200);
        // The socket directory is the server's own, so the run dir plays no
        // part in its length.
        let dir = SocketDir::create().unwrap();
        let sock = dir.path().join(".s.PGSQL.5432");
        assert!(sock.as_os_str().len() <= MAX_SOCKET_PATH, "{sock:?}");
        assert!(!sock.starts_with(&run));
    }

    #[test]
    fn the_socket_dir_is_private_unique_and_removed_on_drop() {
        use std::os::unix::fs::PermissionsExt as _;
        let a = SocketDir::create().unwrap();
        let b = SocketDir::create().unwrap();
        assert_ne!(a.path(), b.path());
        let mode = std::fs::metadata(a.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let gone = a.path().to_path_buf();
        drop(a);
        assert!(!gone.exists());
    }

    #[test]
    fn a_near_socket_stays_in_its_run_and_a_far_one_moves() {
        let near = path_for(Path::new("/x/run"), "s");
        assert_eq!(near, Path::new("/x/run/s"));
        let far = path_for(&deep(), "s");
        assert!(far.as_os_str().len() <= MAX_SOCKET_PATH);
        assert_eq!(far, path_for(&deep(), "s"));
        prepare(&far).unwrap();
        assert!(far.parent().unwrap().is_dir());
        release(&far);
        assert!(!far.parent().unwrap().exists());
    }

    /// A run directory under `/tmp` keeps its near socket's directory: the
    /// release removed it, data and all, before it named what it made.
    #[test]
    fn releasing_a_near_socket_leaves_a_run_under_tmp_alone() {
        let run =
            Path::new(ROOT).join(format!("wdb-near-{}", std::process::id()));
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(run.join("data"), b"kept").unwrap();
        let sock = path_for(&run, "s");
        assert_eq!(sock, run.join("s"));
        prepare(&sock).unwrap();
        release(&sock);
        assert_eq!(std::fs::read(run.join("data")).unwrap(), b"kept");
        std::fs::remove_dir_all(&run).unwrap();
    }
}
