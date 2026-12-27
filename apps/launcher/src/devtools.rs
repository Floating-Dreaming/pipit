//! Launcher-only inclusion of the pure JSON/Diff helpers.
//!
//! The kernel no longer compiles `developer-tools` engine sources. JSON and
//! Diff static pages still live in the launcher and call these standard-library
//! helpers directly; the plugin worker compiles the same file for its scopes.

#[path = "../../../plugins/first-party/developer-tools/src/engine/devtools.rs"]
mod devtools_engine;

pub use devtools_engine::*;
