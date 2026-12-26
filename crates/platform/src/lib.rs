#![forbid(unsafe_code)]

//! Target-selected host services.
//!
//! Application and UI code depend on this crate instead of a concrete
//! operating-system adapter. Unsupported operations are explicit errors or
//! capability states, never silently successful empty results.

pub use pipit_platform_api::paths::{
    HostOs, bundled_plugin_packages_dir as bundled_plugin_packages_dir_for,
};
pub use pipit_platform_api::{AppPaths, Capability, CapabilityStatus, home_dir, paths};

/// Resolves the fixed bundled-plugin directory beside the running executable.
pub fn bundled_plugin_packages_dir() -> Option<std::path::PathBuf> {
    let executable = std::env::current_exe().ok()?;
    bundled_plugin_packages_dir_for(HostOs::current(), &executable)
}
pub use pipit_platform_api::{
    HotkeyModifier, HotkeyPlatform, HotkeyPresetDef, HotkeyRegistrationError,
    MACOS_EVENT_HOTKEY_EXISTS, WINDOWS_HOTKEY_ALREADY_REGISTERED, classify_macos_error,
    classify_windows_error, conflict_message, format_hotkey, modifier_labels, presets,
};
pub use pipit_protocol::hotkey::{
    HotkeyCaptureEvent, HotkeyKey, HotkeyModifiers, HotkeyPlatform as HotkeySpecPlatform,
    HotkeySpec, MacOsModifiers, WindowsModifiers,
};

// The concrete adapters stay behind this curated facade. New host services
// must be added to the lists below explicitly so the application surface is
// reviewable instead of silently mirroring an adapter crate.
#[cfg(windows)]
use pipit_platform_windows as adapter;

#[cfg(target_os = "macos")]
use pipit_platform_macos as adapter;

/// Window activation, foreground tracking, and window/process control.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{
    activate_window, center_window_on_monitor, configure_frameless_window, cursor_monitor_bounds,
    find_window_by_process_names, focus_window, foreground_is_lock_screen, last_foreground_window,
    list_processes, list_windows, maximize_window, minimize_window, remember_foreground_window,
    restore_window, snap_window_left, snap_window_right, snap_window_top_left,
    snap_window_top_right, terminate_process,
};

/// System power, session, and recycle-bin actions.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{
    empty_recycle_bin, lock_workstation, log_off_user, open_recycle_bin, power_off_system,
    restart_system, sleep_system,
};

/// Shell integration: installed apps, paths, URLs, and settings pages.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{
    move_to_recycle_bin, open_in_terminal, open_path, open_path_as_admin, open_settings_uri,
    open_url, resolve_app_path, reveal_path, scan_installed_apps, shell_open,
    shortcut_target_missing,
};

/// Native confirmation dialogs, file pickers, and theme query.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{confirm, pick_pipitpkg_file, pick_text_file, system_uses_light_theme};

/// Clipboard watching and protected clipboard history persistence.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{
    ClipboardWatcher, StoredClipboardEntry, clear_clipboard_store, clipboard_store,
    load_clipboard_store, persist_clipboard_store, start_clipboard_watcher,
};

/// Icon extraction and host secret protection.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{dpapi, icons, load_or_extract_icon_raster};

/// Executable materialization and atomic file replacement.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{atomic_replace_file, make_executable};

/// Single-instance acquisition and reactivation.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{InstanceAcquisition, acquire_single_instance, signal_existing_instance};

/// Notifications, HTTP requests, and autostart registration.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{
    is_auto_start_enabled, send_http_request, set_auto_start_enabled, show_notification,
};

/// Global hotkey registration on the host platform.
#[cfg(any(windows, target_os = "macos"))]
pub use adapter::{GlobalHotkey, register_spec};

/// macOS-only diagnostics and app-bundle launch helpers used by the launcher.
#[cfg(target_os = "macos")]
pub use pipit_platform_macos::{
    build_plugin_invocation, build_terminal_invocation, mac_fd_count, mac_sample,
    resolve_plugin_program, window_access,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "linux")]
pub fn register<F>(callback: F) -> Result<linux::GlobalHotkey, HotkeyRegistrationError>
where
    F: Fn() + Send + 'static,
{
    linux::register(callback).map_err(HotkeyRegistrationError::backend)
}

