//! Explicit Linux fallback while the Linux desktop adapter is implemented.
//!
//! Standard file locations work immediately. Desktop integrations that need
//! X11, Wayland, portals, or desktop-environment support return an actionable
//! error instead of pretending to succeed.

use std::path::{Path, PathBuf};

pub use pipit_protocol::hotkey::HotkeySpec;
pub use pipit_protocol::view::ClipboardCapture;

const UNSUPPORTED: &str = "this desktop capability is not implemented on Linux yet";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    pub key: String,
    pub name: String,
    pub path: PathBuf,
    pub group: String,
}

pub struct ClipboardWatcher;

pub fn start_clipboard_watcher(
    _callback: impl Fn(ClipboardCapture) + Send + 'static,
) -> Result<ClipboardWatcher, String> {
    Err(UNSUPPORTED.to_owned())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredClipboardEntry {
    pub text: String,
    pub captured_at: u64,
    pub pinned: bool,
}

pub mod clipboard_store {
    use super::StoredClipboardEntry;

    pub fn store_path() -> Option<std::path::PathBuf> {
        crate::paths::current().map(|paths| paths.clipboard_store_file())
    }

    pub fn load() -> Vec<StoredClipboardEntry> {
        Vec::new()
    }

    pub fn persist(_entries: &[StoredClipboardEntry]) -> Result<(), String> {
        Err("protected clipboard storage is not implemented on Linux yet".to_owned())
    }

    pub fn clear() -> Result<(), String> {
        Err("protected clipboard storage is not implemented on Linux yet".to_owned())
    }

    pub fn now_unix() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs())
    }
}

pub fn clear_clipboard_store() -> Result<(), String> {
    clipboard_store::clear()
}

pub fn load_clipboard_store() -> Vec<StoredClipboardEntry> {
    clipboard_store::load()
}

pub fn persist_clipboard_store(entries: &[StoredClipboardEntry]) -> Result<(), String> {
    clipboard_store::persist(entries)
}

pub mod dpapi {
    pub fn protect_bytes(_plaintext: &[u8]) -> Result<Vec<u8>, String> {
        Err("the desktop key store is not implemented on Linux yet".to_owned())
    }

