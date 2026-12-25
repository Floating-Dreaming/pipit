//! Bounded read-only access to the single recent-paths key in VS Code `state.vscdb`.

use std::ffi::{c_int, c_void};
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OpenFlags, types::ValueRef};

pub(crate) const MAX_RECENT_VALUE_BYTES: usize = 262_144;
pub(crate) const DB_BUSY_TIMEOUT: Duration = Duration::from_millis(50);
pub(crate) const DB_QUERY_TIMEOUT: Duration = Duration::from_millis(50);

const RECENT_PATHS_METADATA_SQL: &str = "SELECT typeof(value), length(CAST(value AS BLOB)) \
     FROM ItemTable WHERE key = 'history.recentlyOpenedPathsList'";
const RECENT_PATHS_VALUE_SQL: &str =
    "SELECT value FROM ItemTable WHERE key = 'history.recentlyOpenedPathsList'";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DbReadOutcome {
    Valid(String),
    MissingFile,
    MissingKey,
    TooLarge,
    InvalidValue,
    Locked,
    TimedOut,
    BudgetExhausted,
    Corrupt,
}

pub(crate) fn read_recent_paths_value(path: &Path, scan_deadline: Instant) -> DbReadOutcome {
    if Instant::now() >= scan_deadline {
        return DbReadOutcome::BudgetExhausted;
    }
    let connection = match open_read_only(path) {
        Ok(connection) => connection,
        Err(error) => return classify_error(&error, scan_deadline),
    };
    let query_deadline = (Instant::now() + DB_QUERY_TIMEOUT).min(scan_deadline);
    let _progress = ProgressGuard::install(&connection, query_deadline);

    let metadata = {
        let mut statement = match connection.prepare(RECENT_PATHS_METADATA_SQL) {
            Ok(statement) => statement,
            Err(error) => return classify_error(&error, scan_deadline),
        };
        let mut rows = match statement.query([]) {
            Ok(rows) => rows,
            Err(error) => return classify_error(&error, scan_deadline),
        };
        match rows.next() {
            Ok(Some(row)) => {
                let kind = match row.get_ref(0) {
                    Ok(ValueRef::Text(bytes)) => std::str::from_utf8(bytes).ok().map(str::to_owned),
                    _ => None,
                };
                let length = match row.get_ref(1) {
                    Ok(ValueRef::Integer(length)) => Some(length),
                    _ => None,
                };
                match (kind, length) {
                    (Some(kind), Some(length)) => Some((kind, length)),
                    _ => return DbReadOutcome::InvalidValue,
                }
            }
            Ok(None) => return DbReadOutcome::MissingKey,
            Err(error) => return classify_error(&error, scan_deadline),
        }
    };

    let Some((kind, length)) = metadata else {
        return DbReadOutcome::InvalidValue;
    };
    if kind != "text" && kind != "blob" {
        return DbReadOutcome::InvalidValue;
    }
    let Ok(length) = usize::try_from(length) else {
        return DbReadOutcome::InvalidValue;
    };
    if length > MAX_RECENT_VALUE_BYTES {
        return DbReadOutcome::TooLarge;
    }
    if Instant::now() >= query_deadline {
        return if Instant::now() >= scan_deadline {
            DbReadOutcome::BudgetExhausted
        } else {
            DbReadOutcome::TimedOut
        };
    }

    let mut statement = match connection.prepare(RECENT_PATHS_VALUE_SQL) {
        Ok(statement) => statement,
        Err(error) => return classify_error(&error, scan_deadline),
    };
    let mut rows = match statement.query([]) {
        Ok(rows) => rows,
        Err(error) => return classify_error(&error, scan_deadline),
    };
    match rows.next() {
        Ok(Some(row)) => match row.get_ref(0) {
            Ok(ValueRef::Text(bytes) | ValueRef::Blob(bytes)) => {
                if bytes.len() > MAX_RECENT_VALUE_BYTES {
                    return DbReadOutcome::TooLarge;
                }
                match String::from_utf8(bytes.to_vec()) {
                    Ok(value) => DbReadOutcome::Valid(value),
                    Err(_) => DbReadOutcome::InvalidValue,
                }
            }
            Ok(_) => DbReadOutcome::InvalidValue,
            Err(error) => classify_error(&error, scan_deadline),
        },
        Ok(None) => DbReadOutcome::MissingKey,
        Err(error) => classify_error(&error, scan_deadline),
    }
}

