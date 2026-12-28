//! Process-wide panic capture: writes a bounded `crash.log` entry and records
//! the launch in `last-run.txt`. Text only; never records query text, clipboard
//! contents, frecency/search history or file paths.

use std::backtrace::Backtrace;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use pipit_platform_windows::logs;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Installs the panic hook and records `last-run.txt`. Called from `main()`
/// before anything else so early panics are captured too.
pub(crate) fn install() {
    let dir = pipit_platform_windows::paths::current().map(|paths| paths.logs_dir());
    install_with(dir);
}

/// Testable entry point: installs the hook writing into `dir` (no-op without one).
///
/// The hook returns after writing; under `panic = "abort"` the runtime aborts
/// right afterwards, while tests keep unwinding into `catch_unwind`.
pub(crate) fn install_with(dir: Option<PathBuf>) {
    let Some(dir) = dir else {
        return;
    };
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    logs::write_last_run(
        &dir,
        &logs::format_last_run(
            VERSION,
            std::env::consts::OS,
            std::env::consts::ARCH,
            started,
        ),
    );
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
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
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
        install_with(Some(dir.clone()));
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
}
