//! Check the result of a switch without trusting the code that made it.
//!
//! Everything is discovered again from scratch and compared with what was
//! approved before the switch began.

use crate::discovery::SystemRoot;
use crate::hardware::{self, Relation};
use crate::shared::device::{DeviceGroup, VFIO};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    Host,
    Vm,
}

/// Every difference found. Empty means verified.
pub fn verify(
    root: &SystemRoot,
    devices: &DeviceGroup,
    host: (&str, Option<&str>),
    expected: Expected,
) -> Vec<String> {
    let inventory = match hardware::discover(root) {
        Ok(inventory) => inventory,
        Err(e) => return vec![format!("The hardware could not be read: {e}")],
    };
    let mut wrong = Vec::new();

    let (host_address, host_driver) = host;
    match inventory.gpu(host_address) {
        None => wrong.push("The host GPU has disappeared.".into()),
        Some(gpu) => {
            if gpu.pci.driver.as_deref() != host_driver {
                wrong.push(format!("The host GPU driver is now {:?}.", gpu.pci.driver));
            }
            if gpu.display.active().is_empty() {
                wrong.push("The host GPU no longer drives a screen.".into());
            }
        }
    }

    let Some(gpu) = inventory.gpu(devices.gpu.address()) else {
        wrong.push("The primary GPU has disappeared.".into());
        return wrong;
    };
    let mut drivers = vec![(gpu.address(), gpu.pci.driver.as_deref())];
    drivers.extend(
        gpu.related
            .iter()
            .filter(|d| matches!(d.relation, Relation::SameDevice | Relation::SameCard))
            .map(|d| (d.address.as_str(), d.driver.as_deref())),
    );
    if drivers.len() != devices.all().count() {
        wrong.push("The primary GPU has gained or lost functions.".into());
    }
    for device in devices.all() {
        let want = match expected {
            Expected::Host => device.host_driver(),
            Expected::Vm => VFIO,
        };
        match drivers.iter().find(|(a, _)| *a == device.address()) {
            None => wrong.push(format!("{} has disappeared.", device.address())),
            Some((_, now)) if *now != Some(want) => wrong.push(format!(
                "{} should be on {want} but has {}.",
                device.address(),
                now.unwrap_or("no driver")
            )),
            Some(_) => {}
        }
    }
    wrong.extend(gpu.isolation_problems.iter().cloned());
    match expected {
        Expected::Host if gpu.display.card.is_none() => {
            wrong.push("The primary GPU has no Linux display device.".into());
        }
        Expected::Vm if gpu.display.card.is_some() => {
            wrong.push("The primary GPU still has a Linux display device.".into());
        }
        Expected::Vm if !gpu.usage.users.is_empty() || !gpu.usage.complete => {
            wrong.push("The primary GPU may already be in use.".into());
        }
        _ => {}
    }
    wrong
}
