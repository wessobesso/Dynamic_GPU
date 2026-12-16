//! Structured diagnostic report assembly.

use serde::{Deserialize, Serialize};

use crate::discovery::{
    discover_display_gpus, discover_drm, discover_host, discover_iommu_groups, discover_nvidia,
    host::vfio_pci_driver_present,
};
use crate::error::Result;
use crate::types::{
    DrmCard, GpuOwner, GpuTargetSummary, HostSystemInfo, IommuGroup, NvidiaDriverInfo, PciDevice,
    PhaseInfo, UnknownItem,
};

/// Full Phase 1 diagnostic report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticReport {
    pub generated_at: String,
    pub phase: PhaseInfo,
    pub host: HostSystemInfo,
    pub display_pci_devices: Vec<PciDevice>,
    pub iommu_groups: Vec<IommuGroup>,
    pub drm_cards: Vec<DrmCard>,
    pub nvidia: NvidiaDriverInfo,
    pub vfio_pci_available: bool,
    pub gpu_targets: Vec<GpuTargetSummary>,
    pub unknowns: Vec<UnknownItem>,
    pub warnings: Vec<String>,
}

pub struct ReportBuilder;

impl ReportBuilder {
    pub fn new() -> Self {
        Self
    }

    pub fn collect(&self) -> Result<DiagnosticReport> {
        let host = discover_host()?;
        let display_pci_devices = discover_display_gpus()?;
        let iommu_groups = discover_iommu_groups()?;
        let drm_cards = discover_drm()?;
        let nvidia = discover_nvidia()?;
        let vfio_pci_available = vfio_pci_driver_present();

        let gpu_targets = build_gpu_targets(&display_pci_devices, &iommu_groups, &drm_cards);
        let mut warnings = build_warnings(
            &host,
            &display_pci_devices,
            &nvidia,
            &drm_cards,
            vfio_pci_available,
        );
        let unknowns = build_unknowns(
            &host,
            &display_pci_devices,
            &nvidia,
            &drm_cards,
            &gpu_targets,
            vfio_pci_available,
        );

        if gpu_targets.is_empty() {
            warnings.push("No NVIDIA or Intel display GPUs discovered".into());
        }

        Ok(DiagnosticReport {
            generated_at: chrono::Local::now().to_rfc3339(),
            phase: PhaseInfo {
                phase: 1,
                name: "Hardware Discovery".into(),
                read_only: true,
                description: "Read-only PCI, IOMMU, reset capability, NVIDIA, and DRM discovery. \
                     No bind/unbind/reset/unload performed."
                    .into(),
            },
            host,
            display_pci_devices,
            iommu_groups,
            drm_cards,
            nvidia,
            vfio_pci_available,
            gpu_targets,
            unknowns,
            warnings,
        })
    }
}

