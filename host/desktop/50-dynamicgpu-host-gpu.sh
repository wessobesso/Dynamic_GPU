#!/bin/sh
# Keep the Plasma desktop on the host GPU.
# Written by "dynamicgpu setup install"; removed by "dynamicgpu setup remove".
#
# Programs started from the desktop inherit these settings, so they use the host
# GPU too. docs/INSTALL.md shows how to run one program on the primary GPU.

# Without the stable names, for example after the GPU has moved to another slot,
# KWin could not start at all. Leave the desktop alone in that case.
if [ -e /dev/dri/host-card ] && [ -e /dev/dri/host-render ]; then
    export KWIN_DRM_DEVICES=/dev/dri/host-card
    export KWIN_RENDER_NODES=/dev/dri/host-render
    export KWIN_DISABLE_VULKAN=1
    export __EGL_VENDOR_LIBRARY_FILENAMES=@EGL_VENDOR@
    export VK_DRIVER_FILES=@VULKAN_DRIVER@
fi
