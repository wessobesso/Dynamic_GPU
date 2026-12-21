//! Decide whether libvirt may start a VM. Reads only.
//!
//! Left alone, libvirt can take a GPU from Linux without any of DynamicGPU's
//! checks, or reset one that Linux is using. The reasons are in
//! `docs/INSTALL.md`. This must never ask libvirt anything: libvirt is waiting
//! for the answer.

use std::path::Path;

use crate::discovery::SystemRoot;
use crate::hardware::{self, Relation, Vendor};
use crate::shared::device::VFIO;
use crate::shared::record::{Position, StateStore};
use crate::sleep;
use crate::types::PciAddress;

/// A PCI device that a VM definition asks for.
#[derive(Debug, PartialEq, Eq)]
struct Wanted {
    address: String,
    managed: bool,
}

/// `Err` says why the VM must not start.
pub fn allow_start(root: &SystemRoot, state_dir: &Path, definition: &str) -> Result<(), String> {
    let wanted = wanted_devices(definition)?;
    if wanted.is_empty() {
        return Ok(());
    }
    let inventory = hardware::discover(root)
        .map_err(|e| format!("DynamicGPU could not read the hardware: {e}"))?;
    for gpu in &inventory.gpus {
        let related = gpu.related.iter().filter(|d| match d.relation {
            Relation::SameDevice => true,
            Relation::SameCard => d.kind == "audio",
            _ => false,
        });
        let parts: Vec<(&str, Option<&str>)> =
            std::iter::once((gpu.address(), gpu.pci.driver.as_deref()))
                .chain(related.map(|d| (d.address.as_str(), d.driver.as_deref())))
                .collect();
        let Some(request) = wanted
            .iter()
            .find(|w| parts.iter().any(|(a, _)| *a == w.address))
        else {
            continue;
        };

        let store = StateStore::new(state_dir);
        if store.busy() {
            return Err("DynamicGPU is moving a GPU right now. Try again afterwards.".into());
        }
        // The older scripts leave no record, so only a bad one counts.
        match store.load(root).map_err(|e| e.to_string())? {
            Some(s) if !matches!(s.position, Position::Host | Position::Vm) => {
                return Err("The last GPU switch did not finish. See: dynamicgpu status".into());
            }
            Some(s) if s.position == Position::Vm && !sleep::is_blocked(root) => {
                return Err("The computer could go to sleep while the VM has the GPU. Run first: sudo dynamicgpu sleep block".into());
            }
            _ => {}
        }
        if let Some((address, driver)) = parts.iter().find(|(_, d)| *d != Some(VFIO)) {
            return Err(format!(
                "{} has not been moved to the VM side: {address} has {}. Run first: sudo dynamicgpu switch-to-vm",
                gpu.name(),
                driver.map_or("no driver".into(), |d| format!("the Linux driver {d}")),
            ));
        }
        // libvirt would swap vfio-pci for Intel's own VFIO driver, and afterwards
        // give the GPU back to Linux by itself.
        if gpu.vendor == Vendor::Intel && request.managed {
            return Err("Set managed='no' for the Intel GPU in the VM's definition.".into());
        }
    }
    Ok(())
}

/// Read the PCI devices from a definition that libvirt itself has written.
fn wanted_devices(definition: &str) -> Result<Vec<Wanted>, String> {
    let mut found = Vec::new();
    for tag in ["hostdev", "interface"] {
        for block in definition.split(&format!("<{tag} ")).skip(1) {
            let block = block.split(&format!("</{tag}>")).next().unwrap_or_default();
            let opening = block.split('>').next().unwrap_or_default();
            let pci = match tag {
                "hostdev" => attribute(opening, "type") == Some("pci"),
                _ => attribute(opening, "type") == Some("hostdev"),
            };
            if !pci {
                continue;
            }
            let address = block
                .split_once("<source")
                .and_then(|(_, rest)| rest.split("</source>").next())
                .and_then(|source| source.split_once("<address "))
                .and_then(|(_, rest)| address(rest.split('>').next()?))
                .ok_or("DynamicGPU could not read which PCI devices this VM uses.")?;
            found.push(Wanted {
                address,
                managed: attribute(opening, "managed") == Some("yes"),
            });
        }
    }
    Ok(found)
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    loop {
        let (before, after) = rest.split_once(name)?;
        let value = after.trim_start().strip_prefix('=').map(str::trim_start);
        let separate = before.is_empty() || before.ends_with(char::is_whitespace);
        if let Some(value) = value.filter(|_| separate) {
            let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
            return value[1..].split(quote).next();
        }
        rest = after;
    }
}

fn address(tag: &str) -> Option<String> {
    let number = |name| {
        let text = attribute(tag, name)?;
        u32::from_str_radix(text.strip_prefix("0x")?, 16).ok()
    };
    let domain = match attribute(tag, "domain") {
        Some(_) => number("domain")?,
        None => 0,
    };
    let text = format!(
        "{domain:04x}:{:02x}:{:02x}.{:x}",
        number("bus")?,
        number("slot")?,
        number("function")?
    );
    Some(PciAddress::parse(&text)?.as_sysfs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_read_from_a_definition() {
        let text = r#"<domain type='kvm' id='3'><devices>
            <hostdev mode='subsystem' type='usb' managed='yes'><source><address bus='1' device='4'/></source></hostdev>
            <hostdev mode='subsystem' type='pci' managed='yes'>
              <driver name='vfio'/>
              <source>
                <address domain='0x0000' bus='0x02' slot='0x00' function='0x1'/>
              </source>
              <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x0'/>
            </hostdev>
            <hostdev mode="subsystem" type="pci" managed="no"><source writeFiltering='no'><address bus="0xc5" slot="0x1f" function="0x7"/></source></hostdev>
            <interface type='network'><source network='default'/></interface>
            <interface type='hostdev' managed='yes'><source><address type='pci' domain='0x10000' bus='0x01' slot='0x00' function='0x0'/></source></interface>
            </devices></domain>"#;
        let found = wanted_devices(text).unwrap();
        let found: Vec<_> = found
            .iter()
            .map(|w| (w.address.as_str(), w.managed))
            .collect();
        assert_eq!(
            found,
            [
                ("0000:02:00.1", true),
                ("0000:c5:1f.7", false),
                ("10000:01:00.0", true)
            ]
        );
        assert_eq!(wanted_devices("<domain/>").unwrap(), []);
        // Something unexpected is refused, not skipped.
        for bad in [
            "<hostdev type='pci'></hostdev>",
            "<hostdev type='pci'><source><address bus='2'/></source></hostdev>",
        ] {
            assert!(wanted_devices(bad).is_err());
        }
    }
}
