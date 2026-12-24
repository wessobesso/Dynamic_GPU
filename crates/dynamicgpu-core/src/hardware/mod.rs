//! Read-only, vendor-neutral discovery for two-GPU computers.
//!
//! Nothing here assumes an address, a model, a card number, or which vendor
//! fills which role.

mod related;
mod usage;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::discovery::{discover_drm_at, discover_iommu_groups_at, sysfs, SystemRoot};
use crate::error::{Error, Result};
use crate::types::{DrmConnector, IommuGroup, PciAddress};

pub use related::{RelatedDevice, Relation};
pub use usage::{GpuUsage, GpuUser, Holder};

const PCI_DEVICES: &str = "/sys/bus/pci/devices";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vendor {
    Intel,
    Amd,
    Nvidia,
    Other,
}

impl Vendor {
    pub fn from_pci(id: u16) -> Self {
        match id {
            0x8086 => Self::Intel,
            0x1002 => Self::Amd,
            0x10de => Self::Nvidia,
            _ => Self::Other,
        }
    }

    /// Linux drivers DynamicGPU plans to work with, per GPU vendor.
    pub fn native_drivers(self) -> &'static [&'static str] {
        match self {
            Self::Intel => &["i915", "xe"],
            Self::Amd => &["amdgpu"],
            Self::Nvidia => &["nvidia"],
            Self::Other => &[],
        }
    }
}

impl std::fmt::Display for Vendor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Intel => "Intel",
            Self::Amd => "AMD",
            Self::Nvidia => "NVIDIA",
            Self::Other => "Other",
        })
    }
}

