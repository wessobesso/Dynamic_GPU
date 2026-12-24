//! Find processes using a GPU by device number, not by process name or path.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Gpu, Relation, Vendor, PCI_DEVICES};
use crate::discovery::root::{parse_device_number, DeviceNumber};
use crate::discovery::{sysfs, SystemRoot};
use crate::types::PciAddress;

/// Why a process has the GPU open, which decides what can be done about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    /// KWin or Xwayland, or systemd and logind, which keep KWin's display
    /// devices open on its behalf. Gone once KWin runs on the host GPU only.
    Desktop,
    /// A background service of the GPU's own driver.
    Service,
    /// WirePlumber watching the GPU's audio device. No sound is playing.
    Sound,
    #[default]
    Program,
}

impl Holder {
    /// DynamicGPU can ask for the GPU and give it back afterwards.
    pub fn lets_go(self) -> bool {
        matches!(self, Self::Service | Self::Sound)
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::Desktop => "the desktop; it must run on the host GPU only",
            Self::Service => "a driver service; paused while the GPU is away",
            Self::Sound => "watches the GPU's audio; asked to let go during a switch",
            Self::Program => "close it before switching",
        }
    }
}

/// Services that come with a GPU driver and keep the GPU open. They have no work
/// to do without it, and start again without losing anything.
fn driver_services(vendor: Vendor) -> &'static [&'static str] {
    match vendor {
        Vendor::Nvidia => &["nvidia-powerd.service", "nvidia-persistenced.service"],
        _ => &[],
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuUser {
    pub pid: u32,
    pub name: String,
    pub nodes: Vec<String>,
    #[serde(default)]
    pub holder: Holder,
    /// The system service this process belongs to.
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuUsage {
    pub users: Vec<GpuUser>,
    /// Processes that could not be inspected. Above zero, "no users" means "none found".
    pub uninspected: usize,
    pub complete: bool,
}

pub(super) fn fill(root: &SystemRoot, gpus: &mut [Gpu]) {
    let nodes: Vec<BTreeMap<DeviceNumber, String>> =
        gpus.iter().map(|g| device_nodes(root, g)).collect();
    let mut users: Vec<BTreeMap<u32, GpuUser>> = vec![BTreeMap::new(); gpus.len()];
    let mut uninspected = 0;

    let pids: Vec<u32> = sysfs::list_dir_names(root.path("/proc"))
        .unwrap_or_default()
        .iter()
        .filter_map(|n| n.parse().ok())
        .collect();
    for pid in &pids {
        let proc_dir = root.path("/proc").join(pid.to_string());
        let Some(open) = open_devices(root, &proc_dir) else {
            // A process that has just exited is not a gap in the scan.
            if proc_dir.exists() {
                uninspected += 1;
            }
            continue;
        };
        for (index, known) in nodes.iter().enumerate() {
            let hits: Vec<String> = known
                .iter()
                .filter(|(number, _)| open.contains(number))
                .map(|(_, name)| name.clone())
                .collect();
            if !hits.is_empty() {
                let name =
                    sysfs::read_optional(proc_dir.join("comm")).unwrap_or_else(|| "unknown".into());
                let unit = system_unit(&proc_dir);
                let holder = holder(gpus[index].vendor, *pid, &name, unit.as_deref(), &hits);
                users[index].insert(
                    *pid,
                    GpuUser {
                        pid: *pid,
                        name,
                        nodes: hits,
                        holder,
                        unit,
                    },
                );
            }
        }
    }

    // With hidden processes (`hidepid`), even PID 1 is missing from the list.
    let complete = uninspected == 0 && pids.contains(&1);
    for (gpu, users) in gpus.iter_mut().zip(users) {
        gpu.usage = GpuUsage {
            users: users.into_values().collect(),
            uninspected,
            complete,
        };
    }
}

/// `0::/system.slice/nvidia-powerd.service` names a system service. A program
/// cannot place itself there without root, unlike choosing its own name.
fn system_unit(proc_dir: &Path) -> Option<String> {
    let text = sysfs::read_optional(proc_dir.join("cgroup"))?;
    let unit = text
        .lines()
        .find_map(|l| l.strip_prefix("0::/system.slice/"))?;
    (unit.ends_with(".service") && !unit.contains('/')).then(|| unit.to_string())
}

fn holder(vendor: Vendor, pid: u32, name: &str, unit: Option<&str>, nodes: &[String]) -> Holder {
    if unit.is_some_and(|u| driver_services(vendor).contains(&u)) {
        return Holder::Service;
    }
    let only_controls = nodes.iter().all(|n| n.starts_with("controlC"));
    if name == "wireplumber" && only_controls {
        return Holder::Sound;
    }
    if pid == 1
        || unit == Some("systemd-logind.service")
        || matches!(name, "kwin_wayland" | "Xwayland")
    {
        return Holder::Desktop;
    }
    Holder::Program
}

/// Every device node that belongs to a GPU or to the rest of its card.
fn device_nodes(root: &SystemRoot, gpu: &Gpu) -> BTreeMap<DeviceNumber, String> {
    let mut nodes = BTreeMap::new();
    let own = gpu
        .related
        .iter()
        .filter(|d| matches!(d.relation, Relation::SameDevice | Relation::SameCard))
        .map(|d| (d.address.as_str(), d.iommu_group));
    for (address, group) in std::iter::once((gpu.address(), gpu.pci.iommu_group)).chain(own) {
        collect_dev_files(&root.path(PCI_DEVICES).join(address), 0, &mut nodes);
        if let Some(group) = group {
            let path = format!("/dev/vfio/{group}");
            if let Some(number) = root.device_number(&root.path(&path)) {
                nodes.insert(number, path);
            }
        }
    }
    if gpu.vendor == Vendor::Nvidia && gpu.pci.driver.as_deref() == Some("nvidia") {
        let minor = super::nvidia_info(root, gpu.address())
            .get("Device Minor")
            .cloned();
        // The control nodes are shared by all NVIDIA GPUs, so a user of them
        // counts against each one.
        let names = minor.map(|m| format!("nvidia{m}")).into_iter().chain(
            [
                "nvidiactl",
                "nvidia-modeset",
                "nvidia-uvm",
                "nvidia-uvm-tools",
            ]
            .map(String::from),
        );
        for name in names {
            let path = format!("/dev/{name}");
            if let Some(number) = root.device_number(&root.path(&path)) {
                nodes.insert(number, path);
            }
        }
    }
    if gpu.pci.driver.as_deref() == Some("amdgpu") {
        // Compute programs reach every AMD GPU through this one node, so a user
        // of it counts against each one.
        if let Some(number) = root.device_number(&root.path("/dev/kfd")) {
            nodes.insert(number, "/dev/kfd".into());
        }
    }
    nodes
}

/// Read `dev` files below a device, without following links or entering child devices.
fn collect_dev_files(dir: &Path, depth: u32, nodes: &mut BTreeMap<DeviceNumber, String>) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && PciAddress::parse(&name).is_none() {
            collect_dev_files(&entry.path(), depth + 1, nodes);
        } else if kind.is_file() && name == "dev" {
            let number = sysfs::read_optional(entry.path()).and_then(|t| parse_device_number(&t));
            if let (Some(number), Some(owner)) = (number, dir.file_name()) {
                nodes.insert(number, owner.to_string_lossy().into_owned());
            }
        }
    }
}

/// Device numbers a process has open or mapped. `None` if it cannot be inspected.
fn open_devices(root: &SystemRoot, proc_dir: &Path) -> Option<BTreeSet<DeviceNumber>> {
    let mut open = BTreeSet::new();
    for entry in fs::read_dir(proc_dir.join("fd")).ok()?.flatten() {
        if let Some(number) = root.device_number(&entry.path()) {
            open.insert(number);
        }
    }
    // A mapping keeps a device in use after its file descriptor is closed.
    let maps = fs::read_to_string(proc_dir.join("maps")).ok()?;
    for path in maps
        .lines()
        .filter_map(|l| l.find("/dev/").map(|i| &l[i..]))
    {
        let path = path.trim_end_matches(" (deleted)");
        if let Some(number) = root.device_number(&root.path(path)) {
            open.insert(number);
        }
    }
    Some(open)
}
