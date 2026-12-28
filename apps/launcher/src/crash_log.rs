//! Process-wide panic capture and bounded runtime-event logging: writes
//! `crash.log`, `events.log` and the launch record `last-run.txt`. Text only;
//! never records query text, result titles, clipboard contents, frecency or
//! search history, credentials or file paths.

use std::backtrace::Backtrace;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use pipit_platform_windows::logs;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Set when the current process was asked to quit through the confirm-quit
/// action, so the `exit` event can report `reason=confirm_quit`.
static CONFIRMED_QUIT: AtomicBool = AtomicBool::new(false);

/// Records one whitelisted runtime event in `events.log`. I/O failures are
/// ignored and a missing log directory simply skips the event.
pub(crate) fn log_event(kind: &str, detail: &str) {
    let Some(dir) = pipit_platform_windows::paths::current().map(|paths| paths.logs_dir()) else {
        return;
    };
    log_event_into(&dir, kind, detail);
}

fn log_event_into(dir: &std::path::Path, kind: &str, detail: &str) {
    logs::append_event(dir, unix_seconds(), kind, detail);
}

/// Marks that the process is quitting because the user confirmed `ConfirmQuit`.
pub(crate) fn note_confirmed_quit() {
    CONFIRMED_QUIT.store(true, Ordering::Relaxed);
}

/// Whether a `ConfirmQuit` action asked the event loop to stop.
pub(crate) fn confirmed_quit() -> bool {
    CONFIRMED_QUIT.load(Ordering::Relaxed)
}

/// Short, closed-set label for a hotkey registration failure.
pub(crate) fn hotkey_error_code(
    error: &pipit_platform_windows::HotkeyRegistrationError,
) -> &'static str {
    match error {
        pipit_platform_windows::HotkeyRegistrationError::Conflict => "conflict",
        pipit_platform_windows::HotkeyRegistrationError::Invalid => "invalid",
        pipit_platform_windows::HotkeyRegistrationError::Backend(_) => "backend",
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Installs the panic hook and, for GUI launches, records `last-run.txt`.
/// Called from `main()` before anything else so early panics are captured
/// too. CLI-only subcommands pass `record_launch = false` so tools such as
/// `pipit logs export` leave the logs directory untouched.
pub(crate) fn install(record_launch: bool) {
    let dir = pipit_platform_windows::paths::current().map(|paths| paths.logs_dir());
    install_with(dir, record_launch);
}

/// Testable entry point: installs the hook writing into `dir` (no-op without one).
///
/// The hook returns after writing; under `panic = "abort"` the runtime aborts
/// right afterwards, while tests keep unwinding into `catch_unwind`.
pub(crate) fn install_with(dir: Option<PathBuf>, record_launch: bool) {
    let Some(dir) = dir else {
        return;
    };
    if record_launch {
        logs::write_last_run(
            &dir,
            &logs::format_last_run(
                VERSION,
                std::env::consts::OS,
                std::env::consts::ARCH,
                unix_seconds(),
            ),
        );
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let entry = crash_entry(info);
        // 保留默认 stderr 输出（重定向到文件时仍能直接看到 panic 文本）。
        previous(info);
        let _ = std::io::stderr().flush();
        logs::append_crash(&dir, &entry);
    }));
}

fn crash_entry(info: &std::panic::PanicHookInfo<'_>) -> String {
    let now = unix_seconds();
    let meta = format!(
        "time_unix={now} pipit {VERSION} {}/{} pid={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::process::id()
    );
    let message = panic_message(info);
    let location = info
        .location()
        .map(|location| {
            format!(
                "{}:{}:{}",
                location.file(),
                location.line(),
                location.column()
            )
        })
        .unwrap_or_else(|| "<unknown>".to_owned());
    let thread_name = std::thread::current()
        .name()
        .unwrap_or("<unnamed>")
        .to_owned();
    // 符号被 strip 后 Display 只剩 `<unknown>` 帧，但能看出确有 backtrace；
    // 需要地址/符号时看 WER LocalDumps 的 dump。
    let backtrace = Backtrace::force_capture().to_string();
    logs::format_entry(&meta, &message, &location, &thread_name, Some(&backtrace))
}

fn panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    if let Some(message) = info.payload().downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = info.payload().downcast_ref::<String>() {
        message.clone()
    } else {
        "<non-string panic>".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::install_with;
    use std::sync::Mutex;

    // Panic hooks are process-global; keep this test isolated from others.
    static HOOK_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn install_with_records_panic_to_crash_log_and_last_run() {
        let _guard = HOOK_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("pipit-crash-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let previous = std::panic::take_hook();
        install_with(Some(dir.clone()), true);
        let result = std::panic::catch_unwind(|| panic!("pipit crash log probe"));
        std::panic::set_hook(previous);
        assert!(result.is_err());
        let text = std::fs::read_to_string(dir.join("crash.log")).expect("crash.log written");
        assert!(text.contains("panicked at"), "{text}");
        assert!(text.contains("pipit crash log probe"), "{text}");
        assert!(text.contains("crash_log.rs"), "{text}");
        assert!(text.contains("thread: "), "{text}");
        let last_run = std::fs::read_to_string(dir.join("last-run.txt")).expect("last-run.txt");
        assert!(last_run.starts_with("pipit "), "{last_run}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_without_launch_record_leaves_logs_directory_untouched() {
        let _guard = HOOK_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("pipit-cli-hook-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let previous = std::panic::take_hook();
        super::install_with(Some(dir.clone()), false);
        std::panic::set_hook(previous);
        assert!(!dir.join("last-run.txt").exists());
        assert!(!dir.join("crash.log").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_event_into_appends_sanitized_lines_to_events_log() {
        use super::log_event_into;
        let dir =
            std::env::temp_dir().join(format!("pipit-events-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        log_event_into(&dir, "start", "version=0.12.1 os=windows\nforged=1");
        log_event_into(&dir, "exit", "reason=tray_quit");
        let text = std::fs::read_to_string(dir.join("events.log")).expect("events.log");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(
            lines[0].ends_with(" start version=0.12.1 os=windows forged=1"),
            "{text}"
        );
        assert!(lines[1].ends_with(" exit reason=tray_quit"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
