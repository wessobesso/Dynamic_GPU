use std::fs;
use std::path::Path;

use crate::discovery::sysfs;
use crate::error::{Error, Result};
use crate::types::{
    LinkInfo, PciAddress, PciBar, PciDevice, PciId, PowerInfo, ResetCapabilities,
};

const PCI_DEVICES: &str = "/sys/bus/pci/devices";

/// List all PCI device addresses present in sysfs.
pub fn list_pci_addresses() -> Result<Vec<String>> {
    sysfs::list_dir_names(PCI_DEVICES)
}

/// Discover a single PCI device by address (e.g. `0000:02:00.0`).
pub fn discover_pci_device(address: &str) -> Result<PciDevice> {
    let path = sysfs::pci_device_path(address);
    if !path.is_dir() {
        return Err(Error::Message(format!(
            "PCI device {address} not found at {}",
            path.display()
        )));
    }

    let addr = PciAddress::parse(address)
        .ok_or_else(|| Error::parse(&path, format!("invalid PCI address: {address}")))?;

    let vendor = sysfs::read_u16_hex(path.join("vendor"))?;
    let device = sysfs::read_u16_hex(path.join("device"))?;
    let subsystem_vendor = sysfs::read_u16_hex(path.join("subsystem_vendor")).ok();
    let subsystem_device = sysfs::read_u16_hex(path.join("subsystem_device")).ok();
    let revision = sysfs::read_u8_hex(path.join("revision")).ok();
    let class = sysfs::read_u32_hex(path.join("class")).ok();

    let driver = sysfs::symlink_target_name(path.join("driver"));
    let kernel_modules = read_modalias_modules(&path);
    let iommu_group = read_iommu_group(&path);
    let reset = read_reset_capabilities(&path);
    let link = read_link_info(&path);
    let power = read_power_info(&path);
    let bars = read_bars(&path);
    let numa_node = sysfs::read_optional(path.join("numa_node"))
        .and_then(|s| s.parse().ok());
    let irq = sysfs::read_optional(path.join("irq")).and_then(|s| s.parse().ok());
    let parent_bridge = detect_parent_bridge(&path);

    let is_display_class = class
        .map(|c| {
            let base = (c >> 16) & 0xff;
            base == 0x03
        })
        .unwrap_or(false);
    let is_nvidia = vendor == 0x10de;
    let is_intel_graphics = vendor == 0x8086 && is_display_class;

    Ok(PciDevice {
        address: addr,
        ids: PciId {
            vendor,
            device,
            subsystem_vendor,
            subsystem_device,
            revision,
            class,
        },
        driver,
        kernel_modules,
        iommu_group,
        reset,
        link,
        power,
        bars,
        numa_node,
        irq,
        parent_bridge,
        is_display_class,
        is_nvidia,
        is_intel_graphics,
    })
}

/// Discover display-class GPUs (VGA / 3D / display controllers) plus NVIDIA audio siblings.
pub fn discover_display_gpus() -> Result<Vec<PciDevice>> {
    let mut devices = Vec::new();
    for addr in list_pci_addresses()? {
        let path = sysfs::pci_device_path(&addr);
        let class = match sysfs::read_u32_hex(path.join("class")) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let vendor = match sysfs::read_u16_hex(path.join("vendor")) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let base = (class >> 16) & 0xff;
        let sub = (class >> 8) & 0xff;
        // 0x03 = Display; also include NVIDIA HD Audio (0x0403) on same slot family
        let is_display = base == 0x03;
        let is_nvidia_audio = vendor == 0x10de && base == 0x04 && sub == 0x03;
        if is_display || is_nvidia_audio {
            devices.push(discover_pci_device(&addr)?);
        }
    }
    Ok(devices)
}

