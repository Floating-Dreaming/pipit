//! macOS host services for Pipit.
//!
//! AppKit, Accessibility, Keychain, Carbon, and launch-agent details stay in
//! this crate. Application and UI code depend on `pipit-platform`, which selects
//! this adapter only for macOS targets. The pure plugin launch helpers compile
//! on every target so their path and quoting rules can be tested directly.

/// Returns the host's current UTC offset in whole minutes east of UTC
/// (for example `480` for UTC+8).
#[cfg(target_os = "macos")]
pub fn local_utc_offset_minutes() -> i32 {
    #[repr(C)]
    struct Tm {
        tm_sec: std::ffi::c_int,
        tm_min: std::ffi::c_int,
        tm_hour: std::ffi::c_int,
        tm_mday: std::ffi::c_int,
        tm_mon: std::ffi::c_int,
        tm_year: std::ffi::c_int,
        tm_wday: std::ffi::c_int,
        tm_yday: std::ffi::c_int,
        tm_isdst: std::ffi::c_int,
        tm_gmtoff: std::ffi::c_long,
        tm_zone: *const std::ffi::c_char,
    }

    unsafe extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64);
    // SAFETY: `now` is a plain `time_t` value and `result` points to a
    // caller-owned `struct tm`; `localtime_r` writes only into `result`.
    let mut result = std::mem::MaybeUninit::<Tm>::zeroed();
    if unsafe { localtime_r(&now, result.as_mut_ptr()) }.is_null() {
        return 0;
    }
    let tm = unsafe { result.assume_init() };
    (tm.tm_gmtoff / 60) as i32
}

#[cfg(not(target_os = "macos"))]
pub fn local_utc_offset_minutes() -> i32 {
    0
}

/// Atomically replaces `target` with an already-written same-directory
/// `replacement` file using macOS `rename(2)` semantics.
pub fn atomic_replace_file(
    replacement: &std::path::Path,
    target: &std::path::Path,
) -> Result<(), String> {
    std::fs::rename(replacement, target).map_err(|error| format!("atomic replace failed: {error}"))
}

/// Cross-platform pure helpers for macOS plugin program resolution and launch
/// argv construction. Only the macOS adapter calls them at runtime; the module
/// still compiles on every target so its path, quoting, and invocation rules
/// can be unit tested directly.
pub mod plugin_launch;

/// macOS terminal detection and selection. The candidate and invocation
/// helpers are pure and compile on every target so they can be unit tested
/// directly.
pub mod terminal;

/// Clipboard image capture helpers. The PNG IHDR parser and Swift `ImageSink`
/// kind mapping are pure and compile on every target so they can be unit
/// tested; the PNG codec and staging pipeline are macOS-only.
pub mod clipboard_image;

#[cfg(target_os = "macos")]
pub mod activation;
#[cfg(target_os = "macos")]
pub mod apps;
#[cfg(target_os = "macos")]
pub mod autostart;
#[cfg(target_os = "macos")]
pub mod clipboard;
#[cfg(target_os = "macos")]
pub mod clipboard_store;
#[cfg(target_os = "macos")]
pub mod dpapi;
#[cfg(target_os = "macos")]
pub mod http;
#[cfg(target_os = "macos")]
pub mod icons;
/// Single-instance socket protocol. Pure path/message helpers compile on every
/// target so they can be unit tested; the socket transport is Unix-only.
pub mod instance;
#[cfg(target_os = "macos")]
pub mod notify;
#[cfg(target_os = "macos")]
pub mod windows_shell;

#[cfg(target_os = "macos")]
mod hotkey;
#[cfg(target_os = "macos")]
mod macos;

pub use plugin_launch::{
    PluginInvocation, build_invocation as build_plugin_invocation, build_terminal_invocation,
    plugin_program_search_dirs, resolve_plugin_program,
};

#[cfg(target_os = "macos")]
pub use activation::{ActivationObserver, observe as observe_app_activation};
#[cfg(target_os = "macos")]
pub use apps::{
    InstalledApp, move_to_recycle_bin, open_in_terminal, open_path, open_path_as_admin, open_url,
    reveal_path, scan_installed_apps, shortcut_target_missing,
};
#[cfg(target_os = "macos")]
pub use autostart::{is_auto_start_enabled, set_auto_start_enabled};
#[cfg(target_os = "macos")]
pub use clipboard::{
    ClipboardCapture, ClipboardText, ClipboardWatcher, start as start_clipboard_watcher,
};
#[cfg(target_os = "macos")]
pub use clipboard_store::{
    StoredClipboardEntry, clear as clear_clipboard_store, load as load_clipboard_store,
    persist as persist_clipboard_store,
};
#[cfg(target_os = "macos")]
pub use hotkey::{GlobalHotkey, GlobalHotkeySet, register, register_bindings, register_spec};
#[cfg(target_os = "macos")]
pub use http::{send_http_get_follow_redirects, send_http_request};
#[cfg(target_os = "macos")]
pub use icons::{IconRaster, load_or_extract_icon as load_or_extract_icon_raster};
#[cfg(target_os = "macos")]
pub use instance::{
    InstanceAcquisition, PrimaryInstance, acquire as acquire_single_instance,
    signal_existing as signal_existing_instance,
};
#[cfg(target_os = "macos")]
pub use macos::{
    confirm, mac_fd_count, mac_sample, pick_pipitpkg_file, pick_text_file, system_uses_light_theme,
    window_access,
};
#[cfg(target_os = "macos")]
pub use notify::show_notification;
#[cfg(target_os = "macos")]
pub use pipit_platform_api::hotkey::HotkeyRegistrationError;
#[cfg(target_os = "macos")]
pub use pipit_protocol::hotkey::{HotkeyKey, HotkeySpec};
#[cfg(target_os = "macos")]
pub use windows_shell::{
    ProcessInfo, WindowInfo, center_window_on_monitor, cursor_monitor_bounds, empty_recycle_bin,
    find_window_by_process_names, focus_window, foreground_is_lock_screen, foreground_window,
    list_processes, list_windows, lock_workstation, log_off_user, maximize_window, minimize_window,
    open_recycle_bin, power_off_system, restart_system, restore_window, sleep_system,
    snap_window_left, snap_window_right, snap_window_top_left, snap_window_top_right,
    terminate_process,
};

