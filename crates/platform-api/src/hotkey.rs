//! Platform-independent hotkey presentation, presets, and error classification.
//!
//! The pure implementation lives in `pipit-protocol` so the kernel can use it
//! without depending on any platform crate; this module re-exports it for
//! existing platform adapter call sites.

pub use pipit_protocol::hotkey_presentation::*;
