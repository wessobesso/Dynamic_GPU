//! Simulated computers. Passing a test here says nothing about real hardware.
#![allow(dead_code)]

pub mod sim;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use dynamicgpu_core::capture::{Fixture, Provenance};
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::{discover, Inventory};

pub const REFERENCE: &str = include_str!("../fixtures/captured/legion-5-16iax10.json");

pub fn reference() -> Fixture {
    serde_json::from_str(REFERENCE).expect("reference fixture")
}

/// A fixture written to a temporary directory, removed when dropped.
pub struct Replay {
    dir: PathBuf,
}

impl Replay {
    pub fn new(fixture: &Fixture) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "dynamicgpu-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("fresh test directory");
        let at = |p: &str| dir.join(p.trim_start_matches('/'));
        for (path, text) in &fixture.files {
            fs::create_dir_all(at(path).parent().unwrap()).unwrap();
            fs::write(at(path), text).unwrap();
        }
        for (path, target) in &fixture.links {
            fs::create_dir_all(at(path).parent().unwrap()).unwrap();
            symlink(at(target), at(path)).unwrap();
        }
        Self { dir }
    }

    pub fn root(&self) -> SystemRoot {
        SystemRoot::simulated(&self.dir).unwrap()
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn inventory(fixture: &Fixture) -> Inventory {
    discover(&Replay::new(fixture).root()).expect("discovery")
}

/// Builds a synthetic computer one device at a time.
pub struct Machine {
    fixture: Fixture,
    cards: u32,
    iommu: bool,
}

/// A device to add. `path` is its place in the PCI tree, outermost bridge first.
pub struct Device<'a> {
    pub path: &'a [&'a str],
    pub id: (u16, u16),
    pub class: u32,
    pub driver: &'a str,
    pub group: u32,
}

pub const VGA: u32 = 0x030000;
pub const AUDIO: u32 = 0x040300;
pub const USB: u32 = 0x0c0330;
pub const BRIDGE: u32 = 0x060400;
pub const NVME: u32 = 0x010802;

impl Machine {
    pub fn new(cpu: &str) -> Self {
        let mut m = Self {
            fixture: Fixture {
                provenance: Provenance::Synthetic,
                description: "synthetic".into(),
                files: BTreeMap::new(),
                links: BTreeMap::new(),
            },
            cards: 0,
            iommu: true,
        };
        m.file(
            "/proc/cpuinfo",
            &format!("vendor_id\t: {cpu}\nmodel name\t: Test CPU"),
        );
        m.file("/proc/sys/kernel/osrelease", "7.3.9-arch1-1");
        m.file("/etc/os-release", "PRETTY_NAME=\"Arch Linux\"");
        m.file("/sys/class/dmi/id/sys_vendor", "Simulated");
        m.file("/sys/class/dmi/id/product_name", "Synthetic PC");
        m
    }
    pub fn intel() -> Self {
        Self::new("GenuineIntel")
    }
    pub fn amd() -> Self {
        Self::new("AuthenticAMD")
    }

    /// Turn the IOMMU off. Call before adding devices.
    pub fn without_iommu(mut self) -> Self {
        self.iommu = false;
        self
    }

    pub fn file(&mut self, path: &str, text: &str) -> &mut Self {
        self.fixture.files.insert(path.into(), text.into());
        self
    }

    pub fn link(&mut self, path: &str, target: &str) -> &mut Self {
        self.fixture.links.insert(path.into(), target.into());
        self
    }

    pub fn device(mut self, d: Device<'_>) -> Self {
        let address = *d.path.last().unwrap();
        let (domain, rest) = address.split_once(':').unwrap();
        let root_bus = if d.path.len() == 1 { &rest[..2] } else { "00" };
        let dir = format!("/sys/devices/pci{domain}:{root_bus}/{}", d.path.join("/"));
        for (name, text) in [
            ("vendor", format!("0x{:04x}", d.id.0)),
            ("device", format!("0x{:04x}", d.id.1)),
            ("subsystem_vendor", "0x1043".into()),
            ("subsystem_device", "0x0001".into()),
            ("class", format!("0x{:06x}", d.class)),
        ] {
            self.file(&format!("{dir}/{name}"), &text);
        }
        self.link(&format!("/sys/bus/pci/devices/{address}"), &dir);
        if !d.driver.is_empty() {
            let driver = format!("/sys/bus/pci/drivers/{}", d.driver);
            self.file(&format!("{driver}/.keep"), "");
            self.link(&format!("{dir}/driver"), &driver);
        }
        if self.iommu {
            let group = format!("/sys/kernel/iommu_groups/{}", d.group);
            self.file(&format!("{group}/.keep"), "");
            self.link(&format!("{dir}/iommu_group"), &group);
            self.link(&format!("{group}/devices/{address}"), &dir);
        }
        if d.class == VGA && !matches!(d.driver, "" | "vfio-pci") {
            let n = self.cards;
            self.cards += 1;
            for (name, minor) in [
                (format!("card{n}"), n),
                (format!("renderD{}", 128 + n), 128 + n),
            ] {
                let node = format!("{dir}/drm/{name}");
                self.file(&format!("{node}/dev"), &format!("226:{minor}"));
                self.file(&format!("/dev/dri/{name}"), &format!("226:{minor}"));
                self.link(&format!("{node}/device"), &dir);
                self.link(&format!("/sys/class/drm/{name}"), &node);
            }
        }
        self
    }

