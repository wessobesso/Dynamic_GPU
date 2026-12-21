//! Confirmation-gated FLR execution.
//!
//! This module is the only place that may unbind drivers or write the PCI
//! reset node. It never falls back to bus reset and never retries a failed reset.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::discovery::sysfs;
use crate::error::{Error, Result};

use super::discovery::snapshot_function;
use super::preflight::{run_preflight, PreflightReport};
use super::recovery::{
    attempt_safe_recovery, bind_driver, unbind_driver, write_reset_method, RecoveryReport,
};
use super::verification::{scan_kernel_logs, verify_current_state, VerificationReport};
use super::{
    flr_confirmation_token, is_effective_root, KernelLogScan, OperationCategory,
    PciFunctionSnapshot,
};

#[derive(Debug, Clone)]
pub struct ExecuteRequest {
    pub gpu_pci: String,
    pub audio_pci: String,
    pub method: String,
    pub confirm: Option<String>,
    pub cycle_index: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteResult {
    pub generated_at: String,
    pub category: OperationCategory,
    pub executed: bool,
    pub refused_reason: Option<String>,
    pub gpu_pci: String,
    pub audio_pci: String,
    pub method: String,
    pub cycle_index: u32,
    pub kernel_release: String,
    pub nvidia_driver_version: Option<String>,
    pub gpu_identity: String,
    pub original_reset_method: Option<String>,
    pub reset_method_used: Option<String>,
    pub preflight: Option<PreflightReport>,
    pub before_gpu: Option<PciFunctionSnapshot>,
    pub before_audio: Option<PciFunctionSnapshot>,
    pub after_unbind_gpu: Option<PciFunctionSnapshot>,
    pub after_reset_gpu: Option<PciFunctionSnapshot>,
    pub after_gpu: Option<PciFunctionSnapshot>,
    pub after_audio: Option<PciFunctionSnapshot>,
    pub reset_write_ok: Option<bool>,
    pub reset_write_error: Option<String>,
    pub pcie_reset_succeeded: Option<bool>,
    pub verification_before: Option<VerificationReport>,
    pub verification_after: Option<VerificationReport>,
    pub kernel_logs_during: Option<KernelLogScan>,
    pub recovery: Option<RecoveryReport>,
    pub steps: Vec<String>,
    pub success: bool,
}

/// The last check before the hardware is touched: only a passed preflight
/// lets the test go on. Otherwise the result says so and nothing is done.
pub(crate) fn admit(preflight: PreflightReport, result: &mut ExecuteResult) -> bool {
    let passed = preflight.passed && preflight.blockers.is_empty();
    result.preflight = Some(preflight);
    if !passed {
        result.refused_reason = Some(
            "Preflight failed. No unbind, reset_method change, or reset was performed.".into(),
        );
    }
    passed
}

/// Execute exactly one FLR cycle after confirmation. Never executes a bus reset.
pub fn execute_flr_test(req: ExecuteRequest) -> Result<ExecuteResult> {
    let kernel_release =
        sysfs::read_optional("/proc/sys/kernel/osrelease").unwrap_or_else(|| "unknown".into());
    let nvidia_driver_version = sysfs::read_optional("/sys/module/nvidia/version");
    let gpu_snap = snapshot_function(&req.gpu_pci);
    let gpu_identity = format!(
        "{}:{:04x}:{:04x}",
        req.gpu_pci,
        gpu_snap.vendor.unwrap_or(0),
        gpu_snap.device.unwrap_or(0)
    );

    let mut result = ExecuteResult {
        generated_at: chrono::Local::now().to_rfc3339(),
        category: OperationCategory::HardwareChanging,
        executed: false,
        refused_reason: None,
        gpu_pci: req.gpu_pci.clone(),
        audio_pci: req.audio_pci.clone(),
        method: req.method.clone(),
        cycle_index: req.cycle_index,
        kernel_release,
        nvidia_driver_version,
        gpu_identity,
        original_reset_method: sysfs::read_optional(
            sysfs::pci_device_path(&req.gpu_pci).join("reset_method"),
        ),
        reset_method_used: None,
        preflight: None,
        verification_before: verify_current_state(&req.gpu_pci, &req.audio_pci, None).ok(),
        verification_after: None,
        before_gpu: Some(gpu_snap),
        before_audio: Some(snapshot_function(&req.audio_pci)),
        after_unbind_gpu: None,
        after_reset_gpu: None,
        after_gpu: None,
        after_audio: None,
        reset_write_ok: None,
        reset_write_error: None,
        pcie_reset_succeeded: None,
        kernel_logs_during: None,
        recovery: None,
        steps: Vec::new(),
        success: false,
    };

    // Like switching, a real reset needs a build made for hardware tests.
    if !cfg!(feature = "physical-switching") {
        result.refused_reason =
            Some("This build cannot change devices, so no reset was performed.".into());
        return Ok(result);
    }

    if req.method != "flr" {
        result.refused_reason = Some(format!(
            "Reset method '{}' is not executable. Phase 2 hardware tests use FLR exclusively; bus reset is blocked.",
            req.method
        ));
        return Ok(result);
    }

    let expected = flr_confirmation_token(&req.gpu_pci);
    match req.confirm.as_deref() {
        Some(token) if token == expected => {}
        Some(_) => {
            result.refused_reason = Some(format!(
                "Confirmation token mismatch. Pass --confirm {expected}"
            ));
            return Ok(result);
        }
        None => {
            result.refused_reason = Some(format!(
                "Hardware FLR requires explicit confirmation: --confirm {expected}"
            ));
            return Ok(result);
        }
    }

    if !is_effective_root() {
        result.refused_reason = Some(
            "Hardware FLR requires root privileges. Re-run the confirmed test with sudo.".into(),
        );
        return Ok(result);
    }

    if !admit(run_preflight(&req.gpu_pci, &req.audio_pci)?, &mut result) {
        return Ok(result);
    }

    result.executed = true;
    let started = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let original_gpu_driver = result
        .before_gpu
        .as_ref()
        .and_then(|g| g.driver.clone())
        .unwrap_or_else(|| "nvidia".into());
    let original_audio_driver = result
        .before_audio
        .as_ref()
        .and_then(|a| a.driver.clone())
        .unwrap_or_else(|| "snd_hda_intel".into());
    let original_reset_method = result.original_reset_method.clone();

    // Unload idle DRM/modeset modules only if refcounts are already zero.
    if let Err(e) = unload_idle_nvidia_drm_stack(&mut result.steps) {
        return fail_and_recover(
            result,
            format!("failed to unload idle nvidia_drm stack: {e}"),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }

    if snapshot_function(&req.audio_pci).driver.is_some() {
        result.steps.push("unbind audio function".into());
        if let Err(e) = unbind_driver(&original_audio_driver, &req.audio_pci) {
            return fail_and_recover(
                result,
                format!("audio unbind failed: {e}"),
                &original_gpu_driver,
                &original_audio_driver,
                original_reset_method.as_deref(),
            );
        }
        if snapshot_function(&req.audio_pci).driver.is_some() {
            return fail_and_recover(
                result,
                "audio unbind write returned success but driver is still bound".into(),
                &original_gpu_driver,
                &original_audio_driver,
                original_reset_method.as_deref(),
            );
        }
    }

    result.steps.push("unbind NVIDIA GPU driver".into());
    if let Err(e) = unbind_driver(&original_gpu_driver, &req.gpu_pci) {
        return fail_and_recover(
            result,
            format!("GPU unbind failed: {e}"),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }
    let after_unbind = snapshot_function(&req.gpu_pci);
    result.after_unbind_gpu = Some(after_unbind.clone());
    if after_unbind.driver.is_some() {
        return fail_and_recover(
            result,
            "GPU unbind write returned success but a driver is still bound".into(),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }

    result
        .steps
        .push("set reset_method to flr exclusively".into());
    if let Err(e) = write_reset_method(&req.gpu_pci, "flr") {
        return fail_and_recover(
            result,
            format!("failed to set reset_method=flr: {e}"),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }
    let configured =
        sysfs::read_optional(sysfs::pci_device_path(&req.gpu_pci).join("reset_method"));
    result.reset_method_used = configured.clone();
    if configured.as_deref() != Some("flr") {
        return fail_and_recover(
            result,
            format!(
                "reset_method after write is {:?}, expected exactly 'flr' (refusing fallback)",
                configured
            ),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }

    result.steps.push("execute one sysfs FLR".into());
    let reset_path = Path::new("/sys/bus/pci/devices")
        .join(&req.gpu_pci)
        .join("reset");
    match fs::write(&reset_path, b"1\n") {
        Ok(()) => {
            result.reset_write_ok = Some(true);
        }
        Err(e) => {
            result.reset_write_ok = Some(false);
            result.reset_write_error = Some(e.to_string());
            return fail_and_recover(
                result,
                format!("FLR sysfs write failed: {e}"),
                &original_gpu_driver,
                &original_audio_driver,
                original_reset_method.as_deref(),
            );
        }
    }

    let accessible = wait_for_pci_access(&req.gpu_pci, Duration::from_secs(10));
    result.pcie_reset_succeeded = Some(accessible);
    result.after_reset_gpu = Some(snapshot_function(&req.gpu_pci));
    result.kernel_logs_during = Some(scan_kernel_logs(Some(&started)));
    if !accessible {
        return fail_and_recover(
            result,
            "PCI configuration space not accessible after FLR".into(),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }

    result.steps.push("rebind NVIDIA GPU".into());
    if let Err(e) = bind_driver(&original_gpu_driver, &req.gpu_pci) {
        return fail_and_recover(
            result,
            format!("NVIDIA rebind failed: {e}"),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }
    if let Err(e) = reload_nvidia_drm_stack(&mut result.steps) {
        result
            .steps
            .push(format!("warning: nvidia_drm reload: {e}"));
    }
    thread::sleep(Duration::from_secs(2));

    result.steps.push("rebind audio function".into());
    if let Err(e) = bind_driver(&original_audio_driver, &req.audio_pci) {
        return fail_and_recover(
            result,
            format!("audio rebind failed: {e}"),
            &original_gpu_driver,
            &original_audio_driver,
            original_reset_method.as_deref(),
        );
    }

    if let Some(method) = original_reset_method.as_deref() {
        let _ = write_reset_method(&req.gpu_pci, method);
        result
            .steps
            .push(format!("restored original reset_method '{method}'"));
    }

    result.after_gpu = Some(snapshot_function(&req.gpu_pci));
    result.after_audio = Some(snapshot_function(&req.audio_pci));
    let verification = verify_current_state(&req.gpu_pci, &req.audio_pci, Some(&started))?;
    let ok = verification.overall_operational && result.pcie_reset_succeeded == Some(true);
    result.verification_after = Some(verification);
    result.success = ok;
    if !ok {
        result.steps.push("verification failed after rebind".into());
        result.recovery = Some(attempt_safe_recovery(
            &req.gpu_pci,
            &req.audio_pci,
            Some(&original_gpu_driver),
            Some(&original_audio_driver),
            original_reset_method.as_deref(),
        )?);
    }
    Ok(result)
}

fn fail_and_recover(
    mut result: ExecuteResult,
    reason: String,
    gpu_driver: &str,
    audio_driver: &str,
    original_reset_method: Option<&str>,
) -> Result<ExecuteResult> {
    result.steps.push(format!("failure: {reason}"));
    result.success = false;
    result.refused_reason = Some(reason);
    result.recovery = Some(attempt_safe_recovery(
        &result.gpu_pci,
        &result.audio_pci,
        Some(gpu_driver),
        Some(audio_driver),
        original_reset_method,
    )?);
    result.after_gpu = Some(snapshot_function(&result.gpu_pci));
    result.after_audio = Some(snapshot_function(&result.audio_pci));
    result.verification_after = verify_current_state(&result.gpu_pci, &result.audio_pci, None).ok();
    Ok(result)
}

fn wait_for_pci_access(pci: &str, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        let snap = snapshot_function(pci);
        if snap.vendor == Some(0x10de) && snap.config_readable {
            return true;
        }
        thread::sleep(Duration::from_millis(200));
    }
    false
}

fn unload_idle_nvidia_drm_stack(steps: &mut Vec<String>) -> Result<()> {
    for module in ["nvidia_drm", "nvidia_modeset", "nvidia_uvm"] {
        let refcnt = sysfs::read_optional(format!("/sys/module/{module}/refcnt"))
            .and_then(|s| s.parse::<u32>().ok());
        if Path::new(&format!("/sys/module/{module}")).is_dir() {
            if refcnt.unwrap_or(1) != 0 {
                return Err(Error::Message(format!(
                    "{module} refcnt is {:?}; refusing to unload",
                    refcnt
                )));
            }
            steps.push(format!("rmmod {module} (refcnt 0)"));
            let status = Command::new("rmmod")
                .arg(module)
                .status()
                .map_err(|e| Error::Message(format!("rmmod {module}: {e}")))?;
            if !status.success() {
                return Err(Error::Message(format!("rmmod {module} failed")));
            }
        }
    }
    Ok(())
}

fn reload_nvidia_drm_stack(steps: &mut Vec<String>) -> Result<()> {
    for module in ["nvidia_modeset", "nvidia_drm"] {
        if !Path::new(&format!("/sys/module/{module}")).is_dir() {
            steps.push(format!("modprobe {module}"));
            let status = Command::new("modprobe")
                .arg(module)
                .status()
                .map_err(|e| Error::Message(format!("modprobe {module}: {e}")))?;
            if !status.success() {
                return Err(Error::Message(format!("modprobe {module} failed")));
            }
        }
    }
    Ok(())
}
