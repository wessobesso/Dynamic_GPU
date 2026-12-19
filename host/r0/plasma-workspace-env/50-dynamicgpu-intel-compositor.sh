#!/bin/sh
# DynamicGPU R0: Intel-only policy for the Plasma/KWin session.
# Sourced by startplasma via ~/.config/plasma-workspace/env/.
#
# Scope: Plasma graphical session for this user only.
# Does NOT remove NVIDIA drivers, ICDs, or host PRIME capability system-wide.
#
# R1 broker MUST override for authorized NVIDIA apps, e.g.:
#   env -u __EGL_VENDOR_LIBRARY_FILENAMES \
#       -u VK_DRIVER_FILES \
#       __NV_PRIME_RENDER_OFFLOAD=1 \
#       __GLX_VENDOR_LIBRARY_NAME=nvidia \
#       __VK_LAYER_NV_optimus=NVIDIA_only \
#       VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/nvidia_icd.json \
#       "$@"
# (Exact broker wrapper lands in R1; do not inherit this lockdown blindly.)

export KWIN_DRM_DEVICES=/dev/dri/intel-card
export KWIN_RENDER_NODES=/dev/dri/intel-render
export KWIN_DISABLE_VULKAN=1
export __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json
