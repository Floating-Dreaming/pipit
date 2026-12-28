//! Bounded local crash log writer (std-only).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// Active crash log file inside the logs directory.
pub const CRASH_LOG_FILE: &str = "crash.log";
/// Rotated crash log file inside the logs directory.
pub const CRASH_ROTATED_FILE: &str = "crash.1.log";
/// One-line startup record; overwritten on every launch.
pub const LAST_RUN_FILE: &str = "last-run.txt";
/// Upper bound for each crash log file, in bytes.
pub const MAX_CRASH_LOG_BYTES: u64 = 256 * 1024;

/// Formats one crash entry for `crash.log`.
pub fn format_entry(
    meta: &str,
    message: &str,
    location: &str,
    thread: &str,
    backtrace: Option<&str>,
) -> String {
    let mut entry = String::new();
    entry.push_str("--- pipit crash ---\n");
    entry.push_str(meta.trim_end());
    entry.push('\n');
    entry.push_str("thread: ");
    entry.push_str(thread);
    entry.push('\n');
    entry.push_str("panicked at ");
    entry.push_str(location);
    entry.push_str(": ");
    entry.push_str(message.trim_end());
    entry.push('\n');
    if let Some(backtrace) = backtrace {
        let backtrace = backtrace.trim_end();
        if !backtrace.is_empty() {
            entry.push_str("backtrace:\n");
            entry.push_str(backtrace);
            entry.push('\n');
        }
    }
    entry
}

/// Formats the single `last-run.txt` line written at startup.
pub fn format_last_run(version: &str, os: &str, arch: &str, unix_seconds: u64) -> String {
    format!("pipit {version} {os}/{arch} started_at_unix={unix_seconds}\n")
}

/// Appends `text` to `crash.log` in `dir`. When the active file would exceed
/// [`MAX_CRASH_LOG_BYTES`], it is rotated to `crash.1.log` (replacing the
/// previous rotated file) first. Every I/O failure is ignored: crash logging
/// must never panic or abort.
pub fn append_crash(dir: &Path, text: &str) {
    let _ = fs::create_dir_all(dir);
    let bounded = truncate_to_bound(text);
    let active = dir.join(CRASH_LOG_FILE);
    let rotated = dir.join(CRASH_ROTATED_FILE);
    let active_len = fs::metadata(&active).map(|meta| meta.len()).unwrap_or(0);
    if active_len > 0 && active_len.saturating_add(bounded.len() as u64) > MAX_CRASH_LOG_BYTES {
        let _ = fs::remove_file(&rotated);
        let _ = fs::rename(&active, &rotated);
    }
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&active) else {
        return;
    };
    if file.write_all(bounded.as_bytes()).is_ok() {
        let _ = file.sync_all();
    }
}

/// Overwrites `last-run.txt` in `dir`. I/O failures are ignored.
pub fn write_last_run(dir: &Path, line: &str) {
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(dir.join(LAST_RUN_FILE), line.as_bytes());
}

fn truncate_to_bound(text: &str) -> &str {
    let limit = MAX_CRASH_LOG_BYTES as usize;
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::{
        CRASH_LOG_FILE, CRASH_ROTATED_FILE, LAST_RUN_FILE, MAX_CRASH_LOG_BYTES, append_crash,
        format_entry, format_last_run, write_last_run,
    };
    use std::fs;
    use std::path::PathBuf;

    fn unique_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("pipit-logs-test-{tag}-{}", std::process::id()))
    }

    #[test]
    fn format_entry_carries_meta_thread_location_message_and_backtrace() {
        let entry = format_entry(
            "time_unix=1 pipit 0.12.0 windows/x86_64 pid=7",
            "boom",
            "src\\main.rs:1:2",
            "main",
            Some("0: backtrace::capture"),
        );
        assert!(entry.contains("time_unix=1 pipit 0.12.0 windows/x86_64 pid=7"));
        assert!(entry.contains("thread: main"));
        assert!(entry.contains("panicked at src\\main.rs:1:2: boom"));
        assert!(entry.contains("backtrace:\n0: backtrace::capture"));
        let without = format_entry("meta", "msg", "loc", "main", None);
        assert!(!without.contains("backtrace:"));
        assert!(format_last_run("0.12.0", "windows", "x86_64", 5).contains("0.12.0"));
    }

    #[test]
    fn append_crash_rotates_at_the_bound_and_keeps_at_most_two_files() {
        let dir = unique_dir("rotate");
        let _ = fs::remove_dir_all(&dir);
        let payload = "x".repeat(100_000);
        for _ in 0..4 {
            append_crash(&dir, &payload);
        }
        let files = fs::read_dir(&dir)
            .expect("logs dir")
            .filter_map(|entry| entry.ok())
            .count();
        assert_eq!(files, 2);
        let active = fs::metadata(dir.join(CRASH_LOG_FILE)).expect("active log");
        let rotated = fs::metadata(dir.join(CRASH_ROTATED_FILE)).expect("rotated log");
        assert!(active.len() <= MAX_CRASH_LOG_BYTES);
        assert!(rotated.len() <= MAX_CRASH_LOG_BYTES);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_crash_truncates_oversized_entry_and_ignores_unwritable_dirs() {
        let dir = unique_dir("oversize");
        let _ = fs::remove_dir_all(&dir);
        let huge = "y".repeat(MAX_CRASH_LOG_BYTES as usize * 2);
        append_crash(&dir, &huge);
        let active = fs::metadata(dir.join(CRASH_LOG_FILE)).expect("active log");
        assert_eq!(active.len(), MAX_CRASH_LOG_BYTES);
        let _ = fs::remove_dir_all(&dir);

        let blocker = unique_dir("blocker");
        let _ = fs::remove_dir_all(&blocker);
        fs::write(&blocker, b"not a directory").unwrap();
        append_crash(&blocker.join("logs"), "boom");
        write_last_run(&blocker.join("logs"), "line\n");
        let _ = fs::remove_file(&blocker);
    }

    #[test]
    fn write_last_run_overwrites_the_previous_line() {
        let dir = unique_dir("lastrun");
        let _ = fs::remove_dir_all(&dir);
        write_last_run(&dir, "first\n");
        write_last_run(&dir, "second\n");
        let text = fs::read_to_string(dir.join(LAST_RUN_FILE)).expect("last run");
        assert_eq!(text, "second\n");
        let _ = fs::remove_dir_all(&dir);
    }
}
