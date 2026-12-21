//! Work out which devices belong to a GPU, and whether the set can move alone.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::PciNode;
use crate::types::IommuGroup;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// Another function of the same PCI device.
    SameDevice,
    /// A separate device on the same graphics card, such as Intel Arc audio.
    SameCard,
    /// Shares an IOMMU group but does not belong to the GPU.
    SharedIommuGroup,
    /// The kernel links it to the GPU, but it lives elsewhere.
    LinkedElsewhere,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelatedDevice {
    pub address: String,
    pub vendor_id: u16,
    pub device_id: u16,
    pub kind: String,
    pub driver: Option<String>,
    pub iommu_group: Option<u32>,
    pub relation: Relation,
}

/// Find the outermost bridge that is part of the graphics card itself.
///
/// On-card bridges carry the GPU vendor's ID. The slot's own port is on the
/// root bus or belongs to the chipset, so the climb stops there. A chain that
/// cannot be told apart from the card only adds devices, which makes the group
/// harder to approve, never easier.
fn card_root<'a>(gpu: &'a PciNode, pci: &BTreeMap<String, PciNode>) -> Option<&'a str> {
    gpu.ancestors
        .iter()
        .skip(1)
        .rev()
        .take_while(|a| pci.get(*a).is_some_and(|b| b.vendor_id == gpu.vendor_id))
        .last()
        .map(String::as_str)
}

pub(super) fn collect(
    gpu: &PciNode,
    pci: &BTreeMap<String, PciNode>,
    groups: &[IommuGroup],
) -> (Vec<RelatedDevice>, Vec<String>) {
    let card = card_root(gpu, pci);
    let mut found: BTreeMap<&str, Relation> = BTreeMap::new();
    for node in pci.values() {
        if node.address == gpu.address || node.is_bridge() {
            continue;
        }
        if node.slot() == gpu.slot() {
            found.insert(&node.address, Relation::SameDevice);
        } else if card.is_some_and(|c| node.ancestors.iter().any(|a| a == c)) {
            found.insert(&node.address, Relation::SameCard);
        }
    }

    let mut problems = Vec::new();
    let members: BTreeSet<&str> = std::iter::once(gpu.address.as_str())
        .chain(found.keys().copied())
        .collect();

    // Intel puts the audio part of a card behind its own bridge. Anything else
    // there may be a dock or an add-in card that only happens to share bridges.
    for (address, relation) in &found {
        let node = &pci[*address];
        let own_audio = gpu.vendor_id == 0x8086
            && node.vendor_id == gpu.vendor_id
            && node.kind_name() == "audio";
        if *relation == Relation::SameCard && !own_audio {
            problems.push(format!(
                "{address} ({}) is behind the same bridges as this GPU, and it is unclear whether it belongs to the card.",
                node.kind_name()
            ));
        }
    }

    // Every moved device brings its whole IOMMU group with it.
    let group_ids: BTreeSet<u32> = members
        .iter()
        .filter_map(|a| pci.get(*a)?.iommu_group)
        .collect();
    for group in groups.iter().filter(|g| group_ids.contains(&g.id)) {
        for address in &group.devices {
            match pci.get(address) {
                _ if members.contains(address.as_str()) => {}
                // Bridges stay with the host and do not need to move.
                Some(node) if node.is_bridge() => {}
                Some(node) => {
                    found.insert(&node.address, Relation::SharedIommuGroup);
                    problems.push(format!(
                        "IOMMU group {} also contains {} ({}), which does not belong to this GPU.",
                        group.id,
                        address,
                        node.kind_name()
                    ));
                }
                None => problems.push(format!(
                    "IOMMU group {} contains {address}, which could not be read.",
                    group.id
                )),
            }
        }
    }

    for link in &gpu.links {
        if let Some(node) = pci.get(link) {
            if !found.contains_key(node.address.as_str()) && !node.is_bridge() {
                found.insert(&node.address, Relation::LinkedElsewhere);
                problems.push(format!(
                    "{link} ({}) depends on this GPU but is not part of it.",
                    node.kind_name()
                ));
            }
        }
    }

    for address in &members {
        let node = &pci[*address];
        if node.iommu_group.is_none() {
            problems.push(format!("{address} has no IOMMU group."));
        }
        if node.address != gpu.address && node.is_display() {
            problems.push(format!(
                "{address} is another display device on the same card."
            ));
        }
    }

    let related = found
        .into_iter()
        .map(|(address, relation)| {
            let node = &pci[address];
            RelatedDevice {
                address: address.to_string(),
                vendor_id: node.vendor_id,
                device_id: node.device_id,
                kind: node.kind_name().to_string(),
                driver: node.driver.clone(),
                iommu_group: node.iommu_group,
                relation,
            }
        })
        .collect();
    (related, problems)
}