impl Default for ReportBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DiagnosticReport {
    pub fn to_json_pretty(&self) -> Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| crate::error::Error::Message(format!("JSON serialize failed: {e}")))
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("=== DynamicGPU Phase 1 Diagnostic Report ===\n");
        out.push_str(&format!("Generated: {}\n", self.generated_at));
        out.push_str(&format!(
            "Phase: {} — {} (read_only={})\n\n",
            self.phase.phase, self.phase.name, self.phase.read_only
        ));

        out.push_str("--- Host ---\n");
        out.push_str(&format!(
            "OS: {}\n",
            self.host.os_pretty_name.as_deref().unwrap_or("unknown")
        ));
        out.push_str(&format!("Kernel: {}\n", self.host.kernel_release));
        out.push_str(&format!("Cmdline: {}\n", self.host.cmdline));
        out.push_str(&format!("IOMMU enabled: {}\n", self.host.iommu_enabled));
        for note in &self.host.iommu_notes {
            out.push_str(&format!("  • {note}\n"));
        }
        out.push_str(&format!(
            "Session: {}  Wayland: {}  KWIN_DRM_DEVICES: {}\n\n",
            self.host.session_type.as_deref().unwrap_or("unset"),
            self.host.wayland_display.as_deref().unwrap_or("unset"),
            self.host
                .kwin_drm_devices
                .as_deref()
                .unwrap_or("unset")
        ));

        out.push_str("--- GPU Targets ---\n");
        if self.gpu_targets.is_empty() {
            out.push_str("(none)\n");
        }
        for t in &self.gpu_targets {
            out.push_str(&format!(
                "{}  [{}]  driver={}  owner={:?}\n",
                t.address,
                t.vendor_device,
                t.driver.as_deref().unwrap_or("(none)"),
                t.owner
            ));
            if let Some(sub) = &t.subsystem {
                out.push_str(&format!("  subsystem: {sub}\n"));
            }
            out.push_str(&format!(
                "  IOMMU group: {}  members: {}\n",
                t.iommu_group
                    .map(|g| g.to_string())
                    .unwrap_or_else(|| "(none)".into()),
                t.iommu_group_devices.join(", ")
            ));
            out.push_str(&format!(
                "  reset methods: {}\n",
                if t.reset_methods.is_empty() {
                    "(none exposed)".into()
                } else {
                    t.reset_methods.join(", ")
                }
            ));
            if let Some(audio) = &t.audio_function {
                out.push_str(&format!(
                    "  audio: {audio} (driver={})\n",
                    t.audio_driver.as_deref().unwrap_or("(none)")
                ));
            }
            out.push_str(&format!(
                "  DRM card: {}  bridge: {}\n",
                t.drm_card.as_deref().unwrap_or("(none)"),
                t.parent_bridge.as_deref().unwrap_or("(unknown)")
            ));
        }
        out.push('\n');

        out.push_str("--- Display PCI Devices ---\n");
        for d in &self.display_pci_devices {
            out.push_str(&format!(
                "{}  {:04x}:{:04x}  class={:06x?}  driver={}  iommu={:?}  reset={:?}  power={:?}\n",
                d.address,
                d.ids.vendor,
                d.ids.device,
                d.ids.class,
                d.driver.as_deref().unwrap_or("(none)"),
                d.iommu_group,
                d.reset.methods,
                d.power.power_state
            ));
            out.push_str(&format!(
                "  link: {} x{} (max {} x{})\n",
                d.link.current_speed.as_deref().unwrap_or("?"),
                d.link.current_width.as_deref().unwrap_or("?"),
                d.link.max_speed.as_deref().unwrap_or("?"),
                d.link.max_width.as_deref().unwrap_or("?")
            ));
        }
        out.push('\n');

        out.push_str("--- DRM Cards ---\n");
        for card in &self.drm_cards {
            out.push_str(&format!(
                "{}  pci={}  driver={}  render={}\n",
                card.name,
                card.pci_address.as_deref().unwrap_or("?"),
                card.driver.as_deref().unwrap_or("?"),
                card.render_node.as_deref().unwrap_or("?")
            ));
            for c in &card.connectors {
                out.push_str(&format!(
                    "  {}  status={}  enabled={}  modes={}\n",
                    c.name,
                    c.status.as_deref().unwrap_or("?"),
                    c.enabled.as_deref().unwrap_or("?"),
                    c.mode_count
                ));
            }
        }
        out.push('\n');

        out.push_str("--- NVIDIA Driver ---\n");
        out.push_str(&format!(
            "module_loaded={}  version={}\n",
            self.nvidia.module_loaded,
            self.nvidia
                .module_version
                .as_deref()
                .unwrap_or("(none)")
        ));
        if let Some(v) = &self.nvidia.proc_version {
            out.push_str(&format!("proc: {v}\n"));
        }
        out.push_str(&format!(
            "open_kernel_module={:?}  NVreg_EnableGpuFirmware={:?}  rm_firmware_active={:?}\n",
            self.nvidia.open_kernel_module,
            self.nvidia.gsp_firmware_param,
            self.nvidia.rm_firmware_active
        ));
        out.push_str(&format!(
            "device nodes: {}\n",
            if self.nvidia.device_nodes_present.is_empty() {
                "(none present)".into()
            } else {
                self.nvidia.device_nodes_present.join(", ")
            }
        ));
        out.push_str(&format!(
            "loaded modules: {}\n",
            self.nvidia.loaded_modules.join(", ")
        ));
        for g in &self.nvidia.gpus {
            out.push_str(&format!(
                "  GPU {}  model={}  vbios={}  firmware={}\n",
                g.pci_address,
                g.model.as_deref().unwrap_or("?"),
                g.video_bios.as_deref().unwrap_or("?"),
                g.gpu_firmware.as_deref().unwrap_or("?")
            ));
        }
        out.push('\n');

        out.push_str(&format!(
            "--- VFIO ---\nvfio-pci driver available: {}\n\n",
            self.vfio_pci_available
        ));

        out.push_str("--- IOMMU Groups (GPU-related) ---\n");
        let gpu_group_ids: Vec<u32> = self
            .gpu_targets
            .iter()
            .filter_map(|t| t.iommu_group)
            .collect();
        for g in &self.iommu_groups {
            if gpu_group_ids.contains(&g.id) {
                out.push_str(&format!("group {}: {}\n", g.id, g.devices.join(", ")));
            }
        }
        out.push_str(&format!(
            "(total IOMMU groups on system: {})\n\n",
            self.iommu_groups.len()
        ));

        if !self.warnings.is_empty() {
            out.push_str("--- Warnings ---\n");
            for w in &self.warnings {
                out.push_str(&format!("! {w}\n"));
            }
            out.push('\n');
        }

        out.push_str("--- Unknowns / Not Yet Verified ---\n");
        for (i, u) in self.unknowns.iter().enumerate() {
            out.push_str(&format!("{}. {}\n", i + 1, u.topic));
            out.push_str(&format!("   detail: {}\n", u.detail));
            out.push_str(&format!("   why: {}\n", u.why_it_matters));
            out.push_str(&format!("   next: {}\n", u.how_to_resolve));
        }

        out
    }
}

