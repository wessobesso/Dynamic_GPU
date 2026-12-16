//! DynamicGPU core library.
//!
//! Phase 1 discovery is read-only. Phase 2 reset diagnostics keep read-only
//! inspection separate from confirmation-gated hardware operations.

pub mod discovery;
pub mod error;
pub mod report;
pub mod reset;
pub mod types;

pub use error::{Error, Result};
pub use report::{DiagnosticReport, ReportBuilder};
pub use types::*;

/// Collect a full Phase 1 diagnostic report from the running system.
pub fn collect_report() -> Result<DiagnosticReport> {
    ReportBuilder::new().collect()
}
