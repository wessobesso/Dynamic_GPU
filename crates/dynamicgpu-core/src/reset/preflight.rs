//! Read-only preflight for reset diagnostics.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::discovery::{discover_drm, discover_nvidia, sysfs};
use crate::error::Result;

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

    let vm_indicators = detect_vm_indicators(gpu_pci, audio_pci);
    let modules = module_refcounts(&[
        "nvidia",
        "nvidia_modeset",
        "nvidia_drm",
        "nvidia_uvm",
        "snd_hda_intel",
    ]);

    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    let mut notes = Vec::new();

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
    if !is_effective_root() {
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

    Ok(PreflightReport {
        generated_at: chrono::Local::now().to_rfc3339(),
        category: OperationCategory::ReadOnly,
        gpu_pci: gpu_pci.to_string(),
        audio_pci: audio_pci.to_string(),
        passed: blockers.is_empty(),
        blockers,
        warnings,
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
        notes,
    })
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
                if wanted.iter().any(|w| t == *w || t.starts_with(&format!("{w} "))) {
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
                if let Ok(pid) = tok.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<u32>() {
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

fn detect_vm_indicators(gpu_pci: &str, audio_pci: &str) -> Vec<String> {
    let mut indicators = Vec::new();
    for pci in [gpu_pci, audio_pci] {
        if let Some(driver) = sysfs::symlink_target_name(sysfs::pci_device_path(pci).join("driver")) {
            if driver == "vfio-pci" {
                indicators.push(format!("{pci} is bound to vfio-pci"));
            }
        }
    }
    if let Ok(output) = Command::new("pgrep").args(["-a", "qemu"]).output() {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if line.contains(gpu_pci) || line.contains("vfio-pci") {
                indicators.push(format!("QEMU process: {line}"));
            }
        }
    }
    if Path::new("/dev/vfio").exists() {
        if let Ok(entries) = fs::read_dir("/dev/vfio") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.chars().all(|c| c.is_ascii_digit()) {
                    indicators.push(format!("VFIO group device node /dev/vfio/{name} exists"));
                }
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
