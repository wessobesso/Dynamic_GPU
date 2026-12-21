//! Save a redacted copy of the files discovery reads, for use as a test fixture.
//!
//! Only listed files are copied. Serial numbers, the GPU UUID, the hostname,
//! the kernel command line and running processes are never included.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::discovery::{sysfs, SystemRoot};
use crate::error::Result;
use crate::hardware::Inventory;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    /// Recorded on a real computer. Replaying it is still a simulation.
    CapturedFromHardware,
    Synthetic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fixture {
    pub provenance: Provenance,
    pub description: String,
    pub files: BTreeMap<String, String>,
    /// Link path to link target.
    pub links: BTreeMap<String, String>,
}

const PCI_FILES: &[&str] = &[
    "class",
    "vendor",
    "device",
    "subsystem_vendor",
    "subsystem_device",
    "boot_vga",
    "reset_method",
    "vbios_version",
];

/// Record the running computer. `inventory` must come from the same root.
pub fn capture(root: &SystemRoot, inventory: &Inventory, description: &str) -> Result<Fixture> {
    let mut fixture = Fixture {
        provenance: Provenance::CapturedFromHardware,
        description: description.to_string(),
        files: BTreeMap::new(),
        links: BTreeMap::new(),
    };
    let mut recorder = Recorder {
        root,
        fixture: &mut fixture,
    };

    for path in [
        "/proc/sys/kernel/osrelease",
        "/etc/os-release",
        "/sys/module/nvidia/version",
    ] {
        recorder.file(path);
    }
    for name in [
        "sys_vendor",
        "product_name",
        "product_version",
        "bios_version",
    ] {
        recorder.file(&format!("/sys/class/dmi/id/{name}"));
    }
    // One CPU entry is enough, and only these two fields are used.
    if let Some(text) = sysfs::read_optional(root.path("/proc/cpuinfo")) {
        let lines: Vec<&str> = ["vendor_id", "model name"]
            .iter()
            .filter_map(|key| text.lines().find(|l| l.starts_with(key)))
            .collect();
        recorder.text("/proc/cpuinfo", lines.join("\n"));
    }
    for (name, version) in &inventory.firmware_packages {
        recorder.text(
            &format!("/var/lib/pacman/local/{name}-{version}/desc"),
            String::new(),
        );
    }
    for unit in &inventory.iommu.units {
        recorder.text(&format!("/sys/class/iommu/{unit}/uevent"), String::new());
    }

    for address in sysfs::list_dir_names(root.path("/sys/bus/pci/devices"))? {
        recorder.pci_device(&address);
    }
    for group in &inventory.iommu.groups {
        for address in &group.devices {
            let path = format!("/sys/kernel/iommu_groups/{}/devices/{address}", group.id);
            recorder.link_to(&path, &format!("/sys/bus/pci/devices/{address}"));
        }
    }
    recorder.drm()?;

    let mut names = String::new();
    for gpu in &inventory.gpus {
        let info = format!("/proc/driver/nvidia/gpus/{}/information", gpu.address());
        if let Some(text) = sysfs::read_optional(root.path(&info)) {
            let kept: Vec<&str> = text
                .lines()
                .filter(|l| {
                    ["Model", "Video BIOS", "Device Minor"]
                        .iter()
                        .any(|k| l.trim_start().starts_with(k))
                })
                .collect();
            recorder.text(&info, kept.join("\n"));
        }
        if let Some(model) = &gpu.model {
            names.push_str(&format!(
                "{:04x}  {}\n\t{:04x}  {model}\n",
                gpu.pci.vendor_id, gpu.vendor, gpu.pci.device_id
            ));
        }
    }
    recorder.text("/usr/share/hwdata/pci.ids", names);
    Ok(fixture)
}

struct Recorder<'a> {
    root: &'a SystemRoot,
    fixture: &'a mut Fixture,
}

impl Recorder<'_> {
    fn text(&mut self, path: &str, text: String) {
        self.fixture.files.insert(path.to_string(), text);
    }

    fn file(&mut self, path: &str) {
        if let Some(text) = sysfs::read_optional(self.root.path(path)) {
            self.text(path, text);
        }
    }

    fn link_to(&mut self, path: &str, target: &str) {
        self.fixture
            .links
            .insert(path.to_string(), target.to_string());
    }

    /// Record a link by its final destination.
    fn link(&mut self, path: &str) {
        if let Some(target) = self.resolve(path) {
            self.link_to(path, &target);
        }
    }

    fn resolve(&self, path: &str) -> Option<String> {
        self.root
            .resolve(&self.root.path(path))
            .map(|p| p.to_string_lossy().into_owned())
    }

    fn pci_device(&mut self, address: &str) {
        let entry = format!("/sys/bus/pci/devices/{address}");
        let Some(real) = self.resolve(&entry) else {
            return;
        };
        self.link_to(&entry, &real);
        for name in PCI_FILES {
            self.file(&format!("{real}/{name}"));
        }
        for name in ["driver", "iommu_group", "physfn"] {
            let path = format!("{real}/{name}");
            if self.root.path(&path).symlink_metadata().is_ok() {
                self.link(&path);
            }
        }
        for name in sysfs::list_dir_names(self.root.path(&real)).unwrap_or_default() {
            if name.starts_with("consumer:pci:") || name.starts_with("supplier:pci:") {
                self.text(&format!("{real}/{name}"), String::new());
            }
        }
        // Keep driver and group targets present, so their links resolve.
        for name in ["driver", "iommu_group"] {
            if let Some(target) = self.fixture.links.get(&format!("{real}/{name}")).cloned() {
                self.text(&format!("{target}/.keep"), String::new());
            }
        }
    }

    fn drm(&mut self) -> Result<()> {
        let class = "/sys/class/drm";
        let dir = self.root.path(class);
        if !dir.is_dir() {
            return Ok(());
        }
        for name in sysfs::list_dir_names(&dir)? {
            let entry = format!("{class}/{name}");
            let Some(real) = self.resolve(&entry) else {
                continue;
            };
            if !Path::new(&self.root.path(&real)).is_dir() {
                continue;
            }
            self.link_to(&entry, &real);
            for file in ["dev", "status", "enabled"] {
                self.file(&format!("{real}/{file}"));
            }
            if !name.contains('-') {
                self.link(&format!("{real}/device"));
            }
            if let Some(number) = sysfs::read_optional(self.root.path(&real).join("dev")) {
                self.text(&format!("/dev/dri/{name}"), number);
            }
        }
        Ok(())
    }
}