    /// Attach a switched-on screen to the GPU at `path`.
    pub fn screen(mut self, address: &str, connector: &str) -> Self {
        let dir = self.fixture.links[&format!("/sys/bus/pci/devices/{address}")].clone();
        let card = self
            .fixture
            .files
            .keys()
            .find_map(|k| {
                let name = k
                    .strip_prefix(&format!("{dir}/drm/"))?
                    .strip_suffix("/dev")?;
                name.starts_with("card").then(|| name.to_string())
            })
            .expect("GPU with a card");
        let node = format!("{dir}/drm/{card}/{card}-{connector}");
        self.file(&format!("{node}/status"), "connected");
        self.file(&format!("{node}/enabled"), "enabled");
        self.link(&format!("/sys/class/drm/{card}-{connector}"), &node);
        self
    }

    /// Add a process holding the given device numbers.
    pub fn process(mut self, pid: u32, name: &str, open: &[&str], maps: &str) -> Self {
        self.file(&format!("/proc/{pid}/comm"), name);
        self.file(&format!("/proc/{pid}/maps"), maps);
        self.file(&format!("/proc/{pid}/fd/0"), "/dev/null");
        for (i, number) in open.iter().enumerate() {
            self.file(&format!("/proc/{pid}/fd/{}", i + 3), number);
        }
        self
    }

    pub fn with(mut self, change: impl FnOnce(&mut Self)) -> Self {
        change(&mut self);
        self
    }

    pub fn fixture(&self) -> &Fixture {
        &self.fixture
    }
    pub fn inventory(&self) -> Inventory {
        inventory(&self.fixture)
    }

    // Typical GPUs, laid out the way each vendor builds them.

    pub fn intel_igpu(self, driver: &str) -> Self {
        self.device(Device {
            path: &["0000:00:02.0"],
            id: (0x8086, 0x7d67),
            class: VGA,
            driver,
            group: 0,
        })
    }

    /// An AMD integrated GPU: behind an internal bridge, next to CPU functions.
    pub fn amd_igpu(self) -> Self {
        let b = "0000:00:08.1";
        self.bridge(&[b], 0x1022, 20)
            .function(&[b, "0000:c5:00.0"], (0x1002, 0x164e), VGA, "amdgpu", 21)
            .function(
                &[b, "0000:c5:00.1"],
                (0x1002, 0x1640),
                AUDIO,
                "snd_hda_intel",
                22,
            )
            .function(&[b, "0000:c5:00.2"], (0x1022, 0x1649), 0x108000, "ccp", 23)
            .function(&[b, "0000:c5:00.3"], (0x1022, 0x15b6), USB, "xhci_hcd", 24)
    }

    pub fn nvidia(self, port: &str, bus: &str, group: u32) -> Self {
        let gpu = format!("0000:{bus}:00.0");
        let audio = format!("0000:{bus}:00.1");
        self.bridge(&[port], 0x8086, group + 50)
            .function(&[port, &gpu], (0x10de, 0x2d59), VGA, "nvidia", group)
            .function(
                &[port, &audio],
                (0x10de, 0x22eb),
                AUDIO,
                "snd_hda_intel",
                group,
            )
    }

    /// An AMD card: on-card switch, then GPU, audio and USB in separate groups.
    pub fn amd_card(self, port: &str, bus: u8, group: u32) -> Self {
        let up = format!("0000:{bus:02x}:00.0");
        let down = format!("0000:{:02x}:00.0", bus + 1);
        let at = |f: u8| format!("0000:{:02x}:00.{f}", bus + 2);
        self.bridge(&[port], 0x8086, group + 50)
            .bridge(&[port, &up], 0x1002, group + 51)
            .bridge(&[port, &up, &down], 0x1002, group + 52)
            .function(
                &[port, &up, &down, &at(0)],
                (0x1002, 0x7550),
                VGA,
                "amdgpu",
                group,
            )
            .function(
                &[port, &up, &down, &at(1)],
                (0x1002, 0xab40),
                AUDIO,
                "snd_hda_intel",
                group + 1,
            )
            .function(
                &[port, &up, &down, &at(2)],
                (0x1002, 0x7446),
                USB,
                "xhci_hcd",
                group + 2,
            )
    }

    /// An Intel Arc card: audio on a different bus from the GPU.
    pub fn arc_card(self, port: &str, bus: u8, group: u32) -> Self {
        let up = format!("0000:{bus:02x}:00.0");
        let left = format!("0000:{:02x}:01.0", bus + 1);
        let right = format!("0000:{:02x}:04.0", bus + 1);
        let gpu = format!("0000:{:02x}:00.0", bus + 2);
        let audio = format!("0000:{:02x}:00.0", bus + 3);
        self.bridge(&[port], 0x8086, group + 50)
            .bridge(&[port, &up], 0x8086, group + 51)
            .bridge(&[port, &up, &left], 0x8086, group + 52)
            .bridge(&[port, &up, &right], 0x8086, group + 53)
            .function(
                &[port, &up, &left, &gpu],
                (0x8086, 0xe20b),
                VGA,
                "xe",
                group,
            )
            .function(
                &[port, &up, &right, &audio],
                (0x8086, 0xe2f7),
                AUDIO,
                "snd_hda_intel",
                group + 1,
            )
    }

    pub fn bridge(self, path: &[&str], vendor: u16, group: u32) -> Self {
        self.function(path, (vendor, 0x1111), BRIDGE, "pcieport", group)
    }

    pub fn function(
        self,
        path: &[&str],
        id: (u16, u16),
        class: u32,
        driver: &str,
        group: u32,
    ) -> Self {
        self.device(Device {
            path,
            id,
            class,
            driver,
            group,
        })
    }
}

pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dynamicgpu-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}
