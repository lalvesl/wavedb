//! MySQL on the [`Driver`] seam.
//!
//! The durability knob is `innodb_flush_log_at_trx_commit`, passed at startup
//! rather than `SET GLOBAL`, so the value is what the server ran under from
//! its first write and not from its first client. The driver carries none of
//! it.
//!
//! Statements are prepared once and held: `mysql::Statement` is an owned
//! handle, so nothing per-operation enters the timed window.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mysql::prelude::Queryable;
use mysql::{Conn, OptsBuilder, Statement, params};

use crate::harness::{Driver, DriverFactory};

use super::mysql_server::{restart_files, sock};
use crate::harness::reopen::Reopen;

use crate::plan::op::MicroOp;
use crate::systems::server::Server;

pub const DDL: &str = "
CREATE TABLE thing (
  id    BIGINT PRIMARY KEY,
  kind  INT     NOT NULL,
  score BIGINT  NOT NULL,
  name  TEXT    NOT NULL,
  tag   VARCHAR(64) NOT NULL,
  body  TEXT    NOT NULL
) ENGINE=InnoDB
";

const INSERT: &str = "INSERT INTO thing (id, kind, score, name, tag, body) \
                      VALUES (:id, :kind, :score, :name, :tag, :body)";
const SELECT: &str = "SELECT name FROM thing WHERE id = :id";
const UPDATE: &str = "UPDATE thing SET kind = :kind, score = :score, \
                      name = :name, tag = :tag, body = :body WHERE id = :id";

/// A running server, shared so a phase boundary can restart it.
pub type Shared = Arc<Mutex<Option<Server>>>;

/// The directory of an already-running server.
pub struct Factory {
    pub dir: PathBuf,
    pub database: String,
    pub create: bool,
    /// `1` or `2` — kept so a restart brings the server back under the same
    /// durability it was measured with.
    pub flush: &'static str,
    pub server: Shared,
}

pub struct MysqlDriver {
    conn: Conn,
    insert: Statement,
    select: Statement,
    update: Statement,
    dir: PathBuf,
    database: String,
    flush: &'static str,
    server: Shared,
    reopen: Option<Reopen>,
}

impl DriverFactory for Factory {
    type Driver = MysqlDriver;

    fn consumers(&self) -> usize {
        1
    }

    fn build(&self, _shard: usize) -> Result<MysqlDriver, String> {
        // Connected **without** a database, then `USE`. A row that is not
        // seeded has no `bench` schema yet, so naming it in the connection
        // would fail before there was anything able to create it.
        let mut conn = Conn::new(
            OptsBuilder::new()
                .socket(Some(sock(&self.dir).display().to_string()))
                .user(Some("root")),
        )
        .map_err(sql)?;
        if self.create {
            conn.query_drop(format!("CREATE DATABASE {}", self.database))
                .map_err(sql)?;
        }
        conn.query_drop(format!("USE {}", self.database))
            .map_err(sql)?;
        if self.create {
            conn.query_drop(DDL).map_err(sql)?;
            conn.query_drop("CREATE INDEX idx_thing_tag ON thing(tag)")
                .map_err(sql)?;
        }
        Ok(MysqlDriver {
            insert: conn.prep(INSERT).map_err(sql)?,
            select: conn.prep(SELECT).map_err(sql)?,
            update: conn.prep(UPDATE).map_err(sql)?,
            conn,
            dir: self.dir.clone(),
            database: self.database.clone(),
            flush: self.flush,
            server: Arc::clone(&self.server),
            reopen: None,
        })
    }

    fn route(&self, _op: &MicroOp) -> usize {
        0
    }

    /// The **server's** disk writes, not this process's. Read from the shared
    /// handle at the start of each phase, so a restart at a phase boundary
    /// hands the next phase the pid that is actually running.
    fn meter(&self) -> crate::io_counters::Meter {
        match self.server.lock() {
            Ok(g) => {
                g.as_ref().map_or(crate::io_counters::Meter::Current, |s| {
                    crate::io_counters::Meter::Pid(s.pid)
                })
            }
            // A poisoned mutex means a consumer panicked mid-restart; the row
            // is already failing, and a wrong pid would not make it clearer.
            Err(_) => crate::io_counters::Meter::Current,
        }
    }
}

