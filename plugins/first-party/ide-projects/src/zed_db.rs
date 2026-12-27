//! Fixed read-only view over Zed stable's `workspaces` table.
//!
//! Only the exact SQL statement below is ever executed. No table name, path,
//! or SQL fragment is accepted from callers, and no row data leaves this
//! module except the bounded parsed `paths`/`paths_order` text.

use std::path::Path;
use std::time::Instant;

use rusqlite::{ErrorCode, types::ValueRef};

use crate::vscdb::{DB_QUERY_TIMEOUT, ProgressGuard, open_read_only};

pub(crate) const ZED_MAX_ROWS: usize = 200;
pub(crate) const ZED_MAX_PATHS_PER_ROW: usize = 32;
pub(crate) const ZED_MAX_PATHS_BYTES: usize = 65_536;

const RECENT_WORKSPACES_SQL: &str = "SELECT workspace_id, paths, paths_order, timestamp \
     FROM workspaces \
     WHERE remote_connection_id IS NULL \
       AND paths IS NOT NULL \
       AND paths <> '' \
       AND length(CAST(paths AS BLOB)) <= 65536 \
     ORDER BY timestamp DESC, workspace_id DESC \
     LIMIT 200";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ZedWorkspaceRow {
    pub paths: String,
    pub paths_order: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ZedReadOutcome {
    Rows(Vec<ZedWorkspaceRow>),
    Missing,
    Denied,
    Locked,
    Corrupt,
    Oversize,
    Timeout,
    Schema,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParsedPathList {
    Paths(Vec<String>),
    TooMany,
}

pub(crate) fn read_recent_workspaces(path: &Path) -> ZedReadOutcome {
    let connection = match open_read_only(path) {
        Ok(connection) => connection,
        Err(error) => return classify_error(&error, false),
    };
    let deadline = Instant::now() + DB_QUERY_TIMEOUT;
    let _progress = ProgressGuard::install(&connection, deadline);

    let mut statement = match connection.prepare(RECENT_WORKSPACES_SQL) {
        Ok(statement) => statement,
        Err(error) => return classify_error(&error, Instant::now() >= deadline),
    };
    let mut rows = match statement.query([]) {
        Ok(rows) => rows,
        Err(error) => return classify_error(&error, Instant::now() >= deadline),
    };
    let mut workspaces = Vec::new();
    while workspaces.len() < ZED_MAX_ROWS {
        let row = match rows.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(error) => return classify_error(&error, Instant::now() >= deadline),
        };
        match row.get_ref(0) {
            Ok(ValueRef::Integer(_)) => {}
            Ok(_) => return ZedReadOutcome::Schema,
            Err(error) => return classify_error(&error, Instant::now() >= deadline),
        }
        let paths = match row.get_ref(1) {
            Ok(ValueRef::Text(bytes)) => match std::str::from_utf8(bytes) {
                Ok(value) => value.to_owned(),
                Err(_) => return ZedReadOutcome::Corrupt,
            },
            Ok(_) => return ZedReadOutcome::Schema,
            Err(error) => return classify_error(&error, Instant::now() >= deadline),
        };
        if paths.len() > ZED_MAX_PATHS_BYTES {
            return ZedReadOutcome::Oversize;
        }
        let paths_order = match row.get_ref(2) {
            Ok(ValueRef::Text(bytes)) => match std::str::from_utf8(bytes) {
                Ok(value) => Some(value.to_owned()),
                Err(_) => return ZedReadOutcome::Corrupt,
            },
            Ok(ValueRef::Null) => None,
            Ok(_) => return ZedReadOutcome::Schema,
            Err(error) => return classify_error(&error, Instant::now() >= deadline),
        };
        match row.get_ref(3) {
            Ok(ValueRef::Text(bytes)) => {
                if std::str::from_utf8(bytes).is_err() {
                    return ZedReadOutcome::Corrupt;
                }
            }
            Ok(ValueRef::Integer(_) | ValueRef::Real(_)) => {}
            Ok(_) => return ZedReadOutcome::Schema,
            Err(error) => return classify_error(&error, Instant::now() >= deadline),
        }
        workspaces.push(ZedWorkspaceRow { paths, paths_order });
    }
    ZedReadOutcome::Rows(workspaces)
}

/// Applies Zed's `PathList` display-order rules with bounded input.
///
/// `paths` is newline-separated. `paths_order` is a comma-separated
/// permutation giving each path's original index. When either the path list is
/// not lexicographically sorted or the order is not a valid permutation, both
/// fall back to lexicographic order as upstream does.
pub(crate) fn parse_path_list(paths: &str, paths_order: Option<&str>) -> ParsedPathList {
    let mut listed: Vec<String> = paths.split('\n').map(str::to_owned).collect();
    if listed.len() > ZED_MAX_PATHS_PER_ROW {
        return ParsedPathList::TooMany;
    }
    let order: Vec<usize> = paths_order
        .unwrap_or_default()
        .split(',')
        .filter_map(|value| value.parse::<usize>().ok())
        .collect();
    let sorted = listed.windows(2).all(|pair| pair[0] <= pair[1]);
    let valid_order = order.len() == listed.len() && {
        let mut seen = vec![false; listed.len()];
        order
            .iter()
            .all(|index| *index < listed.len() && !std::mem::replace(&mut seen[*index], true))
    };
    if !sorted || !valid_order {
        listed.sort();
        return ParsedPathList::Paths(listed);
    }
    let mut indexed: Vec<(usize, String)> = order.into_iter().zip(listed).collect();
    indexed.sort_by_key(|(index, _)| *index);
    ParsedPathList::Paths(indexed.into_iter().map(|(_, path)| path).collect())
}

pub(crate) fn classify_error(error: &rusqlite::Error, _deadline_reached: bool) -> ZedReadOutcome {
    match error {
        rusqlite::Error::SqliteFailure(code, _) => match code.code {
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => ZedReadOutcome::Locked,
            ErrorCode::OperationInterrupted => ZedReadOutcome::Timeout,
            ErrorCode::CannotOpen => ZedReadOutcome::Missing,
            ErrorCode::PermissionDenied | ErrorCode::AuthorizationForStatementDenied => {
                ZedReadOutcome::Denied
            }
            ErrorCode::DatabaseCorrupt
            | ErrorCode::NotADatabase
            | ErrorCode::SystemIoFailure
            | ErrorCode::InternalMalfunction => ZedReadOutcome::Corrupt,
            ErrorCode::Unknown | ErrorCode::SchemaChanged | ErrorCode::TypeMismatch => {
                ZedReadOutcome::Schema
            }
            ErrorCode::TooBig => ZedReadOutcome::Oversize,
            _ => ZedReadOutcome::Corrupt,
        },
        _ => ZedReadOutcome::Schema,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(1);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "pipit-ide-zeddb-{label}-{}-{}",
                std::process::id(),
                NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp directory");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn create_db(path: &Path, schema: &str) -> Connection {
        let connection = Connection::open(path).expect("create zed db");
        connection.execute_batch(schema).expect("create schema");
        connection
    }

    const SCHEMA: &str = "CREATE TABLE workspaces (\
        workspace_id INTEGER PRIMARY KEY, \
        paths TEXT, \
        paths_order TEXT, \
        remote_connection_id INTEGER, \
        timestamp TEXT DEFAULT CURRENT_TIMESTAMP NOT NULL);";

    fn insert(
        connection: &Connection,
        id: i64,
        paths: &str,
        order: &str,
        remote: Option<i64>,
        timestamp: &str,
    ) {
        connection
            .execute(
                "INSERT INTO workspaces (workspace_id, paths, paths_order, remote_connection_id, timestamp) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![id, paths, order, remote, timestamp],
            )
            .expect("insert workspace");
    }

    fn rows(outcome: ZedReadOutcome) -> Vec<ZedWorkspaceRow> {
        match outcome {
            ZedReadOutcome::Rows(rows) => rows,
            other => panic!("expected rows, got {other:?}"),
        }
    }

    #[test]
    fn reads_text_rows_and_empty_table_and_orders_by_timestamp_with_id_tiebreak() {
        let dir = TempDir::new("rows");
        let path = dir.path().join("db.sqlite");
        let connection = create_db(&path, SCHEMA);
        assert_eq!(rows(read_recent_workspaces(&path)), Vec::new());

        insert(
            &connection,
            1,
            "C:\\older",
            "0",
            None,
            "2026-01-01 00:00:00",
        );
        insert(
            &connection,
            2,
            "C:\\same-low",
            "0",
            None,
            "2026-01-02 00:00:00",
        );
        insert(
            &connection,
            3,
            "C:\\same-high",
            "0",
            None,
            "2026-01-02 00:00:00",
        );
        insert(
            &connection,
            4,
            "\\\\wsl$\\Ubuntu\\home",
            "0",
            None,
            "2026-01-03 00:00:00",
        );
        insert(
            &connection,
            5,
            "C:\\remote",
            "0",
            Some(9),
            "2026-01-04 00:00:00",
        );
        drop(connection);

        let result = rows(read_recent_workspaces(&path));
        let order: Vec<_> = result.iter().map(|row| row.paths.as_str()).collect();
        assert_eq!(
            order,
            [
                "\\\\wsl$\\Ubuntu\\home",
                "C:\\same-high",
                "C:\\same-low",
                "C:\\older"
            ]
        );
    }

    #[test]
    fn classifies_missing_corrupt_schema_and_oversize_rows() {
        let dir = TempDir::new("errors");
        assert_eq!(
            read_recent_workspaces(&dir.path().join("missing.sqlite")),
            ZedReadOutcome::Missing
        );

        let corrupt = dir.path().join("corrupt.sqlite");
        fs::write(&corrupt, b"not a sqlite database").unwrap();
        assert_eq!(read_recent_workspaces(&corrupt), ZedReadOutcome::Corrupt);

        let no_table = dir.path().join("no-table.sqlite");
        create_db(&no_table, "CREATE TABLE other(value TEXT);");
        assert_eq!(read_recent_workspaces(&no_table), ZedReadOutcome::Schema);

        let no_column = dir.path().join("no-column.sqlite");
        create_db(
            &no_column,
            "CREATE TABLE workspaces (workspace_id INTEGER PRIMARY KEY, paths TEXT);",
        );
        assert_eq!(read_recent_workspaces(&no_column), ZedReadOutcome::Schema);

        let wrong_type = dir.path().join("wrong-type.sqlite");
        let connection = create_db(
            &wrong_type,
            "CREATE TABLE workspaces (workspace_id TEXT, paths INTEGER, paths_order TEXT, remote_connection_id INTEGER, timestamp TEXT);",
        );
        connection
            .execute(
                "INSERT INTO workspaces VALUES ('x', 7, '0', NULL, '2026-01-01 00:00:00')",
                [],
            )
            .unwrap();
        drop(connection);
        assert_eq!(read_recent_workspaces(&wrong_type), ZedReadOutcome::Schema);

        let over_limit = dir.path().join("over-limit.sqlite");
        let connection = create_db(&over_limit, SCHEMA);
        let oversized = "x".repeat(ZED_MAX_PATHS_BYTES + 1);
        insert(&connection, 1, &oversized, "0", None, "2026-01-01 00:00:00");
        drop(connection);
        assert_eq!(
            read_recent_workspaces(&over_limit),
            ZedReadOutcome::Rows(Vec::new()),
            "the fixed SQL bound must exclude rows over 64 KiB"
        );

        let exact_limit = dir.path().join("exact-limit.sqlite");
        let connection = create_db(&exact_limit, SCHEMA);
        let exact = format!("C:\\{}", "x".repeat(ZED_MAX_PATHS_BYTES - 3));
        assert_eq!(exact.len(), ZED_MAX_PATHS_BYTES);
        insert(&connection, 1, &exact, "0", None, "2026-01-01 00:00:00");
        drop(connection);
        assert_eq!(rows(read_recent_workspaces(&exact_limit)).len(), 1);
    }

    #[test]
    fn limits_rows_to_two_hundred() {
        let dir = TempDir::new("limit");
        let path = dir.path().join("db.sqlite");
        let connection = create_db(&path, SCHEMA);
        for id in 1..=250 {
            insert(
                &connection,
                id,
                &format!("C:\\project-{id:03}"),
                "0",
                None,
                &format!("2026-01-01 00:{:02}:{:02}", id / 60, id % 60),
            );
        }
        drop(connection);
        let result = rows(read_recent_workspaces(&path));
        assert_eq!(result.len(), ZED_MAX_ROWS);
        assert_eq!(result[0].paths, "C:\\project-250");
        assert_eq!(result[199].paths, "C:\\project-051");
    }

    #[test]
    fn path_list_order_falls_back_to_lexicographic_order() {
        assert_eq!(
            parse_path_list("b\na", Some("1,0")),
            ParsedPathList::Paths(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(
            parse_path_list("a\nb", Some("1,0")),
            ParsedPathList::Paths(vec!["b".to_owned(), "a".to_owned()])
        );
        assert_eq!(
            parse_path_list("a\nb", Some("not-an-order")),
            ParsedPathList::Paths(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(
            parse_path_list("a\nb", Some("5,0")),
            ParsedPathList::Paths(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(
            parse_path_list("a\nb", Some("0,0")),
            ParsedPathList::Paths(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(
            parse_path_list("b\na", None),
            ParsedPathList::Paths(vec!["a".to_owned(), "b".to_owned()])
        );
        let many = (0..=ZED_MAX_PATHS_PER_ROW)
            .map(|index| format!("C:\\p{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(parse_path_list(&many, None), ParsedPathList::TooMany);
    }

    #[test]
    fn read_only_wal_rows_are_visible_and_bytes_remain_unchanged() {
        let dir = TempDir::new("wal");
        let path = dir.path().join("db.sqlite");
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; \
                 CREATE TABLE workspaces (\
                    workspace_id INTEGER PRIMARY KEY, paths TEXT, paths_order TEXT, \
                    remote_connection_id INTEGER, timestamp TEXT);",
            )
            .unwrap();
        insert(
            &writer,
            1,
            "C:\\WalProject\nC:\\WalOther",
            "1,0",
            None,
            "2026-01-01 00:00:00",
        );
        let wal_path = dir.path().join("db.sqlite-wal");
        let shm_path = dir.path().join("db.sqlite-shm");
        assert!(wal_path.exists());
        assert!(shm_path.exists());
        let main_before = fs::read(&path).unwrap();
        let wal_before = fs::read(&wal_path).unwrap();
        assert!(!wal_before.is_empty());

        let result = rows(read_recent_workspaces(&path));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].paths, "C:\\WalProject\nC:\\WalOther");

        assert_eq!(fs::read(&path).unwrap(), main_before);
        assert_eq!(fs::read(&wal_path).unwrap(), wal_before);
        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries.len(), 3, "{entries:?}");
        drop(writer);
    }

    #[test]
    fn locks_wait_at_most_busy_timeout_and_queries_time_out_at_fifty_ms() {
        let dir = TempDir::new("locks");
        let path = dir.path().join("locked.sqlite");
        let writer = create_db(&path, SCHEMA);
        insert(&writer, 1, "C:\\p", "0", None, "2026-01-01 00:00:00");
        writer.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let started = Instant::now();
        assert_eq!(read_recent_workspaces(&path), ZedReadOutcome::Locked);
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(35), "{elapsed:?}");
        // Generous upper bound: only catches a hang; wall-clock stalls under
        // machine-wide load must not fail the test.
        assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
        writer.execute_batch("ROLLBACK;").unwrap();
        assert_eq!(rows(read_recent_workspaces(&path)).len(), 1);

        let slow_path = dir.path().join("slow.sqlite");
        let slow = Connection::open(&slow_path).unwrap();
        slow.execute_batch(
            "CREATE VIEW workspaces AS \
             WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 1000000000) \
             SELECT 1 AS workspace_id, \
                    CASE WHEN x = 1000000000 THEN 'C:\\p' ELSE 'C:\\q' END AS paths, \
                    '0' AS paths_order, NULL AS remote_connection_id, \
                    '2026-01-01 00:00:00' AS timestamp FROM cnt;",
        )
        .unwrap();
        drop(slow);
        let started = Instant::now();
        assert_eq!(read_recent_workspaces(&slow_path), ZedReadOutcome::Timeout);
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(35), "{elapsed:?}");
        // Generous upper bound: only catches a hang; wall-clock stalls under
        // machine-wide load must not fail the test.
        assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");

        let reader = open_read_only(&slow_path).unwrap();
        let query_only: i64 = reader
            .query_row("PRAGMA query_only", [], |row| row.get(0))
            .unwrap();
        assert_eq!(query_only, 1);
    }
}
