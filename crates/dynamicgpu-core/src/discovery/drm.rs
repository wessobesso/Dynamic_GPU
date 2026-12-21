use std::fs;
use std::path::Path;

use crate::discovery::root::SystemRoot;
use crate::discovery::sysfs;
use crate::error::Result;
use crate::types::{DrmCard, DrmConnector};

const DRM_CLASS: &str = "/sys/class/drm";
const DRI_DEV: &str = "/dev/dri";

/// Discover DRM cards, connectors, and related render nodes.
pub fn discover_drm() -> Result<Vec<DrmCard>> {
    discover_drm_at(&SystemRoot::live())
}

/// Same as [`discover_drm`], reading from the given root.
pub fn discover_drm_at(root: &SystemRoot) -> Result<Vec<DrmCard>> {
    let class = root.path(DRM_CLASS);
    let pci_devices = root.path("/sys/bus/pci/devices");
    if !class.is_dir() {
        return Ok(Vec::new());
    }

    let names = sysfs::list_dir_names(&class)?;
    let card_names: Vec<String> = names
        .iter()
        .filter(|n| n.starts_with("card") && !n.contains('-'))
        .cloned()
        .collect();

    let mut cards = Vec::new();
    for card_name in card_names {
        let card_path = class.join(&card_name);
        let pci_address = resolve_pci_address(&card_path);
        let (vendor, device) = match &pci_address {
            Some(addr) => {
                let pci = pci_devices.join(addr);
                (
                    sysfs::read_u16_hex(pci.join("vendor")).ok(),
                    sysfs::read_u16_hex(pci.join("device")).ok(),
                )
            }
            None => (None, None),
        };
        let driver = pci_address
            .as_ref()
            .and_then(|addr| sysfs::symlink_target_name(pci_devices.join(addr).join("driver")));

        let connectors = discover_connectors(&class, &card_name, &names)?;
        let render_node = find_render_node(root, &class, &card_name);

        cards.push(DrmCard {
            name: card_name,
            pci_address,
            vendor,
            device,
            driver,
            connectors,
            render_node,
        });
    }

    cards.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(cards)
}

fn resolve_pci_address(card_path: &Path) -> Option<String> {
    let device_link = card_path.join("device");
    let resolved = fs::canonicalize(&device_link).ok()?;
    // Walk up until we find a PCI BDF directory name
    for ancestor in resolved.ancestors() {
        if let Some(name) = ancestor.file_name() {
            let s = name.to_string_lossy();
            if crate::types::PciAddress::parse(&s).is_some() {
                return Some(s.into_owned());
            }
        }
    }
    None
}

fn discover_connectors(
    class: &Path,
    card_name: &str,
    all_names: &[String],
) -> Result<Vec<DrmConnector>> {
    let prefix = format!("{card_name}-");
    let mut connectors = Vec::new();
    for name in all_names.iter().filter(|n| n.starts_with(&prefix)) {
        let path = class.join(name);
        let status = sysfs::read_optional(path.join("status"));
        let enabled = sysfs::read_optional(path.join("enabled"));
        let mode_count = sysfs::read_optional(path.join("modes"))
            .map(|m| m.lines().filter(|l| !l.is_empty()).count())
            .unwrap_or(0);
        connectors.push(DrmConnector {
            name: name.clone(),
            status,
            enabled,
            mode_count,
        });
    }
    connectors.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(connectors)
}

fn find_render_node(root: &SystemRoot, class: &Path, card_name: &str) -> Option<String> {
    // cardN does not reliably map to renderD(128+N). Match by PCI device instead.
    let card_pci = fs::canonicalize(class.join(card_name).join("device")).ok()?;
    let entries = fs::read_dir(class).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("renderD") {
            continue;
        }
        if let Ok(resolved) = fs::canonicalize(entry.path().join("device")) {
            if resolved == card_pci {
                let dev = root.path(DRI_DEV).join(&name);
                if dev.exists() {
                    return Some(format!("/dev/dri/{name}"));
                }
                return Some(format!("/sys/class/drm/{name}"));
            }
        }
    }
    None
}
