//! Intel platform checks. Reads only.

use crate::discovery::SystemRoot;
use crate::hardware::{Inventory, Vendor};
use crate::shared::device::{refuse, Step};

/// VT-d must be isolating devices. Linux names its units `dmar0`, `dmar1`, ...
pub fn check(root: &SystemRoot, inventory: &Inventory) -> Step {
    if inventory.cpu.vendor != Vendor::Intel {
        return refuse("This is not an Intel computer.");
    }
    if !inventory.iommu.active {
        return refuse("VT-d is not isolating any devices.");
    }
    if !inventory.iommu.units.iter().any(|u| u.starts_with("dmar")) {
        return refuse("No Intel VT-d unit was found.");
    }
    super::isolation_is_real(root)
}
