#![forbid(unsafe_code)]

//! UI-agnostic contracts for Pipit, including platform-native hotkey
//! specifications, shared view models, `.pipitpkg` archive reading, and
//! manifest v1-v5 parsing and validation.

pub mod archive;
pub mod context_action;
pub mod detail;
pub mod hotkey;
pub mod hotkey_presentation;
pub mod native;
pub mod plugin;
pub mod rpc;
pub mod view;

pub use hotkey::{
    HotkeyCaptureEvent, HotkeyKey, HotkeyModifiers, HotkeyPlatform, HotkeySpec, MacOsModifiers,
    WindowsModifiers,
};
pub use view::*;
