//! Phase 2 report and FLR test-plan generation.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

use super::discovery::{discover_reset_capabilities, BusResetSafetyReport, ResetCapabilityReport};
use super::executor::ExecuteResult;
use super::preflight::{run_preflight, PreflightReport};
use super::verification::{verify_current_state, VerificationReport};
use super::{flr_confirmation_token, OperationCategory, DEFAULT_AUDIO_PCI, DEFAULT_GPU_PCI};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlrPlanStep {
    pub index: u32,
    pub category: OperationCategory,
    pub action: String,
    pub mutates_hardware: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlrTestPlan {
    pub generated_at: String,
    pub gpu_pci: String,
    pub audio_pci: String,
    pub method: String,
    pub confirmation_token: String,
    pub executable_now: bool,
    pub blockers: Vec<String>,
    pub steps: Vec<FlrPlanStep>,
    pub forbidden: Vec<String>,
    pub bus_reset: BusResetSafetyReport,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Phase2Summary {
    pub generated_at: String,
    pub kernel_release: String,
    pub nvidia_driver_version: Option<String>,
    pub gpu_pci: String,
    pub capabilities: Option<ResetCapabilityReport>,
    pub preflight: Option<PreflightReport>,
    pub verification: Option<VerificationReport>,
    pub flr_tests: Vec<String>,
    pub first_flr_succeeded: bool,
    pub notes: Vec<String>,
}

pub fn generate_flr_plan(gpu_pci: &str, audio_pci: &str) -> Result<FlrTestPlan> {
    let caps = discover_reset_capabilities(gpu_pci, audio_pci)?;
    let preflight = run_preflight(gpu_pci, audio_pci)?;
    let token = flr_confirmation_token(gpu_pci);
    let steps = vec![
        step(
            1,
            OperationCategory::ReadOnly,
            "Capture complete baseline (PCI, drivers, DRM, nvidia-smi, kernel logs)",
            false,
        ),
        step(
            2,
            OperationCategory::ReadOnly,
            "Confirm no NVIDIA applications or processes are using the GPU",
            false,
        ),
        step(
            3,
            OperationCategory::ReadOnly,
            "Confirm the GPU is not driving an active display",
            false,
        ),
        step(
            4,
            OperationCategory::ReadOnly,
            "Confirm no VM/VFIO is using either PCI function",
            false,
        ),
        step(
            5,
            OperationCategory::ReadOnly,
            "Verify GPU and audio current driver bindings",
            false,
        ),
        step(
            6,
            OperationCategory::HardwareChanging,
            "Unbind audio function if bound",
            true,
        ),
        step(
            7,
            OperationCategory::HardwareChanging,
            "Unbind NVIDIA GPU from nvidia (only after DRM/modeset refcounts are zero)",
            true,
        ),
        step(
            8,
            OperationCategory::HardwareChanging,
            "Set reset_method to flr exclusively and verify the value",
            true,
        ),
        step(
            9,
            OperationCategory::HardwareChanging,
            "Execute exactly one sysfs PCI reset",
            true,
        ),
        step(
            10,
            OperationCategory::ReadOnly,
            "Record reset result, PCI accessibility, and kernel messages",
            false,
        ),
        step(
            11,
            OperationCategory::HardwareChanging,
            "Rebind NVIDIA GPU and idle DRM stack",
            true,
        ),
        step(
            12,
            OperationCategory::ReadOnly,
            "Verify NVIDIA initialization, memory, telemetry, and GSP firmware separately",
            false,
        ),
        step(
            13,
            OperationCategory::HardwareChanging,
            "Rebind audio function",
            true,
        ),
        step(
            14,
            OperationCategory::ReadOnly,
            "Verify both PCI functions are operational",
            false,
        ),
    ];

    Ok(FlrTestPlan {
        generated_at: chrono::Local::now().to_rfc3339(),
        gpu_pci: gpu_pci.into(),
        audio_pci: audio_pci.into(),
        method: "flr".into(),
        confirmation_token: token,
        executable_now: preflight.passed,
        blockers: preflight.blockers.clone(),
        steps,
        forbidden: vec![
            "Do not execute a bus reset during the FLR test.".into(),
            "Do not fall back to another reset method.".into(),
            "Do not retry a failed reset automatically.".into(),
            "Do not unload the nvidia kernel module blindly.".into(),
            "Do not reset the GPU while a driver still owns it.".into(),
            "Do not treat a successful sysfs write as successful hardware recovery.".into(),
            "Do not kill processes to free the GPU.".into(),
            "Do not reboot the laptop automatically.".into(),
        ],
        bus_reset: caps.bus_reset_safety,
        notes: vec![
            "This plan does not execute hardware operations.".into(),
            format!(
                "A later confirmed command is required: sudo dynamicgpu reset test --method flr --confirm {}",
                flr_confirmation_token(gpu_pci)
            ),
            "Repeated FLR cycles are allowed only after the first FLR test succeeds.".into(),
        ],
    })
}

fn step(index: u32, category: OperationCategory, action: &str, mutates: bool) -> FlrPlanStep {
    FlrPlanStep {
        index,
        category,
        action: action.into(),
        mutates_hardware: mutates,
    }
}

pub fn phase2_dir() -> PathBuf {
    PathBuf::from("reports/phase2")
}

pub fn write_json(path: impl AsRef<Path>, value: &impl Serialize) -> Result<()> {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let body = serde_json::to_string_pretty(value)
        .map_err(|e| Error::Message(format!("JSON serialize failed: {e}")))?;
    fs::write(path, body).map_err(|e| Error::io(path, e))
}

pub fn write_baseline() -> Result<PreflightReport> {
    let preflight = run_preflight(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI)?;
    write_json(phase2_dir().join("baseline.json"), &preflight)?;
    Ok(preflight)
}

pub fn write_flr_result(result: &ExecuteResult) -> Result<PathBuf> {
    let name = format!("flr-test-{:02}.json", result.cycle_index);
    let path = phase2_dir().join(&name);
    write_json(&path, result)?;
    if let Some(recovery) = &result.recovery {
        write_json(phase2_dir().join("recovery.json"), recovery)?;
    }
    Ok(path)
}

pub fn next_flr_index() -> u32 {
    let dir = phase2_dir();
    let mut max = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(rest) = name.strip_prefix("flr-test-") {
                if let Some(num) = rest.strip_suffix(".json") {
                    if let Ok(n) = num.parse::<u32>() {
                        max = max.max(n);
                    }
                }
            }
        }
    }
    max + 1
}