fn build_gpu_targets(
    devices: &[PciDevice],
    groups: &[IommuGroup],
    drm: &[DrmCard],
) -> Vec<GpuTargetSummary> {
    let mut targets = Vec::new();
    for d in devices.iter().filter(|d| d.is_display_class && d.is_nvidia) {
        let addr = d.address.as_sysfs();
        let group_devices = d
            .iommu_group
            .and_then(|id| groups.iter().find(|g| g.id == id))
            .map(|g| g.devices.clone())
            .unwrap_or_default();

        // Audio function: same bus/device, function 1 typically
        let audio = devices.iter().find(|a| {
            a.is_nvidia
                && a.address.domain == d.address.domain
                && a.address.bus == d.address.bus
                && a.address.device == d.address.device
                && a.address.function != d.address.function
                && !a.is_display_class
        });

        let drm_card = drm
            .iter()
            .find(|c| c.pci_address.as_deref() == Some(addr.as_str()))
            .map(|c| c.name.clone());

        let owner = match d.driver.as_deref() {
            Some("nvidia") | Some("nvidia_drm") => GpuOwner::HostNvidia,
            Some("nouveau") => GpuOwner::HostNouveau,
            Some("vfio-pci") => GpuOwner::Vfio,
            None => GpuOwner::Unbound,
            _ => GpuOwner::Unknown,
        };

        let subsystem = match (d.ids.subsystem_vendor, d.ids.subsystem_device) {
            (Some(sv), Some(sd)) => Some(format!("{sv:04x}:{sd:04x}")),
            _ => None,
        };

        targets.push(GpuTargetSummary {
            address: addr,
            vendor_device: format!("{:04x}:{:04x}", d.ids.vendor, d.ids.device),
            subsystem,
            driver: d.driver.clone(),
            owner,
            iommu_group: d.iommu_group,
            iommu_group_devices: group_devices,
            reset_methods: d.reset.methods.clone(),
            audio_function: audio.map(|a| a.address.as_sysfs()),
            audio_driver: audio.and_then(|a| a.driver.clone()),
            drm_card,
            parent_bridge: d.parent_bridge.clone(),
        });
    }
    targets
}

