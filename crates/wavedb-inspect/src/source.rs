//! The database a run reads: a directory, or an object store whose
//! credentials come from the environment and nowhere else (RFC 0089 §4).

use std::fs;

use wavedb_platform::s3::{Bucket, Credentials};
use wavedb_storage::StorageError;
use wavedb_storage::inspection::Snapshot;

use crate::cli::Cli;
use crate::error::Error;

/// The environment variables the credentials are read from.
const ACCESS: &str = "WAVEDB_S3_ACCESS_KEY";
const SECRET: &str = "WAVEDB_S3_SECRET_KEY";
const REGION: &str = "WAVEDB_S3_REGION";

/// `s3://bucket/prefix` as `(bucket, prefix)`; the prefix may be empty.
fn split(url: &str) -> Result<(&str, &str), Error> {
    let rest = url.strip_prefix("s3://").ok_or_else(|| {
        Error::Usage(format!("--s3 takes s3://bucket/prefix, not {url:?}"))
    })?;
    let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
    if bucket.is_empty() {
        return Err(Error::Usage(format!("--s3 {url:?} names no bucket")));
    }
    Ok((bucket, prefix))
}

/// The credentials, each from its variable: a missing one is named.
fn credentials(
    var: impl Fn(&str) -> Option<String>,
) -> Result<Credentials, Error> {
    let get = |name: &str| {
        var(name).filter(|v| !v.is_empty()).ok_or_else(|| {
            Error::Usage(format!(
                "{name} is not set: S3 credentials come from the environment \
                 only ({ACCESS}, {SECRET}, {REGION})"
            ))
        })
    };
    Ok(Credentials {
        access: get(ACCESS)?,
        secret: get(SECRET)?,
        region: get(REGION)?,
    })
}

/// The snapshot `cli` asks for.
///
/// # Errors
/// No source, a bad `--s3`, a missing credential, an unreadable `--ca`, or
/// the engine's reader failing.
pub fn open(cli: &Cli) -> Result<Snapshot, Error> {
    if let Some(url) = &cli.s3 {
        let (name, prefix) = split(url)?;
        let endpoint = cli.endpoint.as_deref().ok_or_else(|| {
            Error::Usage("--s3 needs --endpoint <URL>".into())
        })?;
        let creds = credentials(|n| std::env::var(n).ok())?;
        let mut bucket = Bucket::new(endpoint, name, creds);
        for path in &cli.ca {
            let der = fs::read(path).map_err(|e| {
                Error::Usage(format!("--ca {}: {e}", path.display()))
            })?;
            bucket = bucket.trusting(der);
        }
        return Snapshot::open_remote(bucket, prefix).map_err(|e| {
            absent(e, &format!("under s3://{name}/{prefix}"), "and no storage/")
        });
    }
    let dir = cli.dir.as_deref().ok_or_else(|| {
        Error::Usage("give the database: --dir <PATH> or --s3 <URL>".into())
    })?;
    Snapshot::open(dir).map_err(|e| {
        absent(
            e,
            &format!("at {}", dir.display()),
            "(point --dir at the store's directory)",
        )
    })
}

/// A missing database named for the source it was looked for in; any other
/// fault passes through.
fn absent(e: StorageError, place: &str, hint: &str) -> Error {
    if matches!(e, StorageError::NoDatabase) {
        return Error::Usage(no_database(place, hint));
    }
    Error::Storage(e)
}

/// The message of a source with nothing to read.
fn no_database(place: &str, hint: &str) -> String {
    format!("no database {place}: no MANIFEST {hint}")
}

#[cfg(test)]
mod tests {
    use super::{credentials, no_database, split};

    #[test]
    fn only_a_missing_database_is_renamed() {
        use wavedb_storage::StorageError;

        let named = super::absent(StorageError::NoDatabase, "at /x", "h");
        assert_eq!(named.to_string(), "no database at /x: no MANIFEST h");
        let other = super::absent(StorageError::EngineBusy, "at /x", "h");
        assert!(matches!(other, crate::error::Error::Storage(_)));
    }

    #[test]
    fn a_missing_database_names_its_source() {
        assert_eq!(
            no_database("at /x", "(point --dir at the store's directory)"),
            "no database at /x: no MANIFEST (point --dir at the store's directory)"
        );
        assert_eq!(
            no_database("under s3://b/db", "and no storage/"),
            "no database under s3://b/db: no MANIFEST and no storage/"
        );
    }

    #[test]
    fn an_s3_url_is_a_bucket_and_a_prefix() {
        assert_eq!(split("s3://b/db/one").unwrap(), ("b", "db/one"));
        assert_eq!(split("s3://b/db").unwrap(), ("b", "db"));
        assert_eq!(split("s3://b/db/").unwrap(), ("b", "db/"));
        assert_eq!(split("s3://b").unwrap(), ("b", ""));
        assert_eq!(split("s3://b/").unwrap(), ("b", ""));
        assert!(split("s3:///x").is_err());
        assert!(split("http://b/x").is_err());
    }

    #[test]
    fn a_missing_credential_is_named() {
        let all = [
            ("WAVEDB_S3_ACCESS_KEY", "a"),
            ("WAVEDB_S3_SECRET_KEY", "s"),
            ("WAVEDB_S3_REGION", "r"),
        ];
        let with = |skip: Option<usize>| {
            move |n: &str| {
                all.iter()
                    .enumerate()
                    .find(|(i, (k, _))| *k == n && Some(*i) != skip)
                    .map(|(_, (_, v))| (*v).to_owned())
            }
        };
        let creds = credentials(with(None)).unwrap();
        assert_eq!((creds.access.as_str(), creds.region.as_str()), ("a", "r"));
        for (missing, (name, _)) in all.iter().enumerate() {
            let err = credentials(with(Some(missing))).unwrap_err().to_string();
            assert!(err.contains(name), "{err}");
        }
    }
}
