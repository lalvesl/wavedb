//! What stops a run.

use std::io;

use wavedb_storage::StorageError;

/// Why a run failed. Printed on stderr; stdout holds data only.
#[derive(Debug)]
pub enum Error {
    /// The command line asks for something that cannot be answered.
    Usage(String),
    /// The engine's reader failed (no database, a torn file).
    Storage(StorageError),
    /// Writing the output failed.
    Io(io::Error),
}

impl Error {
    /// A closed pipe (`… | head`) is the reader's choice, not a fault.
    #[must_use]
    pub fn is_broken_pipe(&self) -> bool {
        matches!(self, Self::Io(e) if e.kind() == io::ErrorKind::BrokenPipe)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Usage(m) => f.write_str(m),
            Self::Storage(e) => write!(f, "{e}"),
            Self::Io(e) => write!(f, "write failed: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<StorageError> for Error {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
