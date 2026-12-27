//! An NVIDIA primary GPU, through the driver's PRIME render offload.
//!
//! The program draws on the NVIDIA GPU and the host GPU shows the result, so
//! KWin never touches the NVIDIA GPU. Tested with an Intel host GPU on the
//! reference laptop, with Vulkan, GLX through XWayland and EGL on Wayland.

use super::Offload;

pub const NVIDIA: Offload = Offload {
    name: "NVIDIA",
    drivers: &["nvidia"],
    set: &[
        // OpenGL through GLX and EGL, and the switch for the Vulkan layer below.
        ("__NV_PRIME_RENDER_OFFLOAD", "1"),
        // GLVND loads NVIDIA's GLX library instead of Mesa's.
        ("__GLX_VENDOR_LIBRARY_NAME", "nvidia"),
        // Asks VK_LAYER_NV_optimus for the NVIDIA GPU only. With driver
        // 620.85.02 it is listed first and the others still follow it, so a
        // program that takes the first device gets the NVIDIA GPU.
        ("__VK_LAYER_NV_optimus", "NVIDIA_only"),
    ],
    unset: &[
        ("__NV_PRIME_RENDER_OFFLOAD", "0"),
        // Without the GPU, NVIDIA's GLX library fails instead of making way.
        ("__GLX_VENDOR_LIBRARY_NAME", "mesa"),
        ("__VK_LAYER_NV_optimus", ""),
    ],
    egl: "/usr/share/glvnd/egl_vendor.d/10_nvidia.json",
    vulkan: "/usr/share/vulkan/icd.d/nvidia_icd.json",
    // Would switch VK_LAYER_NV_optimus off again.
    remove: &["DISABLE_LAYER_NV_OPTIMUS_1"],
};
