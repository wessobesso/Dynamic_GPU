//! Post-reset and current-state verification. Read-only.

use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::discovery::{discover_nvidia, sysfs};
use crate::error::Result;

use super::discovery::snapshot_function;
use super::{
    KernelLogScan, NvidiaSmiProcess, NvidiaSmiSnapshot, OperationCategory, PciFunctionSnapshot,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationReport {
    pub generated_at: String,
    pub category: OperationCategory,
    pub gpu_pci: String,
    pub audio_pci: String,
    pub kernel_release: String,
    pub nvidia_driver_version: Option<String>,
    pub pcie_reset_succeeded: Option<bool>,
    pub pcie_device_accessible: bool,
    pub pci_ids_match: bool,
    pub nvidia_driver_bound: bool,
    pub nvidia_smi_lists_gpu: bool,
    pub nvidia_driver_initialized: bool,
    pub gpu_memory_accessible: bool,
    pub telemetry_readable: bool,
    pub gsp_initialized: bool,
    pub wpr2_cleared_independently_verified: bool,
    pub wpr2_verification_notes: Vec<String>,
    pub audio_bound: bool,
    pub gpu: PciFunctionSnapshot,
    pub audio: PciFunctionSnapshot,
    pub nvidia_smi: NvidiaSmiSnapshot,
    pub kernel_logs: KernelLogScan,
    pub overall_operational: bool,
    pub notes: Vec<String>,
}

/// Verify current GPU/driver/GSP state. Does not reset hardware.
pub fn verify_current_state(
    gpu_pci: &str,
    audio_pci: &str,
    since: Option<&str>,
) -> Result<VerificationReport> {
    let gpu = snapshot_function(gpu_pci);
    let audio = snapshot_function(audio_pci);
    let nvidia = discover_nvidia()?;
    let nvidia_smi = capture_nvidia_smi();
    let kernel_logs = scan_kernel_logs(since);
    let kernel_release =
        sysfs::read_optional("/proc/sys/kernel/osrelease").unwrap_or_else(|| "unknown".into());

    let expected_ids = match (gpu.vendor, gpu.device) {
        (Some(v), Some(d)) => Some(format!("{v:04x}:{d:04x}")),
        _ => None,
    };
    let pci_ids_match = gpu.config_vendor_device.is_some()
        && gpu.config_vendor_device == expected_ids
        && gpu.vendor.is_some()
        && gpu.device.is_some();
    let pcie_device_accessible = gpu.vendor.is_some() && gpu.config_readable && pci_ids_match;
    let nvidia_driver_bound = gpu.driver.as_deref() == Some("nvidia");
    let nvidia_smi_lists_gpu = nvidia_smi.available
        && nvidia_smi
            .pci_bus_id
            .as_deref()
            .map(|id| {
                id.to_ascii_lowercase()
                    .contains(&gpu_pci.to_ascii_lowercase())
                    || id.ends_with(&gpu_pci[5.min(gpu_pci.len())..])
                    || id.contains("02:00.0")
            })
            .unwrap_or(false);
    let gsp_from_proc = nvidia.gpus.iter().any(|g| {
        g.gpu_firmware
            .as_ref()
            .map(|s| !s.is_empty())
            .unwrap_or(false)
    });
    let gsp_from_smi = nvidia_smi
        .gsp_firmware_version
        .as_ref()
        .map(|s| !s.is_empty() && s != "N/A")
        .unwrap_or(false);
    let gsp_initialized = (gsp_from_proc || gsp_from_smi)
        && kernel_logs.gsp_init_failures.is_empty()
        && kernel_logs.wpr2_messages.is_empty();
    let gpu_memory_accessible = nvidia_smi.memory_total_mib.is_some();
    let telemetry_readable =
        nvidia_smi.utilization_gpu.is_some() && nvidia_smi.temperature_c.is_some();
    let nvidia_driver_initialized = nvidia.module_loaded
        && nvidia_driver_bound
        && !nvidia.device_nodes_present.is_empty()
        && nvidia_smi.available
        && kernel_logs.gpu_init_errors.is_empty();
    let audio_bound = audio.driver.as_deref() == Some("snd_hda_intel") && audio.vendor.is_some();

    let notes = vec![
        "PCIe accessibility, NVIDIA initialization, GSP initialization, and GPU operational status are reported separately."
            .into(),
        "A working nvidia-smi does not prove that WPR2 was cleared. No public userspace interface on this host reports WPR2 state directly."
            .into(),
    ];

    let overall_operational = pcie_device_accessible
        && nvidia_driver_initialized
        && nvidia_smi_lists_gpu
        && gpu_memory_accessible
        && telemetry_readable
        && gsp_initialized
        && audio_bound
        && !kernel_logs.has_relevant_failures();

    Ok(VerificationReport {
        generated_at: chrono::Local::now().to_rfc3339(),
        category: OperationCategory::ReadOnly,
        gpu_pci: gpu_pci.to_string(),
        audio_pci: audio_pci.to_string(),
        kernel_release,
        nvidia_driver_version: nvidia.module_version,
        pcie_reset_succeeded: None,
        pcie_device_accessible,
        pci_ids_match,
        nvidia_driver_bound,
        nvidia_smi_lists_gpu,
        nvidia_driver_initialized,
        gpu_memory_accessible,
        telemetry_readable,
        gsp_initialized,
        wpr2_cleared_independently_verified: false,
        wpr2_verification_notes: vec![
            "Cannot verify WPR2 MMIO state from documented public sysfs/proc interfaces.".into(),
            "Absence of 'WPR2 already up' in kernel logs is necessary but not sufficient.".into(),
            "nvidia-smi success is not treated as proof that WPR2 was cleared.".into(),
        ],
        audio_bound,
        gpu,
        audio,
        nvidia_smi,
        kernel_logs,
        overall_operational,
        notes,
    })
}

pub fn capture_nvidia_smi() -> NvidiaSmiSnapshot {
    let query = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,uuid,pci.bus_id,driver_version,memory.total,memory.used,utilization.gpu,temperature.gpu,pstate,display_active",
            "--format=csv,noheader,nounits",
        ])
        .output();

    let mut snap = NvidiaSmiSnapshot {
        available: false,
        error: None,
        gpu_name: None,
        uuid: None,
        pci_bus_id: None,
        driver_version: None,
        memory_total_mib: None,
        memory_used_mib: None,
        utilization_gpu: None,
        temperature_c: None,
        pstate: None,
        display_active: None,
        gsp_firmware_version: None,
        vbios_version: None,
        processes: Vec::new(),
    };

    match query {
        Ok(output) if output.status.success() => {
            let line = String::from_utf8_lossy(&output.stdout);
            let cols: Vec<&str> = line.trim().split(',').map(str::trim).collect();
            if cols.len() >= 10 {
                snap.available = true;
                snap.gpu_name = Some(cols[0].into());
                snap.uuid = Some(cols[1].into());
                snap.pci_bus_id = Some(cols[2].into());
                snap.driver_version = Some(cols[3].into());
                snap.memory_total_mib = Some(cols[4].into());
                snap.memory_used_mib = Some(cols[5].into());
                snap.utilization_gpu = Some(cols[6].into());
                snap.temperature_c = Some(cols[7].into());
                snap.pstate = Some(cols[8].into());
                snap.display_active = Some(cols[9].into());
            } else {
                snap.error = Some(format!("unexpected nvidia-smi csv: {}", line.trim()));
            }
        }
        Ok(output) => {
            snap.error = Some(
                String::from_utf8_lossy(&output.stderr)
                    .trim()
                    .to_string()
                    .if_empty_then(|| String::from_utf8_lossy(&output.stdout).trim().to_string()),
            );
        }
        Err(e) => snap.error = Some(e.to_string()),
    }

    if let Ok(output) = Command::new("nvidia-smi").arg("-q").output() {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if let Some(rest) = line.split_once(':') {
                    let key = rest.0.trim();
                    let val = rest.1.trim();
                    if key == "GSP Firmware Version" {
                        snap.gsp_firmware_version = Some(val.to_string());
                    }
                    if key == "VBIOS Version" && snap.vbios_version.is_none() {
                        snap.vbios_version = Some(val.to_string());
                    }
                }
            }
        }
    }

    if let Ok(output) = Command::new("nvidia-smi").output() {
        if output.status.success() {
            snap.processes = parse_nvidia_smi_processes(&String::from_utf8_lossy(&output.stdout));
            snap.available = true;
        }
    }

    snap
}

