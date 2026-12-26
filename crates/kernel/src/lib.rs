//! Pipit kernel: host-owned domain logic, independent of Slint and platform
//! crates.
//!
//! The kernel owns query orchestration, the hot catalog view assembly, scope
//! routing, action planning, settings snapshot building, page models, plugin
//! package/runtime domain logic and pure helpers. It never depends on
//! `slint`, `pipit-ui`, `pipit-platform*` or the launcher binary.
//!
//! Two ports keep the boundary compiler-enforced:
//! - [`host::KernelHost`] is the kernel's only boundary to operating-system
//!   services (paths, secrets, icons, process metrics, capability effects).
//!   The launcher shell installs the platform-backed implementation at startup.
//! - [`kernel::effects::ActionEffects`] is the effect boundary for action
//!   execution: the kernel decides which effect to run and with what
//!   arguments, and the shell adapter performs the OS/view call.

pub use pipit_catalog::{frecency, search_text};

// Pure developer-tool and system-settings code lives with the first-party
// plugins that own it. The host includes the same source files through
// `#[path]` instead of a Cargo dependency so the kernel and the out-of-process
// plugin workers cannot drift apart.
#[path = "../../../plugins/first-party/developer-tools/src/engine/mod.rs"]
mod devtools_engine;
#[path = "../../../plugins/first-party/system-tools/src/catalog/mod.rs"]
pub mod system_settings;

pub use devtools_engine::{calculator, devtools, transform_tools, units};

pub mod bundled_plugins;
pub mod cli;
pub mod commands;
pub mod content_search;
pub mod context_actions;
pub mod demo_data;
pub mod dynamic_query;
pub mod file_index;
pub mod host;
pub mod kernel;
pub mod perf_monitor;
pub mod plugin_packages;
pub mod plugin_runtime;
pub mod plugins;
pub mod quicklinks;
pub mod scopes;
pub mod search_history;
pub mod settings;
pub mod source_hints;
pub mod theme;
pub mod tray_menu;
