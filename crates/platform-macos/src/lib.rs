#![cfg(target_os = "macos")]

//! macOS host services for Pipit.
//!
//! AppKit, Accessibility, Keychain, Carbon, and launch-agent details stay in
//! this crate. Application and UI code depend on `pipit-platform`, which selects
//! this adapter only for macOS targets.

pub mod apps;
pub mod autostart;
pub mod clipboard;
pub mod clipboard_store;
pub mod dpapi;
pub mod http;
pub mod icons;
pub mod instance;
pub mod notify;
pub mod windows_shell;

mod hotkey;
mod macos;

pub use apps::{
    InstalledApp, move_to_recycle_bin, open_in_terminal, open_path, open_path_as_admin, open_url,
    reveal_path, scan_installed_apps, shortcut_target_missing,
};
pub use autostart::{is_auto_start_enabled, set_auto_start_enabled};
pub use clipboard::{ClipboardText, ClipboardWatcher, start as start_clipboard_watcher};
pub use clipboard_store::{
    StoredClipboardEntry, clear as clear_clipboard_store, load as load_clipboard_store,
    persist as persist_clipboard_store,
};
pub use hotkey::{GlobalHotkey, GlobalHotkeySet, register, register_bindings, register_spec};
pub use http::send_http_request;
pub use icons::{IconRaster, load_or_extract_icon as load_or_extract_icon_raster};
pub use instance::{
    InstanceAcquisition, PrimaryInstance, acquire as acquire_single_instance,
    signal_existing as signal_existing_instance,
};
pub use macos::{
    confirm, mac_fd_count, mac_sample, pick_pipitpkg_file, pick_text_file, system_uses_light_theme,
    window_access,
};
pub use notify::show_notification;
pub use pipit_protocol::hotkey::{HotkeyKey, HotkeySpec};
pub use windows_shell::{
    ProcessInfo, WindowInfo, center_window_on_monitor, cursor_monitor_bounds, empty_recycle_bin,
    find_window_by_process_names, focus_window, foreground_is_lock_screen, foreground_window,
    list_processes, list_windows, lock_workstation, log_off_user, maximize_window, minimize_window,
    open_recycle_bin, power_off_system, restart_system, restore_window, sleep_system,
    snap_window_left, snap_window_right, snap_window_top_left, snap_window_top_right,
    terminate_process,
};

use std::sync::atomic::{AtomicIsize, Ordering};

static LAST_EXTERNAL_WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Opens an HTTP(S) URL with the registered macOS handler.
pub fn shell_open(target: &str) -> Result<(), String> {
    apps::open_url(target)
}

/// Adds the owner execute bit required before launching a materialized plugin.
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
pub fn remember_foreground_window() {
    let window = windows_shell::foreground_window();
    if window != 0 {
        LAST_EXTERNAL_WINDOW.store(window, Ordering::Relaxed);
    }
}

/// Returns the last remembered external window identifier, or zero when none exists.
pub fn last_foreground_window() -> isize {
    LAST_EXTERNAL_WINDOW.load(Ordering::Relaxed)
}

/// macOS activation is owned by AppKit rather than a caller-supplied window ID.
pub fn activate_window(_window: isize) {}

/// Pipit uses its own native macOS window chrome.
pub fn configure_frameless_window(_window: isize) {}

/// Resolves a bounded executable name for plugin workers.
///
/// The macOS adapter does not yet provide an `App Paths` equivalent, so names
/// remain unresolved instead of accepting arbitrary filesystem paths.
pub fn resolve_app_path(program: &str) -> Option<std::path::PathBuf> {
    let program = program.trim();
    if program.is_empty()
        || program.len() > 128
        || program.contains(['/', '\\', '*', '?', ':', '"', '\0'])
        || program.contains("..")
    {
        return None;
    }
    None
}

const MAX_SETTINGS_URI_BYTES: usize = 512;

/// Opens a macOS System Settings pane, falling back to the Settings app when
/// the requested pane identifier is unavailable.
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
    use super::{open_settings_uri, resolve_app_path};

    #[test]
    fn app_path_resolution_rejects_paths_and_traversal() {
        assert!(resolve_app_path("").is_none());
        assert!(resolve_app_path("/usr/bin/open").is_none());
        assert!(resolve_app_path("../open").is_none());
    }

    #[test]
    fn settings_uri_requires_the_macos_scheme_and_bounded_input() {
        assert!(open_settings_uri("").is_err());
        assert!(open_settings_uri("https://example.com").is_err());
        assert!(
            open_settings_uri(&format!("x-apple.systempreferences:{}", "a".repeat(600))).is_err()
        );
    }
}
