#![forbid(unsafe_code)]

//! Platform-neutral host contracts shared by Pipit applications and adapters.

pub mod capabilities;
pub mod paths;

pub use capabilities::{Capability, CapabilityStatus};
pub use paths::{AppPaths, home_dir};
