//! Listing a bucket: every object under a prefix, with its size.

use super::{Bucket, between, unescape};
use crate::error::{Error, Result};

/// One object of a [`list`](Bucket::list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub key: String,
    /// Its length in bytes.
    pub size: u64,
}

impl Bucket {
    /// Every object under `prefix`, in key order, with its size — as many
    /// `ListObjectsV2` pages as it takes. A read: nothing is changed.
    ///
    /// # Errors
    /// [`Error::Status`] for any answer but `200`; socket and protocol
    /// faults, or a listing that is not UTF-8.
    pub async fn list(&self, prefix: &str) -> Result<Vec<Listed>> {
        let mut out = Vec::new();
        let mut token = String::new();
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", prefix)];
            if !token.is_empty() {
                query.insert(0, ("continuation-token", token.as_str()));
            }
            let r = self.send("GET", "", &query, &[], &[]).await?;
            if r.status != 200 {
                return Err(Error::Status(r.status));
            }
            let text = core::str::from_utf8(&r.body)
                .map_err(|_| Error::Http("object listing is not utf-8"))?;
            for entry in text.split("<Contents>").skip(1) {
                let entry = entry.split("</Contents>").next().unwrap_or(entry);
                if let Some(key) = between(entry, "<Key>", "</Key>") {
                    let size = between(entry, "<Size>", "</Size>")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    out.push(Listed {
                        key: unescape(key),
                        size,
                    });
                }
            }
            let next = between(
                text,
                "<NextContinuationToken>",
                "</NextContinuationToken>",
            );
            match next {
                Some(next) if text.contains("<IsTruncated>true") => {
                    token = unescape(next);
                }
                _ => return Ok(out),
            }
        }
    }
}
