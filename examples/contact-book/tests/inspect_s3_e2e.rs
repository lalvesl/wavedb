//! The inspect tool over an object store (RFC 0089 phase 4), end to end: a
//! database the example's own types wrote, uploaded to a local S3 server,
//! read through the built `contact-book-inspect` binary with `--s3`, the
//! credentials in the environment. Run with
//! `cargo test -p contact-book --features inspection --test inspect_s3_e2e`.

// The engine is used from one thread; its futures are not `Send`.
#![allow(clippy::future_not_send)]

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Output};

use contact_book::{Contact, REGISTRY};
use futures::executor::block_on;
use wavedb_core::wire::serde_json::{self, Value};
use wavedb_core::{LocalHandle, U48};
use wavedb_platform::s3::Bucket;
use wavedb_platform::s3::test_server::{ACCESS, BUCKET, SECRET, TestServer};
use wavedb_storage::{PageStore, Remote, StorageRegistry, StoreOptions};

const TENANT: u64 = 7;

/// A disk database with the object store behind it: batches of inserts,
/// saves that move records, removals — uploaded.
fn write_database(dir: &Path, bucket: Bucket) -> PageStore {
    let options = StoreOptions {
        remote: Some(Remote::new(bucket, "db/")),
        ..StoreOptions::default()
    };
    let store = PageStore::open_with(dir, &REGISTRY.storage_entries(), options)
        .unwrap();
    block_on(async {
        let db = LocalHandle::new(&store, U48::new(TENANT).unwrap());
        let col =
            Contact::collection(Contact::create_pivot(&db).await.unwrap());
        let mut ids = Vec::new();
        for n in 0..40usize {
            let c = Contact {
                name: format!("Name {n:03}"),
                phone: format!("555-{n:04}"),
                city: ["Lisbon", "Porto", "Faro"][n % 3].to_owned(),
            };
            ids.push(col.insert(&db, &c).await.unwrap());
        }
        store.drain().unwrap();
        for id in ids.iter().skip(20).take(6) {
            assert!(col.remove(&db, *id).await.unwrap());
        }
        store.drain().unwrap();
        store.upload_all().await.unwrap();
    });
    store
}

/// The tool over `source`, credentials from the environment.
fn tool(source: &[&str], _server: &TestServer, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
        .args(source)
        .args(args)
        .env("WAVEDB_S3_ACCESS_KEY", ACCESS)
        .env("WAVEDB_S3_SECRET_KEY", SECRET)
        .env("WAVEDB_S3_REGION", "us-east-1")
        .output()
        .expect("run the tool")
}