#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicIsize, Ordering};

#[cfg(target_os = "macos")]
static LAST_EXTERNAL_WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Opens an HTTP(S) URL with the registered macOS handler.
#[cfg(target_os = "macos")]
pub fn shell_open(target: &str) -> Result<(), String> {
    apps::open_url(target)
}

/// Adds the owner execute bit required before launching a materialized plugin.
#[cfg(target_os = "macos")]
pub fn make_executable(path: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = std::fs::metadata(path)
        .map_err(|error| format!("unable to inspect native worker: {error}"))?
        .permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(path, permissions)
        .map_err(|error| format!("unable to mark native worker executable: {error}"))
}

/// Remembers the window that was foreground immediately before Pipit opened.
#[cfg(target_os = "macos")]
pub fn remember_foreground_window() {
    let window = windows_shell::foreground_window();
    if window != 0 {
        LAST_EXTERNAL_WINDOW.store(window, Ordering::Relaxed);
    }
}

/// Returns the last remembered external window identifier, or zero when none exists.
#[cfg(target_os = "macos")]
pub fn last_foreground_window() -> isize {
    LAST_EXTERNAL_WINDOW.load(Ordering::Relaxed)
}

// macOS activation is owned by AppKit rather than a caller-supplied window ID.
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn pipit_activate_app();
}

#[cfg(target_os = "macos")]
pub fn activate_window(_window: isize) {
    // SAFETY: AppKit activation runs on the main thread; pipit_activate_app
    // checks Thread.isMainThread before touching NSApp and takes no pointers.
    unsafe { pipit_activate_app() }
}

/// Pipit uses its own native macOS window chrome.
#[cfg(target_os = "macos")]
pub fn configure_frameless_window(_window: isize) {}

/// Resolves a bounded executable name to a known macOS `.app` bundle under
/// `/Applications` or `~/Applications`.
///
/// Names are validated first; arbitrary filesystem paths are never accepted.
pub fn resolve_app_path(program: &str) -> Option<std::path::PathBuf> {
    plugin_launch::resolve_installed_app_bundle(program)
}

#[cfg(target_os = "macos")]
const MAX_SETTINGS_URI_BYTES: usize = 512;

/// Opens a macOS System Settings pane, falling back to the Settings app when
/// the requested pane identifier is unavailable.
#[cfg(target_os = "macos")]
pub fn open_settings_uri(uri: &str) -> Result<(), String> {
    if uri.is_empty() || uri.len() > MAX_SETTINGS_URI_BYTES {
        return Err("settings URI is empty or too long".to_owned());
    }
    if uri
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err("settings URI contains a control character or whitespace".to_owned());
    }
    const SCHEME: &str = "x-apple.systempreferences:";
    if !uri
        .get(..SCHEME.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(SCHEME))
    {
        return Err("settings URI must use the x-apple.systempreferences: scheme".to_owned());
    }
    let status = std::process::Command::new("/usr/bin/open")
        .arg(uri)
        .status()
        .map_err(|error| format!("failed to launch open: {error}"))?;
    if status.success() {
        return Ok(());
    }
    let fallback = std::process::Command::new("/usr/bin/open")
        .args(["-b", "com.apple.systempreferences"])
        .status()
        .map_err(|error| format!("failed to open System Settings: {error}"))?;
    if fallback.success() {
        Ok(())
    } else {
        Err(format!("open exited with {fallback}"))
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_app_path;

    #[test]
    fn app_path_resolution_rejects_paths_and_traversal() {
        assert!(resolve_app_path("").is_none());
        assert!(resolve_app_path("/usr/bin/open").is_none());
        assert!(resolve_app_path("../open").is_none());
        assert!(resolve_app_path("open\n").is_none());
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::open_settings_uri;

    #[test]
    fn settings_uri_requires_the_macos_scheme_and_bounded_input() {
        assert!(open_settings_uri("").is_err());
        assert!(open_settings_uri("https://example.com").is_err());
        assert!(
            open_settings_uri(&format!("x-apple.systempreferences:{}", "a".repeat(600))).is_err()
        );
    }
}
