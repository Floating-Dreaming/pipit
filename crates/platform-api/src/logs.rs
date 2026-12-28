//! Bounded local crash and runtime-event log writer (std-only).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Active crash log file inside the logs directory.
pub const CRASH_LOG_FILE: &str = "crash.log";
/// Rotated crash log file inside the logs directory.
pub const CRASH_ROTATED_FILE: &str = "crash.1.log";
/// Active runtime-event log file inside the logs directory.
pub const EVENT_LOG_FILE: &str = "events.log";
/// Rotated runtime-event log file inside the logs directory.
pub const EVENT_ROTATED_FILE: &str = "events.1.log";
/// One-line startup record; overwritten on every launch.
pub const LAST_RUN_FILE: &str = "last-run.txt";
/// Upper bound for each crash log file, in bytes.
pub const MAX_CRASH_LOG_BYTES: u64 = 256 * 1024;
/// Upper bound for each event log file, in bytes.
pub const MAX_EVENT_LOG_BYTES: u64 = 200 * 1024;
/// Upper bound for one sanitized event field, in bytes.
pub const MAX_EVENT_FIELD_BYTES: usize = 200;
/// Files read by [`export`], in order. Nothing outside this list is read.
pub const EXPORT_FILES: [&str; 5] = [
    CRASH_LOG_FILE,
    CRASH_ROTATED_FILE,
    EVENT_LOG_FILE,
    EVENT_ROTATED_FILE,
    LAST_RUN_FILE,
];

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

/// Formats one runtime-event line: `time_unix=<n> <kind> <detail>`.
///
/// Both fields are sanitized (control characters become spaces) and bounded to
/// [`MAX_EVENT_FIELD_BYTES`]; the line always ends with a newline.
pub fn format_event(unix_seconds: u64, kind: &str, detail: &str) -> String {
    let kind = sanitize_event_field(kind);
    let detail = sanitize_event_field(detail);
    let mut line = format!("time_unix={unix_seconds} {kind}");
    if !detail.is_empty() {
        line.push(' ');
        line.push_str(&detail);
    }
    line.push('\n');
    line
}

/// Appends `text` to `crash.log` in `dir`. When the active file would exceed
/// [`MAX_CRASH_LOG_BYTES`], it is rotated to `crash.1.log` (replacing the
/// previous rotated file) first. Every I/O failure is ignored: crash logging
/// must never panic or abort.
pub fn append_crash(dir: &Path, text: &str) {
    let _ = fs::create_dir_all(dir);
    append_rotating(
        dir,
        CRASH_LOG_FILE,
        CRASH_ROTATED_FILE,
        MAX_CRASH_LOG_BYTES,
        truncate_to_bound(text, MAX_CRASH_LOG_BYTES as usize),
    );
}

/// Appends one sanitized event line to `events.log` in `dir`, rotating to
/// `events.1.log` when the active file would exceed [`MAX_EVENT_LOG_BYTES`].
/// Every I/O failure is ignored; event logging must never panic.
pub fn append_event(dir: &Path, unix_seconds: u64, kind: &str, detail: &str) {
    let _ = fs::create_dir_all(dir);
    let entry = format_event(unix_seconds, kind, detail);
    append_rotating(
        dir,
        EVENT_LOG_FILE,
        EVENT_ROTATED_FILE,
        MAX_EVENT_LOG_BYTES,
        truncate_to_bound(&entry, MAX_EVENT_LOG_BYTES as usize),
    );
}

/// Overwrites `last-run.txt` in `dir`. I/O failures are ignored.
pub fn write_last_run(dir: &Path, line: &str) {
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(dir.join(LAST_RUN_FILE), line.as_bytes());
}

/// Result summary of one `pipit logs export` run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportSummary {
    /// Number of whitelisted files that existed and were included.
    pub files: usize,
    /// Total size of the written export file, in bytes.
    pub bytes: u64,
}

