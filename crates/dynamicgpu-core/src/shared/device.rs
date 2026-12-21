//! Move one approved device between drivers, and confirm what happened.

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::checks::responds;
use super::record::Run;
use super::system::{Wait, Written};
use crate::discovery::{sysfs, SystemRoot};
use crate::hardware::{Gpu, Relation};

pub const VFIO: &str = "vfio-pci";

/// Limits from the verified scripts: look once a second, for 15 seconds.
pub const BIND_WAIT: Wait = Wait {
    every: Duration::from_secs(1),
    limit: Duration::from_secs(15),
};
/// Settings such as `power/control` finish at once unless the device is stuck.
const SETTING_WAIT: Wait = Wait {
    every: Duration::from_millis(10),
    limit: Duration::from_secs(15),
};
const RESET_WAIT: Wait = Wait {
    every: Duration::from_secs(1),
    limit: Duration::from_secs(30),
};

/// Why a switch stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// Nothing on the device has been changed.
    Refused(String),
    Failed(String),
    /// A kernel write is stuck. Nothing more may be written.
    Hung(String),
}

pub type Step<T = ()> = Result<T, Stop>;

pub fn refuse<T>(why: impl Into<String>) -> Step<T> {
    Err(Stop::Refused(why.into()))
}
pub fn fail<T>(why: impl Into<String>) -> Step<T> {
    Err(Stop::Failed(why.into()))
}

/// A device that may be changed, with the settings to put back.
///
/// Only [`DeviceGroup::approve`] and a saved record create one, so no other
/// address can reach the functions that write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    address: String,
    kind: String,
    host_driver: String,
    power_control: String,
}

impl Moved {
    pub fn address(&self) -> &str {
        &self.address
    }
    pub fn kind(&self) -> &str {
        &self.kind
    }
    pub fn host_driver(&self) -> &str {
        &self.host_driver
    }

    fn read(root: &SystemRoot, address: &str, kind: &str, driver: Option<&str>) -> Step<Self> {
        let Some(driver) = driver else {
            return refuse(format!(
                "{address} ({kind}) has no Linux driver to return to."
            ));
        };
        let path = file(address, "power/control");
        let power = sysfs::read_optional(root.path(&path)).unwrap_or_default();
        if !matches!(power.as_str(), "auto" | "on") {
            return refuse(format!("{path} has an unexpected value: {power:?}."));
        }
        Ok(Self {
            address: address.into(),
            kind: kind.into(),
            host_driver: driver.into(),
            power_control: power,
        })
    }
}

/// The primary GPU and the functions that must travel with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceGroup {
    pub gpu: Moved,
    pub companions: Vec<Moved>,
    pub iommu_groups: BTreeSet<u32>,
}

impl DeviceGroup {
    /// Approve a GPU that discovery has shown can move on its own.
    pub fn approve(root: &SystemRoot, gpu: &Gpu) -> Step<Self> {
        if let Some(problem) = gpu.isolation_problems.first() {
            return refuse(problem.clone());
        }
        let mut companions = Vec::new();
        let mut iommu_groups = BTreeSet::from_iter(gpu.pci.iommu_group);
        for d in &gpu.related {
            // Parts of the card are checked in `hardware::related`.
            if !matches!(d.relation, Relation::SameDevice | Relation::SameCard) {
                return refuse(format!(
                    "{} ({}) is a separate device. Moving it with this GPU is not supported.",
                    d.address, d.kind
                ));
            }
            companions.push(Moved::read(root, &d.address, &d.kind, d.driver.as_deref())?);
            iommu_groups.extend(d.iommu_group);
        }
        let driver = gpu.pci.driver.as_deref();
        Ok(Self {
            gpu: Moved::read(root, gpu.address(), "GPU", driver)?,
            companions,
            iommu_groups,
        })
    }

    pub fn all(&self) -> impl Iterator<Item = &Moved> {
        std::iter::once(&self.gpu).chain(&self.companions)
    }
}

pub fn file(address: &str, name: &str) -> String {
    format!("/sys/bus/pci/devices/{address}/{name}")
}

pub fn driver_of(root: &SystemRoot, address: &str) -> Option<String> {
    sysfs::symlink_target_name(root.path(&file(address, "driver")))
}