fn build_warnings(
    host: &HostSystemInfo,
    devices: &[PciDevice],
    nvidia: &NvidiaDriverInfo,
    drm: &[DrmCard],
    vfio: bool,
) -> Vec<String> {
    let mut w = Vec::new();

    if nvidia.module_loaded && nvidia.device_nodes_present.is_empty() {
        w.push(
            "NVIDIA kernel module is loaded but /dev/nvidia* nodes are absent — \
             userspace (nvidia-smi, CUDA, rendering clients) cannot talk to the driver"
                .into(),
        );
    }

    if !vfio {
        w.push("vfio-pci driver is not loaded/available under /sys/bus/pci/drivers".into());
    }

    let nvidia_gpu = devices.iter().find(|d| d.is_nvidia && d.is_display_class);
    if let Some(gpu) = nvidia_gpu {
        if gpu.reset.methods.is_empty() {
            w.push("NVIDIA GPU exposes no reset_method entries in sysfs".into());
        }
        if let Some(speed) = &gpu.link.current_speed {
            if speed.starts_with("2.5") {
                w.push(format!(
                    "NVIDIA PCIe link is currently {speed} (Gen1) — may indicate power-saving \
                     link state, not full runtime bandwidth"
                ));
            }
        }
        // Audio without reset
        if let Some(audio) = devices.iter().find(|a| {
            a.is_nvidia
                && a.address.bus == gpu.address.bus
                && a.address.device == gpu.address.device
                && !a.is_display_class
        }) {
            if !audio.reset.reset_node_present {
                w.push(format!(
                    "NVIDIA audio function {} has no sysfs reset node — group reset strategy \
                     must account for this in Phase 2",
                    audio.address
                ));
            }
        }
    }

    let intel_edp_connected = drm.iter().any(|c| {
        c.connectors
            .iter()
            .any(|conn| conn.name.contains("eDP") && conn.status.as_deref() == Some("connected"))
            && c.vendor == Some(0x8086)
    });
    let nvidia_edp_connected = drm.iter().any(|c| {
        c.connectors
            .iter()
            .any(|conn| conn.name.contains("eDP") && conn.status.as_deref() == Some("connected"))
            && c.vendor == Some(0x10de)
    });
    if intel_edp_connected && !nvidia_edp_connected {
        w.push(
            "Internal panel (eDP) is connected on Intel DRM only; NVIDIA also exposes an eDP \
             connector but it is not connected — display routing/MUX behavior needs confirmation"
                .into(),
        );
    }

    if host.session_type.as_deref() == Some("wayland") && host.kwin_drm_devices.is_none() {
        w.push(
            "Wayland session active without KWIN_DRM_DEVICES — KWin is using default DRM device \
             selection (not an error; relevant for Phase 4)"
                .into(),
        );
    }

    w
}