pub fn first_flr_succeeded() -> bool {
    let path = phase2_dir().join("flr-test-01.json");
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    serde_json::from_str::<ExecuteResult>(&text)
        .map(|r| r.success)
        .unwrap_or(false)
}

pub fn write_phase2_summary() -> Result<Phase2Summary> {
    let caps = discover_reset_capabilities(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI).ok();
    let preflight = run_preflight(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI).ok();
    let verification = verify_current_state(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI, None).ok();
    let mut flr_tests = Vec::new();
    if let Ok(entries) = fs::read_dir(phase2_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("flr-test-") && name.ends_with(".json") {
                flr_tests.push(name);
            }
        }
    }
    flr_tests.sort();
    let summary = Phase2Summary {
        generated_at: chrono::Local::now().to_rfc3339(),
        kernel_release: crate::discovery::sysfs::read_optional("/proc/sys/kernel/osrelease")
            .unwrap_or_else(|| "unknown".into()),
        nvidia_driver_version: crate::discovery::sysfs::read_optional("/sys/module/nvidia/version"),
        gpu_pci: DEFAULT_GPU_PCI.into(),
        first_flr_succeeded: first_flr_succeeded(),
        capabilities: caps,
        preflight,
        verification,
        flr_tests,
        notes: vec![
            "Phase 2 summary is generated from read-only inspection plus any previously recorded FLR results.".into(),
            "No bus reset has been executed by this software.".into(),
        ],
    };
    write_json(phase2_dir().join("phase2-summary.json"), &summary)?;
    fs::write(
        phase2_dir().join("phase2-summary.txt"),
        summary_text(&summary),
    )
    .map_err(|e| Error::io(phase2_dir().join("phase2-summary.txt"), e))?;
    Ok(summary)
}

pub fn load_phase2_summary() -> Result<Phase2Summary> {
    write_phase2_summary()
}

