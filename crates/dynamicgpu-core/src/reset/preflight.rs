//! Read-only preflight for reset diagnostics.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::discovery::{discover_drm, discover_nvidia, sysfs, SystemRoot};
use crate::error::Result;
use crate::requirements::{self, Need};

use super::discovery::{discover_reset_capabilities, snapshot_function, ResetCapabilityReport};
use super::verification::{capture_nvidia_smi, scan_kernel_logs};
use super::{
    is_effective_root, KernelLogScan, ModuleRefcount, NvidiaSmiSnapshot, OperationCategory,
    PciFunctionSnapshot, ProcessHolder,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreflightReport {
    pub generated_at: String,
    pub category: OperationCategory,
    pub gpu_pci: String,
    pub audio_pci: String,
    pub passed: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub privilege_root: bool,
    pub gpu: PciFunctionSnapshot,
    pub audio: PciFunctionSnapshot,
    pub capabilities: ResetCapabilityReport,
    pub nvidia_smi: NvidiaSmiSnapshot,
    pub gpu_processes: Vec<ProcessHolder>,
    pub audio_processes: Vec<ProcessHolder>,
    pub drm_card: Option<String>,
    pub drm_render_node: Option<String>,
    pub nvidia_connectors_active: Vec<String>,
    pub gpu_driving_display: bool,
    pub vm_indicators: Vec<String>,
    pub modules: Vec<ModuleRefcount>,
    pub kernel_logs: KernelLogScan,
    pub fd_scan_incomplete: bool,
    pub notes: Vec<String>,
}

/// Inspect whether a reset test could run. Never unbinds, resets, or kills processes.
pub fn run_preflight(gpu_pci: &str, audio_pci: &str) -> Result<PreflightReport> {
    let capabilities = discover_reset_capabilities(gpu_pci, audio_pci)?;
    let gpu = snapshot_function(gpu_pci);
    let audio = snapshot_function(audio_pci);
    let nvidia = discover_nvidia()?;
    let drm = discover_drm()?;
    let nvidia_smi = capture_nvidia_smi();
    let kernel_logs = scan_kernel_logs(None);

    let drm_card = drm
        .iter()
        .find(|c| c.pci_address.as_deref() == Some(gpu_pci));
    let drm_card_name = drm_card.map(|c| c.name.clone());
    let drm_render_node = drm_card.and_then(|c| c.render_node.clone());

    let nvidia_connectors_active: Vec<String> = drm_card
        .map(|c| {
            c.connectors
                .iter()
                .filter(|conn| {
                    conn.status.as_deref() == Some("connected")
                        || conn.enabled.as_deref() == Some("enabled")
                })
                .map(|conn| {
                    format!(
                        "{} status={} enabled={}",
                        conn.name,
                        conn.status.as_deref().unwrap_or("?"),
                        conn.enabled.as_deref().unwrap_or("?")
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let gpu_driving_display = !nvidia_connectors_active.is_empty();

    let mut device_paths = vec![
        "/dev/nvidia0".into(),
        "/dev/nvidiactl".into(),
        "/dev/nvidia-modeset".into(),
        "/dev/nvidia-uvm".into(),
        "/dev/nvidia-uvm-tools".into(),
    ];
    if let Some(card) = &drm_card_name {
        device_paths.push(format!("/dev/dri/{card}"));
    }
    if let Some(render) = &drm_render_node {
        device_paths.push(render.clone());
    }

    let (mut gpu_processes, fd_scan_incomplete) = scan_device_holders(&device_paths);
    merge_nvidia_smi_processes(&mut gpu_processes, &nvidia_smi);

    let audio_nodes = nvidia_audio_nodes(audio_pci);
    let (audio_processes, audio_fd_incomplete) = scan_device_holders(&audio_nodes);

    let live = SystemRoot::live();
    let vm_indicators = detect_vm_indicators(&live, gpu_pci, audio_pci);
    let modules = module_refcounts(&[
        "nvidia",
        "nvidia_modeset",
        "nvidia_drm",
        "nvidia_uvm",
        "snd_hda_intel",
    ]);

    let mut report = PreflightReport {
        generated_at: chrono::Local::now().to_rfc3339(),
        category: OperationCategory::ReadOnly,
        gpu_pci: gpu_pci.to_string(),
        audio_pci: audio_pci.to_string(),
        passed: false,
        blockers: Vec::new(),
        warnings: Vec::new(),
        privilege_root: is_effective_root(),
        gpu,
        audio,
        capabilities,
        nvidia_smi,
        gpu_processes,
        audio_processes,
        drm_card: drm_card_name,
        drm_render_node,
        nvidia_connectors_active,
        gpu_driving_display,
        vm_indicators,
        modules,
        kernel_logs,
        fd_scan_incomplete,
        notes: Vec::new(),
    };
    let nvidia = NvidiaState {
        module_loaded: nvidia.module_loaded,
        device_nodes_present: nvidia.device_nodes_present,
    };
    judge(&mut report, &live, &nvidia, audio_fd_incomplete);
    Ok(report)
}

/// What `judge` needs about the NVIDIA driver besides the report itself.
pub(crate) struct NvidiaState {
    pub module_loaded: bool,
    pub device_nodes_present: Vec<String>,
}

/// Decides from what was observed whether a reset test may run: fills in
/// blockers, warnings, notes and `passed`. The tools it needs are looked for
/// in `root`.
pub(crate) fn judge(
    report: &mut PreflightReport,
    root: &SystemRoot,
    nvidia: &NvidiaState,
    audio_fd_incomplete: bool,
) {
    let PreflightReport {
        gpu_pci,
        gpu,
        audio,
        capabilities,
        nvidia_smi,
        gpu_processes,
        audio_processes,
        nvidia_connectors_active,
        gpu_driving_display,
        vm_indicators,
        modules,
        kernel_logs,
        fd_scan_incomplete,
        privilege_root,
        ..
    } = &*report;
    let (gpu_driving_display, fd_scan_incomplete, privilege_root) =
        (*gpu_driving_display, *fd_scan_incomplete, *privilege_root);
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    let mut notes = Vec::new();
    tools(root, &mut blockers, &mut warnings);

    if gpu.vendor != Some(0x10de) {
        blockers.push(format!(
            "PCI {gpu_pci} vendor is {:?}, expected NVIDIA 0x10de",
            gpu.vendor
        ));
    }
    if !gpu.reset_node_present {
        blockers.push(format!("PCI {gpu_pci} has no sysfs reset node"));
    }
    if !capabilities.flr_advertised {
        blockers.push("FLR is not advertised in reset_method".into());
    }
    if gpu.driver.as_deref() != Some("nvidia") {
        blockers.push(format!(
            "GPU driver is {:?}, expected nvidia for a host-owned FLR test",
            gpu.driver
        ));
    }
    if audio.driver.as_deref() != Some("snd_hda_intel") && audio.driver.is_some() {
        warnings.push(format!(
            "Audio driver is {:?}; expected snd_hda_intel",
            audio.driver
        ));
    }
    if !gpu.config_readable {
        blockers.push("PCI configuration space is not readable".into());
    }
    if !nvidia.module_loaded {
        blockers.push("NVIDIA kernel module is not loaded".into());
    }
    if nvidia.device_nodes_present.is_empty() {
        blockers.push("NVIDIA device nodes are missing".into());
    }
    if !nvidia_smi.available {
        blockers.push(format!(
            "nvidia-smi is not usable: {}",
            nvidia_smi.error.as_deref().unwrap_or("unknown error")
        ));
    }
    if gpu_driving_display {
        blockers.push(format!(
            "NVIDIA GPU appears to be driving a display: {}",
            nvidia_connectors_active.join(", ")
        ));
    }
    if !gpu_processes.is_empty() {
        let summary: Vec<String> = gpu_processes
            .iter()
            .map(|p| format!("{}:{} ({})", p.pid, p.comm, p.source))
            .collect();
        blockers.push(format!(
            "Processes are using the NVIDIA GPU: {}",
            summary.join(", ")
        ));
    }
    if !vm_indicators.is_empty() {
        blockers.push(format!(
            "Possible VM/VFIO use of the GPU functions: {}",
            vm_indicators.join("; ")
        ));
    }
    if let Some(drm_mod) = modules.iter().find(|m| m.name == "nvidia_drm") {
        if drm_mod.refcnt.unwrap_or(0) > 0 {
            blockers.push(format!(
                "nvidia_drm refcnt is {} — DRM clients still hold the NVIDIA device",
                drm_mod.refcnt.unwrap_or(0)
            ));
        }
    }
    if let Some(modeset) = modules.iter().find(|m| m.name == "nvidia_modeset") {
        if modeset.refcnt.unwrap_or(0) > 0 {
            blockers.push(format!(
                "nvidia_modeset refcnt is {} — cannot unbind safely while modeset is held",
                modeset.refcnt.unwrap_or(0)
            ));
        }
    }
    if !audio_processes.is_empty() {
        let summary: Vec<String> = audio_processes
            .iter()
            .map(|p| format!("{}:{}", p.pid, p.comm))
            .collect();
        warnings.push(format!(
            "Audio function is in use by: {}. Unbind may fail until those clients release the device.",
            summary.join(", ")
        ));
    }
    if fd_scan_incomplete || audio_fd_incomplete {
        warnings.push(
            "Some /proc/*/fd directories were unreadable; process detection may be incomplete without elevated privileges."
                .into(),
        );
    }
    if !privilege_root {
        warnings.push(
            "Current process is not root. Read-only preflight is allowed; hardware FLR requires root."
                .into(),
        );
    }
    if kernel_logs.has_relevant_failures() {
        warnings.push(
            "Kernel logs already contain GSP/WPR2/init-related messages; review them before any reset."
                .into(),
        );
    }

    notes.push(
        "Preflight never kills processes. Blocking clients must release the GPU before a later confirmed test."
            .into(),
    );
    notes.push(
        "NVIDIA connectors being disconnected does not mean the GPU is unused; render offload clients still block reset."
            .into(),
    );
    notes.push(
        "This preflight does not bind VFIO or inspect a Windows guest beyond local QEMU/VFIO indicators."
            .into(),
    );

    report.passed = blockers.is_empty();
    report.blockers = blockers;
    report.warnings = warnings;
    report.notes = notes;
}

fn merge_nvidia_smi_processes(holders: &mut Vec<ProcessHolder>, smi: &NvidiaSmiSnapshot) {
    for proc in &smi.processes {
        if holders.iter().any(|h| h.pid == proc.pid) {
            continue;
        }
        holders.push(ProcessHolder {
            pid: proc.pid,
            user: None,
            comm: proc.name.clone(),
            cmdline: proc.name.clone(),
            source: "nvidia-smi".into(),
            devices: vec!["nvidia-smi process list".into()],
        });
    }
}

fn scan_device_holders(paths: &[String]) -> (Vec<ProcessHolder>, bool) {
    let wanted: Vec<String> = paths
        .iter()
        .filter(|p| Path::new(p).exists())
        .cloned()
        .collect();
    let mut by_pid: BTreeMap<u32, ProcessHolder> = BTreeMap::new();
    let mut incomplete = false;

    let Ok(entries) = fs::read_dir("/proc") else {
        return (Vec::new(), true);
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid: u32 = match name.to_string_lossy().parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let fd_dir = entry.path().join("fd");
        let fds = match fs::read_dir(&fd_dir) {
            Ok(fds) => fds,
            Err(_) => {
                incomplete = true;
                continue;
            }
        };
        let mut hit_devices = Vec::new();
        for fd in fds.flatten() {
            if let Ok(target) = fs::read_link(fd.path()) {
                let t = target.to_string_lossy();
                if wanted
                    .iter()
                    .any(|w| t == *w || t.starts_with(&format!("{w} ")))
                {
                    hit_devices.push(t.into_owned());
                }
            }
        }
        if hit_devices.is_empty() {
            continue;
        }
        hit_devices.sort();
        hit_devices.dedup();
        by_pid.insert(
            pid,
            ProcessHolder {
                pid,
                user: read_status_uid(pid),
                comm: fs::read_to_string(entry.path().join("comm"))
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                cmdline: fs::read(entry.path().join("cmdline"))
                    .ok()
                    .map(|b| {
                        String::from_utf8_lossy(&b)
                            .replace('\0', " ")
                            .trim()
                            .to_string()
                    })
                    .unwrap_or_default(),
                source: "proc-fd".into(),
                devices: hit_devices,
            },
        );
    }

    // fuser supplements unreadable /proc entries when available.
    for path in &wanted {
        if let Ok(output) = Command::new("fuser").arg(path).output() {
            let text = String::from_utf8_lossy(&output.stdout);
            for tok in text.split_whitespace() {
                if let Ok(pid) = tok
                    .trim_end_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u32>()
                {
                    by_pid.entry(pid).or_insert_with(|| ProcessHolder {
                        pid,
                        user: read_status_uid(pid),
                        comm: fs::read_to_string(format!("/proc/{pid}/comm"))
                            .unwrap_or_default()
                            .trim()
                            .to_string(),
                        cmdline: String::new(),
                        source: "fuser".into(),
                        devices: vec![path.clone()],
                    });
                }
            }
        }
    }

    (by_pid.into_values().collect(), incomplete)
}

/// Tools from the shared list that this diagnostic uses: a missing one it
/// cannot do without blocks it, a missing optional one only makes it less complete.
pub(crate) fn tools(root: &SystemRoot, blockers: &mut Vec<String>, warnings: &mut Vec<String>) {
    for r in requirements::ALL
        .iter()
        .filter(|r| !requirements::present(root, r))
    {
        match r.need {
            Need::Operation(_) => blockers.push(requirements::missing_text(r)),
            Need::Diagnostic(_) => warnings.push(format!(
                "{}. This report may be less complete.",
                requirements::missing_text(r)
            )),
            _ => {}
        }
    }
}

fn read_status_uid(pid: u32) -> Option<String> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status.lines().find_map(|l| {
        l.strip_prefix("Uid:")
            .and_then(|rest| rest.split_whitespace().next())
            .map(str::to_string)
    })
}

fn nvidia_audio_nodes(audio_pci: &str) -> Vec<String> {
    let mut nodes = Vec::new();
    let sound = sysfs::pci_device_path(audio_pci).join("sound");
    if let Ok(cards) = fs::read_dir(&sound) {
        for card in cards.flatten() {
            let name = card.file_name().to_string_lossy().into_owned();
            if let Some(idx) = name.strip_prefix("card") {
                nodes.push(format!("/dev/snd/controlC{idx}"));
                if let Ok(devs) = fs::read_dir("/dev/snd") {
                    for dev in devs.flatten() {
                        let n = dev.file_name().to_string_lossy().into_owned();
                        if n.starts_with(&format!("pcmC{idx}")) {
                            nodes.push(format!("/dev/snd/{n}"));
                        }
                    }
                }
            }
        }
    }
    nodes
}

/// Signs that a VM may be using the GPU. Everything is looked up in `root`,
/// pgrep included (at the path the shared list names), so a fake system can
/// stand in for the real one.
pub(crate) fn detect_vm_indicators(
    root: &SystemRoot,
    gpu_pci: &str,
    audio_pci: &str,
) -> Vec<String> {
    let mut indicators = Vec::new();
    for pci in [gpu_pci, audio_pci] {
        let link = root.path(&format!("/sys/bus/pci/devices/{pci}/driver"));
        if let Some(driver) = sysfs::symlink_target_name(link) {
            if driver == "vfio-pci" {
                indicators.push(format!("{pci} is bound to vfio-pci"));
            }
        }
    }
    let pgrep = requirements::find("pgrep").map_or("/usr/bin/pgrep", |r| r.path);
    // pgrep exits with 1 when nothing matches; anything else means it could not look.
    match Command::new(root.path(pgrep)).args(["-a", "qemu"]).output() {
        Ok(output) if matches!(output.status.code(), Some(0 | 1)) => {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if line.contains(gpu_pci) || line.contains("vfio-pci") {
                    indicators.push(format!("QEMU process: {line}"));
                }
            }
        }
        _ => {
            indicators.push("QEMU processes could not be checked, because pgrep did not run".into())
        }
    }
    if let Ok(entries) = fs::read_dir(root.path("/dev/vfio")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.chars().all(|c| c.is_ascii_digit()) {
                indicators.push(format!("VFIO group device node /dev/vfio/{name} exists"));
            }
        }
    }
    indicators
}

fn module_refcounts(names: &[&str]) -> Vec<ModuleRefcount> {
    names
        .iter()
        .map(|name| {
            let base = Path::new("/sys/module").join(name);
            let loaded = base.is_dir();
            let refcnt = sysfs::read_optional(base.join("refcnt")).and_then(|s| s.parse().ok());
            let holders = fs::read_dir(base.join("holders"))
                .ok()
                .map(|entries| {
                    let mut v: Vec<String> = entries
                        .flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect();
                    v.sort();
                    v
                })
                .unwrap_or_default();
            ModuleRefcount {
                name: (*name).to_string(),
                loaded,
                refcnt,
                holders,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_tools_block_or_warn_as_the_list_says() {
        let dir = std::env::temp_dir().join(format!("dynamicgpu-preflight-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("usr/bin")).unwrap();
        let root = SystemRoot::simulated(&dir).unwrap();
        let run = || {
            let (mut blockers, mut warnings) = (Vec::new(), Vec::new());
            tools(&root, &mut blockers, &mut warnings);
            (blockers, warnings)
        };

        let (blockers, warnings) = run();
        assert_eq!(
            blockers,
            ["pgrep (package procps-ng) is missing: it looks for QEMU processes before a reset test"]
        );
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].starts_with("fuser (package psmisc) is missing"));
        assert!(warnings[1].starts_with("dmesg (package util-linux) is missing"));

        for tool in ["pgrep", "fuser", "dmesg"] {
            fs::write(dir.join("usr/bin").join(tool), "").unwrap();
        }
        assert_eq!(run(), (Vec::new(), Vec::new()));
        let _ = fs::remove_dir_all(&dir);
    }

    const GPU: &str = "0000:02:00.0";
    const AUDIO: &str = "0000:02:00.1";

    /// A fake system for the preflight: fuser and dmesg exist, and pgrep is
    /// one of the cases below. Removed when dropped.
    struct Fake {
        dir: std::path::PathBuf,
        root: SystemRoot,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Pgrep {
        Missing,
        /// Exits with 2, as pgrep does for a usage or system error.
        Fails,
        /// Exits with 1: no QEMU process.
        NoMatch,
        /// Finds a QEMU process that uses the GPU.
        FindsQemu,
    }

    fn fake(pgrep: Pgrep) -> Fake {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("dynamicgpu-pgrep-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("usr/bin")).unwrap();
        let script = match pgrep {
            Pgrep::Missing => None,
            Pgrep::Fails => Some("echo 'pgrep: cannot read /proc' >&2; exit 2".to_string()),
            Pgrep::NoMatch => Some("exit 1".to_string()),
            Pgrep::FindsQemu => Some(format!(
                "echo '4242 qemu-system-x86_64 -device vfio-pci,host={GPU}'"
            )),
        };
        // fuser and dmesg are present (they are never run by the preflight's decision).
        let mut files = vec![
            ("fuser", "exit 0".to_string()),
            ("dmesg", "exit 0".to_string()),
        ];
        files.extend(script.map(|s| ("pgrep", s)));
        for (name, body) in files {
            // Written by a separate process, so that no thread of this test
            // process holds the file open while it is run ("Text file busy").
            let path = dir.join("usr/bin").join(name);
            let ok = Command::new("sh")
                .args([
                    "-c",
                    "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"",
                    "sh",
                ])
                .arg(&path)
                .arg(&body)
                .status()
                .unwrap()
                .success();
            assert!(ok);
        }
        Fake {
            root: SystemRoot::simulated(&dir).unwrap(),
            dir,
        }
    }

    /// Everything else as it must be for a reset test to be allowed.
    fn healthy() -> PreflightReport {
        let function = |address: &str, driver: &str| {
            serde_json::json!({
                "address": address, "vendor": 0x10de, "device": 0x2d59, "driver": driver,
                "iommu_group": 12, "power_state": "D0", "reset_methods": ["flr", "bus"],
                "reset_node_present": true, "config_readable": true,
                "config_vendor_device": "10de:2d59"
            })
        };
        let logs = serde_json::json!({
            "source": "test", "accessible": true, "notes": [], "gsp_init_failures": [],
            "wpr2_messages": [], "firmware_boot_failures": [], "gpu_init_errors": [],
            "bar_firewall_errors": [], "pcie_config_failures": [], "nvidia_rm_errors": [],
            "xid_messages": []
        });
        let safety = serde_json::json!({
            "generated_at": "test", "executable": false, "execution_blocked_reason": "",
            "gpu_pci": GPU, "parent_bridge": null, "parent_bridge_reset_methods": [],
            "devices_on_secondary_bus": [], "audio_function_would_be_affected": false,
            "host_critical_devices_on_bus": [], "reset_scope": "", "findings": [],
            "approval_required": true
        });
        let capabilities = serde_json::json!({
            "generated_at": "test", "category": "read_only", "gpu_pci": GPU, "audio_pci": AUDIO,
            "gpu_vendor_device": "10de:2d59", "audio_vendor_device": null,
            "gpu_driver": "nvidia", "audio_driver": "snd_hda_intel", "gpu_reset_node": true,
            "gpu_reset_methods": ["flr"], "original_reset_method": "flr bus",
            "flr_advertised": true, "bus_advertised": true, "audio_reset_node": true,
            "audio_reset_methods": [], "parent_bridge": null,
            "parent_bridge_reset_methods": [], "devices_on_gpu_bus": [],
            "iommu_group": 12, "iommu_members": [], "notes": [],
            "bus_reset_safety": safety,
            "kernel_log_baseline": logs.clone()
        });
        let smi = serde_json::json!({
            "available": true, "error": null, "gpu_name": null, "uuid": null,
            "pci_bus_id": null, "driver_version": null, "memory_total_mib": null,
            "memory_used_mib": null, "utilization_gpu": null, "temperature_c": null,
            "pstate": null, "display_active": null, "gsp_firmware_version": null,
            "vbios_version": null, "processes": []
        });
        serde_json::from_value(serde_json::json!({
            "generated_at": "test", "category": "read_only", "gpu_pci": GPU, "audio_pci": AUDIO,
            "passed": false, "blockers": [], "warnings": [], "privilege_root": true,
            "gpu": function(GPU, "nvidia"), "audio": function(AUDIO, "snd_hda_intel"),
            "capabilities": capabilities,
            "nvidia_smi": smi,
            "gpu_processes": [], "audio_processes": [], "drm_card": null,
            "drm_render_node": null, "nvidia_connectors_active": [], "gpu_driving_display": false,
            "vm_indicators": [], "modules": [], "kernel_logs": logs, "fd_scan_incomplete": false,
            "notes": []
        }))
        .unwrap()
    }

    fn nvidia() -> NvidiaState {
        NvidiaState {
            module_loaded: true,
            device_nodes_present: vec!["/dev/nvidia0".into()],
        }
    }

    fn refused_result() -> super::super::executor::ExecuteResult {
        serde_json::from_value(serde_json::json!({
            "generated_at": "test", "category": "hardware_changing", "executed": false,
            "gpu_pci": GPU, "audio_pci": AUDIO, "method": "flr", "cycle_index": 1,
            "kernel_release": "test", "gpu_identity": "test", "steps": [], "success": false
        }))
        .unwrap()
    }

    /// The preflight's real path for the VM check and its tools, on a fake
    /// system, then the executor's last check before touching hardware.
    fn preflight_on(fake: &Fake, report: &mut PreflightReport) -> (bool, Option<String>) {
        report.vm_indicators = detect_vm_indicators(&fake.root, GPU, AUDIO);
        judge(report, &fake.root, &nvidia(), false);
        let mut result = refused_result();
        let admitted = super::super::executor::admit(report.clone(), &mut result);
        assert!(!result.executed);
        (admitted, result.refused_reason)
    }

    #[test]
    fn without_a_working_pgrep_a_reset_is_refused() {
        for pgrep in [Pgrep::Missing, Pgrep::Fails] {
            let fake = fake(pgrep);
            let mut report = healthy();
            let (admitted, refused) = preflight_on(&fake, &mut report);
            assert!(
                !report.passed && !admitted,
                "{pgrep:?}: {:?}",
                report.blockers
            );
            assert!(refused
                .unwrap()
                .contains("No unbind, reset_method change, or reset was performed"));
            assert!(
                report
                    .blockers
                    .iter()
                    .any(|b| b.contains("QEMU processes could not be checked")),
                "{pgrep:?}: {:?}",
                report.blockers
            );
            let named = report
                .blockers
                .iter()
                .any(|b| b.starts_with("pgrep (package procps-ng) is missing"));
            assert_eq!(
                named,
                matches!(pgrep, Pgrep::Missing),
                "{:?}",
                report.blockers
            );
        }
    }

    #[test]
    fn a_working_pgrep_decides_only_about_qemu() {
        // No QEMU process and nothing else wrong: allowed.
        let fake_ok = fake(Pgrep::NoMatch);
        let mut report = healthy();
        let (admitted, refused) = preflight_on(&fake_ok, &mut report);
        assert!(report.passed && admitted, "{:?}", report.blockers);
        assert_eq!(refused, None);
        assert_eq!(report.warnings, Vec::<String>::new());

        // A QEMU process with the GPU: refused.
        let fake_qemu = fake(Pgrep::FindsQemu);
        let mut report = healthy();
        let (admitted, _) = preflight_on(&fake_qemu, &mut report);
        assert!(!admitted);
        assert!(
            report
                .blockers
                .iter()
                .any(|b| b.contains("QEMU process: 4242")),
            "{:?}",
            report.blockers
        );

        // pgrep finding nothing does not override any other check.
        type Change = fn(&mut PreflightReport);
        let others: [(&str, Change); 5] = [
            ("Processes are using the NVIDIA GPU", |r| {
                r.gpu_processes.push(ProcessHolder {
                    pid: 7,
                    user: None,
                    comm: "game".into(),
                    cmdline: "game".into(),
                    source: "proc-fd".into(),
                    devices: vec!["/dev/nvidia0".into()],
                })
            }),
            ("expected nvidia", |r| {
                r.gpu.driver = Some("vfio-pci".into())
            }),
            ("FLR is not advertised", |r| {
                r.capabilities.flr_advertised = false
            }),
            ("driving a display", |r| {
                r.gpu_driving_display = true;
                r.nvidia_connectors_active.push("DP-1".into());
            }),
            ("nvidia-smi is not usable", |r| {
                r.nvidia_smi.available = false
            }),
        ];
        for (why, change) in others {
            let mut report = healthy();
            change(&mut report);
            let (admitted, _) = preflight_on(&fake_ok, &mut report);
            assert!(!admitted, "{why}");
            assert!(
                report.blockers.iter().any(|b| b.contains(why)),
                "{why}: {:?}",
                report.blockers
            );
        }

        // Other VM signs in the fake system still count.
        let link = fake_ok.root.path(&format!("/sys/bus/pci/devices/{AUDIO}"));
        fs::create_dir_all(&link).unwrap();
        std::os::unix::fs::symlink("../../../bus/pci/drivers/vfio-pci", link.join("driver"))
            .unwrap();
        fs::create_dir_all(fake_ok.root.path("/dev/vfio/12")).unwrap();
        let mut report = healthy();
        let (admitted, _) = preflight_on(&fake_ok, &mut report);
        assert!(!admitted);
        let vm = report
            .blockers
            .iter()
            .find(|b| b.contains("Possible VM/VFIO use"))
            .unwrap();
        assert!(
            vm.contains(&format!("{AUDIO} is bound to vfio-pci")) && vm.contains("/dev/vfio/12"),
            "{vm}"
        );
    }
}