/// Writes the export bundle to `dest`: `header` on the first line, then every
/// existing whitelisted file from [`EXPORT_FILES`] in order, each preceded by
/// `=== <name> (<bytes> bytes) ===`. Files outside the whitelist are never
/// read, and nothing in `dir` is modified or removed.
pub fn export(dir: &Path, dest: &Path, header: &str) -> Result<ExportSummary, String> {
    let mut text = String::new();
    text.push_str(header.trim_end());
    text.push('\n');
    let mut files = 0usize;
    for name in EXPORT_FILES {
        let Ok(bytes) = fs::read(dir.join(name)) else {
            continue;
        };
        text.push_str(&format!("=== {name} ({} bytes) ===\n", bytes.len()));
        text.push_str(&String::from_utf8_lossy(&bytes));
        if !text.ends_with('\n') {
            text.push('\n');
        }
        files += 1;
    }
    if files == 0 {
        text.push_str("=== (no logs) ===\n");
    }
    fs::write(dest, text.as_bytes())
        .map_err(|error| format!("unable to write {}: {error}", dest.display()))?;
    Ok(ExportSummary {
        files,
        bytes: text.len() as u64,
    })
}

/// Resolves where `pipit logs export` writes.
///
/// Without `--out` the file goes to `<cwd>/pipit-logs-<stamp>.txt`. With one,
/// an existing directory (or a value ending in a path separator) receives the
/// default file name inside it, while any other value is used as the file path
/// itself. Missing target directories are reported as errors, never created.
pub fn resolve_export_destination(
    out: Option<&str>,
    cwd: &Path,
    stamp: &str,
) -> Result<PathBuf, String> {
    let file_name = format!("pipit-logs-{stamp}.txt");
    let Some(raw) = out else {
        return Ok(cwd.join(file_name));
    };
    let ends_with_separator = raw.ends_with('/') || raw.ends_with('\\');
    let candidate = PathBuf::from(raw);
    if candidate.is_dir() {
        return Ok(candidate.join(file_name));
    }
    if ends_with_separator {
        return Err(format!("export directory does not exist: {raw}"));
    }
    match candidate.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            if parent.is_dir() {
                Ok(candidate)
            } else {
                Err(format!(
                    "export parent directory does not exist: {}",
                    parent.display()
                ))
            }
        }
        _ => Ok(candidate),
    }
}

/// Formats `unix_seconds` at `offset_minutes` east of UTC as
/// `yyyy-MM-ddTHH:mm:ss±hh:mm`.
pub fn format_timestamp(unix_seconds: u64, offset_minutes: i32) -> String {
    let (year, month, day, hour, minute, second) = local_parts(unix_seconds, offset_minutes);
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let offset = offset_minutes.unsigned_abs();
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{sign}{:02}:{:02}",
        offset / 60,
        offset % 60
    )
}

/// Formats `unix_seconds` at `offset_minutes` east of UTC as `yyyyMMdd-HHmmss`
/// for export file names.
pub fn file_stamp(unix_seconds: u64, offset_minutes: i32) -> String {
    let (year, month, day, hour, minute, second) = local_parts(unix_seconds, offset_minutes);
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

fn append_rotating(dir: &Path, active_name: &str, rotated_name: &str, limit: u64, text: &str) {
    let active = dir.join(active_name);
    let rotated = dir.join(rotated_name);
    let active_len = fs::metadata(&active).map(|meta| meta.len()).unwrap_or(0);
    if active_len > 0 && active_len.saturating_add(text.len() as u64) > limit {
        let _ = fs::remove_file(&rotated);
        let _ = fs::rename(&active, &rotated);
    }
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&active) else {
        return;
    };
    if file.write_all(text.as_bytes()).is_ok() {
        let _ = file.sync_all();
    }
}

fn sanitize_event_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_EVENT_FIELD_BYTES));
    for character in raw.chars() {
        let character = if character.is_control() {
            ' '
        } else {
            character
        };
        if out.len() + character.len_utf8() > MAX_EVENT_FIELD_BYTES {
            break;
        }
        out.push(character);
    }
    out.trim_end().to_owned()
}