pub fn summary_text(summary: &Phase2Summary) -> String {
    let mut out = String::new();
    out.push_str("=== DynamicGPU Phase 2 Reset Diagnostics ===\n");
    out.push_str(&format!("Generated: {}\n", summary.generated_at));
    out.push_str(&format!("Kernel: {}\n", summary.kernel_release));
    out.push_str(&format!(
        "NVIDIA driver: {}\n",
        summary
            .nvidia_driver_version
            .as_deref()
            .unwrap_or("unknown")
    ));
    out.push_str(&format!("GPU: {}\n\n", summary.gpu_pci));
    if let Some(caps) = &summary.capabilities {
        out.push_str(&format!(
            "Reset methods: {}\nFLR advertised: {}\nBus reset advertised: {} (not executable)\n",
            caps.gpu_reset_methods.join(", "),
            caps.flr_advertised,
            caps.bus_advertised
        ));
        out.push_str(&format!(
            "Parent bridge: {}\nBus peers: {}\n\n",
            caps.parent_bridge.as_deref().unwrap_or("unknown"),
            caps.devices_on_gpu_bus.join(", ")
        ));
    }
    if let Some(pre) = &summary.preflight {
        out.push_str(&format!("Preflight passed: {}\n", pre.passed));
        for b in &pre.blockers {
            out.push_str(&format!("  BLOCK: {b}\n"));
        }
        for w in &pre.warnings {
            out.push_str(&format!("  WARN: {w}\n"));
        }
        out.push('\n');
    }
    if let Some(ver) = &summary.verification {
        out.push_str("Current verification:\n");
        out.push_str(&format!(
            "  PCIe accessible: {}\n  NVIDIA bound: {}\n  nvidia-smi: {}\n  driver initialized: {}\n  GSP initialized: {}\n  audio bound: {}\n  operational: {}\n  WPR2 independently verified: {}\n\n",
            ver.pcie_device_accessible,
            ver.nvidia_driver_bound,
            ver.nvidia_smi_lists_gpu,
            ver.nvidia_driver_initialized,
            ver.gsp_initialized,
            ver.audio_bound,
            ver.overall_operational,
            ver.wpr2_cleared_independently_verified
        ));
    }
    out.push_str(&format!(
        "Recorded FLR tests: {}\nFirst FLR succeeded: {}\n",
        if summary.flr_tests.is_empty() {
            "(none)".into()
        } else {
            summary.flr_tests.join(", ")
        },
        summary.first_flr_succeeded
    ));
    out
}

pub fn plan_text(plan: &FlrTestPlan) -> String {
    let mut out = String::new();
    out.push_str("=== FLR Test Plan (not executed) ===\n");
    out.push_str(&format!(
        "GPU: {}  Audio: {}\n",
        plan.gpu_pci, plan.audio_pci
    ));
    out.push_str(&format!("Method: {}\n", plan.method));
    out.push_str(&format!("Executable now: {}\n", plan.executable_now));
    out.push_str(&format!(
        "Confirmation token: {}\n\n",
        plan.confirmation_token
    ));
    if !plan.blockers.is_empty() {
        out.push_str("Blockers:\n");
        for b in &plan.blockers {
            out.push_str(&format!("  - {b}\n"));
        }
        out.push('\n');
    }
    out.push_str("Steps:\n");
    for s in &plan.steps {
        out.push_str(&format!(
            "  {}. [{}{}] {}\n",
            s.index,
            match s.category {
                OperationCategory::ReadOnly => "read-only",
                OperationCategory::ReversiblePreparation => "prepare",
                OperationCategory::HardwareChanging => "hardware",
            },
            if s.mutates_hardware { ", mutates" } else { "" },
            s.action
        ));
    }
    out.push_str("\nForbidden:\n");
    for f in &plan.forbidden {
        out.push_str(&format!("  - {f}\n"));
    }
    out.push_str("\nBus-reset safety (read-only):\n");
    for f in &plan.bus_reset.findings {
        out.push_str(&format!("  - {f}\n"));
    }
    out.push_str(&format!(
        "  executable: {}\n  reason: {}\n",
        plan.bus_reset.executable, plan.bus_reset.execution_blocked_reason
    ));
    out
}
