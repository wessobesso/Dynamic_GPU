use std::fs;
use std::path::Path;

use crate::discovery::iommu;
use crate::discovery::sysfs;
use crate::error::Result;
use crate::types::HostSystemInfo;

/// Discover host OS, kernel, IOMMU, and session context.
pub fn discover_host() -> Result<HostSystemInfo> {
    let kernel_release = sysfs::read_optional("/proc/sys/kernel/osrelease")
        .or_else(|| sysfs::read_optional("/proc/version").map(|_| uname_release()))
        .unwrap_or_else(|| "unknown".into());

    let kernel_version = sysfs::read_optional("/proc/version").unwrap_or_default();
    let cmdline = sysfs::read_optional("/proc/cmdline").unwrap_or_default();
    let os_pretty_name = read_os_pretty_name();
    let hostname = sysfs::read_optional("/etc/hostname")
        .or_else(|| sysfs::read_optional("/proc/sys/kernel/hostname"));

    let iommu_enabled = iommu::iommu_groups_present();
    let mut iommu_notes = Vec::new();
    if iommu_enabled {
        iommu_notes.push("IOMMU groups present under /sys/kernel/iommu_groups".into());
    } else {
        iommu_notes.push("No IOMMU groups found — passthrough will not work".into());
    }
    if cmdline.contains("intel_iommu=on") || cmdline.contains("amd_iommu=on") {
        iommu_notes.push("IOMMU explicitly enabled on kernel cmdline".into());
    } else if iommu_enabled {
        iommu_notes.push(
            "IOMMU groups exist without intel_iommu=/amd_iommu= on cmdline \
             (platform may force-enable IOMMU)"
                .into(),
        );
    }
    if cmdline.contains("iommu=pt") {
        iommu_notes.push("iommu=pt present on cmdline".into());
    }
    if !cmdline.contains("vfio") {
        iommu_notes.push("No vfio-related cmdline parameters detected".into());
    }

    Ok(HostSystemInfo {
        kernel_release,
        kernel_version,
        os_pretty_name,
        cmdline,
        iommu_enabled,
        iommu_notes,
        session_type: std::env::var("XDG_SESSION_TYPE").ok(),
        wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
        kwin_drm_devices: std::env::var("KWIN_DRM_DEVICES").ok(),
        hostname,
    })
}

fn uname_release() -> String {
    // Fallback if osrelease missing
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".into())
}

fn read_os_pretty_name() -> Option<String> {
    let content = fs::read_to_string("/etc/os-release").ok()?;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
            return Some(rest.trim_matches('"').to_string());
        }
    }
    None
}

/// Check whether a path looks like a VFIO driver is available.
pub fn vfio_pci_driver_present() -> bool {
    Path::new("/sys/bus/pci/drivers/vfio-pci").is_dir()
}
