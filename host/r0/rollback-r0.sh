#!/bin/bash
# Rollback DynamicGPU R0 host configuration. Requires root.
set -euo pipefail
if [[ ${EUID} -ne 0 ]]; then
  if [[ -t 0 ]]; then
    exec sudo "$0" "$@"
  else
    exec sudo -A "$0" "$@"
  fi
fi
if [[ -z "${SUDO_USER:-}" || "${SUDO_USER}" == "root" ]]; then
  echo "Run this script with sudo from the desktop account that owns the Plasma session." >&2
  exit 1
fi
TARGET_USER="$SUDO_USER"
TARGET_HOME=$(getent passwd "$TARGET_USER" | cut -d: -f6)

rm -f /etc/udev/rules.d/99-dynamicgpu-dri-intel.rules
rm -f /etc/sddm.conf.d/10-dynamicgpu-wayland.conf
rm -f "$TARGET_HOME/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh"

udevadm control --reload-rules
udevadm trigger --subsystem-match=drm --action=add
# Remove leftover symlinks if udev did not
rm -f /dev/dri/intel-card /dev/dri/intel-render

echo "R0 rollback complete. Restart SDDM / re-login later to fully drop Wayland greeter policy."
