//! Is the computer itself ready? One module per CPU vendor.

pub mod amd;
pub mod intel;

use crate::discovery::{sysfs, SystemRoot};
use crate::shared::device::{refuse, Step};

/// The `pcie_acs_override` option splits IOMMU groups on paper only, which makes
/// it impossible to tell whether a device is isolated.
pub fn isolation_is_real(root: &SystemRoot) -> Step {
    let options = sysfs::read_optional(root.path("/proc/cmdline")).unwrap_or_default();
    if options.contains("pcie_acs_override") {
        return refuse(
            "The pcie_acs_override kernel option hides which devices are really isolated. Remove it.",
        );
    }
    Ok(())
}
