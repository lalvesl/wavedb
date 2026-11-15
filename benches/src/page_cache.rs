//! Emptying the OS page cache of a system's data files.
//!
//! Killing a process, or the scope it runs in, does not free what the kernel
//! cached for its files, and `drop_caches` needs root. What needs neither is
//! `posix_fadvise(DONTNEED)` over each file, which is what a cold open
//! ([`crate::row::opens`]) and the `read_disk` phase use. It drops **clean**
//! pages only, so the system has to be quiet first: drained, checkpointed or
//! stopped, whichever its own `read_cold` boundary already does.

use std::fs::File;
use std::path::Path;

use rustix::fs::{Advice, fadvise};

/// Ask the OS to drop every regular file under `dir` from its page cache.
/// Sockets and other special files are left alone.
///
/// # Errors
/// A file or directory could not be read.
pub fn drop_dir(dir: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        if path.is_dir() {
            drop_dir(&path)?;
        } else if path.is_file() {
            drop_file(&path)?;
        }
    }
    Ok(())
}

/// Ask the OS to drop one file from its page cache.
///
/// # Errors
/// The file could not be opened or advised.
pub fn drop_file(path: &Path) -> Result<(), String> {
    let file =
        File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    fadvise(&file, 0, None, Advice::DontNeed)
        .map_err(|e| format!("fadvise {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::drop_dir;

    #[test]
    fn dropping_a_tree_walks_nested_files() {
        let dir = std::env::temp_dir()
            .join(format!("wavedb-bench-pc-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/b")).expect("tree");
        std::fs::write(dir.join("a/b/f"), b"x").expect("file");
        assert_eq!(drop_dir(&dir), Ok(()));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn a_missing_directory_is_an_error() {
        let dir = std::env::temp_dir().join("wavedb-bench-pc-missing");
        assert!(drop_dir(&dir).is_err());
    }
}