/// Whether a GPU is built into the CPU. Linux does not say so directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuKind {
    Integrated,
    Discrete,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuInfo {
    pub vendor: Vendor,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineInfo {
    pub vendor: Option<String>,
    pub product: Option<String>,
    pub version: Option<String>,
    pub firmware_version: Option<String>,
    pub os: Option<String>,
    pub kernel: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IommuInfo {
    /// Groups exist, so the IOMMU is isolating devices right now.
    pub active: bool,
    pub units: Vec<String>,
    pub groups: Vec<IommuGroup>,
}

/// One PCI device, with only the facts needed to reason about GPUs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciNode {
    pub address: String,
    pub vendor_id: u16,
    pub device_id: u16,
    pub subsystem: Option<(u16, u16)>,
    pub class: u32,
    pub driver: Option<String>,
    pub iommu_group: Option<u32>,
    /// Bridges above this device, outermost first.
    pub ancestors: Vec<String>,
    /// Position in the PCI tree without bus numbers, which can change.
    pub topology: String,
    pub links: Vec<String>,
    pub virtual_function: bool,
}

impl PciNode {
    pub fn base_class(&self) -> u32 {
        self.class >> 16
    }
    pub fn is_display(&self) -> bool {
        self.base_class() == 0x03
    }
    pub fn is_bridge(&self) -> bool {
        self.base_class() == 0x06
    }
    pub fn slot(&self) -> &str {
        self.address.rsplit_once('.').map_or(&self.address, |s| s.0)
    }
    /// Plain-language device type.
    pub fn kind_name(&self) -> &'static str {
        match self.class >> 8 {
            0x0401 | 0x0403 => "audio",
            0x0c03 => "USB controller",
            0x0c80 => "USB-C controller",
            0x0108 => "NVMe storage",
            0x0200 | 0x0280 => "network",
            c if c >> 8 == 0x03 => "display",
            c if c >> 8 == 0x06 => "bridge",
            _ => "other device",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub card: Option<String>,
    pub render_node: Option<String>,
    pub connectors: Vec<DrmConnector>,
}

impl DisplayInfo {
    /// Connectors with a screen that is switched on.
    pub fn active(&self) -> Vec<&DrmConnector> {
        self.connectors
            .iter()
            .filter(|c| {
                c.status.as_deref() == Some("connected") && c.enabled.as_deref() == Some("enabled")
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gpu {
    pub pci: PciNode,
    pub vendor: Vendor,
    /// Marketing name when the driver or the PCI ID database provides one.
    pub model: Option<String>,
    pub kind: GpuKind,
    pub kind_reason: String,
    pub boot_display: Option<bool>,
    pub reset_methods: Vec<String>,
    pub video_bios: Option<String>,
    pub display: DisplayInfo,
    pub related: Vec<RelatedDevice>,
    /// Reasons this GPU's device group cannot be moved safely.
    pub isolation_problems: Vec<String>,
    pub usage: GpuUsage,
}

impl Gpu {
    pub fn address(&self) -> &str {
        &self.pci.address
    }
    pub fn name(&self) -> String {
        let id = format!("{:04x}:{:04x}", self.pci.vendor_id, self.pci.device_id);
        match &self.model {
            Some(m) => format!("{m} [{id}]"),
            None => format!("{} GPU [{id}]", self.vendor),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Inventory {
    /// False when the data came from a fixture. Never treat that as a hardware test.
    pub physical: bool,
    pub cpu: CpuInfo,
    pub machine: MachineInfo,
    pub iommu: IommuInfo,
    pub gpus: Vec<Gpu>,
    /// Display devices outside the project's scope, such as server management chips.
    pub other_displays: Vec<String>,
    /// Versions of loaded out-of-tree GPU drivers.
    pub driver_versions: BTreeMap<String, String>,
    pub firmware_packages: BTreeMap<String, String>,
    pub notes: Vec<String>,
}

impl Inventory {
    pub fn gpu(&self, address: &str) -> Option<&Gpu> {
        let wanted = PciAddress::parse(address)?.as_sysfs();
        self.gpus.iter().find(|g| g.pci.address == wanted)
    }
}

/// Discover the hardware. Reads only; never opens a GPU device node.
pub fn discover(root: &SystemRoot) -> Result<Inventory> {
    let mut notes = Vec::new();
    let pci = scan_pci(root, &mut notes)?;
    let groups = discover_iommu_groups_at(root)?;
    let cards = discover_drm_at(root)?;

    let mut gpus = Vec::new();
    let mut other_displays = Vec::new();
    for node in pci.values().filter(|n| n.is_display()) {
        let vendor = Vendor::from_pci(node.vendor_id);
        if node.virtual_function {
            notes.push(format!(
                "{} is a virtual function of another GPU and is not counted.",
                node.address
            ));
            continue;
        }
        if vendor == Vendor::Other {
            other_displays.push(format!(
                "{} [{:04x}:{:04x}]",
                node.address, node.vendor_id, node.device_id
            ));
            continue;
        }
        let path = root.path(PCI_DEVICES).join(&node.address);
        let (kind, kind_reason) = classify(node, vendor, &pci);
        let card = cards
            .iter()
            .find(|c| c.pci_address.as_deref() == Some(node.address.as_str()));
        let (related, isolation_problems) = related::collect(node, &pci, &groups);
        let nvidia = nvidia_info(root, &node.address);
        gpus.push(Gpu {
            vendor,
            model: nvidia
                .get("Model")
                .cloned()
                .or_else(|| pci_database_name(root, node.vendor_id, node.device_id)),
            kind,
            kind_reason,
            boot_display: sysfs::read_optional(path.join("boot_vga")).map(|v| v == "1"),
            reset_methods: sysfs::read_optional(path.join("reset_method"))
                .map(|m| m.split_whitespace().map(String::from).collect())
                .unwrap_or_default(),
            video_bios: nvidia
                .get("Video BIOS")
                .filter(|v| !v.contains('?'))
                .cloned()
                .or_else(|| sysfs::read_optional(path.join("vbios_version"))),
            display: DisplayInfo {
                card: card.map(|c| c.name.clone()),
                render_node: card.and_then(|c| c.render_node.clone()),
                connectors: card.map(|c| c.connectors.clone()).unwrap_or_default(),
            },
            related,
            isolation_problems,
            usage: GpuUsage::default(),
            pci: node.clone(),
        });
    }
    usage::fill(root, &mut gpus);

    Ok(Inventory {
        physical: root.is_live(),
        cpu: read_cpu(root),
        machine: read_machine(root),
        iommu: IommuInfo {
            active: groups.iter().any(|g| !g.devices.is_empty()),
            units: sysfs::list_dir_names(root.path("/sys/class/iommu")).unwrap_or_default(),
            groups,
        },
        gpus,
        other_displays,
        driver_versions: sysfs::read_optional(root.path("/sys/module/nvidia/version"))
            .map(|v| BTreeMap::from([("nvidia".to_string(), v)]))
            .unwrap_or_default(),
        firmware_packages: read_firmware_packages(root),
        notes,
    })
}

fn scan_pci(root: &SystemRoot, notes: &mut Vec<String>) -> Result<BTreeMap<String, PciNode>> {
    let base = root.path(PCI_DEVICES);
    let mut nodes = BTreeMap::new();
    for address in sysfs::list_dir_names(&base)? {
        match read_pci_node(root, &base.join(&address), &address) {
            Ok(node) => {
                nodes.insert(address, node);
            }
            Err(e) => notes.push(format!("{address} could not be read: {e}")),
        }
    }
    Ok(nodes)
}

fn read_pci_node(root: &SystemRoot, path: &Path, address: &str) -> Result<PciNode> {
    let real = root
        .resolve(path)
        .ok_or_else(|| Error::Message(format!("cannot resolve {}", path.display())))?;
    let mut ancestors = Vec::new();
    let mut topology = Vec::new();
    for part in real.iter().map(|p| p.to_string_lossy()) {
        if part.starts_with("pci") {
            topology.push(part.into_owned());
        } else if let Some(a) = PciAddress::parse(&part) {
            topology.push(format!("{:02x}.{}", a.device, a.function));
            if part != address {
                ancestors.push(part.into_owned());
            }
        }
    }
    let links = sysfs::list_dir_names(path)?
        .iter()
        .filter_map(|n| {
            n.strip_prefix("consumer:pci:")
                .or_else(|| n.strip_prefix("supplier:pci:"))
        })
        .map(String::from)
        .collect();
    let subsystem = sysfs::read_u16_hex(path.join("subsystem_vendor"))
        .ok()
        .zip(sysfs::read_u16_hex(path.join("subsystem_device")).ok());
    Ok(PciNode {
        address: address.to_string(),
        vendor_id: sysfs::read_u16_hex(path.join("vendor"))?,
        device_id: sysfs::read_u16_hex(path.join("device"))?,
        subsystem,
        class: sysfs::read_u32_hex(path.join("class"))?,
        driver: sysfs::symlink_target_name(path.join("driver")),
        iommu_group: sysfs::symlink_target_name(path.join("iommu_group"))
            .and_then(|g| g.parse().ok()),
        ancestors,
        topology: topology.join("/"),
        links,
        virtual_function: path.join("physfn").symlink_metadata().is_ok(),
    })
}

/// Decide whether a GPU is integrated, using only positive evidence.
fn classify(node: &PciNode, vendor: Vendor, pci: &BTreeMap<String, PciNode>) -> (GpuKind, String) {
    let on_root_bus = node.ancestors.is_empty();
    let cpu_siblings = pci
        .values()
        .any(|n| n.slot() == node.slot() && n.vendor_id == 0x1022);
    let own_bridge = node
        .ancestors
        .iter()
        .skip(1)
        .any(|a| pci.get(a).is_some_and(|b| b.vendor_id == node.vendor_id));
    let (kind, why) = match vendor {
        Vendor::Nvidia => (GpuKind::Discrete, "NVIDIA GPUs on PCs are discrete"),
        _ if on_root_bus => (GpuKind::Integrated, "attached directly to the CPU"),
        Vendor::Intel => (
            GpuKind::Discrete,
            "attached through a PCI Express slot or link",
        ),
        Vendor::Amd if cpu_siblings => (
            GpuKind::Integrated,
            "shares its device with AMD processor functions",
        ),
        Vendor::Amd if own_bridge => (GpuKind::Discrete, "sits behind its own on-card bridge"),
        _ => (GpuKind::Unknown, "no reliable evidence either way"),
    };
    (kind, why.to_string())
}

fn read_cpu(root: &SystemRoot) -> CpuInfo {
    let text = fs::read_to_string(root.path("/proc/cpuinfo")).unwrap_or_default();
    let field = |name: &str| {
        text.lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim() == name)
            .map(|(_, v)| v.trim().to_string())
    };
    CpuInfo {
        vendor: match field("vendor_id").as_deref() {
            Some("GenuineIntel") => Vendor::Intel,
            Some("AuthenticAMD") => Vendor::Amd,
            _ => Vendor::Other,
        },
        model: field("model name"),
    }
}

fn read_machine(root: &SystemRoot) -> MachineInfo {
    let dmi = |name: &str| sysfs::read_optional(root.path("/sys/class/dmi/id").join(name));
    MachineInfo {
        vendor: dmi("sys_vendor"),
        product: dmi("product_name"),
        version: dmi("product_version"),
        firmware_version: dmi("bios_version"),
        os: sysfs::read_optional(root.path("/etc/os-release")).and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        }),
        kernel: sysfs::read_optional(root.path("/proc/sys/kernel/osrelease")),
    }
}

pub(crate) fn nvidia_info(root: &SystemRoot, address: &str) -> BTreeMap<String, String> {
    let path = root
        .path("/proc/driver/nvidia/gpus")
        .join(address)
        .join("information");
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

/// GPU firmware packages from the pacman database. Their updates can change GPU behaviour.
/// The database is where pacman.conf puts it; if that cannot be read, where it
/// usually is (captured fixtures have no pacman.conf).
fn read_firmware_packages(root: &SystemRoot) -> BTreeMap<String, String> {
    let db = crate::requirements::pacman_db(root)
        .unwrap_or_else(|_| crate::requirements::DEFAULT_DB.into());
    let local = format!("{}/local", db.trim_end_matches('/'));
    sysfs::list_dir_names(root.path(&local))
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| {
            let (rest, release) = entry.rsplit_once('-')?;
            let (name, version) = rest.rsplit_once('-')?;
            let wanted = BTreeSet::from([
                "linux-firmware",
                "linux-firmware-amdgpu",
                "linux-firmware-intel",
                "linux-firmware-nvidia",
            ]);
            wanted
                .contains(name)
                .then(|| (name.to_string(), format!("{version}-{release}")))
        })
        .collect()
}

/// Look a device up in the `hwdata` PCI ID database.
fn pci_database_name(root: &SystemRoot, vendor: u16, device: u16) -> Option<String> {
    let bytes = fs::read(root.path("/usr/share/hwdata/pci.ids")).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let vendor = format!("{vendor:04x}  ");
    let device = format!("\t{device:04x}  ");
    text.lines()
        .skip_while(|l| !l.starts_with(&vendor))
        .skip(1)
        .take_while(|l| l.starts_with('\t') || l.starts_with('#'))
        .find_map(|l| l.strip_prefix(&device))
        .map(|s| s.trim().to_string())
}
