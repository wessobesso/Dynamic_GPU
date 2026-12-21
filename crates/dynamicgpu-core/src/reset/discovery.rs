//! Read-only reset capability and bus-reset safety discovery.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::discovery::{discover_pci_device, sysfs};
use crate::error::Result;
use crate::types::PciAddress;

use super::{KernelLogScan, OperationCategory};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResetCapabilityReport {
    pub generated_at: String,
    pub category: OperationCategory,
    pub gpu_pci: String,
    pub audio_pci: String,
    pub gpu_vendor_device: String,
    pub audio_vendor_device: Option<String>,
    pub gpu_driver: Option<String>,
    pub audio_driver: Option<String>,
    pub gpu_reset_node: bool,
    pub gpu_reset_methods: Vec<String>,
    pub original_reset_method: Option<String>,
    pub flr_advertised: bool,
    pub bus_advertised: bool,
    pub audio_reset_node: bool,
    pub audio_reset_methods: Vec<String>,
    pub parent_bridge: Option<String>,
    pub parent_bridge_reset_methods: Vec<String>,
    pub devices_on_gpu_bus: Vec<String>,
    pub iommu_group: Option<u32>,
    pub iommu_members: Vec<String>,
    pub notes: Vec<String>,
    pub bus_reset_safety: BusResetSafetyReport,
    pub kernel_log_baseline: KernelLogScan,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BusResetSafetyReport {
    pub generated_at: String,
    pub executable: bool,
    pub execution_blocked_reason: String,
    pub gpu_pci: String,
    pub parent_bridge: Option<String>,
    pub parent_bridge_reset_methods: Vec<String>,
    pub devices_on_secondary_bus: Vec<BusPeer>,
    pub audio_function_would_be_affected: bool,
    pub host_critical_devices_on_bus: Vec<String>,
    pub reset_scope: String,
    pub findings: Vec<String>,
    pub approval_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BusPeer {
    pub address: String,
    pub vendor_device: String,
    pub class: Option<String>,
    pub driver: Option<String>,
    pub description: String,
}

/// Discover reset methods and build a bus-reset safety report. Never writes sysfs.
pub fn discover_reset_capabilities(
    gpu_pci: &str,
    audio_pci: &str,
) -> Result<ResetCapabilityReport> {
    let gpu = discover_pci_device(gpu_pci)?;
    let audio = discover_pci_device(audio_pci).ok();
    let original = sysfs::read_optional(sysfs::pci_device_path(gpu_pci).join("reset_method"));
    let parent = gpu.parent_bridge.clone();
    let parent_methods = parent
        .as_ref()
        .and_then(|b| sysfs::read_optional(sysfs::pci_device_path(b).join("reset_method")))
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();

    let bus_devices = devices_on_same_bus(gpu_pci)?;
    let iommu_members = gpu.iommu_group.map(iommu_members).unwrap_or_default();

    let mut notes = Vec::new();
    notes.push(
        "sysfs reset_method lists advertised/enabled methods; it does not prove a reset recovers the GPU."
            .into(),
    );
    if gpu.reset.flr_available {
        notes.push("FLR is advertised on the NVIDIA VGA function.".into());
    } else {
        notes.push("FLR is not advertised on the NVIDIA VGA function.".into());
    }
    if gpu.reset.bus_reset_available {
        notes.push(
            "Bus reset is advertised but remains non-executable in Phase 2 until a safety review."
                .into(),
        );
    }
    if audio
        .as_ref()
        .map(|a| !a.reset.reset_node_present)
        .unwrap_or(false)
    {
        notes.push(
            "Audio function has no sysfs reset node; FLR of the VGA function should not be assumed to reset audio."
                .into(),
        );
    }

    let bus_reset_safety = build_bus_reset_safety(gpu_pci, audio_pci, &gpu, parent.as_deref())?;
    let kernel_log_baseline = super::verification::scan_kernel_logs(None);

    Ok(ResetCapabilityReport {
        generated_at: chrono::Local::now().to_rfc3339(),
        category: OperationCategory::ReadOnly,
        gpu_pci: gpu_pci.to_string(),
        audio_pci: audio_pci.to_string(),
        gpu_vendor_device: format!("{:04x}:{:04x}", gpu.ids.vendor, gpu.ids.device),
        audio_vendor_device: audio
            .as_ref()
            .map(|a| format!("{:04x}:{:04x}", a.ids.vendor, a.ids.device)),
        gpu_driver: gpu.driver.clone(),
        audio_driver: audio.as_ref().and_then(|a| a.driver.clone()),
        gpu_reset_node: gpu.reset.reset_node_present,
        gpu_reset_methods: gpu.reset.methods.clone(),
        original_reset_method: original,
        flr_advertised: gpu.reset.flr_available,
        bus_advertised: gpu.reset.bus_reset_available,
        audio_reset_node: audio
            .as_ref()
            .map(|a| a.reset.reset_node_present)
            .unwrap_or(false),
        audio_reset_methods: audio
            .as_ref()
            .map(|a| a.reset.methods.clone())
            .unwrap_or_default(),
        parent_bridge: parent,
        parent_bridge_reset_methods: parent_methods,
        devices_on_gpu_bus: bus_devices,
        iommu_group: gpu.iommu_group,
        iommu_members,
        notes,
        bus_reset_safety,
        kernel_log_baseline,
    })
}

pub fn build_bus_reset_safety(
    gpu_pci: &str,
    audio_pci: &str,
    gpu: &crate::types::PciDevice,
    parent: Option<&str>,
) -> Result<BusResetSafetyReport> {
    let peers = peer_details(gpu_pci)?;
    let parent_methods = parent
        .and_then(|b| sysfs::read_optional(sysfs::pci_device_path(b).join("reset_method")))
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();

    let audio_on_bus = peers.iter().any(|p| p.address == audio_pci);
    let host_critical: Vec<String> = peers
        .iter()
        .filter(|p| p.address != gpu_pci && p.address != audio_pci)
        .map(|p| {
            format!(
                "{} {} driver={}",
                p.address,
                p.vendor_device,
                p.driver.as_deref().unwrap_or("none")
            )
        })
        .collect();

    let mut findings = Vec::new();
    findings.push(format!(
        "GPU parent bridge: {}",
        parent.unwrap_or("(unknown)")
    ));
    findings.push(format!(
        "Devices sharing PCI bus with the GPU: {}",
        peers
            .iter()
            .map(|p| p.address.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    if audio_on_bus {
        findings.push(
            "A secondary bus reset would affect the NVIDIA audio function on the same bus.".into(),
        );
    }
    if host_critical.is_empty() {
        findings.push(
            "No additional PCI devices were found on the GPU secondary bus besides the NVIDIA functions."
                .into(),
        );
    } else {
        findings.push(format!(
            "Host devices other than NVIDIA VGA/audio share this bus: {}",
            host_critical.join("; ")
        ));
    }
    findings.push(
        "Bus reset is a wider operation than FLR and is not executable in this Phase 2 build."
            .into(),
    );
    findings.push(
        "Desktop GB202/GB203 WPR2 reports must not be assumed to apply to this laptop GB206M GPU."
            .into(),
    );

    let _ = gpu;
    Ok(BusResetSafetyReport {
        generated_at: chrono::Local::now().to_rfc3339(),
        executable: false,
        execution_blocked_reason:
            "Bus reset requires a separate safety review and explicit approval. Phase 2 does not execute it."
                .into(),
        gpu_pci: gpu_pci.to_string(),
        parent_bridge: parent.map(str::to_string),
        parent_bridge_reset_methods: parent_methods,
        devices_on_secondary_bus: peers,
        audio_function_would_be_affected: audio_on_bus,
        host_critical_devices_on_bus: host_critical,
        reset_scope: "Secondary bus reset on the GPU parent bridge would reset every device on the GPU's PCI bus, including the HD Audio function.".into(),
        findings,
        approval_required: true,
    })
}

fn devices_on_same_bus(pci: &str) -> Result<Vec<String>> {
    let addr = PciAddress::parse(pci)
        .ok_or_else(|| crate::error::Error::Message(format!("invalid PCI address {pci}")))?;
    let mut out = Vec::new();
    for name in sysfs::list_dir_names("/sys/bus/pci/devices")? {
        if let Some(other) = PciAddress::parse(&name) {
            if other.domain == addr.domain && other.bus == addr.bus {
                out.push(name);
            }
        }
    }
    Ok(out)
}

fn peer_details(pci: &str) -> Result<Vec<BusPeer>> {
    let mut peers = Vec::new();
    for addr in devices_on_same_bus(pci)? {
        let dev = discover_pci_device(&addr)?;
        peers.push(BusPeer {
            address: addr,
            vendor_device: format!("{:04x}:{:04x}", dev.ids.vendor, dev.ids.device),
            class: dev.ids.class.map(|c| format!("{c:06x}")),
            driver: dev.driver,
            description: if dev.is_display_class {
                "display controller".into()
            } else if dev.is_nvidia {
                "NVIDIA companion function".into()
            } else {
                "PCI device".into()
            },
        });
    }
    Ok(peers)
}

fn iommu_members(group: u32) -> Vec<String> {
    let path = format!("/sys/kernel/iommu_groups/{group}/devices");
    fs::read_dir(path)
        .ok()
        .map(|entries| {
            let mut v: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        })
        .unwrap_or_default()
}

/// Read PCI vendor/device from config space bytes 0..4. Read-only.
pub fn read_config_ids(pci: &str) -> (bool, Option<String>) {
    let path = sysfs::pci_device_path(pci).join("config");
    match fs::read(&path) {
        Ok(bytes) if bytes.len() >= 4 => {
            let vendor = u16::from_le_bytes([bytes[0], bytes[1]]);
            let device = u16::from_le_bytes([bytes[2], bytes[3]]);
            (true, Some(format!("{vendor:04x}:{device:04x}")))
        }
        Ok(_) => (false, None),
        Err(_) => (false, None),
    }
}

pub fn snapshot_function(pci: &str) -> super::PciFunctionSnapshot {
    let path = sysfs::pci_device_path(pci);
    let vendor = sysfs::read_u16_hex(path.join("vendor")).ok();
    let device = sysfs::read_u16_hex(path.join("device")).ok();
    let (config_readable, config_vendor_device) = read_config_ids(pci);
    let methods = sysfs::read_optional(path.join("reset_method"))
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();
    let iommu_group = fs::read_link(path.join("iommu_group"))
        .ok()
        .and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()))
        .and_then(|n| n.parse().ok());
    super::PciFunctionSnapshot {
        address: pci.to_string(),
        vendor,
        device,
        driver: sysfs::symlink_target_name(path.join("driver")),
        iommu_group,
        power_state: sysfs::read_optional(path.join("power_state")),
        reset_methods: methods,
        reset_node_present: Path::new(&path.join("reset")).exists(),
        config_readable,
        config_vendor_device,
    }
}
