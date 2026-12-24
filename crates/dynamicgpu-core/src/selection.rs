//! Work out which platform, host and switching implementations apply.
//!
//! The three are matched independently. Matching names the right one; it does
//! not make it usable. What has never moved a real GPU is `Status::Experimental`
//! and needs a deliberate trial; see [`Selection::permits`].

use std::collections::BTreeMap;

use serde::Serialize;

use crate::hardware::{Gpu, Inventory, Vendor};
use crate::roles::{Roles, SavedRoles, Suggestion};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Platform,
    Host,
    Switching,
}

/// One planned or finished Rust implementation.
#[derive(Debug, Clone)]
pub struct Implementation {
    pub part: Part,
    pub vendor: Vendor,
    /// May run on real hardware in this build.
    pub available: bool,
    /// The code exists, but has passed simulated tests only: it has never run
    /// on real hardware.
    pub simulated: bool,
    pub roadmap_step: u8,
}

/// A hardware combination that passed on a real machine.
#[derive(Debug, Clone)]
pub struct VerifiedSetup {
    pub machine: (&'static str, &'static str),
    pub cpu: Vendor,
    /// Vendor ID, device ID and Linux driver.
    pub host: (u16, u16, &'static str),
    pub primary: (u16, u16, &'static str),
    pub environment: &'static [(&'static str, &'static str)],
    /// True if the Rust implementations passed. The older scripts do not count.
    pub rust: bool,
}

/// A reported fault that rules a setup out.
#[derive(Debug, Clone)]
pub struct KnownProblem {
    pub primary_vendor_id: u16,
    /// Empty means every model.
    pub device_ids: &'static [u16],
    /// First and last affected release, both included. Empty means every kernel.
    pub kernels: &'static [(&'static str, &'static str)],
    /// The problem does not apply if Linux would use this reset method.
    pub avoided_by_reset: Option<&'static str>,
    pub reason: &'static str,
}

#[derive(Debug, Clone)]
pub struct Registry {
    pub implementations: Vec<Implementation>,
    pub verified: Vec<VerifiedSetup>,
    pub known_problems: Vec<KnownProblem>,
}

impl Registry {
    /// What this build actually contains.
    pub fn current() -> Self {
        let part = |part, vendor, roadmap_step, simulated| Implementation {
            part,
            vendor,
            available: true,
            simulated,
            roadmap_step,
        };
        // "Tested" means a completed round trip on a real computer, as recorded
        // in docs/VERIFICATION.md. Change it only together with that record.
        let tested = |p, vendor, step| part(p, vendor, step, false);
        let simulated = |p, vendor, step| part(p, vendor, step, true);
        Self {
            implementations: vec![
                tested(Part::Platform, Vendor::Intel, 2),
                simulated(Part::Platform, Vendor::Amd, 3),
                tested(Part::Host, Vendor::Intel, 2),
                simulated(Part::Host, Vendor::Amd, 3),
                simulated(Part::Host, Vendor::Nvidia, 6),
                tested(Part::Switching, Vendor::Nvidia, 2),
                simulated(Part::Switching, Vendor::Amd, 4),
                simulated(Part::Switching, Vendor::Intel, 5),
            ],
            verified: vec![VerifiedSetup {
                machine: ("LENOVO", "83NX"),
                cpu: Vendor::Intel,
                host: (0x8086, 0x7d67, "i915"),
                primary: (0x10de, 0x2d59, "nvidia"),
                environment: &[
                    (KERNEL, "7.3.9-arch1-1"),
                    (SYSTEM_FIRMWARE, "Q6CN79WW"),
                    (HOST_DRIVER, "i915"),
                    (PRIMARY_DRIVER, "nvidia 620.85.02"),
                    (PRIMARY_VIDEO_BIOS, "98.06.2a.40.bc"),
                    (HOST_GPU_FIRMWARE, "20261124-1"),
                    (PRIMARY_GPU_FIRMWARE, "20261124-1"),
                ],
                rust: false,
            }],
            known_problems: vec![
                KnownProblem {
                    primary_vendor_id: 0x1002,
                    device_ids: &[],
                    kernels: &[
                        ("6.6.122", "6.6.129"),
                        ("6.12.67", "6.12.76"),
                        ("6.18.7", "6.18.16"),
                        ("6.19", "6.19.9"),
                    ],
                    avoided_by_reset: None,
                    reason: "Detaching an AMD GPU can freeze the computer on this kernel, because of a fault in amdgpu that newer releases fix (https://lkml.iu.edu/hypermail/linux/kernel/2602.0/07758.html). Update the kernel.",
                },
                KnownProblem {
                    primary_vendor_id: 0x1002,
                    device_ids: AMD_RESET_FAULT,
                    kernels: &[],
                    avoided_by_reset: Some("device_specific"),
                    reason: "This AMD GPU generation cannot be reset properly by Linux alone. It needs the vendor-reset module, with device_specific as its first reset method (https://github.com/gnif/vendor-reset).",
                },
                KnownProblem {
                    primary_vendor_id: 0x8086,
                    device_ids: &[0x4905, 0x4906, 0x4907, 0x4908, 0x4909],
                    kernels: &[],
                    avoided_by_reset: None,
                    reason: "Linux marks this first Intel card generation (DG1) as unable to recover from a reset, so it may not come back from a VM (https://github.com/torvalds/linux/blob/master/drivers/pci/quirks.c).",
                },
                KnownProblem {
                    primary_vendor_id: 0x10de,
                    device_ids: &[0x2b85, 0x2b87, 0x2b8c],
                    kernels: &[],
                    avoided_by_reset: None,
                    reason: "Some GPUs of this model were reported to hang the host when a VM shuts down, because of a GPU firmware defect (https://lkml.iu.edu/2604.2/01326.html).",
                },
            ],
        }
    }

    /// Whether moving this vendor's GPUs has never been tried on real hardware.
    pub fn is_experimental(&self, primary: Vendor) -> bool {
        self.find(Part::Switching, primary)
            .is_none_or(|i| i.simulated)
    }

    fn find(&self, part: Part, vendor: Vendor) -> Option<&Implementation> {
        self.implementations
            .iter()
            .find(|i| i.part == part && i.vendor == vendor)
    }
}

/// Polaris, Vega and Navi 10, 12 and 14: the models the vendor-reset project covers.
const AMD_RESET_FAULT: &[u16] = &[
    0x66a0, 0x66a1, 0x66a2, 0x66a3, 0x66a4, 0x66a7, 0x66af, 0x67c0, 0x67c1, 0x67c2, 0x67c4, 0x67c7,
    0x67c8, 0x67c9, 0x67ca, 0x67cc, 0x67cf, 0x67d0, 0x67df, 0x67e0, 0x67e1, 0x67e3, 0x67e7, 0x67e8,
    0x67e9, 0x67eb, 0x67ef, 0x67ff, 0x6860, 0x6861, 0x6862, 0x6863, 0x6864, 0x6867, 0x6868, 0x6869,
    0x686a, 0x686b, 0x686c, 0x686d, 0x686e, 0x686f, 0x687f, 0x6980, 0x6981, 0x6985, 0x6986, 0x6987,
    0x6995, 0x6997, 0x699f, 0x6fdf, 0x7310, 0x7312, 0x7318, 0x7319, 0x731a, 0x731b, 0x731e, 0x731f,
    0x7340, 0x7341, 0x7347, 0x734f, 0x7360, 0x7362, 0x738c,
];

const KERNEL: &str = "kernel";
const SYSTEM_FIRMWARE: &str = "system firmware";
const HOST_DRIVER: &str = "host GPU driver";
const PRIMARY_DRIVER: &str = "primary GPU driver";
const PRIMARY_VIDEO_BIOS: &str = "primary GPU video BIOS";
const HOST_GPU_FIRMWARE: &str = "host GPU firmware package";
const PRIMARY_GPU_FIRMWARE: &str = "primary GPU firmware package";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Outside the scope, or ruled out by the hardware or a known problem.
    Unsupported,
    /// The user must say which GPU is which.
    RolesUnclear,
    /// The right implementation is known, but cannot be used in this build.
    NotImplemented,
    /// Something on this computer must be changed first.
    ActionNeeded,
    RolesUnconfirmed,
    /// The code to move this vendor's GPUs has never run on real hardware.
    Experimental,
    /// Verified before, but the kernel, a driver or firmware has changed since.
    RevalidationRequired,
    /// The code works on real hardware, but this combination is not verified.
    Unverified,
    Verified,
}

#[derive(Debug, Clone, Serialize)]
pub struct Match {
    pub part: Part,
    /// The implementation that fits this hardware, if one is planned or exists.
    pub implementation: Option<Vendor>,
    pub available: bool,
    pub simulated: bool,
    pub roadmap_step: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub item: String,
    pub verified: String,
    pub current: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Selection {
    pub status: Status,
    pub host: Option<String>,
    pub primary: Option<String>,
    pub roles_confirmed: bool,
    pub matches: Vec<Match>,
    /// Everything standing in the way, not just the first thing.
    pub reasons: Vec<String>,
    /// Differences from the environment this hardware was verified with.
    pub changes: Vec<Change>,
    /// This hardware was verified with the older scripts, not with Rust code.
    pub verified_with_scripts: bool,
}

impl Selection {
    /// The only gate a switch may rely on. `trial` is the explicit wish to test
    /// code that has never moved a real GPU; it opens nothing else.
    pub fn permits(&self, trial: bool) -> bool {
        match self.status {
            Status::Verified | Status::Unverified | Status::RevalidationRequired => true,
            Status::Experimental => trial,
            _ => false,
        }
    }
}

struct Findings {
    items: Vec<(Status, String)>,
}

impl Findings {
    fn add(&mut self, status: Status, reason: impl Into<String>) {
        self.items.push((status, reason.into()));
    }
}

/// Match implementations to the hardware and explain anything in the way.
pub fn select(inventory: &Inventory, saved: Option<&SavedRoles>, registry: &Registry) -> Selection {
    let mut found = Findings { items: Vec::new() };
    let (roles, roles_confirmed) = settle_roles(inventory, saved, &mut found);

    let mut matches = vec![match_part(
        registry,
        Part::Platform,
        inventory.cpu.vendor,
        &mut found,
    )];
    if !inventory.iommu.active {
        found.add(Status::ActionNeeded, iommu_advice(inventory.cpu.vendor));
    }

    let mut changes = Vec::new();
    let mut verified_with_scripts = false;
    if let Some(roles) = roles {
        matches.push(match_part(
            registry,
            Part::Host,
            roles.host.vendor,
            &mut found,
        ));
        matches.push(match_part(
            registry,
            Part::Switching,
            roles.primary.vendor,
            &mut found,
        ));
        check_gpus(roles, &mut found);

        let saved = saved.filter(|_| roles_confirmed);
        let host_driver = host_driver(roles.host, None, "host", &mut found);
        let primary_driver = host_driver_of_primary(roles.primary, saved, &mut found);
        check_known_problems(inventory, roles.primary, registry, &mut found);

        if let (Some(host_driver), Some(primary_driver)) = (host_driver, primary_driver) {
            let environment = environment(inventory, roles, &host_driver, &primary_driver);
            let fits = |v: &&VerifiedSetup| {
                let gpu = |g: &Gpu, driver: &str, want: (u16, u16, &str)| {
                    (g.pci.vendor_id, g.pci.device_id, driver) == want
                };
                inventory.machine.vendor.as_deref() == Some(v.machine.0)
                    && inventory.machine.product.as_deref() == Some(v.machine.1)
                    && inventory.cpu.vendor == v.cpu
                    && gpu(roles.host, &host_driver, v.host)
                    && gpu(roles.primary, &primary_driver, v.primary)
            };
            // Prefer a record whose environment still matches.
            let best = |rust: bool| {
                registry
                    .verified
                    .iter()
                    .filter(|v| v.rust == rust)
                    .filter(fits)
                    .map(|v| compare(v, &environment))
                    .min_by_key(Vec::len)
            };
            let scripts = best(false);
            verified_with_scripts = scripts.is_some();
            match best(true) {
                Some(c) => {
                    if !c.is_empty() {
                        found.add(
                            Status::RevalidationRequired,
                            "The kernel, a driver or firmware has changed since this hardware was verified.",
                        );
                    }
                    changes = c;
                }
                None => {
                    changes = scripts.unwrap_or_default();
                    found.add(
                        Status::Unverified,
                        "This exact combination of hardware and software has not been fully verified with DynamicGPU.",
                    );
                }
            }
        }
    }

    // Simulated data must never look verified.
    if !inventory.physical {
        found.add(
            Status::Unverified,
            "This is simulated hardware, not a real computer.",
        );
    }

    // `Status` is ordered from most to least severe.
    found.items.sort_by_key(|(status, _)| *status as u8);
    Selection {
        status: found.items.first().map_or(Status::Verified, |i| i.0),
        host: roles.map(|r| r.host.address().to_string()),
        primary: roles.map(|r| r.primary.address().to_string()),
        roles_confirmed,
        matches,
        reasons: found.items.into_iter().map(|i| i.1).collect(),
        changes,
        verified_with_scripts,
    }
}

fn settle_roles<'a>(
    inventory: &'a Inventory,
    saved: Option<&SavedRoles>,
    found: &mut Findings,
) -> (Option<Roles<'a>>, bool) {
    if let Some(saved) = saved {
        match saved.resolve(inventory) {
            Ok(roles) => return (Some(roles), true),
            Err(reason) => found.add(Status::RolesUnconfirmed, reason),
        }
    }
    match crate::roles::suggest(inventory) {
        Suggestion::Suggested { roles, .. } => {
            if saved.is_none() {
                found.add(
                    Status::RolesUnconfirmed,
                    "The suggested GPU roles have not been confirmed.",
                );
            }
            (Some(roles), false)
        }
        Suggestion::Ambiguous { reason } => {
            found.add(Status::RolesUnclear, reason);
            (None, false)
        }
        Suggestion::Unsupported { reason } => {
            found.add(Status::Unsupported, reason);
            (None, false)
        }
    }
}

fn match_part(registry: &Registry, part: Part, vendor: Vendor, found: &mut Findings) -> Match {
    let name = match part {
        Part::Platform => "platform",
        Part::Host => "host GPU",
        Part::Switching => "switching",
    };
    let implementation = registry.find(part, vendor);
    match implementation {
        None => found.add(
            Status::Unsupported,
            format!("There is no {name} implementation for this vendor ({vendor})."),
        ),
        Some(i) if !i.available => found.add(
            Status::NotImplemented,
            format!(
                "The {vendor} {name} implementation is not written yet (roadmap step {}).",
                i.roadmap_step
            ),
        ),
        Some(i) if i.simulated && part == Part::Switching => found.add(
            Status::Experimental,
            format!("Moving {vendor} GPUs is not supported yet. The code for it has only run in simulation, never on real hardware."),
        ),
        Some(i) if i.simulated => found.add(
            Status::Unverified,
            format!("DynamicGPU has never been tested on a computer with this {} vendor ({vendor}).", match part {
                Part::Platform => "CPU",
                _ => "host GPU",
            }),
        ),
        Some(_) => {}
    }
    Match {
        part,
        implementation: implementation.map(|i| i.vendor),
        available: implementation.is_some_and(|i| i.available),
        simulated: implementation.is_some_and(|i| i.simulated),
        roadmap_step: implementation.map(|i| i.roadmap_step),
    }
}

pub(crate) fn iommu_advice(cpu: Vendor) -> String {
    let fix = match cpu {
        Vendor::Intel => {
            "Enable VT-d in the system firmware. If it is already on, the intel_iommu=on kernel parameter may also be needed."
        }
        Vendor::Amd => "Enable IOMMU (AMD-Vi) in the system firmware.",
        _ => "Enable the IOMMU in the system firmware.",
    };
    format!("The IOMMU is not active, so no device can be isolated. {fix} This command restarts into the firmware settings on most computers: systemctl reboot --firmware-setup. Afterwards, start DynamicGPU again.")
}

fn check_gpus(roles: Roles<'_>, found: &mut Findings) {
    if (roles.host.vendor, roles.primary.vendor) == (Vendor::Nvidia, Vendor::Nvidia) {
        found.add(
            Status::Unsupported,
            "Two NVIDIA GPUs are not supported: their driver shares its control device between both, so DynamicGPU cannot tell whether the desktop is using the primary GPU.",
        );
    }
    for problem in &roles.primary.isolation_problems {
        // A missing group is already covered by the IOMMU advice.
        if roles.primary.pci.iommu_group.is_some() {
            found.add(Status::Unsupported, problem.clone());
        }
    }
    let screens: Vec<&str> = roles
        .primary
        .display
        .active()
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    if !screens.is_empty() {
        found.add(
            Status::ActionNeeded,
            format!(
                "The primary GPU is driving a screen ({}). Connect the screen to the host GPU, or change the graphics mode in the system firmware.",
                screens.join(", ")
            ),
        );
    }
    if roles.host.display.active().is_empty() {
        found.add(
            Status::ActionNeeded,
            "The host GPU is not driving a screen, so there would be no Linux desktop while the VM runs.",
        );
    }
}

fn host_driver(
    gpu: &Gpu,
    fallback: Option<&str>,
    role: &str,
    found: &mut Findings,
) -> Option<String> {
    let native = gpu.vendor.native_drivers();
    match gpu.pci.driver.as_deref() {
        Some(d) if native.contains(&d) => Some(d.to_string()),
        Some("vfio-pci") | None if fallback.is_some() => fallback.map(String::from),
        other => {
            found.add(
                Status::ActionNeeded,
                format!(
                    "The {role} GPU uses {}; DynamicGPU needs {}.",
                    other.map_or("no driver".to_string(), |d| format!("the {d} driver")),
                    native.join(" or ")
                ),
            );
            None
        }
    }
}

/// While the GPU is with a VM, its Linux driver is known only from the saved roles.
fn host_driver_of_primary(
    gpu: &Gpu,
    saved: Option<&SavedRoles>,
    found: &mut Findings,
) -> Option<String> {
    let remembered = saved.and_then(|s| s.primary.host_driver.as_deref());
    host_driver(gpu, remembered, "primary", found)
}

fn check_known_problems(
    inventory: &Inventory,
    primary: &Gpu,
    registry: &Registry,
    found: &mut Findings,
) {
    let kernel = inventory.machine.kernel.as_deref().unwrap_or_default();
    // "6.18.8-arch1-1" and "6.18.8" are the same upstream release.
    let release = kernel.split(['-', '_', '+']).next().unwrap_or_default();
    let release = version(release);
    let affected =
        |(first, last): &(&str, &str)| (version(first)..=version(last)).contains(&release);
    for problem in &registry.known_problems {
        if problem.primary_vendor_id == primary.pci.vendor_id
            && (problem.device_ids.is_empty()
                || problem.device_ids.contains(&primary.pci.device_id))
            && (problem.kernels.is_empty() || problem.kernels.iter().any(affected))
            && (problem.avoided_by_reset.is_none()
                || problem.avoided_by_reset != primary.reset_methods.first().map(String::as_str))
        {
            found.add(Status::Unsupported, problem.reason);
        }
    }
}

/// Versions whose change calls for revalidation.
fn environment(
    inventory: &Inventory,
    roles: Roles<'_>,
    host_driver: &str,
    primary_driver: &str,
) -> BTreeMap<&'static str, String> {
    let firmware = |vendor: Vendor| {
        let package = match vendor {
            Vendor::Intel => "linux-firmware-intel",
            Vendor::Amd => "linux-firmware-amdgpu",
            Vendor::Nvidia => "linux-firmware-nvidia",
            Vendor::Other => return None,
        };
        let packages = &inventory.firmware_packages;
        packages
            .get(package)
            .or(packages.get("linux-firmware"))
            .cloned()
    };
    // In-kernel drivers have no version of their own; the kernel covers them.
    let driver = |name: &str| match inventory.driver_versions.get(name) {
        Some(version) => format!("{name} {version}"),
        None => name.to_string(),
    };
    [
        (KERNEL, inventory.machine.kernel.clone()),
        (SYSTEM_FIRMWARE, inventory.machine.firmware_version.clone()),
        (HOST_DRIVER, Some(driver(host_driver))),
        (PRIMARY_DRIVER, Some(driver(primary_driver))),
        (PRIMARY_VIDEO_BIOS, roles.primary.video_bios.clone()),
        (HOST_GPU_FIRMWARE, firmware(roles.host.vendor)),
        (PRIMARY_GPU_FIRMWARE, firmware(roles.primary.vendor)),
    ]
    .into_iter()
    .filter_map(|(k, v)| Some((k, v?)))
    .collect()
}

/// A value that cannot be read counts as changed: it cannot be shown to match.
fn compare(setup: &VerifiedSetup, current: &BTreeMap<&'static str, String>) -> Vec<Change> {
    setup
        .environment
        .iter()
        .filter(|(item, verified)| current.get(item).map(String::as_str) != Some(*verified))
        .map(|(item, verified)| Change {
            item: item.to_string(),
            verified: verified.to_string(),
            current: current.get(item).cloned(),
        })
        .collect()
}

/// "6.19" and "6.19.0" are the same release, and 6.12.100 is newer than 6.12.67.
fn version(text: &str) -> [u32; 3] {
    let mut parts = text.split('.').map(|p| p.parse().unwrap_or(0));
    std::array::from_fn(|_| parts.next().unwrap_or(0))
}
