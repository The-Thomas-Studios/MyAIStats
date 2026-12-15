//! Read-only access to other tools' SQLite databases.
//!
//! Opens with `SQLITE_OPEN_READ_ONLY` (the equivalent of `?mode=ro`) and a busy timeout.
//! If the file is locked, or its WAL cannot be read without write access, the database plus
//! its `-wal`/`-shm` files are copied to a private temp dir and the copy is read instead.
//! The original files are never written, locked for writing or migrated.

use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

/// A read-only connection; keeps the temp copy (if any) alive as long as it lives.
pub struct RoDb {
    pub conn: Connection,
    _tmp: Option<tempfile::TempDir>,
    pub used_copy: bool,
}

impl RoDb {
    /// The connection and the private copy it reads (dropped = deleted), if one was made.
    pub fn into_parts(self) -> (Connection, Option<tempfile::TempDir>) {
        (self.conn, self._tmp)
    }
}

impl std::ops::Deref for RoDb {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.conn
    }
}

fn open_direct(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(1500))?;
    // Force the schema (and WAL index) to load now so failures surface here.
    let mut tries = 0;
    loop {
        match conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        }) {
            Ok(_) => return Ok(conn),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DatabaseBusy && tries < 3 =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e),
        }
    }
}

fn open_copy(path: &Path) -> anyhow::Result<RoDb> {
    let tmp = tempfile::tempdir()?;
    let name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "db".into());
    let dst = tmp.path().join(&name);
    std::fs::copy(path, &dst)?;
    for suffix in ["-wal", "-shm"] {
        let mut src = path.as_os_str().to_owned();
        src.push(suffix);
        let src = std::path::PathBuf::from(src);
        if src.exists() {
            let mut d = dst.as_os_str().to_owned();
            d.push(suffix);
            // A missing or racing -shm is fine; SQLite rebuilds it from the WAL.
            let _ = std::fs::copy(&src, std::path::PathBuf::from(d));
        }
    }
    // The copy is ours: open read-write so SQLite may replay the WAL into it.
    let conn = Connection::open_with_flags(
        &dst,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(1500))?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })?;
    Ok(RoDb {
        conn,
        _tmp: Some(tmp),
        used_copy: true,
    })
}

/// Open a foreign SQLite database without ever writing to it.
pub fn open(path: &Path) -> anyhow::Result<RoDb> {
    match open_direct(path) {
        Ok(conn) => Ok(RoDb {
            conn,
            _tmp: None,
            used_copy: false,
        }),
        Err(direct_err) => open_copy(path).map_err(|copy_err| {
            anyhow::anyhow!(
                "cannot open {} read-only ({direct_err}); copy failed: {copy_err}",
                path.display()
            )
        }),
    }
}

/// True when `table` exists.
pub fn has_table(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type IN ('table','view') AND name = ?1",
        [table],
        |_| Ok(()),
    )
    .is_ok()
}

/// Column names of a table.
pub fn columns(conn: &Connection, table: &str) -> Vec<String> {
    let sql = format!("PRAGMA table_info(\"{}\")", table.replace('"', ""));
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    stmt.query_map([], |r| r.get::<_, String>(1))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(
                "PRAGMA journal_mode=WAL; CREATE TABLE t(a); INSERT INTO t VALUES (1);",
            )
            .unwrap();
            // Keep the WAL alive by leaving a connection open while we read.
            let db = open(&p).unwrap();
            let n: i64 = db
                .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 1);
            assert!(has_table(&db, "t"));
            assert_eq!(columns(&db, "t"), vec!["a".to_string()]);
            // Writes must fail on the read-only handle.
            if !db.used_copy {
                assert!(db.execute("INSERT INTO t VALUES (2)", []).is_err());
            }
        }
    }
}
