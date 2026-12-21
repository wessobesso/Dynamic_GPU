//! An AMD host GPU, integrated or discrete.
//!
//! The primary GPU may also be AMD and use the same `amdgpu` driver. The
//! renderer name then proves nothing about which GPU is in use, so the checks
//! in [`super::plasma`] rely on device numbers. Only the primary GPU's own
//! address is ever detached, and the driver module is never unloaded.

use super::plasma::Maker;

pub const AMD: Maker = Maker {
    name: "AMD",
    drivers: &["amdgpu"],
    renders: |vendor, renderer| vendor.starts_with("AMD") && renderer.contains("radeonsi"),
};
