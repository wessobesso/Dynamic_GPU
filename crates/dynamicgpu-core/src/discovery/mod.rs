//! Read-only discovery against Linux sysfs/procfs.
//!
//! Interfaces used (none are written):
//! - `/sys/bus/pci/devices/*` — PCI identity, driver, BARs, link, power, reset_method
//! - `/sys/kernel/iommu_groups/*` — IOMMU group membership
//! - `/sys/class/drm/*` — DRM cards and connectors
//! - `/proc/driver/nvidia/*` — NVIDIA driver and per-GPU information
//! - `/sys/module/nvidia/*` — module version and parameters
//! - `/proc/cmdline`, `/proc/version`, `/etc/os-release` — host context

pub mod drm;
pub mod host;
pub mod iommu;
pub mod nvidia;
pub mod pci;
pub mod root;
pub mod sysfs;

pub use drm::{discover_drm, discover_drm_at};
pub use host::discover_host;
pub use iommu::{discover_iommu_groups, discover_iommu_groups_at};
pub use nvidia::discover_nvidia;
pub use pci::{discover_display_gpus, discover_pci_device, list_pci_addresses};
pub use root::SystemRoot;
