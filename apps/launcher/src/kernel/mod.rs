//! Launcher kernel: host-owned domain logic.
//!
//! The kernel owns query orchestration, the hot catalog view assembly, scope
//! routing, action resolution/options, settings snapshot building, page models
//! and pure domain helpers. It operates on [`state::KernelState`] plus explicit
//! inputs and returns view-model snapshots or plans.
//!
//! Boundary rules:
//! - No Slint view handles (`LauncherWindow`, `LauncherHandle`,
//!   `LauncherActivationHandle`, Slint `Timer`) and no live platform OS handles
//!   (`GlobalHotkey`, `HotkeyCapture`, `ClipboardWatcher`) appear in kernel
//!   code or its signatures. The shell layer owns those and passes what the
//!   kernel needs in, then applies returned plans/outcomes to the view.
//! - Platform facts that require OS calls are passed in (for example
//!   [`settings::SettingsHostFacts`]); kernel hotkey code may use pure
//!   value/presentation helpers (`HotkeyPlatform`, label/preset formatting),
//!   and opaque action payloads such as a window HWND may pass through as data.
//! - Plain view-model data types from `pipit_protocol::view` (e.g.
//!   `LauncherItem`, `LauncherPage`, `UiAction`) and `pipit_ui` snapshot structs
//!   are allowed; they are values, not handles.
//! - New domain logic goes in `kernel/`, not `main.rs`.

pub(crate) mod actions;
pub(crate) mod clipboard;
pub(crate) mod helpers;
pub(crate) mod history;
pub(crate) mod hotkeys;
pub(crate) mod launch;
pub(crate) mod navigation;
pub(crate) mod pages;
pub(crate) mod plugin_cli;
pub(crate) mod plugins;
pub(crate) mod query;
pub(crate) mod settings;
pub(crate) mod state;

#[cfg(test)]
pub(crate) mod test_support;