fn truncate_to_bound(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Splits a unix timestamp shifted by `offset_minutes` into calendar parts.
fn local_parts(unix_seconds: u64, offset_minutes: i32) -> (i64, u32, u32, u32, u32, u32) {
    let local = unix_seconds as i64 + i64::from(offset_minutes) * 60;
    let days = local.div_euclid(86_400);
    let seconds_of_day = local.rem_euclid(86_400) as u32;
    let (year, month, day) = civil_from_days(days);
    (
        year,
        month,
        day,
        seconds_of_day / 3_600,
        (seconds_of_day / 60) % 60,
        seconds_of_day % 60,
    )
}

/// Days since 1970-01-01 to proleptic Gregorian `(year, month, day)`.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = (if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::{
        CRASH_LOG_FILE, CRASH_ROTATED_FILE, EVENT_LOG_FILE, EVENT_ROTATED_FILE, LAST_RUN_FILE,
        MAX_CRASH_LOG_BYTES, MAX_EVENT_FIELD_BYTES, MAX_EVENT_LOG_BYTES, append_crash,
        append_event, export, file_stamp, format_entry, format_event, format_last_run,
        format_timestamp, resolve_export_destination, write_last_run,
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
        append_event(&blocker.join("logs"), 1, "start", "version=0.0.0");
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

    #[test]
    fn format_event_sanitizes_control_characters_and_bounds_each_field() {
        let line = format_event(5, "start\n", "version=0.12.1\r\nos=windows\tpid=1");
        assert_eq!(line, "time_unix=5 start version=0.12.1  os=windows pid=1\n");
        let long = "z".repeat(MAX_EVENT_FIELD_BYTES * 3);
        let bounded = format_event(7, "hotkey.register_failed", &long);
        assert!(bounded.ends_with('\n'));
        let detail = bounded
            .trim_end()
            .split_once(" hotkey.register_failed ")
            .map(|(_, detail)| detail)
            .unwrap_or("");
        assert_eq!(detail.len(), MAX_EVENT_FIELD_BYTES);
        assert_eq!(
            format_event(9, "exit", "reason=error\n"),
            "time_unix=9 exit reason=error\n"
        );
    }

    #[test]
    fn append_event_rotates_at_the_bound_and_keeps_at_most_two_files() {
        let dir = unique_dir("events");
        let _ = fs::remove_dir_all(&dir);
        let detail = "d".repeat(50_000);
        // Each line is bounded to ~220 bytes (200-byte field cap), so enough
        // lines are needed to cross the 200 KiB per-file bound several times.
        for _ in 0..3_000 {
            append_event(&dir, 1, "start", &detail);
        }
        let names: Vec<String> = fs::read_dir(&dir)
            .expect("logs dir")
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&EVENT_LOG_FILE.to_owned()));
        assert!(names.contains(&EVENT_ROTATED_FILE.to_owned()));
        let active = fs::metadata(dir.join(EVENT_LOG_FILE)).expect("active log");
        let rotated = fs::metadata(dir.join(EVENT_ROTATED_FILE)).expect("rotated log");
        assert!(active.len() <= MAX_EVENT_LOG_BYTES);
        assert!(rotated.len() <= MAX_EVENT_LOG_BYTES);
        let text = fs::read_to_string(dir.join(EVENT_LOG_FILE)).expect("active text");
        assert!(text.starts_with("time_unix=1 start "), "{text:.40}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_reads_only_whitelisted_files_in_order() {
        let dir = unique_dir("export-src");
        let out = unique_dir("export-out");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&out);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("crash.log"), "crash body\n").unwrap();
        fs::write(dir.join("events.1.log"), "old events\n").unwrap();
        fs::write(dir.join(LAST_RUN_FILE), "last run line\n").unwrap();
        fs::write(dir.join("secret.txt"), "never exported\n").unwrap();
        fs::create_dir_all(&out).unwrap();
        let dest = out.join("bundle.txt");

        let summary = export(
            &dir,
            &dest,
            "pipit logs export 0.12.1 2026-12-28T22:00:00+08:00",
        )
        .expect("export");
        assert_eq!(summary.files, 3);
        let text = fs::read_to_string(&dest).expect("export file");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "pipit logs export 0.12.1 2026-12-28T22:00:00+08:00"
        );
        assert_eq!(lines[1], "=== crash.log (11 bytes) ===");
        assert_eq!(lines[2], "crash body");
        assert!(text.contains("=== events.1.log (11 bytes) ==="));
        assert!(text.contains("=== last-run.txt (14 bytes) ==="));
        assert!(!text.contains("secret"));
        assert!(!text.contains("events.log"));
        assert!(dir.join("secret.txt").exists());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn export_without_any_logs_writes_only_the_header_and_marker() {
        let missing = unique_dir("export-missing");
        let _ = fs::remove_dir_all(&missing);
        let out = unique_dir("export-missing-out");
        let _ = fs::remove_dir_all(&out);
        fs::create_dir_all(&out).unwrap();
        let dest = out.join("bundle.txt");
        let summary = export(&missing, &dest, "pipit logs export 0.12.1 T").expect("export");
        assert_eq!(summary.files, 0);
        let text = fs::read_to_string(&dest).expect("export file");
        assert_eq!(text, "pipit logs export 0.12.1 T\n=== (no logs) ===\n");
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn resolve_export_destination_honours_default_dir_and_file_forms() {
        let root = unique_dir("export-dest");
        let _ = fs::remove_dir_all(&root);
        let existing_dir = root.join("existing");
        fs::create_dir_all(&existing_dir).unwrap();
        let stamp = "20261228-220000";

        let cwd = root.join("cwd");
        fs::create_dir_all(&cwd).unwrap();
        assert_eq!(
            resolve_export_destination(None, &cwd, stamp).unwrap(),
            cwd.join("pipit-logs-20261228-220000.txt")
        );
        assert_eq!(
            resolve_export_destination(Some(&existing_dir.to_string_lossy()), &cwd, stamp).unwrap(),
            existing_dir.join("pipit-logs-20261228-220000.txt")
        );
        let with_separator = format!("{}{}", existing_dir.display(), std::path::MAIN_SEPARATOR);
        assert_eq!(
            resolve_export_destination(Some(&with_separator), &cwd, stamp).unwrap(),
            existing_dir.join("pipit-logs-20261228-220000.txt")
        );
        let explicit_file = existing_dir.join("custom.txt");
        assert_eq!(
            resolve_export_destination(Some(&explicit_file.to_string_lossy()), &cwd, stamp)
                .unwrap(),
            explicit_file
        );
        let missing_dir = format!(
            "{}{}",
            root.join("nope").display(),
            std::path::MAIN_SEPARATOR
        );
        assert!(resolve_export_destination(Some(&missing_dir), &cwd, stamp).is_err());
        let missing_parent = root.join("nope").join("out.txt");
        assert!(
            resolve_export_destination(Some(&missing_parent.to_string_lossy()), &cwd, stamp)
                .is_err()
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn timestamps_render_local_offset_wall_clock_and_file_stamp() {
        assert_eq!(format_timestamp(0, 0), "1970-01-01T00:00:00+00:00");
        assert_eq!(file_stamp(0, 0), "19700101-000000");
        // 2026-12-28T14:10:11Z at UTC+8.
        let unix = 1_798_467_011;
        assert_eq!(format_timestamp(unix, 8 * 60), "2026-12-28T22:10:11+08:00");
        assert_eq!(file_stamp(unix, 8 * 60), "20261228-221011");
        assert_eq!(format_timestamp(unix, -5 * 60), "2026-12-28T09:10:11-05:00");
        assert_eq!(format_timestamp(unix, 330), "2026-12-28T19:40:11+05:30");
        // Leap day and year rollover in local time.
        assert_eq!(
            format_timestamp(1_709_164_800, 0),
            "2024-02-29T00:00:00+00:00"
        );
        assert_eq!(
            format_timestamp(1_735_689_599, 2 * 60),
            "2025-01-01T01:59:59+02:00"
        );
    }
}