fn stdout(source: &[&str], server: &TestServer, args: &[&str]) -> String {
    let out = tool(source, server, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// The rows of a listing: header columns, then each line split on TABs.
fn listing(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let split = |l: &str| l.split('\t').map(str::to_owned).collect::<Vec<_>>();
    let mut lines = text.lines();
    let header = split(lines.next().expect("a header line"));
    (header, lines.map(split).collect())
}

fn column(header: &[String], name: &str) -> usize {
    header.iter().position(|c| *c == name).expect(name)
}

/// The phone numbers every `Contact` record of the live pages holds.
fn phones(source: &[&str], server: &TestServer) -> BTreeSet<String> {
    let (header, pages) = listing(&stdout(source, server, &["pages"]));
    let kind = column(&header, "kind");
    let mut out = BTreeSet::new();
    for row in pages
        .iter()
        .filter(|r| !matches!(r[kind].as_str(), "header" | "roots"))
    {
        let page: Value =
            serde_json::from_str(&stdout(source, server, &["page", &row[1]]))
                .unwrap();
        let mut sections =
            page["sections"].as_array().cloned().unwrap_or_default();
        if page["records"].is_array() {
            sections.push(page.clone());
        }
        for s in sections.iter().filter(|s| s["slot"]["name"] == "Contact") {
            for r in s["records"].as_array().unwrap() {
                if let Some(p) = r["value"]["body"]["phone"].as_str() {
                    out.insert(p.to_owned());
                }
            }
        }
    }
    out
}

fn objects(server: &TestServer) -> Vec<(String, u64)> {
    block_on(server.bucket().list(""))
        .unwrap()
        .into_iter()
        .map(|o| (o.key, o.size))
        .collect()
}

#[test]
fn every_view_reads_the_bucket_the_example_uploaded() {
    let root = tempfile::tempdir().unwrap();
    let server = TestServer::start(&root.path().join("objects"));
    let dir = root.path().join("db");
    let _store = write_database(&dir, server.bucket());
    let endpoint = format!("http://{}", server.addr());
    let s3_url = format!("s3://{BUCKET}/db/");
    let s3 = ["--s3", s3_url.as_str(), "--endpoint", endpoint.as_str()];
    let disk = ["--dir", dir.to_str().unwrap()];
    let before = objects(&server);
    assert!(before.len() >= 2, "a MANIFEST and files");

    // manifest: the bucket's own, the same seed as the directory's
    let (header, rows) = listing(&stdout(&s3, &server, &["manifest"]));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][column(&header, "source")], "bucket");
    assert_eq!(rows[0][column(&header, "object_backed")], "yes");
    let (dheader, drows) = listing(&stdout(&disk, &server, &["manifest"]));
    assert_eq!(drows[0][column(&dheader, "source")], "dir");
    assert_eq!(
        rows[0][column(&header, "seed")],
        drows[0][column(&dheader, "seed")]
    );

    // roots, headers, alloc, index: every view answers over --s3
    let (_, roots) = listing(&stdout(&s3, &server, &["roots"]));
    assert_eq!(roots.len(), 1, "one live root");
    let (header, headers) = listing(&stdout(&s3, &server, &["headers"]));
    assert_ne!(headers.len(), 0);
    assert!(
        headers
            .iter()
            .any(|r| r[column(&header, "batch_end")] == "yes")
    );
    let (header, diffs) =
        listing(&stdout(&s3, &server, &["headers", "--diffs"]));
    assert!(
        diffs
            .iter()
            .any(|r| r[column(&header, "slot")].starts_with("Contact"))
    );
    let (_, files) = listing(&stdout(&s3, &server, &["alloc"]));
    assert_ne!(files.len(), 0);
    let (header, ranges) =
        listing(&stdout(&s3, &server, &["alloc", "--ranges"]));
    assert!(ranges.iter().any(|r| r[column(&header, "state")] == "live"));
    let (_, leaves) =
        listing(&stdout(&s3, &server, &["index", "--type", "Contact"]));
    assert_ne!(leaves.len(), 0);
    let (header, pages) =
        listing(&stdout(&s3, &server, &["pages", "--type", "Contact"]));
    assert!(
        pages
            .iter()
            .all(|r| r[column(&header, "slot")].starts_with("Contact"))
    );
    let (_, all) = listing(&stdout(&s3, &server, &["pages", "--all"]));
    assert_ne!(all.len(), 0);
    let lines = stdout(&s3, &server, &["pages", "--json"]);
    assert!(
        lines
            .lines()
            .all(|l| serde_json::from_str::<Value>(l).is_ok())
    );

    // the records the disk shows are the records the bucket shows
    let from_bucket = phones(&s3, &server);
    assert_eq!(from_bucket.len(), 40, "every anchor, removed ones too");
    assert_eq!(from_bucket, phones(&disk, &server));

    // nothing was written: the bucket is as it was
    assert_eq!(objects(&server), before);
}

#[test]
fn the_credentials_come_from_the_environment_and_a_missing_one_is_named() {
    let root = tempfile::tempdir().unwrap();
    let server = TestServer::start(&root.path().join("objects"));
    let endpoint = format!("http://{}", server.addr());
    let s3_url = format!("s3://{BUCKET}/db/");
    for var in [
        "WAVEDB_S3_ACCESS_KEY",
        "WAVEDB_S3_SECRET_KEY",
        "WAVEDB_S3_REGION",
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_contact-book-inspect"))
            .args(["--s3", &s3_url, "--endpoint", &endpoint, "manifest"])
            .env("WAVEDB_S3_ACCESS_KEY", ACCESS)
            .env("WAVEDB_S3_SECRET_KEY", SECRET)
            .env("WAVEDB_S3_REGION", "us-east-1")
            .env_remove(var)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{var}");
        assert_eq!(out.stdout.len(), 0);
        let message = String::from_utf8_lossy(&out.stderr);
        assert!(message.contains(var), "{message}");
        assert!(!message.contains(SECRET), "a secret is never printed");
    }

    // an empty prefix is no database, said plainly
    let out = tool(
        &["--s3", &s3_url, "--endpoint", &endpoint],
        &server,
        &["manifest"],
    );
    assert!(!out.status.success());
    assert_ne!(out.stderr.len(), 0);
}
