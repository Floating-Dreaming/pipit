#![forbid(unsafe_code)]

//! UI-agnostic, platform-independent data contracts for Pipit.
//!
//! This crate owns shared view models, hotkey specifications, `.pipitpkg`
//! archive reading, and manifest v1-v4 parsing and validation.

pub mod archive;
pub mod context_action;
pub mod hotkey;
pub mod native;
pub mod plugin;
pub mod rpc;
pub mod view;

pub use hotkey::{HotkeyKey, HotkeySpec};
pub use view::*;