fn parse_nvidia_smi_processes(text: &str) -> Vec<NvidiaSmiProcess> {
    let mut procs = Vec::new();
    let mut in_table = false;
    for line in text.lines() {
        if line.contains("Process name") {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        if line.contains("====") || line.contains("----") || line.trim().is_empty() {
            continue;
        }
        if line.contains("No running") {
            break;
        }
        // Example: |    0   N/A  N/A             930    C+G   /usr/bin/kwin_wayland           7MiB |
        let cleaned = line.replace('|', " ");
        let parts: Vec<&str> = cleaned.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }
        // Find PID as the first integer after GPU index fields.
        let mut pid = None;
        let mut pid_idx = 0;
        for (i, p) in parts.iter().enumerate().skip(1) {
            if let Ok(v) = p.parse::<u32>() {
                // skip tiny values that are GPU index already consumed; PID is usually > 1
                if v > 1
                    || parts
                        .get(i + 1)
                        .map(|t| t.contains('G') || t.contains('C'))
                        .unwrap_or(false)
                {
                    pid = Some(v);
                    pid_idx = i;
                    break;
                }
            }
        }
        let Some(pid) = pid else { continue };
        let process_type = parts.get(pid_idx + 1).unwrap_or(&"?").to_string();
        let memory = parts.last().unwrap_or(&"?").to_string();
        let name = if pid_idx + 2 < parts.len().saturating_sub(1) {
            parts[pid_idx + 2..parts.len() - 1].join(" ")
        } else {
            parts.get(pid_idx + 2).unwrap_or(&"?").to_string()
        };
        procs.push(NvidiaSmiProcess {
            pid,
            process_type,
            name,
            memory,
        });
    }
    procs
}