impl Driver for MysqlDriver {
    type Op = MicroOp;

    fn execute(&mut self, op: MicroOp) -> Result<(), String> {
        match op {
            MicroOp::Insert { n, row } => {
                self.conn
                    .exec_drop(
                        &self.insert,
                        params! {
                            "id" => n,
                            "kind" => row.kind,
                            "score" => row.score,
                            "name" => row.name,
                            "tag" => row.tag,
                            "body" => row.body,
                        },
                    )
                    .map_err(sql)?;
            }
            MicroOp::Read { n } => {
                let got: Option<String> = self
                    .conn
                    .exec_first(&self.select, params! { "id" => n })
                    .map_err(sql)?;
                if got.is_none() {
                    return Err(format!("row {n} came back empty"));
                }
            }
            MicroOp::Update { n, row } => {
                self.conn
                    .exec_drop(
                        &self.update,
                        params! {
                            "id" => n,
                            "kind" => row.kind,
                            "score" => row.score,
                            "name" => row.name,
                            "tag" => row.tag,
                            "body" => row.body,
                        },
                    )
                    .map_err(sql)?;
                if self.conn.affected_rows() != 1 {
                    return Err(format!(
                        "update {n} touched {} rows",
                        self.conn.affected_rows()
                    ));
                }
            }
        }
        Ok(())
    }

    /// The boundary that matters is a **server** restart: the InnoDB buffer
    /// pool lives in the server, not the connection, so reconnecting would
    /// leave the cache exactly as hot as it was.
    fn between_phases(
        &mut self,
        done: &str,
        _next: &str,
    ) -> Result<(), String> {
        match done {
            "insert" => self.conn.query_drop("FLUSH TABLES").map_err(sql),
            "read_hot" => self.restart(false),
            // Stopped and restarted again with its files dropped from the OS
            // page cache in between: `read_disk`.
            "read_cold" => self.restart(true),
            _ => Ok(()),
        }
    }

    fn take_reopen(&mut self) -> Option<Reopen> {
        self.reopen.take()
    }

    fn close(self) -> Result<(), String> {
        drop(self.conn);
        Ok(())
    }
}

pub(super) fn sql(e: mysql::Error) -> String {
    format!("mysql: {e}")
}

impl MysqlDriver {
    /// Stop the server, start it again, and reconnect.
    ///
    /// Takes the `Server` out of the shared slot because `Server::stop`
    /// consumes it, and puts the replacement back — so whoever started it can
    /// still stop it at the end of the row. The start, from the spawn until a
    /// connection is accepted, is timed and kept for the harness
    /// ([`Driver::take_reopen`]); the stop and the page-cache drop are not.
    fn restart(&mut self, drop_files: bool) -> Result<(), String> {
        self.reopen = Some(restart_files(
            &self.server,
            &self.dir,
            self.flush,
            drop_files,
        )?);

        self.conn = Conn::new(
            OptsBuilder::new()
                .socket(Some(sock(&self.dir).display().to_string()))
                .user(Some("root")),
        )
        .map_err(sql)?;
        self.conn
            .query_drop(format!("USE {}", self.database))
            .map_err(sql)?;
        self.insert = self.conn.prep(INSERT).map_err(sql)?;
        self.select = self.conn.prep(SELECT).map_err(sql)?;
        self.update = self.conn.prep(UPDATE).map_err(sql)?;
        Ok(())
    }
}

/// `OPTIMIZE TABLE` — InnoDB rebuilds the tablespace, which is the floor a
/// `compacted` footprint is asking for.
///
/// # Errors
/// The server refused the connection or the rebuild.
pub fn compact(dir: &Path, database: &str) -> Result<(), String> {
    let mut conn = Conn::new(
        OptsBuilder::new()
            .socket(Some(sock(dir).display().to_string()))
            .user(Some("root"))
            .db_name(Some(database.to_string())),
    )
    .map_err(sql)?;
    conn.query_drop("OPTIMIZE TABLE thing").map_err(sql)
}
