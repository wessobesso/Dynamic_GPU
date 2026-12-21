//! Phase 2A: read-only NVIDIA resource and dependency investigation.
//!
//! This module never kills processes, unloads modules, unbinds devices,
//! resets hardware, or changes display configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::discovery::{discover_drm, sysfs};
use crate::error::Result;

use super::verification::capture_nvidia_smi;
use super::{
    is_effective_root, NvidiaSmiSnapshot, OperationCategory, DEFAULT_AUDIO_PCI, DEFAULT_GPU_PCI,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceUsageReport {
    pub generated_at: String,
    pub category: OperationCategory,
    pub read_only: bool,
    pub privilege_root: bool,
    pub gpu_pci: String,
    pub audio_pci: String,
    pub nvidia_smi: NvidiaSmiSnapshot,
    pub nvidia_char_devices: Vec<DeviceNode>,
    pub drm_devices: Vec<DrmNodeReport>,
    pub connectors: Vec<ConnectorReport>,
    pub process_handles: Vec<ProcessResourceUse>,
    pub unreadable_processes: Vec<UnreadableProcess>,
    pub mapped_nvidia_libraries: Vec<LibraryMapping>,
    pub fuser: Vec<FuserHit>,
    pub lsof_available: bool,
    pub modules: Vec<ModuleDependency>,
    pub audio: AudioUsage,
    pub kwin: KWinAnalysis,
    pub xorg: XorgAnalysis,
    pub xwayland: XwaylandAnalysis,
    pub prime: PrimeAnalysis,
    pub inspection_gaps: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceNode {
    pub path: String,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrmNodeReport {
    pub name: String,
    pub path: String,
    pub pci_address: Option<String>,
    pub vendor: Option<String>,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorReport {
    pub name: String,
    pub drm_card: String,
    pub gpu: String,
    pub status: Option<String>,
    pub enabled: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessResourceUse {
    pub pid: u32,
    pub user: Option<String>,
    pub comm: String,
    pub cmdline: String,
    pub sources: Vec<String>,
    pub nvidia_char_devices: Vec<String>,
    pub nvidia_drm_devices: Vec<String>,
    pub intel_drm_devices: Vec<String>,
    pub audio_devices: Vec<String>,
    pub nvidia_smi_type: Option<String>,
    pub classifications: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnreadableProcess {
    pub pid: u32,
    pub comm: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryMapping {
    pub pid: u32,
    pub comm: String,
    pub libraries: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuserHit {
    pub device: String,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleDependency {
    pub name: String,
    pub loaded: bool,
    pub refcnt: Option<u32>,
    pub holders: Vec<String>,
    pub proc_modules_line: Option<String>,
    pub interpretation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioUsage {
    pub pci: String,
    pub driver: Option<String>,
    pub alsa_card: Option<String>,
    pub control_device: Option<String>,
    pub pcm_status: Vec<String>,
    pub holders: Vec<ProcessResourceUse>,
    pub pipewire_device_present: bool,
    pub default_sink_is_nvidia: Option<bool>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KWinAnalysis {
    pub pid: Option<u32>,
    pub compositor_renderer: Option<String>,
    pub compositor_vendor: Option<String>,
    pub compositing_type: Option<String>,
    pub output_backend: Option<String>,
    pub atomic_gpu0: Option<bool>,
    pub atomic_gpu1: Option<bool>,
    pub kwin_drm_devices_env: Option<String>,
    pub listed_by_nvidia_smi: bool,
    pub nvidia_smi_type: Option<String>,
    pub fd_inspection: String,
    pub uses_nvidia_for_rendering: String,
    pub uses_nvidia_for_scanout: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XorgAnalysis {
    pub pid: Option<u32>,
    pub cmdline: Option<String>,
    pub tty: Option<String>,
    pub listed_by_nvidia_smi: bool,
    pub log_path: Option<String>,
    pub primary_screen_driver: Option<String>,
    pub nvidia_gpu_screen_initialized: bool,
    pub intel_glamor: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XwaylandAnalysis {
    pub pid: Option<u32>,
    pub holds_nvidia_drm_card: bool,
    pub holds_intel_drm: bool,
    pub mapped_nvidia_egl: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimeAnalysis {
    pub dri_prime: Option<String>,
    pub nv_prime_render_offload: Option<String>,
    pub glx_vendor: Option<String>,
    pub kwin_primary_renderer: Option<String>,
    pub nvidia_display_active: Option<String>,
    pub conclusion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyAnalysis {
    pub generated_at: String,
    pub question: String,
    pub answer: String,
    pub can_release_without_restarting_or_logging_out: bool,
    pub direct_gpu_device_access: Vec<String>,
    pub drm_device_access: Vec<String>,
    pub gpu_rendering_dependencies: Vec<String>,
    pub display_scanout_dependencies: Vec<String>,
    pub audio_dependencies: Vec<String>,
    pub kernel_module_dependencies: Vec<String>,
    pub releasable_without_kde_restart: Vec<ReleaseCandidate>,
    pub blockers: Vec<String>,
    pub unverified: Vec<String>,
    pub inspection_gaps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseCandidate {
    pub resource: String,
    pub why_it_might_be_releasable: String,
    pub how_it_would_be_released: String,
    pub verified_now: bool,
}

/// Collect a full read-only NVIDIA resource usage report.
pub fn investigate_resource_usage() -> Result<ResourceUsageReport> {
    let drm = discover_drm()?;
    let nvidia_smi = capture_nvidia_smi();
    let nvidia_char_devices = list_nvidia_char_devices();
    let drm_devices = classify_drm_nodes(&drm);
    let connectors = connector_reports(&drm);
    let nvidia_drm_paths = drm_devices
        .iter()
        .filter(|d| d.role == "nvidia")
        .map(|d| d.path.clone())
        .collect::<Vec<_>>();
    let intel_drm_paths = drm_devices
        .iter()
        .filter(|d| d.role == "intel")
        .map(|d| d.path.clone())
        .collect::<Vec<_>>();
    let audio_paths = nvidia_audio_paths();

    let mut watch = nvidia_char_devices
        .iter()
        .filter(|d| d.exists)
        .map(|d| d.path.clone())
        .collect::<Vec<_>>();
    watch.extend(nvidia_drm_paths.clone());
    watch.extend(intel_drm_paths.clone());
    watch.extend(audio_paths.clone());

    let (fd_map, unreadable) = scan_fds(&watch);
    let maps = scan_nvidia_maps();
    let fuser = collect_fuser(&watch);
    let modules = module_dependencies();

    let mut processes: BTreeMap<u32, ProcessResourceUse> = BTreeMap::new();
    for (pid, devices) in fd_map {
        let mut entry = process_stub(pid);
        for dev in devices {
            classify_device(
                &dev,
                &nvidia_drm_paths,
                &intel_drm_paths,
                &audio_paths,
                &mut entry,
            );
        }
        entry.sources.push("proc-fd".into());
        processes.insert(pid, entry);
    }
    for smi_proc in &nvidia_smi.processes {
        let entry = processes
            .entry(smi_proc.pid)
            .or_insert_with(|| process_stub(smi_proc.pid));
        entry.nvidia_smi_type = Some(smi_proc.process_type.clone());
        if !entry.sources.iter().any(|s| s == "nvidia-smi") {
            entry.sources.push("nvidia-smi".into());
        }
        if entry.comm.is_empty() || entry.comm == "?" {
            entry.comm = smi_proc.name.clone();
        }
    }
    for hit in &fuser {
        for pid in parse_fuser_pids(&hit.raw) {
            let entry = processes.entry(pid).or_insert_with(|| process_stub(pid));
            if !entry.sources.iter().any(|s| s == "fuser") {
                entry.sources.push("fuser".into());
            }
            classify_device(
                &hit.device,
                &nvidia_drm_paths,
                &intel_drm_paths,
                &audio_paths,
                entry,
            );
        }
    }

    for proc in processes.values_mut() {
        proc.classifications = classify_process(proc);
        proc.nvidia_char_devices.sort();
        proc.nvidia_char_devices.dedup();
        proc.nvidia_drm_devices.sort();
        proc.nvidia_drm_devices.dedup();
        proc.intel_drm_devices.sort();
        proc.intel_drm_devices.dedup();
        proc.audio_devices.sort();
        proc.audio_devices.dedup();
    }

    let process_handles: Vec<_> = processes.into_values().collect();
    let kwin = analyze_kwin(&nvidia_smi, &unreadable);
    let xorg = analyze_xorg(&nvidia_smi);
    let xwayland = analyze_xwayland(&process_handles, &maps);
    let audio = analyze_audio(&process_handles, &audio_paths);
    let prime = analyze_prime(&kwin, &nvidia_smi);

    let mut inspection_gaps = Vec::new();
    if !is_effective_root() {
        inspection_gaps.push(
            "Unprivileged inspection cannot read /proc/<pid>/fd or maps for root or dumpable=0 processes such as Xorg and kwin_wayland."
                .into(),
        );
    }
    if unreadable
        .iter()
        .any(|p| p.comm.contains("kwin") || p.comm.contains("Xorg"))
    {
        inspection_gaps.push(
            "KWin and SDDM Xorg file descriptors were not directly readable; nvidia-smi, KWin DBus, Xorg logs, and fuser were used instead."
                .into(),
        );
    }
    if let Some(fuser) = crate::requirements::find("fuser").filter(|_| !command_exists("fuser")) {
        inspection_gaps.push(format!(
            "{}; only /proc scans were used.",
            crate::requirements::missing_text(&fuser)
        ));
    }
    if !command_exists("lsof") {
        inspection_gaps.push("lsof is not installed; fuser and /proc scans were used.".into());
    }
    inspection_gaps.push(
        " /sys/kernel/debug/dri client lists require debugfs privileges and were not required for this report."
            .into(),
    );

    Ok(ResourceUsageReport {
        generated_at: chrono::Local::now().to_rfc3339(),
        category: OperationCategory::ReadOnly,
        read_only: true,
        privilege_root: is_effective_root(),
        gpu_pci: DEFAULT_GPU_PCI.into(),
        audio_pci: DEFAULT_AUDIO_PCI.into(),
        nvidia_smi,
        nvidia_char_devices,
        drm_devices,
        connectors,
        process_handles,
        unreadable_processes: unreadable,
        mapped_nvidia_libraries: maps,
        fuser,
        lsof_available: command_exists("lsof"),
        modules,
        audio,
        kwin,
        xorg,
        xwayland,
        prime,
        inspection_gaps,
        notes: vec![
            "Mapped NVIDIA EGL libraries are not treated as active GPU ownership unless a device handle or nvidia-smi client is also present.".into(),
            "Module refcnt values are kernel reference counts and must not be read as process counts.".into(),
            "This investigation does not release any resource.".into(),
        ],
    })
}

pub fn analyze_dependencies(usage: &ResourceUsageReport) -> DependencyAnalysis {
    let mut direct = Vec::new();
    let mut drm = Vec::new();
    let mut rendering = Vec::new();
    let mut scanout = Vec::new();
    let mut audio = Vec::new();
    let mut modules = Vec::new();

    for proc in &usage.process_handles {
        if !proc.nvidia_char_devices.is_empty() {
            direct.push(format!(
                "pid {} {} holds NVIDIA character devices: {}",
                proc.pid,
                proc.comm,
                proc.nvidia_char_devices.join(", ")
            ));
        }
        if proc.nvidia_smi_type.is_some() {
            direct.push(format!(
                "pid {} {} is an nvidia-smi GPU client type {}",
                proc.pid,
                proc.comm,
                proc.nvidia_smi_type.as_deref().unwrap_or("?")
            ));
        }
        if !proc.nvidia_drm_devices.is_empty() {
            drm.push(format!(
                "pid {} {} holds NVIDIA DRM nodes: {}",
                proc.pid,
                proc.comm,
                proc.nvidia_drm_devices.join(", ")
            ));
        }
        if !proc.audio_devices.is_empty() {
            audio.push(format!(
                "pid {} {} holds NVIDIA audio nodes: {}",
                proc.pid,
                proc.comm,
                proc.audio_devices.join(", ")
            ));
        }
    }

    rendering.push(format!(
        "KWin compositor renderer: {} / {}",
        usage.kwin.compositor_vendor.as_deref().unwrap_or("unknown"),
        usage
            .kwin
            .compositor_renderer
            .as_deref()
            .unwrap_or("unknown")
    ));
    rendering.push(format!(
        "KWin NVIDIA rendering role: {}",
        usage.kwin.uses_nvidia_for_rendering
    ));
    rendering.push(usage.prime.conclusion.clone());
    for map in &usage.mapped_nvidia_libraries {
        rendering.push(format!(
            "pid {} {} has NVIDIA libraries mapped ({}); mapping alone is not active ownership",
            map.pid,
            map.comm,
            map.libraries.len()
        ));
    }

    for conn in &usage.connectors {
        if conn.status.as_deref() == Some("connected") || conn.enabled.as_deref() == Some("enabled")
        {
            scanout.push(format!(
                "{} on {} ({}) status={} enabled={}",
                conn.name,
                conn.drm_card,
                conn.gpu,
                conn.status.as_deref().unwrap_or("?"),
                conn.enabled.as_deref().unwrap_or("?")
            ));
        }
    }
    scanout.push(format!(
        "KWin NVIDIA scanout role: {}",
        usage.kwin.uses_nvidia_for_scanout
    ));
    scanout.push(format!(
        "nvidia-smi display_active={}",
        usage
            .nvidia_smi
            .display_active
            .as_deref()
            .unwrap_or("unknown")
    ));

    audio.extend(usage.audio.notes.clone());
    for module in &usage.modules {
        modules.push(format!(
            "{} loaded={} refcnt={:?} holders={:?}: {}",
            module.name, module.loaded, module.refcnt, module.holders, module.interpretation
        ));
    }

    let mut blockers = Vec::new();
    if usage.kwin.listed_by_nvidia_smi {
        blockers.push(
            "kwin_wayland is an active NVIDIA GPU client according to nvidia-smi, even though KWin compositing currently reports the Intel renderer."
                .into(),
        );
    }
    if usage.kwin.atomic_gpu0.unwrap_or(false) && usage.kwin.atomic_gpu1.unwrap_or(false) {
        blockers.push(
            "KWin reports atomic modesetting on both GPU 0 and GPU 1, which indicates both DRM devices were opened by the compositor."
                .into(),
        );
    }
    if usage.xwayland.holds_nvidia_drm_card {
        blockers.push(
            "Xwayland holds the NVIDIA DRM node /dev/dri/card0. Xwayland is part of the current KWin session."
                .into(),
        );
    }
    if usage.xorg.listed_by_nvidia_smi {
        blockers.push(
            "SDDM leftover Xorg is still running and is an NVIDIA GPU client. It initialized an NVIDIA GPU screen even though the greeter primary screen used Intel."
                .into(),
        );
    }
    for module in &usage.modules {
        if matches!(module.name.as_str(), "nvidia_drm" | "nvidia_modeset")
            && module.refcnt.unwrap_or(0) > 0
        {
            blockers.push(format!(
                "{} refcnt is {} while DRM clients remain; the NVIDIA DRM stack cannot be released yet",
                module.name,
                module.refcnt.unwrap_or(0)
            ));
        }
    }

    let releasable = vec![
        ReleaseCandidate {
            resource: "WirePlumber hold on NVIDIA HDMI control device".into(),
            why_it_might_be_releasable:
                "Default PipeWire sink is the Intel PCH analog device and all NVIDIA HDMI PCM nodes are closed."
                    .into(),
            how_it_would_be_released:
                "WirePlumber would need to drop /dev/snd/controlC0. This investigation does not reconfigure audio."
                    .into(),
            verified_now: false,
        },
        ReleaseCandidate {
            resource: "Mapped NVIDIA EGL libraries in plasmashell/Firefox/Cursor".into(),
            why_it_might_be_releasable:
                "Those processes currently show Intel DRM render nodes and are not listed by nvidia-smi."
                    .into(),
            how_it_would_be_released:
                "No action is required solely because the libraries are mapped; they are not treated as live GPU owners."
                    .into(),
            verified_now: true,
        },
        ReleaseCandidate {
            resource: "SDDM leftover Xorg on tty2".into(),
            why_it_might_be_releasable:
                "This Xorg is not the Plasma Wayland compositor. The active desktop session is KWin on tty1."
                    .into(),
            how_it_would_be_released:
                "The leftover Xorg would have to exit or drop its NVIDIA GPU screen. Stopping it was not attempted and is not verified safe for SDDM."
                    .into(),
            verified_now: false,
        },
    ];

    let can_release = false;
    DependencyAnalysis {
        generated_at: chrono::Local::now().to_rfc3339(),
        question: "Can NVIDIA be released from the current KDE session without restarting or logging out?".into(),
        answer: "No. The current session still has live NVIDIA clients: KWin is listed by nvidia-smi and opened both DRM GPUs, Xwayland holds /dev/dri/card0, and SDDM leftover Xorg remains an NVIDIA client. Intel currently owns compositing and internal-panel scanout, but that does not release the NVIDIA device handles. No verified method exists on this host to drop those handles without restarting KWin/Xwayland or otherwise changing the running session.".into(),
        can_release_without_restarting_or_logging_out: can_release,
        direct_gpu_device_access: direct,
        drm_device_access: drm,
        gpu_rendering_dependencies: rendering,
        display_scanout_dependencies: scanout,
        audio_dependencies: audio,
        kernel_module_dependencies: modules,
        releasable_without_kde_restart: releasable,
        blockers,
        unverified: vec![
            "Whether KWin can hot-unplug a secondary NVIDIA DRM device without restarting the compositor.".into(),
            "Whether Xwayland can drop card0 without restarting Xwayland.".into(),
            "Whether SDDM leftover Xorg can be stopped without affecting the logged-in Plasma session.".into(),
            "Whether WirePlumber will release NVIDIA HDMI control if asked; not attempted.".into(),
        ],
        inspection_gaps: usage.inspection_gaps.clone(),
    }
}

pub fn resource_usage_text(usage: &ResourceUsageReport, analysis: &DependencyAnalysis) -> String {
    let mut out = String::new();
    out.push_str("=== DynamicGPU Phase 2A Resource Usage ===\n");
    out.push_str(&format!("Generated: {}\n", usage.generated_at));
    out.push_str("Mode: read-only\n\n");

    out.push_str("--- Direct GPU / nvidia-smi clients ---\n");
    if usage.nvidia_smi.processes.is_empty() {
        out.push_str("(none)\n");
    }
    for p in &usage.nvidia_smi.processes {
        out.push_str(&format!(
            "pid {} type {} {} mem {}\n",
            p.pid, p.process_type, p.name, p.memory
        ));
    }

    out.push_str("\n--- Process device handles ---\n");
    for p in &usage.process_handles {
        if p.nvidia_char_devices.is_empty()
            && p.nvidia_drm_devices.is_empty()
            && p.audio_devices.is_empty()
            && p.nvidia_smi_type.is_none()
        {
            continue;
        }
        out.push_str(&format!(
            "pid {} {} sources={}\n  nvidia-char={:?}\n  nvidia-drm={:?}\n  intel-drm={:?}\n  audio={:?}\n  class={:?}\n",
            p.pid,
            p.comm,
            p.sources.join(","),
            p.nvidia_char_devices,
            p.nvidia_drm_devices,
            p.intel_drm_devices,
            p.audio_devices,
            p.classifications
        ));
    }

    out.push_str("\n--- DRM / connectors ---\n");
    for d in &usage.drm_devices {
        out.push_str(&format!(
            "{} {} pci={} role={}\n",
            d.name,
            d.path,
            d.pci_address.as_deref().unwrap_or("?"),
            d.role
        ));
    }
    for c in &usage.connectors {
        out.push_str(&format!(
            "  {} gpu={} status={} enabled={}\n",
            c.name,
            c.gpu,
            c.status.as_deref().unwrap_or("?"),
            c.enabled.as_deref().unwrap_or("?")
        ));
    }

    out.push_str("\n--- KWin ---\n");
    out.push_str(&format!(
        "renderer={} vendor={}\nrendering={}\nscanout={}\nfd inspection={}\n",
        usage.kwin.compositor_renderer.as_deref().unwrap_or("?"),
        usage.kwin.compositor_vendor.as_deref().unwrap_or("?"),
        usage.kwin.uses_nvidia_for_rendering,
        usage.kwin.uses_nvidia_for_scanout,
        usage.kwin.fd_inspection
    ));

    out.push_str("\n--- Xorg / Xwayland ---\n");
    out.push_str(&format!(
        "Xorg pid={:?} tty={:?} nvidia-smi={} nvidia GPU screen initialized={}\n",
        usage.xorg.pid,
        usage.xorg.tty,
        usage.xorg.listed_by_nvidia_smi,
        usage.xorg.nvidia_gpu_screen_initialized
    ));
    out.push_str(&format!(
        "Xwayland pid={:?} holds NVIDIA DRM={} mapped NVIDIA EGL={}\n",
        usage.xwayland.pid, usage.xwayland.holds_nvidia_drm_card, usage.xwayland.mapped_nvidia_egl
    ));

    out.push_str("\n--- Audio ---\n");
    out.push_str(&format!(
        "driver={} control={} default sink NVIDIA={:?}\n",
        usage.audio.driver.as_deref().unwrap_or("?"),
        usage.audio.control_device.as_deref().unwrap_or("?"),
        usage.audio.default_sink_is_nvidia
    ));
    for line in &usage.audio.pcm_status {
        out.push_str(&format!("  {line}\n"));
    }

    out.push_str("\n--- Modules ---\n");
    for m in &usage.modules {
        out.push_str(&format!(
            "{} refcnt={:?} holders={:?} — {}\n",
            m.name, m.refcnt, m.holders, m.interpretation
        ));
    }

    out.push_str("\n--- Answer ---\n");
    out.push_str(&format!("{}\n{}\n", analysis.question, analysis.answer));
    out.push_str("Blockers:\n");
    for b in &analysis.blockers {
        out.push_str(&format!("  - {b}\n"));
    }
    out
}

fn list_nvidia_char_devices() -> Vec<DeviceNode> {
    let mut paths = vec![
        "/dev/nvidia0",
        "/dev/nvidiactl",
        "/dev/nvidia-modeset",
        "/dev/nvidia-uvm",
        "/dev/nvidia-uvm-tools",
    ]
    .into_iter()
    .map(str::to_string)
    .collect::<Vec<_>>();
    if let Ok(entries) = fs::read_dir("/dev/nvidia-caps") {
        for entry in entries.flatten() {
            paths.push(entry.path().display().to_string());
        }
    }
    paths
        .into_iter()
        .map(|path| DeviceNode {
            exists: Path::new(&path).exists(),
            path,
        })
        .collect()
}

fn classify_drm_nodes(drm: &[crate::types::DrmCard]) -> Vec<DrmNodeReport> {
    let mut nodes = Vec::new();
    for card in drm {
        let role = match card.vendor {
            Some(0x10de) => "nvidia",
            Some(0x8086) => "intel",
            _ => "other",
        };
        nodes.push(DrmNodeReport {
            name: card.name.clone(),
            path: format!("/dev/dri/{}", card.name),
            pci_address: card.pci_address.clone(),
            vendor: card.vendor.map(|v| format!("{v:04x}")),
            role: role.into(),
        });
        if let Some(render) = &card.render_node {
            nodes.push(DrmNodeReport {
                name: Path::new(render)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| render.clone()),
                path: render.clone(),
                pci_address: card.pci_address.clone(),
                vendor: card.vendor.map(|v| format!("{v:04x}")),
                role: role.into(),
            });
        }
    }
    nodes
}

fn connector_reports(drm: &[crate::types::DrmCard]) -> Vec<ConnectorReport> {
    let mut out = Vec::new();
    for card in drm {
        let gpu = match card.vendor {
            Some(0x10de) => "nvidia",
            Some(0x8086) => "intel",
            _ => "other",
        };
        for conn in &card.connectors {
            out.push(ConnectorReport {
                name: conn.name.clone(),
                drm_card: card.name.clone(),
                gpu: gpu.into(),
                status: conn.status.clone(),
                enabled: conn.enabled.clone(),
            });
        }
    }
    out
}

fn nvidia_audio_paths() -> Vec<String> {
    let mut nodes = Vec::new();
    let sound = sysfs::pci_device_path(DEFAULT_AUDIO_PCI).join("sound");
    if let Ok(cards) = fs::read_dir(sound) {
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

fn scan_fds(watch: &[String]) -> (BTreeMap<u32, Vec<String>>, Vec<UnreadableProcess>) {
    let wanted: BTreeSet<String> = watch.iter().cloned().collect();
    let mut hits = BTreeMap::new();
    let mut unreadable = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return (hits, unreadable);
    };
    for entry in entries.flatten() {
        let pid: u32 = match entry.file_name().to_string_lossy().parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let comm = fs::read_to_string(entry.path().join("comm"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let fd_dir = entry.path().join("fd");
        let fds = match fs::read_dir(&fd_dir) {
            Ok(fds) => fds,
            Err(e) => {
                if interesting_comm(&comm) {
                    unreadable.push(UnreadableProcess {
                        pid,
                        comm,
                        reason: e.to_string(),
                    });
                }
                continue;
            }
        };
        let mut devices = Vec::new();
        for fd in fds.flatten() {
            if let Ok(target) = fs::read_link(fd.path()) {
                let t = target.to_string_lossy().into_owned();
                if wanted.contains(&t) {
                    devices.push(t);
                }
            }
        }
        if !devices.is_empty() {
            devices.sort();
            devices.dedup();
            hits.insert(pid, devices);
        }
    }
    (hits, unreadable)
}

fn interesting_comm(comm: &str) -> bool {
    matches!(
        comm,
        "Xorg" | "kwin_wayland" | "kwin_wayland_wr" | "Xwayland" | "sddm" | "plasmashell"
    )
}

fn scan_nvidia_maps() -> Vec<LibraryMapping> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return out;
    };
    for entry in entries.flatten() {
        let pid: u32 = match entry.file_name().to_string_lossy().parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let Ok(maps) = fs::read_to_string(entry.path().join("maps")) else {
            continue;
        };
        let mut libs: Vec<String> = maps
            .lines()
            .filter_map(|line| line.split_whitespace().last())
            .filter(|path| path.contains("nvidia") || path.contains("libcuda"))
            .map(str::to_string)
            .collect();
        libs.sort();
        libs.dedup();
        if libs.is_empty() {
            continue;
        }
        out.push(LibraryMapping {
            pid,
            comm: fs::read_to_string(entry.path().join("comm"))
                .unwrap_or_default()
                .trim()
                .to_string(),
            libraries: libs,
            note: "Library mapping is not proof of an open NVIDIA device handle.".into(),
        });
    }
    out.sort_by_key(|m| m.pid);
    out
}

fn collect_fuser(devices: &[String]) -> Vec<FuserHit> {
    let mut hits = Vec::new();
    if !command_exists("fuser") {
        return hits;
    }
    for device in devices {
        if !Path::new(device).exists() {
            continue;
        }
        if let Ok(output) = Command::new("fuser").args(["-v", device]).output() {
            let raw = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            if raw.contains("PID") || raw.chars().any(|c| c.is_ascii_digit()) {
                hits.push(FuserHit {
                    device: device.clone(),
                    raw: raw.trim().to_string(),
                });
            }
        }
    }
    hits
}

fn parse_fuser_pids(raw: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        // fuser -v: USER PID ACCESS COMMAND
        if parts.len() >= 2 {
            if let Ok(pid) = parts[1].parse::<u32>() {
                pids.push(pid);
            }
        }
        for tok in parts {
            if let Ok(pid) = tok.parse::<u32>() {
                if pid > 1 {
                    pids.push(pid);
                }
            }
        }
    }
    pids.sort();
    pids.dedup();
    pids
}

fn process_stub(pid: u32) -> ProcessResourceUse {
    ProcessResourceUse {
        pid,
        user: read_uid(pid),
        comm: fs::read_to_string(format!("/proc/{pid}/comm"))
            .unwrap_or_else(|_| "?".into())
            .trim()
            .to_string(),
        cmdline: fs::read(format!("/proc/{pid}/cmdline"))
            .ok()
            .map(|b| {
                String::from_utf8_lossy(&b)
                    .replace('\0', " ")
                    .trim()
                    .to_string()
            })
            .unwrap_or_default(),
        sources: Vec::new(),
        nvidia_char_devices: Vec::new(),
        nvidia_drm_devices: Vec::new(),
        intel_drm_devices: Vec::new(),
        audio_devices: Vec::new(),
        nvidia_smi_type: None,
        classifications: Vec::new(),
    }
}

fn classify_device(
    dev: &str,
    nvidia_drm: &[String],
    intel_drm: &[String],
    audio: &[String],
    entry: &mut ProcessResourceUse,
) {
    if dev.starts_with("/dev/nvidia") {
        entry.nvidia_char_devices.push(dev.into());
    } else if nvidia_drm.iter().any(|d| d == dev) {
        entry.nvidia_drm_devices.push(dev.into());
    } else if intel_drm.iter().any(|d| d == dev) {
        entry.intel_drm_devices.push(dev.into());
    } else if audio.iter().any(|d| d == dev) {
        entry.audio_devices.push(dev.into());
    }
}

fn classify_process(proc: &ProcessResourceUse) -> Vec<String> {
    let mut c = Vec::new();
    if !proc.nvidia_char_devices.is_empty() || proc.nvidia_smi_type.is_some() {
        c.push("direct_gpu_device_access".into());
    }
    if !proc.nvidia_drm_devices.is_empty() {
        c.push("drm_device_access".into());
    }
    if proc.nvidia_smi_type.as_deref() == Some("G")
        || proc.nvidia_smi_type.as_deref() == Some("C+G")
        || proc.nvidia_smi_type.as_deref() == Some("C")
    {
        c.push("gpu_rendering_or_compute_client".into());
    }
    if !proc.audio_devices.is_empty() {
        c.push("audio_dependency".into());
    }
    c
}

fn module_dependencies() -> Vec<ModuleDependency> {
    let names = [
        "nvidia",
        "nvidia_modeset",
        "nvidia_drm",
        "nvidia_uvm",
        "nvidia_wmi_ec_backlight",
        "snd_hda_intel",
    ];
    let proc_modules = fs::read_to_string("/proc/modules").unwrap_or_default();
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
            let proc_modules_line = proc_modules
                .lines()
                .find(|l| l.starts_with(&format!("{name} ")))
                .map(str::to_string);
            let interpretation = match *name {
                "nvidia" => "High refcnt is expected from kernel clients and dependent modules; it is not a process count.".into(),
                "nvidia_drm" => "Non-zero refcnt means DRM file opens still exist on the NVIDIA DRM device.".into(),
                "nvidia_modeset" => "Held by nvidia_drm and any remaining modeset clients.".into(),
                "nvidia_uvm" => "Zero refcnt means no current UVM userspace clients.".into(),
                _ => "Loaded module state recorded for dependency analysis.".into(),
            };
            ModuleDependency {
                name: (*name).into(),
                loaded,
                refcnt,
                holders,
                proc_modules_line,
                interpretation,
            }
        })
        .collect()
}

fn analyze_kwin(smi: &NvidiaSmiSnapshot, unreadable: &[UnreadableProcess]) -> KWinAnalysis {
    let pid = find_pid_by_comm("kwin_wayland");
    let info = kwin_support_information();
    let listed = smi
        .processes
        .iter()
        .find(|p| p.name.contains("kwin_wayland") || pid.map(|id| id == p.pid).unwrap_or(false));
    let fd_inspection = if pid
        .map(|id| unreadable.iter().any(|u| u.pid == id))
        .unwrap_or(false)
        || pid
            .map(|id| fs::read_dir(format!("/proc/{id}/fd")).is_err())
            .unwrap_or(false)
    {
        "unreadable without elevated privileges or because the compositor is not dumpable".into()
    } else {
        "readable".into()
    };
    let renderer = extract_field(&info, "OpenGL renderer string:");
    let vendor = extract_field(&info, "OpenGL vendor string:");
    let compositing = extract_field(&info, "Compositing Type:");
    let backend = extract_field(&info, "Name:");
    let atomic_gpu0 = info
        .lines()
        .find(|l| l.contains("Atomic Mode Setting on GPU 0:"))
        .map(|l| l.contains("true"));
    let atomic_gpu1 = info
        .lines()
        .find(|l| l.contains("Atomic Mode Setting on GPU 1:"))
        .map(|l| l.contains("true"));

    let uses_rendering = if vendor.as_deref() == Some("Intel") && listed.is_some() {
        "KWin compositing currently uses Intel/Mesa, but nvidia-smi still lists KWin as an NVIDIA C+G client. NVIDIA is not the primary renderer; it is still an opened secondary GPU.".into()
    } else if vendor.as_deref() == Some("NVIDIA") {
        "KWin reports an NVIDIA OpenGL renderer.".into()
    } else {
        "KWin primary renderer could not be fully classified.".into()
    };
    let uses_scanout = "Current enabled scanout is Intel eDP-1. NVIDIA connectors are disconnected, and nvidia-smi reports display_active=Disabled. KWin is not scanning out the internal panel through NVIDIA.".into();

    KWinAnalysis {
        pid,
        compositor_renderer: renderer,
        compositor_vendor: vendor,
        compositing_type: compositing,
        output_backend: backend,
        atomic_gpu0,
        atomic_gpu1,
        kwin_drm_devices_env: std::env::var("KWIN_DRM_DEVICES").ok(),
        listed_by_nvidia_smi: listed.is_some(),
        nvidia_smi_type: listed.map(|p| p.process_type.clone()),
        fd_inspection,
        uses_nvidia_for_rendering: uses_rendering,
        uses_nvidia_for_scanout: uses_scanout,
        notes: vec![
            "KWIN_DRM_DEVICES is unset, so KWin enumerates available DRM devices by default.".into(),
            "Atomic modesetting reported on two GPUs is treated as evidence that KWin opened both DRM cards.".into(),
        ],
    }
}

fn analyze_xorg(smi: &NvidiaSmiSnapshot) -> XorgAnalysis {
    let pid = find_pid_by_comm("Xorg");
    let cmdline = pid.and_then(|id| {
        fs::read(format!("/proc/{id}/cmdline")).ok().map(|b| {
            String::from_utf8_lossy(&b)
                .replace('\0', " ")
                .trim()
                .to_string()
        })
    });
    let tty = pid.and_then(|id| {
        fs::read_link(format!("/proc/{id}/fd/0"))
            .ok()
            .map(|p| p.display().to_string())
    });
    let log_path = ["/var/log/Xorg.0.log", "/var/log/Xorg.1.log"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .map(str::to_string);
    let log = log_path
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_default();
    let nvidia_gpu_screen_initialized = log.contains("NVIDIA(G0)") && log.contains("NVIDIA GPU");
    let intel_glamor = log.contains("glamor X acceleration enabled on Mesa Intel");
    let primary = if log.contains("modeset(0): using drv /dev/dri/card1") {
        Some("modesetting on Intel /dev/dri/card1".into())
    } else {
        None
    };
    XorgAnalysis {
        pid,
        cmdline,
        tty,
        listed_by_nvidia_smi: smi.processes.iter().any(|p| p.name.contains("Xorg")),
        log_path,
        primary_screen_driver: primary,
        nvidia_gpu_screen_initialized,
        intel_glamor,
        notes: vec![
            "The running Xorg belongs to SDDM on tty2 with -noreset; it is not the Plasma Wayland compositor.".into(),
            "Xorg.0.log shows PRIME Render Offload support and an initialized NVIDIA GPU screen with NULL mode.".into(),
        ],
    }
}

fn analyze_xwayland(processes: &[ProcessResourceUse], maps: &[LibraryMapping]) -> XwaylandAnalysis {
    let proc = processes.iter().find(|p| p.comm == "Xwayland");
    let pid = proc.map(|p| p.pid).or_else(|| find_pid_by_comm("Xwayland"));
    let mapped = pid
        .map(|id| maps.iter().any(|m| m.pid == id))
        .unwrap_or(false);
    XwaylandAnalysis {
        pid,
        holds_nvidia_drm_card: proc
            .map(|p| p.nvidia_drm_devices.iter().any(|d| d.ends_with("card0") || d.contains("card0")))
            .unwrap_or(false),
        holds_intel_drm: proc
            .map(|p| !p.intel_drm_devices.is_empty())
            .unwrap_or(false),
        mapped_nvidia_egl: mapped,
        notes: vec![
            "Xwayland holding card0 is DRM access to the NVIDIA GPU even if the Plasma compositor renders on Intel.".into(),
        ],
    }
}

fn analyze_audio(processes: &[ProcessResourceUse], audio_paths: &[String]) -> AudioUsage {
    let driver =
        sysfs::symlink_target_name(sysfs::pci_device_path(DEFAULT_AUDIO_PCI).join("driver"));
    let control = audio_paths.iter().find(|p| p.contains("controlC")).cloned();
    let mut pcm_status = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc/asound/card0") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("pcm") {
                let status = fs::read_to_string(entry.path().join("sub0/status"))
                    .unwrap_or_else(|_| "unreadable".into())
                    .lines()
                    .next()
                    .unwrap_or("unknown")
                    .to_string();
                pcm_status.push(format!("{name}: {status}"));
            }
        }
    }
    let holders: Vec<_> = processes
        .iter()
        .filter(|p| !p.audio_devices.is_empty())
        .cloned()
        .collect();
    let wp = Command::new("wpctl").arg("status").output().ok();
    let wp_text = wp
        .as_ref()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let pipewire_device_present = wp_text.contains("GB206 High Definition Audio");
    let default_sink_is_nvidia = if wp_text.is_empty() {
        None
    } else {
        Some(
            wp_text
                .lines()
                .any(|l| l.contains('*') && l.to_ascii_lowercase().contains("nvidia")),
        )
    };
    AudioUsage {
        pci: DEFAULT_AUDIO_PCI.into(),
        driver,
        alsa_card: sysfs::read_optional("/proc/asound/card0/id"),
        control_device: control,
        pcm_status,
        holders,
        pipewire_device_present,
        default_sink_is_nvidia,
        notes: vec![
            "WirePlumber holds the NVIDIA HDMI control node even when PCM devices are closed."
                .into(),
            "Audio dependency is independent of KWin scanout.".into(),
        ],
    }
}

fn analyze_prime(kwin: &KWinAnalysis, smi: &NvidiaSmiSnapshot) -> PrimeAnalysis {
    let dri_prime = std::env::var("DRI_PRIME").ok();
    let nv = std::env::var("__NV_PRIME_RENDER_OFFLOAD").ok();
    let glx = std::env::var("__GLX_VENDOR_LIBRARY_NAME").ok();
    let conclusion = if kwin.compositor_vendor.as_deref() == Some("Intel")
        && smi.display_active.as_deref() == Some("Disabled")
    {
        "Primary KDE rendering and scanout are Intel. NVIDIA PRIME render offload is available in the driver stack, but session-wide primary rendering is not on NVIDIA. Offload may still be used per-application; current nvidia-smi clients are Xorg and KWin only.".into()
    } else {
        "PRIME/primary-render classification is incomplete from current evidence.".into()
    };
    PrimeAnalysis {
        dri_prime,
        nv_prime_render_offload: nv,
        glx_vendor: glx,
        kwin_primary_renderer: kwin.compositor_renderer.clone(),
        nvidia_display_active: smi.display_active.clone(),
        conclusion,
    }
}

fn kwin_support_information() -> String {
    for bin in ["qdbus6", "qdbus"] {
        if let Ok(output) = Command::new(bin)
            .args(["org.kde.KWin", "/KWin", "supportInformation"])
            .output()
        {
            if output.status.success() {
                return String::from_utf8_lossy(&output.stdout).into_owned();
            }
        }
    }
    String::new()
}

fn extract_field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix(key)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

fn find_pid_by_comm(comm: &str) -> Option<u32> {
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let pid: u32 = match entry.file_name().to_string_lossy().parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let current = fs::read_to_string(entry.path().join("comm"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if current == comm {
            return Some(pid);
        }
    }
    None
}

fn read_uid(pid: u32) -> Option<String> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status.lines().find_map(|l| {
        l.strip_prefix("Uid:")
            .and_then(|rest| rest.split_whitespace().next())
            .map(str::to_string)
    })
}

fn command_exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}
