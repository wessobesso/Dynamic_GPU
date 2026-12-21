//! Shared data types for hardware discovery reports.

use serde::{Deserialize, Serialize};

/// High-level ownership inferred from driver bindings (read-only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuOwner {
    HostNvidia,
    HostNouveau,
    Vfio,
    Unbound,
    Unknown,
}

/// PCI address in domain:bus:device.function form.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PciAddress {
    /// Wider than 16 bits: Intel VMD creates domains from `10000` upwards.
    pub domain: u32,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl PciAddress {
    pub fn parse(s: &str) -> Option<Self> {
        // Accept "0000:02:00.0" or "02:00.0"
        let parts: Vec<&str> = s.split(':').collect();
        let (domain, bus_str, rest) = match parts.as_slice() {
            [d, b, r] => (u32::from_str_radix(d, 16).ok()?, *b, *r),
            [b, r] => (0u32, *b, *r),
            _ => return None,
        };
        let bus = u8::from_str_radix(bus_str, 16).ok()?;
        let (dev, func) = rest.split_once('.')?;
        Some(Self {
            domain,
            bus,
            device: u8::from_str_radix(dev, 16).ok()?,
            function: u8::from_str_radix(func, 16).ok()?,
        })
    }

    pub fn as_sysfs(&self) -> String {
        format!(
            "{:04x}:{:02x}:{:02x}.{}",
            self.domain, self.bus, self.device, self.function
        )
    }
}

impl std::fmt::Display for PciAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_sysfs())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciId {
    pub vendor: u16,
    pub device: u16,
    pub subsystem_vendor: Option<u16>,
    pub subsystem_device: Option<u16>,
    pub revision: Option<u8>,
    pub class: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciBar {
    pub index: u8,
    pub start: u64,
    pub end: u64,
    pub flags: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResetCapabilities {
    /// Whether `/sys/.../reset` exists (write triggers reset — we do not write).
    pub reset_node_present: bool,
    /// Ordered methods from `/sys/.../reset_method` (e.g. `flr`, `bus`).
    pub methods: Vec<String>,
    /// True if `flr` appears in methods.
    pub flr_available: bool,
    /// True if `bus` appears in methods.
    pub bus_reset_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkInfo {
    pub current_speed: Option<String>,
    pub current_width: Option<String>,
    pub max_speed: Option<String>,
    pub max_width: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerInfo {
    pub power_state: Option<String>,
    pub runtime_status: Option<String>,
    pub runtime_control: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciDevice {
    pub address: PciAddress,
    pub ids: PciId,
    pub driver: Option<String>,
    pub kernel_modules: Vec<String>,
    pub iommu_group: Option<u32>,
    pub reset: ResetCapabilities,
    pub link: LinkInfo,
    pub power: PowerInfo,
    pub bars: Vec<PciBar>,
    pub numa_node: Option<i32>,
    pub irq: Option<u32>,
    pub parent_bridge: Option<String>,
    pub is_display_class: bool,
    pub is_nvidia: bool,
    pub is_intel_graphics: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IommuGroup {
    pub id: u32,
    pub devices: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrmConnector {
    pub name: String,
    pub status: Option<String>,
    pub enabled: Option<String>,
    pub mode_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrmCard {
    pub name: String,
    pub pci_address: Option<String>,
    pub vendor: Option<u16>,
    pub device: Option<u16>,
    pub driver: Option<String>,
    pub connectors: Vec<DrmConnector>,
    pub render_node: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NvidiaGpuInfo {
    pub pci_address: String,
    pub model: Option<String>,
    pub gpu_uuid: Option<String>,
    pub video_bios: Option<String>,
    pub gpu_firmware: Option<String>,
    pub irq: Option<String>,
    pub bus_type: Option<String>,
    pub device_minor: Option<String>,
    pub gpu_excluded: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NvidiaDriverInfo {
    pub module_loaded: bool,
    pub module_version: Option<String>,
    pub proc_version: Option<String>,
    pub open_kernel_module: Option<bool>,
    pub gsp_firmware_param: Option<String>,
    pub rm_firmware_active: Option<String>,
    pub device_nodes_present: Vec<String>,
    pub gpus: Vec<NvidiaGpuInfo>,
    pub loaded_modules: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostSystemInfo {
    pub kernel_release: String,
    pub kernel_version: String,
    pub os_pretty_name: Option<String>,
    pub cmdline: String,
    pub iommu_enabled: bool,
    pub iommu_notes: Vec<String>,
    pub session_type: Option<String>,
    pub wayland_display: Option<String>,
    pub kwin_drm_devices: Option<String>,
    pub hostname: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuTargetSummary {
    pub address: String,
    pub vendor_device: String,
    pub subsystem: Option<String>,
    pub driver: Option<String>,
    pub owner: GpuOwner,
    pub iommu_group: Option<u32>,
    pub iommu_group_devices: Vec<String>,
    pub reset_methods: Vec<String>,
    pub audio_function: Option<String>,
    pub audio_driver: Option<String>,
    pub drm_card: Option<String>,
    pub parent_bridge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnknownItem {
    pub topic: String,
    pub detail: String,
    pub why_it_matters: String,
    pub how_to_resolve: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhaseInfo {
    pub phase: u32,
    pub name: String,
    pub read_only: bool,
    pub description: String,
}
