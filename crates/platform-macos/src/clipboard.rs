//! Opt-in clipboard text and image monitoring via `NSPasteboard.changeCount`.
//!
//! This module never writes to the clipboard and never logs clipboard content.

pub use pipit_protocol::view::{ClipboardCapture, ClipboardText};

pub use crate::macos::{ClipboardWatcher, start};
