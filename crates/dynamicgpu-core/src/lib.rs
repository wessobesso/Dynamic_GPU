//! DynamicGPU core library.
//!
//! Phase 1 discovery is read-only. Phase 2 reset diagnostics keep read-only
//! inspection separate from confirmation-gated hardware operations.
//!
//! `hardware`, `roles` and `selection` form the two-GPU discovery path: find the
//! hardware, agree on which GPU does what, and work out which implementations
//! apply. They never change a device.
//!
//! `switching` moves the primary GPU, using `platform`, `host` and `shared`.
//! `offload` starts one program on the primary GPU while Linux has it.

pub mod assistant;
pub mod capture;
pub mod discovery;
pub mod error;
pub mod hardware;
pub mod host;
pub mod live;
pub mod menu;
pub mod offload;
pub mod platform;
pub mod readiness;
pub mod report;
pub mod requirements;
pub mod reset;
pub mod role_setup;
pub mod roles;
pub mod selection;
pub mod setup;
pub mod shared;
pub mod sleep;
pub mod status;
pub mod switching;
pub mod types;
pub mod vm_guard;
pub mod welcome;

pub use error::{Error, Result};
pub use report::{DiagnosticReport, ReportBuilder};
pub use types::*;

/// Collect a full Phase 1 diagnostic report from the running system.
pub fn collect_report() -> Result<DiagnosticReport> {
    ReportBuilder::new().collect()
}

/// Local time in RFC 3339 form.
pub fn timestamp() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}
