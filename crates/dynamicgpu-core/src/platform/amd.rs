//! AMD platform checks. Reads only.

use crate::discovery::SystemRoot;
use crate::hardware::{Inventory, Vendor};
use crate::shared::device::{refuse, Step};

/// AMD-Vi must be isolating devices. Linux names its units `ivhd0`, `ivhd1`, ...
pub fn check(root: &SystemRoot, inventory: &Inventory) -> Step {
    if inventory.cpu.vendor != Vendor::Amd {
        return refuse("This is not an AMD computer.");
    }
    if !inventory.iommu.active {
        return refuse("AMD-Vi is not isolating any devices.");
    }
    if !inventory.iommu.units.iter().any(|u| u.starts_with("ivhd")) {
        return refuse("No AMD-Vi unit was found.");
    }
    super::isolation_is_real(root)
}