/// The forced driver, if any. The kernel shows "(null)" when there is none.
pub fn forced_driver(root: &SystemRoot, device: &Moved) -> Option<String> {
    sysfs::read_optional(root.path(&file(&device.address, "driver_override")))
        .filter(|v| v != "(null)")
}

fn set(run: &mut Run<'_>, device: &Moved, name: &str, value: &str) -> Step {
    let path = file(&device.address, name);
    match run.system.write(&path, value, SETTING_WAIT) {
        Written::Done => {}
        Written::Failed(why) => return fail(format!("Setting {path} to {value} failed: {why}.")),
        Written::Hung => {
            return Err(Stop::Hung(format!(
                "Setting {path} to {value} never finished."
            )))
        }
    }
    match sysfs::read_optional(run.system.root().path(&path)) {
        Some(now) if now == value => Ok(()),
        now => fail(format!("{path} is {now:?} after setting it to {value}.")),
    }
}

/// Allow only this driver to claim the device.
pub fn force_driver(run: &mut Run<'_>, device: &Moved, driver: &str) -> Step {
    set(run, device, "driver_override", driver)
}

pub fn force_host_driver(run: &mut Run<'_>, device: &Moved) -> Step {
    force_driver(run, device, &device.host_driver)
}

/// Keep the device awake while it moves.
pub fn keep_awake(run: &mut Run<'_>, device: &Moved) -> Step {
    set(run, device, "power/control", "on")
}

pub fn restore_power(run: &mut Run<'_>, device: &Moved) -> Step {
    set(run, device, "power/control", &device.power_control)
}

/// Detach a device from `driver`, then confirm that it has no driver.
pub fn unbind(run: &mut Run<'_>, device: &Moved, driver: &str) -> Step {
    unbind_within(run, device, driver, BIND_WAIT)
}

pub fn unbind_within(run: &mut Run<'_>, device: &Moved, driver: &str, wait: Wait) -> Step {
    let address = device.address.as_str();
    run.log(format!("Detaching {address} from {driver}"));
    let path = format!("/sys/bus/pci/drivers/{driver}/unbind");
    let written = run.system.write(&path, address, wait);
    let now = driver_of(run.system.root(), address);
    match (written, now) {
        (Written::Hung, _) => Err(Stop::Hung(format!(
            "Detaching {address} from {driver} never finished."
        ))),
        (_, Some(now)) => fail(format!("{address} is still attached to {now}.")),
        (Written::Failed(why), None) => fail(format!(
            "{address} was detached from {driver}, but with an error: {why}."
        )),
        (Written::Done, None) => Ok(()),
    }
}

/// Attach a device to `driver`, then confirm it.
pub fn bind(run: &mut Run<'_>, device: &Moved, driver: &str, wait: Wait) -> Step {
    let address = device.address.as_str();
    run.log(format!("Attaching {address} to {driver}"));
    let path = format!("/sys/bus/pci/drivers/{driver}/bind");
    let written = run.system.write(&path, address, wait);
    let now = driver_of(run.system.root(), address);
    match written {
        Written::Hung => Err(Stop::Hung(format!(
            "Attaching {address} to {driver} never finished."
        ))),
        _ if now.as_deref() != Some(driver) => fail(format!(
            "{address} should be on {driver} but has {}.",
            now.as_deref().unwrap_or("no driver")
        )),
        Written::Failed(why) => fail(format!(
            "{address} was attached to {driver}, but with an error: {why}."
        )),
        Written::Done => Ok(()),
    }
}

/// Reset a device that has no driver, by the method Linux puts first. The vendor
/// module decides whether that method can be trusted.
pub fn reset_detached(run: &mut Run<'_>, device: &Moved) -> Step {
    let address = device.address.as_str();
    if let Some(driver) = driver_of(run.system.root(), address) {
        return fail(format!("{address} cannot be reset while {driver} uses it."));
    }
    match run.system.write(&file(address, "reset"), "1", RESET_WAIT) {
        Written::Done => {}
        Written::Failed(why) => return fail(format!("Resetting {address} failed: {why}.")),
        Written::Hung => {
            return Err(Stop::Hung(format!("Resetting {address} never finished.")));
        }
    }
    if !responds(run.system.root(), device) {
        return fail(format!("{address} is still not responding after a reset."));
    }
    Ok(())
}