#[cfg(target_os = "linux")]
pub fn register_spec<F>(
    spec: pipit_protocol::HotkeySpec,
    callback: F,
) -> Result<linux::GlobalHotkey, HotkeyRegistrationError>
where
    F: Fn() + Send + 'static,
{
    linux::register_spec(spec, callback).map_err(HotkeyRegistrationError::backend)
}

#[cfg(target_os = "linux")]
pub fn register_bindings<F>(
    bindings: Vec<(String, pipit_protocol::HotkeySpec)>,
    callback: F,
) -> Result<(linux::GlobalHotkeySet, Vec<(String, String)>), HotkeyRegistrationError>
where
    F: Fn(&str) + Send + 'static,
{
    linux::register_bindings(bindings, callback).map_err(HotkeyRegistrationError::backend)
}

#[cfg(target_os = "linux")]
pub fn atomic_replace_file(
    replacement: &std::path::Path,
    target: &std::path::Path,
) -> Result<(), String> {
    std::fs::rename(replacement, target).map_err(|error| format!("atomic replace failed: {error}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyPreset {
    pub spec: pipit_protocol::HotkeySpec,
    pub label: String,
}

/// Formats a parsed hotkey for display using the current host platform.
pub fn hotkey_label(spec: pipit_protocol::HotkeySpec) -> String {
    hotkey_label_for(HotkeyPlatform::current(), spec)
}

/// Formats a parsed hotkey with the native labels of the spec's platform.
pub fn hotkey_label_for(_platform: HotkeyPlatform, spec: pipit_protocol::HotkeySpec) -> String {
    match spec.modifiers {
        HotkeyModifiers::Windows(modifiers) => pipit_platform_api::hotkey::format_windows_hotkey(
            modifiers.ctrl,
            modifiers.alt,
            modifiers.shift,
            modifiers.win,
            &spec.key.label(),
        ),
        HotkeyModifiers::MacOs(modifiers) => pipit_platform_api::hotkey::format_macos_hotkey(
            modifiers.control,
            modifiers.option,
            modifiers.shift,
            modifiers.command,
            &spec.key.label(),
        ),
    }
}

/// Returns the host platform's preset chords with canonical specs and labels.
pub fn hotkey_presets() -> Vec<HotkeyPreset> {
    hotkey_presets_for(HotkeyPlatform::current())
}

/// Returns an explicit platform's preset chords with canonical specs and labels.
pub fn hotkey_presets_for(platform: HotkeyPlatform) -> Vec<HotkeyPreset> {
    let spec_platform = match platform {
        HotkeyPlatform::Windows => HotkeySpecPlatform::Windows,
        HotkeyPlatform::MacOs => HotkeySpecPlatform::MacOs,
        HotkeyPlatform::Linux => return Vec::new(),
    };
    presets(platform)
        .iter()
        .map(|preset| {
            let spec = pipit_protocol::HotkeySpec::parse(spec_platform, preset.canonical)
                .expect("static hotkey preset must parse");
            HotkeyPreset {
                label: hotkey_label_for(platform, spec),
                spec,
            }
        })
        .collect()
}

/// Short-lived local keyboard capture guard installed only while recording.
pub struct HotkeyCapture {
    stop: Option<Box<dyn FnOnce()>>,
}

impl HotkeyCapture {
    fn new(stop: Box<dyn FnOnce()>) -> Self {
        Self { stop: Some(stop) }
    }

    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

impl Drop for HotkeyCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts adapter-local key capture for the settings window. No persistent
/// global hook or background event loop is installed.
pub fn start_hotkey_capture(
    callback: impl Fn(HotkeyCaptureEvent) + 'static,
) -> Result<HotkeyCapture, String> {
    #[cfg(windows)]
    {
        pipit_platform_windows::hotkey_capture::start(Box::new(callback)).map(HotkeyCapture::new)
    }
    #[cfg(target_os = "macos")]
    {
        pipit_platform_macos::GlobalHotkey::start_local_capture(callback).map(HotkeyCapture::new)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = callback;
        Err("当前平台不支持快捷键录制".to_owned())
    }
}

/// Human-readable modifier names for parse feedback on the host platform.
pub fn hotkey_modifier_hint() -> String {
    modifier_labels(HotkeyPlatform::current()).join(" / ")
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
compile_error!("Pipit has no host platform adapter for this operating system");

/// Returns the current user-visible availability of a host capability.
pub fn capability_status(capability: Capability) -> CapabilityStatus {
    #[cfg(windows)]
    {
        let _ = capability;
        CapabilityStatus::Available
    }

    #[cfg(target_os = "macos")]
    match capability {
        Capability::WindowManagement if !window_access() => {
            CapabilityStatus::RequiresPermission("Accessibility")
        }
        Capability::SingleInstance => {
            CapabilityStatus::Unavailable("macOS single-instance activation is not implemented")
        }
        Capability::SystemActions => CapabilityStatus::Unavailable(
            "only part of the macOS system-action catalog is implemented",
        ),
        _ => CapabilityStatus::Available,
    }

    #[cfg(target_os = "linux")]
    {
        let _ = capability;
        CapabilityStatus::Unavailable("the Linux desktop adapter is not implemented yet")
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = capability;
        CapabilityStatus::Unavailable("this operating system is not supported")
    }
}

#[cfg(test)]
mod capture_tests {
    use super::HotkeyCapture;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn capture_guard_stops_exactly_once() {
        let calls = Rc::new(Cell::new(0));
        let counter = Rc::clone(&calls);
        let mut capture = HotkeyCapture::new(Box::new(move || {
            counter.set(counter.get() + 1);
        }));
        capture.stop();
        capture.stop();
        drop(capture);
        assert_eq!(calls.get(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Capability, CapabilityStatus, HotkeyPlatform, HotkeySpecPlatform, capability_status,
        hotkey_label_for, hotkey_presets_for,
    };
    use pipit_protocol::HotkeySpec;

    #[test]
    fn global_hotkey_status_matches_the_selected_platform_adapter() {
        assert_eq!(
            capability_status(Capability::GlobalHotkey).is_available(),
            cfg!(any(windows, target_os = "macos"))
        );
        if cfg!(target_os = "linux") {
            assert!(matches!(
                capability_status(Capability::GlobalHotkey),
                CapabilityStatus::Unavailable(_)
            ));
        }
    }

    #[test]
    fn hotkey_display_helpers_use_platform_names_and_canonical_presets() {
        assert_eq!(
            hotkey_label_for(
                HotkeyPlatform::Windows,
                HotkeySpec::parse(HotkeySpecPlatform::Windows, "Ctrl+Alt+Shift+Win+Space").unwrap()
            ),
            "Ctrl+Alt+Shift+Win+Space"
        );
        assert_eq!(
            hotkey_label_for(
                HotkeyPlatform::MacOs,
                HotkeySpec::parse(
                    HotkeySpecPlatform::MacOs,
                    "Control+Option+Shift+Command+Space"
                )
                .unwrap()
            ),
            "Control+Option+Shift+Command+Space"
        );

        let windows = hotkey_presets_for(HotkeyPlatform::Windows);
        assert_eq!(
            windows
                .iter()
                .map(|preset| (preset.spec.canonical(), preset.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Alt+Space".to_owned(), "Alt+Space"),
                ("Ctrl+Space".to_owned(), "Ctrl+Space"),
                ("Ctrl+Alt+Space".to_owned(), "Ctrl+Alt+Space"),
                ("Alt+Q".to_owned(), "Alt+Q"),
            ]
        );

        let macos = hotkey_presets_for(HotkeyPlatform::MacOs);
        assert_eq!(
            macos
                .iter()
                .map(|preset| (preset.spec.canonical(), preset.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Option+Space".to_owned(), "Option+Space"),
                ("Control+Option+Space".to_owned(), "Control+Option+Space"),
                ("Option+Q".to_owned(), "Option+Q"),
                ("Control+Option+Q".to_owned(), "Control+Option+Q"),
            ]
        );
        assert!(macos.iter().all(|preset| {
            preset.spec != HotkeySpec::parse(HotkeySpecPlatform::MacOs, "Command+Space").unwrap()
                && preset.spec
                    != HotkeySpec::parse(HotkeySpecPlatform::MacOs, "Control+Space").unwrap()
        }));
    }
}