type ProgressCallback = unsafe extern "C" fn(*mut c_void) -> c_int;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(1);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "pipit-ide-vscdb-{label}-{}-{}",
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

    fn create_table_connection(path: &Path) -> Connection {
        let connection = Connection::open(path).expect("create db");
        connection
            .execute_batch(
                "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
            )
            .expect("create table");
        connection
    }

    fn write_value(connection: &Connection, value: &str) {
        connection
            .execute(
                "INSERT OR REPLACE INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', ?1)",
                rusqlite::params![value],
            )
            .expect("write recent paths");
    }

    fn later() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    #[test]
    fn reads_text_and_blob_and_rejects_invalid_values() {
        let dir = TempDir::new("values");
        let path = dir.path().join("state.vscdb");
        let connection = create_table_connection(&path);
        let value = r#"{"entries":[{"folderUri":"file:///Users/alice/Project"}]}"#;
        write_value(&connection, value);
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::Valid(value.to_owned())
        );

        connection
            .execute(
                "INSERT OR REPLACE INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', ?1)",
                rusqlite::params![value.as_bytes()],
            )
            .unwrap();
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::Valid(value.to_owned())
        );

        connection
            .execute(
                "INSERT OR REPLACE INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', NULL)",
                [],
            )
            .unwrap();
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::InvalidValue
        );

        connection
            .execute(
                "INSERT OR REPLACE INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', 42)",
                [],
            )
            .unwrap();
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::InvalidValue
        );

        connection
            .execute(
                "INSERT OR REPLACE INTO ItemTable (key, value) VALUES ('history.recentlyOpenedPathsList', ?1)",
                rusqlite::params![vec![0xff_u8, 0xfe]],
            )
            .unwrap();
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::InvalidValue
        );

        let base = r#"{"entries":[]}"#;
        let exact = format!("{base}{}", " ".repeat(MAX_RECENT_VALUE_BYTES - base.len()));
        assert_eq!(exact.len(), MAX_RECENT_VALUE_BYTES);
        write_value(&connection, &exact);
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::Valid(exact.clone())
        );

        let too_large = format!("{exact} ");
        write_value(&connection, &too_large);
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::TooLarge
        );

        connection
            .execute(
                "DELETE FROM ItemTable WHERE key = 'history.recentlyOpenedPathsList'",
                [],
            )
            .unwrap();
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::MissingKey
        );
    }

    #[test]
    fn reports_missing_corrupt_truncated_and_schema_failures_without_leaking() {
        let dir = TempDir::new("corrupt");
        assert_eq!(
            read_recent_paths_value(&dir.path().join("missing.vscdb"), later()),
            DbReadOutcome::MissingFile
        );

        let corrupt = dir.path().join("corrupt.vscdb");
        fs::write(&corrupt, b"not a sqlite database").unwrap();
        assert_eq!(
            read_recent_paths_value(&corrupt, later()),
            DbReadOutcome::Corrupt
        );

        let valid = dir.path().join("valid.vscdb");
        let connection = create_table_connection(&valid);
        write_value(&connection, r#"{"entries":[]}"#);
        drop(connection);
        let bytes = fs::read(&valid).unwrap();
        let truncated = dir.path().join("truncated.vscdb");
        fs::write(&truncated, &bytes[..bytes.len().min(96)]).unwrap();
        assert_eq!(
            read_recent_paths_value(&truncated, later()),
            DbReadOutcome::Corrupt
        );

        let no_table = dir.path().join("no-table.vscdb");
        let connection = Connection::open(&no_table).unwrap();
        connection
            .execute_batch("CREATE TABLE OtherTable (key TEXT, value BLOB);")
            .unwrap();
        drop(connection);
        assert_eq!(
            read_recent_paths_value(&no_table, later()),
            DbReadOutcome::Corrupt
        );

        let no_column = dir.path().join("no-column.vscdb");
        let connection = Connection::open(&no_column).unwrap();
        connection
            .execute_batch("CREATE TABLE ItemTable (key TEXT);")
            .unwrap();
        drop(connection);
        assert_eq!(
            read_recent_paths_value(&no_column, later()),
            DbReadOutcome::Corrupt
        );
    }

    #[test]
    fn read_only_connection_is_query_only_and_blocks_writes() {
        let dir = TempDir::new("read-only");
        let path = dir.path().join("state.vscdb");
        let connection = create_table_connection(&path);
        write_value(&connection, r#"{"entries":[]}"#);
        drop(connection);
        let before = fs::read(&path).unwrap();

        let reader = open_read_only(&path).expect("open read-only");
        let query_only: i64 = reader
            .query_row("PRAGMA query_only", [], |row| row.get(0))
            .unwrap();
        assert_eq!(query_only, 1);
        let write_error = reader
            .execute(
                "INSERT INTO ItemTable (key, value) VALUES ('other', 'x')",
                [],
            )
            .unwrap_err();
        assert!(matches!(write_error, rusqlite::Error::SqliteFailure(_, _)));
        drop(reader);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::Valid(r#"{"entries":[]}"#.to_owned())
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn wal_committed_rows_are_visible_without_checkpoint_or_byte_changes() {
        let dir = TempDir::new("wal");
        let path = dir.path().join("state.vscdb");
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; \
                 CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
            )
            .unwrap();
        let value = format!(
            r#"{{"entries":[{{"folderUri":"file:///Users/alice/Wal%20Project"}}]}}{}"#,
            " ".repeat(1024)
        );
        write_value(&writer, &value);
        let wal_path = dir.path().join("state.vscdb-wal");
        assert!(wal_path.exists());
        let main_before = fs::read(&path).unwrap();
        let wal_before = fs::read(&wal_path).unwrap();
        assert!(!wal_before.is_empty());
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::Valid(value)
        );
        assert_eq!(fs::read(&path).unwrap(), main_before);
        assert_eq!(fs::read(&wal_path).unwrap(), wal_before);
        drop(writer);
    }

    #[test]
    fn locks_time_out_at_busy_timeout_and_queries_interrupt_at_deadline() {
        let dir = TempDir::new("locks");
        let path = dir.path().join("locked.vscdb");
        let writer = create_table_connection(&path);
        write_value(&writer, r#"{"entries":[]}"#);
        writer.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let started = Instant::now();
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::Locked
        );
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(35), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        writer.execute_batch("ROLLBACK;").unwrap();
        assert_eq!(
            read_recent_paths_value(&path, later()),
            DbReadOutcome::Valid(r#"{"entries":[]}"#.to_owned())
        );

        let slow_path = dir.path().join("slow.vscdb");
        let slow = Connection::open(&slow_path).unwrap();
        slow.execute_batch(
            "CREATE VIEW ItemTable AS \
             WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 1000000000) \
             SELECT CASE WHEN x = 1000000000 THEN 'history.recentlyOpenedPathsList' ELSE 'other' END AS key, \
                    x AS value FROM cnt;",
        )
        .unwrap();
        drop(slow);
        let started = Instant::now();
        assert_eq!(
            read_recent_paths_value(&slow_path, later()),
            DbReadOutcome::TimedOut
        );
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(35), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        assert_eq!(
            read_recent_paths_value(&slow_path, Instant::now()),
            DbReadOutcome::BudgetExhausted
        );
        let started = Instant::now();
        assert_eq!(
            read_recent_paths_value(&slow_path, Instant::now() + Duration::from_millis(25)),
            DbReadOutcome::BudgetExhausted
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}

unsafe extern "C" {
    fn sqlite3_progress_handler(
        db: *mut c_void,
        instructions: c_int,
        callback: Option<ProgressCallback>,
        argument: *mut c_void,
    );
}

struct ProgressDeadline {
    deadline: Instant,
}

pub(crate) struct ProgressGuard {
    db: *mut c_void,
    argument: *mut ProgressDeadline,
}

impl ProgressGuard {
    pub(crate) fn install(connection: &Connection, deadline: Instant) -> Self {
        let argument = Box::into_raw(Box::new(ProgressDeadline { deadline }));
        let db = unsafe { connection.handle().cast::<c_void>() };
        unsafe {
            sqlite3_progress_handler(db, 1000, Some(progress_callback), argument.cast());
        }
        Self { db, argument }
    }
}

impl Drop for ProgressGuard {
    fn drop(&mut self) {
        unsafe {
            sqlite3_progress_handler(self.db, 0, None, std::ptr::null_mut());
            drop(Box::from_raw(self.argument));
        }
    }
}

unsafe extern "C" fn progress_callback(argument: *mut c_void) -> c_int {
    if argument.is_null() {
        return 0;
    }
    let deadline = unsafe { &*argument.cast::<ProgressDeadline>() };
    c_int::from(Instant::now() >= deadline.deadline)
}

pub(crate) fn open_read_only(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(DB_BUSY_TIMEOUT)?;
    connection.execute_batch("PRAGMA query_only = ON;")?;
    Ok(connection)
}

fn classify_error(error: &rusqlite::Error, scan_deadline: Instant) -> DbReadOutcome {
    match error {
        rusqlite::Error::SqliteFailure(code, _) => match code.code {
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => DbReadOutcome::Locked,
            ErrorCode::OperationInterrupted => {
                if Instant::now() >= scan_deadline {
                    DbReadOutcome::BudgetExhausted
                } else {
                    DbReadOutcome::TimedOut
                }
            }
            ErrorCode::CannotOpen => DbReadOutcome::MissingFile,
            _ => DbReadOutcome::Corrupt,
        },
        _ => DbReadOutcome::Corrupt,
    }
}
