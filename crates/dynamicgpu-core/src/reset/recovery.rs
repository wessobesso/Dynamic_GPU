//! Safe recovery after a failed reset test.
//!
//! Recovery never issues another reset and never reboots the machine.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::Result;

use super::discovery::snapshot_function;
use super::verification::{scan_kernel_logs, verify_current_state, VerificationReport};
use super::{is_effective_root, KernelLogScan, OperationCategory, PciFunctionSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryReport {
    pub generated_at: String,
    pub category: OperationCategory,
    pub gpu_pci: String,
    pub audio_pci: String,
    pub attempted: bool,
    pub actions: Vec<String>,
    pub gpu_before: PciFunctionSnapshot,
    pub audio_before: PciFunctionSnapshot,
    pub gpu_after: PciFunctionSnapshot,
    pub audio_after: PciFunctionSnapshot,
    pub verification: Option<VerificationReport>,
    pub kernel_logs: KernelLogScan,
    pub recovered: bool,
    pub power_cycle_may_be_required: bool,
    pub notes: Vec<String>,
}

/// Attempt documented rebind-only recovery. Never resets, never reboots.
pub fn attempt_safe_recovery(
    gpu_pci: &str,
    audio_pci: &str,
    original_gpu_driver: Option<&str>,
    original_audio_driver: Option<&str>,
    original_reset_method: Option<&str>,
) -> Result<RecoveryReport> {
    let gpu_before = snapshot_function(gpu_pci);
    let audio_before = snapshot_function(audio_pci);
    let mut actions = Vec::new();
    let mut notes = Vec::new();

    if !is_effective_root() {
        notes.push("Recovery hardware actions require root; recording state only.".into());
        let verification = verify_current_state(gpu_pci, audio_pci, None).ok();
        let power_cycle_may_be_required = !gpu_before.config_readable;
        return Ok(RecoveryReport {
            generated_at: chrono::Local::now().to_rfc3339(),
            category: OperationCategory::HardwareChanging,
            gpu_pci: gpu_pci.into(),
            audio_pci: audio_pci.into(),
            attempted: false,
            actions,
            gpu_after: gpu_before.clone(),
            audio_after: audio_before.clone(),
            gpu_before,
            audio_before,
            verification,
            kernel_logs: scan_kernel_logs(None),
            recovered: false,
            power_cycle_may_be_required,
            notes,
        });
    }

    if let Some(method) = original_reset_method {
        match write_reset_method(gpu_pci, method) {
            Ok(()) => actions.push(format!("restored reset_method to '{method}'")),
            Err(e) => notes.push(format!("failed to restore reset_method: {e}")),
        }
    }

    if gpu_before.driver.is_none() {
        let driver = original_gpu_driver.unwrap_or("nvidia");
        match bind_driver(driver, gpu_pci) {
            Ok(()) => {
                actions.push(format!("bound {gpu_pci} to {driver}"));
                thread::sleep(Duration::from_millis(500));
            }
            Err(e) => notes.push(format!("GPU rebind failed: {e}")),
        }
    } else {
        actions.push(format!(
            "GPU already bound to {}",
            gpu_before.driver.as_deref().unwrap_or("unknown")
        ));
    }

    if audio_before.driver.is_none() {
        let driver = original_audio_driver.unwrap_or("snd_hda_intel");
        match bind_driver(driver, audio_pci) {
            Ok(()) => actions.push(format!("bound {audio_pci} to {driver}")),
            Err(e) => notes.push(format!("audio rebind failed: {e}")),
        }
    }

    let gpu_after = snapshot_function(gpu_pci);
    let audio_after = snapshot_function(audio_pci);
    let verification = verify_current_state(gpu_pci, audio_pci, None).ok();
    let recovered = verification
        .as_ref()
        .map(|v| v.overall_operational)
        .unwrap_or(false);
    let power_cycle_may_be_required = !gpu_after.config_readable
        || verification
            .as_ref()
            .map(|v| v.kernel_logs.has_relevant_failures() || !v.gsp_initialized)
            .unwrap_or(true);

    if power_cycle_may_be_required && !recovered {
        notes.push(
            "Safe rebind did not restore a verified operational GPU. A complete laptop power cycle may be required. DynamicGPU will not reboot automatically."
                .into(),
        );
    }
    notes.push("Recovery never issues a second reset and never power-cycles the laptop.".into());

    Ok(RecoveryReport {
        generated_at: chrono::Local::now().to_rfc3339(),
        category: OperationCategory::HardwareChanging,
        gpu_pci: gpu_pci.into(),
        audio_pci: audio_pci.into(),
        attempted: true,
        actions,
        gpu_before,
        audio_before,
        gpu_after,
        audio_after,
        verification,
        kernel_logs: scan_kernel_logs(None),
        recovered,
        power_cycle_may_be_required,
        notes,
    })
}

pub fn write_reset_method(gpu_pci: &str, method: &str) -> Result<()> {
    let path = Path::new("/sys/bus/pci/devices")
        .join(gpu_pci)
        .join("reset_method");
    fs::write(&path, format!("{method}\n")).map_err(|e| crate::error::Error::io(&path, e))
}

pub fn bind_driver(driver: &str, pci: &str) -> Result<()> {
    let path = Path::new("/sys/bus/pci/drivers").join(driver).join("bind");
    fs::write(&path, format!("{pci}\n")).map_err(|e| crate::error::Error::io(&path, e))
}

pub fn unbind_driver(driver: &str, pci: &str) -> Result<()> {
    let path = Path::new("/sys/bus/pci/drivers")
        .join(driver)
        .join("unbind");
    fs::write(&path, format!("{pci}\n")).map_err(|e| crate::error::Error::io(&path, e))
}
