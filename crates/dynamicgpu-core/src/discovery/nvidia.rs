use std::fs;
use std::path::Path;

use crate::discovery::sysfs;
use crate::error::Result;
use crate::types::{NvidiaDriverInfo, NvidiaGpuInfo};

const NVIDIA_MODULE: &str = "/sys/module/nvidia";
const NVIDIA_PROC: &str = "/proc/driver/nvidia";
const NVIDIA_PROC_GPUS: &str = "/proc/driver/nvidia/gpus";

const NVIDIA_MODULES: &[&str] = &[
    "nvidia",
    "nvidia_modeset",
    "nvidia_drm",
    "nvidia_uvm",
    "nvidia_peermem",
    "nvidia_wmi_ec_backlight",
];

const DEVICE_NODE_CANDIDATES: &[&str] = &[
    "/dev/nvidia0",
    "/dev/nvidiactl",
    "/dev/nvidia-modeset",
    "/dev/nvidia-uvm",
    "/dev/nvidia-uvm-tools",
];

/// Discover NVIDIA driver and GPU information (read-only).
pub fn discover_nvidia() -> Result<NvidiaDriverInfo> {
    let module_loaded = Path::new(NVIDIA_MODULE).is_dir();
    let module_version = sysfs::read_optional(Path::new(NVIDIA_MODULE).join("version"));
    let proc_version = sysfs::read_optional(Path::new(NVIDIA_PROC).join("version"));
    let open_kernel_module = proc_version
        .as_ref()
        .map(|v| v.contains("Open Kernel Module"));

    let gsp_firmware_param =
        sysfs::read_optional(Path::new(NVIDIA_MODULE).join("parameters/NVreg_EnableGpuFirmware"));
    let rm_firmware_active =
        sysfs::read_optional(Path::new(NVIDIA_MODULE).join("parameters/rm_firmware_active"));

    let device_nodes_present = DEVICE_NODE_CANDIDATES
        .iter()
        .filter(|p| Path::new(p).exists())
        .map(|s| (*s).to_string())
        .collect();

    let gpus = discover_nvidia_gpus()?;
    let loaded_modules = loaded_nvidia_modules();

    Ok(NvidiaDriverInfo {
        module_loaded,
        module_version,
        proc_version,
        open_kernel_module,
        gsp_firmware_param,
        rm_firmware_active,
        device_nodes_present,
        gpus,
        loaded_modules,
    })
}

fn discover_nvidia_gpus() -> Result<Vec<NvidiaGpuInfo>> {
    let path = Path::new(NVIDIA_PROC_GPUS);
    if !path.is_dir() {
        return Ok(Vec::new());
    }

    let mut gpus = Vec::new();
    for name in sysfs::list_dir_names(path)? {
        let info_path = path.join(&name).join("information");
        let fields = parse_nvidia_information(&info_path);
        gpus.push(NvidiaGpuInfo {
            pci_address: name,
            model: fields.get("Model").cloned(),
            gpu_uuid: fields.get("GPU UUID").cloned(),
            video_bios: fields.get("Video BIOS").cloned(),
            gpu_firmware: fields.get("GPU Firmware").cloned(),
            irq: fields.get("IRQ").cloned(),
            bus_type: fields.get("Bus Type").cloned(),
            device_minor: fields.get("Device Minor").cloned(),
            gpu_excluded: fields.get("GPU Excluded").cloned(),
        });
    }
    gpus.sort_by(|a, b| a.pci_address.cmp(&b.pci_address));
    Ok(gpus)
}

fn parse_nvidia_information(path: &Path) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    for line in content.lines() {
        if let Some((key, value)) = line.split_once(':') {
            map.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    map
}

fn loaded_nvidia_modules() -> Vec<String> {
    let Ok(modules) = fs::read_to_string("/proc/modules") else {
        return Vec::new();
    };
    let mut loaded = Vec::new();
    for line in modules.lines() {
        let name = line.split_whitespace().next().unwrap_or("");
        if NVIDIA_MODULES.iter().any(|m| *m == name) || name.starts_with("nvidia") {
            loaded.push(name.to_string());
        }
    }
    loaded.sort();
    loaded.dedup();
    loaded
}
