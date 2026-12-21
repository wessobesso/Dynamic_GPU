//! An NVIDIA host GPU, for an AMD or Intel primary GPU.
//!
//! Two NVIDIA GPUs are refused in [`crate::selection`]: their driver shares
//! `/dev/nvidiactl` between all GPUs, so a desktop on one always looks like a
//! user of the other, and detaching a GPU in use hangs.

use super::plasma::Maker;

pub const NVIDIA: Maker = Maker {
    name: "NVIDIA",
    drivers: &["nvidia"],
    renders: |vendor, renderer| vendor.starts_with("NVIDIA") && renderer.contains("NVIDIA"),
};
