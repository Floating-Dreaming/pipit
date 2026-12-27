//! Pure developer-tool evaluators compiled by the first-party `developer-tools`
//! plugin worker and, through `#[path]` inclusion, the launcher's static
//! JSON/Diff pages. The host kernel does not compile these files.
//!
//! The files in this module are standard-library-only and must not depend on
//! the plugin SDK or host crates, so both consumers compile the same source.

pub mod calculator;
pub mod devtools;
pub mod transform_tools;
pub mod units;