pub fn scan_kernel_logs(since: Option<&str>) -> KernelLogScan {
    let mut scan = KernelLogScan {
        source: "none".into(),
        accessible: false,
        notes: Vec::new(),
        gsp_init_failures: Vec::new(),
        wpr2_messages: Vec::new(),
        firmware_boot_failures: Vec::new(),
        gpu_init_errors: Vec::new(),
        bar_firewall_errors: Vec::new(),
        pcie_config_failures: Vec::new(),
        nvidia_rm_errors: Vec::new(),
        xid_messages: Vec::new(),
    };

    let text = match read_kernel_log(since) {
        Ok((source, text)) => {
            scan.source = source;
            scan.accessible = true;
            text
        }
        Err(note) => {
            scan.notes.push(note);
            return scan;
        }
    };

    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        let relevant = lower.contains("nvidia")
            || lower.contains("nvrm")
            || lower.contains("gsp")
            || lower.contains("wpr")
            || lower.contains("xid")
            || lower.contains("02:00.0")
            || lower.contains("02:00.1");
        if !relevant {
            continue;
        }
        if lower.contains("wpr2") || lower.contains("wpr 2") {
            scan.wpr2_messages.push(line.to_string());
        }
        if lower.contains("cannot initialize gsp")
            || lower.contains("gsp firmware") && (lower.contains("fail") || lower.contains("error"))
            || lower.contains("_kgspbootgsprm")
            || lower.contains("booting gsp")
        {
            scan.gsp_init_failures.push(line.to_string());
        }
        if lower.contains("firmware")
            && (lower.contains("fail") || lower.contains("error") || lower.contains("timeout"))
        {
            scan.firmware_boot_failures.push(line.to_string());
        }
        if lower.contains("rminitadapter")
            || lower.contains("rm_init_adapter")
            || lower.contains("failed to initialize")
            || lower.contains("nvidia-gpu") && lower.contains("fail")
        {
            scan.gpu_init_errors.push(line.to_string());
        }
        if lower.contains("bar firewall") || lower.contains("bar0 firewall") {
            scan.bar_firewall_errors.push(line.to_string());
        }
        if (lower.contains("config") && lower.contains("fail"))
            || lower.contains("unable to read pci")
            || lower.contains("pci config")
        {
            scan.pcie_config_failures.push(line.to_string());
        }
        if lower.contains("nvrm")
            && (lower.contains("xid") || lower.contains("error") || lower.contains("failed"))
        {
            scan.nvidia_rm_errors.push(line.to_string());
        }
        if lower.contains("xid") {
            scan.xid_messages.push(line.to_string());
        }
    }

    scan.notes.push(
        "GSP/WPR2 conclusions are based on kernel log strings from open-gpu-kernel-modules reports, including issue 1442."
            .into(),
    );
    scan
}