fn read_reset_capabilities(path: &Path) -> ResetCapabilities {
    let reset_node_present = path.join("reset").exists();
    let methods = sysfs::read_optional(path.join("reset_method"))
        .map(|s| {
            s.split_whitespace()
                .map(|m| m.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let flr_available = methods.iter().any(|m| m == "flr");
    let bus_reset_available = methods.iter().any(|m| m == "bus");
    ResetCapabilities {
        reset_node_present,
        methods,
        flr_available,
        bus_reset_available,
    }
}

fn read_link_info(path: &Path) -> LinkInfo {
    LinkInfo {
        current_speed: sysfs::read_optional(path.join("current_link_speed")),
        current_width: sysfs::read_optional(path.join("current_link_width")),
        max_speed: sysfs::read_optional(path.join("max_link_speed")),
        max_width: sysfs::read_optional(path.join("max_link_width")),
    }
}

fn read_power_info(path: &Path) -> PowerInfo {
    PowerInfo {
        power_state: sysfs::read_optional(path.join("power_state")),
        runtime_status: sysfs::read_optional(path.join("power/runtime_status")),
        runtime_control: sysfs::read_optional(path.join("power/control")),
    }
}

fn read_bars(path: &Path) -> Vec<PciBar> {
    let resource = match sysfs::read_optional(path.join("resource")) {
        Some(s) => s,
        None => return Vec::new(),
    };
    let mut bars = Vec::new();
    for (index, line) in resource.lines().enumerate() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let start = u64::from_str_radix(parts[0].trim_start_matches("0x"), 16).unwrap_or(0);
        let end = u64::from_str_radix(parts[1].trim_start_matches("0x"), 16).unwrap_or(0);
        let flags = u64::from_str_radix(parts[2].trim_start_matches("0x"), 16).unwrap_or(0);
        if start == 0 && end == 0 {
            continue;
        }
        bars.push(PciBar {
            index: index as u8,
            start,
            end,
            flags,
        });
    }
    bars
}

fn read_iommu_group(path: &Path) -> Option<u32> {
    let target = fs::read_link(path.join("iommu_group")).ok()?;
    target
        .file_name()
        .and_then(|n| n.to_string_lossy().parse().ok())
}

fn read_modalias_modules(path: &Path) -> Vec<String> {
    // Prefer the `driver` sibling modules listed in modalias via uevent DRIVER/MODALIAS
    // Also check `.../driver/module` is not enough — use `modules` from lspci-style:
    // `/sys/bus/pci/devices/X/modalias` + look at kernel modules via `driver` directory.
    // Practical approach: read `uevent` for DRIVER and scan for known module symlink.
    let mut modules = Vec::new();
    if let Some(uevent) = sysfs::read_optional(path.join("uevent")) {
        for line in uevent.lines() {
            if let Some(rest) = line.strip_prefix("MODALIAS=") {
                // Not a module list; keep for completeness elsewhere.
                let _ = rest;
            }
        }
    }
    // Kernel exposes possible modules under some distros via `driver_override` only.
    // Fall back: inspect `/sys/bus/pci/devices/X/` for nothing; use `lspci`-equivalent
    // by reading the modules associated with the bound driver if present.
    if let Some(driver) = sysfs::symlink_target_name(path.join("driver")) {
        let module_link = Path::new("/sys/bus/pci/drivers")
            .join(&driver)
            .join("module");
        if let Some(module) = sysfs::symlink_target_name(module_link) {
            modules.push(module);
        }
    }
    // Also check for common alternate modules from class/vendor via modules.alias is heavy;
    // include nouveau/nvidia hints for NVIDIA display devices from vendor id.
    if let (Ok(vendor), Ok(class)) = (
        sysfs::read_u16_hex(path.join("vendor")),
        sysfs::read_u32_hex(path.join("class")),
    ) {
        let base = (class >> 16) & 0xff;
        if vendor == 0x10de && base == 0x03 {
            for m in ["nvidia", "nvidia_drm", "nouveau"] {
                if !modules.iter().any(|x| x == m) {
                    // These are *candidate* modules, not necessarily loaded.
                    modules.push(format!("{m} (candidate)"));
                }
            }
        }
        if vendor == 0x8086 && base == 0x03 {
            for m in ["i915", "xe"] {
                if !modules.iter().any(|x| x == m) {
                    modules.push(format!("{m} (candidate)"));
                }
            }
        }
    }
    modules
}

fn detect_parent_bridge(path: &Path) -> Option<String> {
    // Device path like .../0000:00:06.0/0000:02:00.0 — parent directory name is bridge BDF
    let resolved = fs::canonicalize(path).ok()?;
    let parent = resolved.parent()?;
    let name = parent.file_name()?.to_string_lossy().into_owned();
    if PciAddress::parse(&name).is_some() {
        Some(name)
    } else {
        None
    }
}
