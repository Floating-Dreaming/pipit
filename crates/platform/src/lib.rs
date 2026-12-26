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
    HotkeyModifier, HotkeyPlatform, HotkeyPreset, HotkeyPresetDef, HotkeyRegistrationError,
    MACOS_EVENT_HOTKEY_EXISTS, WINDOWS_HOTKEY_ALREADY_REGISTERED, classify_macos_error,
    classify_windows_error, conflict_message, format_hotkey, hotkey_label, hotkey_label_for,
    hotkey_modifier_hint, hotkey_presets, hotkey_presets_for, modifier_labels, presets,
};
pub use pipit_protocol::hotkey::{
    HotkeyCaptureEvent, HotkeyModifiers, HotkeyPlatform as HotkeySpecPlatform, MacOsModifiers,
    WindowsModifiers,
};

#[cfg(windows)]
pub use pipit_platform_windows::*;

#[cfg(target_os = "macos")]
pub use pipit_platform_macos::*;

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
