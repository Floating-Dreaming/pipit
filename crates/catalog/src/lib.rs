#![forbid(unsafe_code)]

//! UI-agnostic hot catalog indexing primitives for Pipit.

pub mod frecency;
pub mod search_text;

pub use frecency::Frecency;
pub use search_text::SearchText;
