//! Launcher shell layer.
//!
//! The shell owns Slint view handles (`LauncherWindow`, `LauncherHandle`,
//! `LauncherActivationHandle`, Slint timers), platform OS handles (global
//! hotkeys, clipboard watcher, HWNDs) and OS effects. It adapts kernel plans,
//! view-models and outcomes onto the view and platform. Domain decisions live
//! in `kernel/`; new domain logic goes there, not in these modules.

pub(crate) mod adapters;
pub(crate) mod events;
pub(crate) mod host;
