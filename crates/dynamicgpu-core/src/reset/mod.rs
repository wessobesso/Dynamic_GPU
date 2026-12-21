//! Phase 2 reset diagnostics.
//!
//! Operations are split into three categories that must not be combined
//! into one automatic action:
//!
//! - **A. Read-only:** discovery, preflight, verification, bus-reset safety
//! - **B. Planning:** FLR test plan, confirmation token
//! - **C. Hardware-changing:** unbind / FLR / rebind — only via [`executor::execute_flr_test`]
//!   after explicit confirmation, root privileges, and a passing preflight.

pub mod discovery;
pub mod executor;
pub mod preflight;
pub mod recovery;
pub mod report;
pub mod resources;
pub mod verification;

use serde::{Deserialize, Serialize};

use crate::error::Result;

pub use discovery::{discover_reset_capabilities, BusResetSafetyReport, ResetCapabilityReport};
pub use executor::{execute_flr_test, ExecuteRequest, ExecuteResult};
pub use preflight::{run_preflight, PreflightReport};
pub use recovery::{attempt_safe_recovery, RecoveryReport};
pub use report::{
    generate_flr_plan, load_phase2_summary, write_baseline, write_phase2_summary, FlrTestPlan,
    Phase2Summary,
};
pub use resources::{
    analyze_dependencies, investigate_resource_usage, DependencyAnalysis, ResourceUsageReport,
};
pub use verification::{verify_current_state, VerificationReport};

/// Default NVIDIA VGA function on the initial target laptop.
pub const DEFAULT_GPU_PCI: &str = "0000:02:00.0";
/// Default NVIDIA HD Audio function on the initial target laptop.
pub const DEFAULT_AUDIO_PCI: &str = "0000:02:00.1";

/// Confirmation token required before any FLR hardware operation.
pub fn flr_confirmation_token(gpu_pci: &str) -> String {
    format!("RESET-FLR-{gpu_pci}")
}

/// True when the current process has effective UID 0.
pub fn is_effective_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(2))
                .and_then(|euid| euid.parse::<u32>().ok())
        })
        .map(|euid| euid == 0)
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationCategory {
    ReadOnly,
    ReversiblePreparation,
    HardwareChanging,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciFunctionSnapshot {
    pub address: String,
    pub vendor: Option<u16>,
    pub device: Option<u16>,
    pub driver: Option<String>,
    pub iommu_group: Option<u32>,
    pub power_state: Option<String>,
    pub reset_methods: Vec<String>,
    pub reset_node_present: bool,
    pub config_readable: bool,
    pub config_vendor_device: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessHolder {
    pub pid: u32,
    pub user: Option<String>,
    pub comm: String,
    pub cmdline: String,
    pub source: String,
    pub devices: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NvidiaSmiSnapshot {
    pub available: bool,
    pub error: Option<String>,
    pub gpu_name: Option<String>,
    pub uuid: Option<String>,
    pub pci_bus_id: Option<String>,
    pub driver_version: Option<String>,
    pub memory_total_mib: Option<String>,
    pub memory_used_mib: Option<String>,
    pub utilization_gpu: Option<String>,
    pub temperature_c: Option<String>,
    pub pstate: Option<String>,
    pub display_active: Option<String>,
    pub gsp_firmware_version: Option<String>,
    pub vbios_version: Option<String>,
    pub processes: Vec<NvidiaSmiProcess>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NvidiaSmiProcess {
    pub pid: u32,
    pub process_type: String,
    pub name: String,
    pub memory: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KernelLogScan {
    pub source: String,
    pub accessible: bool,
    pub notes: Vec<String>,
    pub gsp_init_failures: Vec<String>,
    pub wpr2_messages: Vec<String>,
    pub firmware_boot_failures: Vec<String>,
    pub gpu_init_errors: Vec<String>,
    pub bar_firewall_errors: Vec<String>,
    pub pcie_config_failures: Vec<String>,
    pub nvidia_rm_errors: Vec<String>,
    pub xid_messages: Vec<String>,
}

impl KernelLogScan {
    pub fn has_relevant_failures(&self) -> bool {
        !self.gsp_init_failures.is_empty()
            || !self.wpr2_messages.is_empty()
            || !self.firmware_boot_failures.is_empty()
            || !self.gpu_init_errors.is_empty()
            || !self.bar_firewall_errors.is_empty()
            || !self.pcie_config_failures.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleRefcount {
    pub name: String,
    pub loaded: bool,
    pub refcnt: Option<u32>,
    pub holders: Vec<String>,
}

/// Public read-only entry used by `dynamicgpu reset capabilities`.
pub fn capabilities() -> Result<ResetCapabilityReport> {
    discover_reset_capabilities(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI)
}

/// Public read-only entry used by `dynamicgpu reset preflight`.
pub fn preflight() -> Result<PreflightReport> {
    run_preflight(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI)
}

/// Public read-only entry used by `dynamicgpu reset verify`.
pub fn verify() -> Result<VerificationReport> {
    verify_current_state(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI, None)
}
