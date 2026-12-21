//! An Intel host GPU.

use super::plasma::Maker;

pub const INTEL: Maker = Maker {
    name: "Intel",
    drivers: &["i915", "xe"],
    renders: |vendor, renderer| vendor.starts_with("Intel") && renderer.contains("Intel"),
};