fn build_unknowns(
    host: &HostSystemInfo,
    devices: &[PciDevice],
    nvidia: &NvidiaDriverInfo,
    drm: &[DrmCard],
    targets: &[GpuTargetSummary],
    vfio: bool,
) -> Vec<UnknownItem> {
    let mut u = Vec::new();

    u.push(UnknownItem {
        topic: "Blackwell GSP / WPR2 retention after reset".into(),
        detail: "Phase 1 only reads reset_method capability; no FLR/bus reset was executed. \
                 GSP firmware state after guest ownership is unverified on this RTX 5060 Laptop."
            .into(),
        why_it_matters: "Failed GSP re-init after VFIO handback is a known failure mode on \
                         Blackwell (see open-gpu-kernel-modules#1442)."
            .into(),
        how_to_resolve: "Phase 2 reset diagnostics: FLR, bus reset, repeated cycles, then NVIDIA \
                         re-bind and GSP readiness checks — without starting a Windows VM."
            .into(),
    });

    u.push(UnknownItem {
        topic: "Whether FLR actually recovers this laptop GPU".into(),
        detail: format!(
            "sysfs advertises methods {:?} on the NVIDIA VGA function; advertising ≠ working.",
            targets
                .first()
                .map(|t| t.reset_methods.clone())
                .unwrap_or_default()
        ),
        why_it_matters: "Automated handoff depends on a reliable reset path.".into(),
        how_to_resolve: "Phase 2: execute controlled reset tests with validation after each method."
            .into(),
    });

    u.push(UnknownItem {
        topic: "Advanced Optimus / MUX / internal panel ownership".into(),
        detail: "Both Intel and NVIDIA DRM expose eDP connectors; only Intel eDP reports \
                 connected/enabled in this snapshot. Whether the panel can be driven by NVIDIA \
                 (MUX switch) is unknown."
            .into(),
        why_it_matters: "Affects whether NVIDIA can be a full desktop rendering GPU including \
                         the built-in display, vs external-only outputs."
            .into(),
        how_to_resolve: "Inspect Lenovo ACPI/WMI (ideapad/gamezone), firmware GPU mode settings, \
                         and connector routing under each MUX mode — still read-only where possible."
            .into(),
    });

    u.push(UnknownItem {
        topic: "KWin primary DRM device hot-switch".into(),
        detail: format!(
            "Session is {:?}; KWIN_DRM_DEVICES={:?}. Whether KWin can change primary render \
             GPU without restarting the session is not verified.",
            host.session_type, host.kwin_drm_devices
        ),
        why_it_matters: "Required for unrestricted NVIDIA desktop use plus detach without logout."
            .into(),
        how_to_resolve: "Phase 4: investigate KWin DRM device management against this dual-GPU setup."
            .into(),
    });

    if nvidia.module_loaded && nvidia.device_nodes_present.is_empty() {
        u.push(UnknownItem {
            topic: "NVIDIA device node absence while module is bound".into(),
            detail: format!(
                "module_loaded={} nodes={:?}. Cause not yet diagnosed (udev, persistence, \
                 failed init, permissions, or transient state).",
                nvidia.module_loaded, nvidia.device_nodes_present
            ),
            why_it_matters: "Host ownership is incomplete if userspace cannot open the device."
                .into(),
            how_to_resolve: "Check dmesg/journal for NVRM/GSP errors, udev rules, and \
                             nvidia-modprobe — still without unbinding the GPU."
                .into(),
        });
    }

    if !vfio {
        u.push(UnknownItem {
            topic: "VFIO stack readiness".into(),
            detail: "vfio-pci is not present as a loaded PCI driver.".into(),
            why_it_matters: "Phase 3+ binding requires vfio-pci (and typically vfio, vfio_iommu_type1)."
                .into(),
            how_to_resolve: "Install/load vfio modules when entering Phase 3; do not bind devices yet \
                             in Phase 1."
                .into(),
        });
    }

    u.push(UnknownItem {
        topic: "External display physical routing".into(),
        detail: format!(
            "NVIDIA connectors: {:?}; Intel connectors: {:?}. No external displays were connected \
             during this capture.",
            drm.iter()
                .filter(|c| c.vendor == Some(0x10de))
                .flat_map(|c| c.connectors.iter().map(|x| x.name.clone()))
                .collect::<Vec<_>>(),
            drm.iter()
                .filter(|c| c.vendor == Some(0x8086))
                .flat_map(|c| c.connectors.iter().map(|x| x.name.clone()))
                .collect::<Vec<_>>()
        ),
        why_it_matters: "Confirms which GPU owns HDMI/DP ports for host vs guest display use.".into(),
        how_to_resolve: "Connect an external display and re-run `dynamicgpu inspect` / diagnostics."
            .into(),
    });

    let _ = devices; // reserved for future per-device unknowns
    u
}
