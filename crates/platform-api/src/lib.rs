#![forbid(unsafe_code)]

//! Platform-neutral host contracts shared by Pipit applications and adapters.

pub mod capabilities;
pub mod clipboard_image;
pub mod hotkey;
pub mod index_cache;
pub mod logs;
pub mod paths;

pub use capabilities::{Capability, CapabilityStatus};
pub use hotkey::{
    HotkeyModifier, HotkeyPlatform, HotkeyPreset, HotkeyPresetDef, HotkeyRegistrationError,
    MACOS_EVENT_HOTKEY_EXISTS, WINDOWS_HOTKEY_ALREADY_REGISTERED, classify_macos_error,
    classify_windows_error, conflict_message, format_hotkey, hotkey_label, hotkey_label_for,
    hotkey_modifier_hint, hotkey_presets, hotkey_presets_for, modifier_labels, presets,
};
pub use paths::{AppPaths, HostOs, bundled_plugin_packages_dir, home_dir};