    pub fn unprotect_bytes(_protected: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub mod icons {
    use super::IconRaster;
    use std::path::Path;

    pub fn icon_cache_dir() -> Option<std::path::PathBuf> {
        crate::paths::current().map(|paths| paths.icon_cache_dir("v2"))
    }

    pub fn extract_icon_raster(_path: &Path) -> Result<IconRaster, String> {
        Err("desktop icon extraction is not implemented on Linux yet".to_owned())
    }

    pub fn load_or_extract_icon(path: &Path, _key: u64) -> Result<IconRaster, String> {
        extract_icon_raster(path)
    }

    pub fn decode_and_normalize_png(_bytes: &[u8]) -> Result<IconRaster, String> {
        Err("plugin icon decoding is not implemented on Linux yet".to_owned())
    }
}

pub fn load_or_extract_icon_raster(path: &Path, key: u64) -> Result<IconRaster, String> {
    icons::load_or_extract_icon(path, key)
}

pub enum InstanceAcquisition {
    Primary(PrimaryInstance),
    AlreadyRunning,
}

pub struct PrimaryInstance;

pub fn acquire_single_instance<F>(_on_show: F) -> Result<InstanceAcquisition, String>
where
    F: Fn() + Send + 'static,
{
    Ok(InstanceAcquisition::Primary(PrimaryInstance))
}

pub fn signal_existing_instance() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub pid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
}

pub fn foreground_window() -> isize {
    0
}

pub fn last_foreground_window() -> isize {
    0
}

pub fn remember_foreground_window() {}

pub fn foreground_is_lock_screen() -> bool {
    false
}

pub fn list_windows(_limit: usize) -> Vec<WindowInfo> {
    Vec::new()
}

pub fn list_processes(_limit: usize) -> Vec<ProcessInfo> {
    Vec::new()
}

pub fn terminate_process(_pid: u32) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn find_window_by_process_names(_names: &[&str]) -> Option<isize> {
    None
}

pub fn focus_window(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn maximize_window(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn minimize_window(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn restore_window(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn snap_window_left(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn snap_window_right(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn snap_window_top_left(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn snap_window_top_right(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn center_window_on_monitor(_window: isize) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn set_window_topmost(_window: isize, _topmost: bool) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn cursor_monitor_bounds() -> Option<(i32, i32, i32, i32)> {
    None
}

pub fn lock_workstation() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn log_off_user() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn open_recycle_bin() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn empty_recycle_bin() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn sleep_system() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn restart_system() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn power_off_system() -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn scan_installed_apps(_limit: usize) -> Vec<InstalledApp> {
    Vec::new()
}

pub fn open_path(_path: &Path) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn reveal_path(_path: &Path) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn open_path_as_admin(_path: &Path) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn open_in_terminal(_path: &Path) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn move_to_recycle_bin(_path: &Path) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn open_url(_url: &str) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn shortcut_target_missing(_path: &Path) -> bool {
    false
}

pub fn resolve_app_path(_program: &str) -> Option<PathBuf> {
    None
}

pub fn open_settings_uri(_uri: &str) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn shell_open(_target: &str) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

/// Linux uses a file permission bit rather than a filename extension.
pub fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = std::fs::metadata(path)
        .map_err(|error| format!("unable to inspect native worker: {error}"))?
        .permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(path, permissions)
        .map_err(|error| format!("unable to mark native worker executable: {error}"))
}

pub fn activate_window(_window: isize) {}

pub fn configure_frameless_window(_window: isize) {}

pub fn confirm(_title: &str, _message: &str) -> bool {
    false
}

pub fn pick_pipitpkg_file() -> Option<PathBuf> {
    None
}

pub fn pick_text_file(_title: &str) -> Option<PathBuf> {
    None
}

pub fn system_uses_light_theme() -> bool {
    false
}

pub fn is_auto_start_enabled() -> bool {
    false
}

pub fn set_auto_start_enabled(_enabled: bool) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn show_notification(_title: &str, _body: &str) -> Result<(), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn send_http_request(
    _method: &str,
    _url: &str,
    _body: &[u8],
    _content_type: Option<&str>,
    _timeout_ms: u32,
    _max_bytes: usize,
) -> Result<(u16, Vec<u8>), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn send_http_get_follow_redirects(
    _url: &str,
    _timeout_ms: u32,
    _max_bytes: usize,
    _max_redirects: u32,
) -> Result<(u16, Vec<u8>), String> {
    Err(UNSUPPORTED.to_owned())
}

pub fn window_access() -> bool {
    false
}

pub fn mac_sample() -> Option<[u64; 6]> {
    None
}

pub fn mac_fd_count() -> u32 {
    0
}

#[derive(Debug)]
pub struct GlobalHotkey {
    spec: HotkeySpec,
    label: String,
}

impl GlobalHotkey {
    pub fn shortcut(&self) -> &str {
        &self.label
    }

    pub fn spec(&self) -> HotkeySpec {
        self.spec
    }
}

pub struct GlobalHotkeySet(Vec<GlobalHotkey>);

impl GlobalHotkeySet {
    pub fn count(&self) -> usize {
        self.0.len()
    }
}

pub fn register_spec<F>(_spec: HotkeySpec, _callback: F) -> Result<GlobalHotkey, String>
where
    F: Fn() + Send + 'static,
{
    Err(UNSUPPORTED.to_owned())
}

pub fn register<F>(_callback: F) -> Result<GlobalHotkey, String>
where
    F: Fn() + Send + 'static,
{
    Err(UNSUPPORTED.to_owned())
}

pub fn register_bindings<F>(
    _bindings: Vec<(String, HotkeySpec)>,
    _callback: F,
) -> Result<(GlobalHotkeySet, Vec<(String, String)>), String>
where
    F: Fn(&str) + Send + 'static,
{
    Err(UNSUPPORTED.to_owned())
}

/// Linux fallback reports UTC (zero offset) until a desktop adapter exists.
pub fn local_utc_offset_minutes() -> i32 {
    0
}

#[cfg(test)]
mod tests {
    use super::{HotkeySpec, register_spec};

    #[test]
    fn unsupported_hotkeys_return_an_actionable_error() {
        let error = register_spec(HotkeySpec::default_alt_space(), || {}).unwrap_err();
        assert!(error.contains("not implemented on Linux"));
    }
}