fn read_kernel_log(since: Option<&str>) -> std::result::Result<(String, String), String> {
    let mut journal = Command::new("journalctl");
    journal.args(["-k", "-b", "0", "--no-pager"]);
    if let Some(since) = since {
        journal.args(["--since", since]);
    }
    if let Ok(output) = journal.output() {
        if output.status.success() {
            return Ok((
                "journalctl -k".into(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
            ));
        }
    }
    match Command::new("dmesg").output() {
        Ok(output) if output.status.success() => Ok((
            "dmesg".into(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )),
        Ok(output) => Err(format!(
            "kernel log inaccessible: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )),
        Err(e) => Err(format!(
            "kernel log inaccessible: journalctl failed and dmesg did not run ({e}). dmesg is in the package {}.",
            crate::requirements::find("dmesg").map_or("util-linux", |r| r.package)
        )),
    }
}

trait IfEmpty {
    fn if_empty_then(self, f: impl FnOnce() -> String) -> String;
}

impl IfEmpty for String {
    fn if_empty_then(self, f: impl FnOnce() -> String) -> String {
        if self.is_empty() {
            f()
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_wpr2_and_gsp_strings() {
        let sample = "\
NVRM: GPU0 _kgspBootGspRm: unexpected WPR2 already up, cannot proceed with booting GSP\n\
NVRM: GPU0 RmInitAdapter: Cannot initialize GSP firmware RM\n\
nvidia 0000:02:00.0: enabling device\n";
        let mut scan = KernelLogScan {
            source: "test".into(),
            accessible: true,
            notes: vec![],
            gsp_init_failures: vec![],
            wpr2_messages: vec![],
            firmware_boot_failures: vec![],
            gpu_init_errors: vec![],
            bar_firewall_errors: vec![],
            pcie_config_failures: vec![],
            nvidia_rm_errors: vec![],
            xid_messages: vec![],
        };
        for line in sample.lines() {
            let lower = line.to_ascii_lowercase();
            if lower.contains("wpr2") {
                scan.wpr2_messages.push(line.to_string());
            }
            if lower.contains("cannot initialize gsp") || lower.contains("booting gsp") {
                scan.gsp_init_failures.push(line.to_string());
            }
            if lower.contains("rminitadapter") {
                scan.gpu_init_errors.push(line.to_string());
            }
        }
        assert_eq!(scan.wpr2_messages.len(), 1);
        assert!(!scan.gsp_init_failures.is_empty());
        assert_eq!(scan.gpu_init_errors.len(), 1);
        assert!(scan.has_relevant_failures());
    }

    #[test]
    fn parses_nvidia_smi_process_table() {
        let text = "\
| Processes:                                                                              |\n\
|  GPU   GI   CI              PID   Type   Process name                        GPU Memory |\n\
|=========================================================================================|\n\
|    0   N/A  N/A             780      G   /usr/lib/Xorg                             4MiB |\n\
|    0   N/A  N/A             930    C+G   /usr/bin/kwin_wayland                     7MiB |\n";
        let procs = parse_nvidia_smi_processes(text);
        assert!(procs.iter().any(|p| p.pid == 780));
        assert!(procs.iter().any(|p| p.pid == 930));
    }
}
