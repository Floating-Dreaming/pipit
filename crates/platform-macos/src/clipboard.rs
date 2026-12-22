//! Opt-in clipboard text monitoring via `NSPasteboard.changeCount`.
//!
//! This module never writes to the clipboard and never logs clipboard content.

/// One committed clipboard text update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardText {
    pub sequence: u64,
    pub text: String,
}

pub use crate::macos::{ClipboardWatcher, start};
