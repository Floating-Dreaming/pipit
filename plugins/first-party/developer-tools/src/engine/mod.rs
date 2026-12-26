//! Pure developer-tool evaluators shared by the first-party `developer-tools`
//! plugin worker and, through `#[path]` inclusion, the host kernel.
//!
//! The files in this module are standard-library-only and must not depend on
//! the plugin SDK or host crates, so both consumers compile the same source.

pub mod calculator;
pub mod devtools;
pub mod transform_tools;
pub mod units;
