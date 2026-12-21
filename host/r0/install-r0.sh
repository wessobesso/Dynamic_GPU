#!/bin/bash
# Install DynamicGPU R0 host configuration. Requires root.
# Does NOT restart SDDM, KWin, or udev-settle the session compositor.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"

# The udev rule is a template. Installed unfilled, it would match no GPU.
if unfilled=$(grep -rnoE '@[A-Z][A-Z_]*@' "$ROOT/udev" "$ROOT/plasma-workspace-env" "$ROOT/sddm.conf.d"); then
  echo "These placeholders must be replaced with this computer's values first:" >&2
  echo "$unfilled" >&2
  exit 1
fi

TS=$(date +%Y%m%dT%H%M%S)
BACKUP_ROOT="${ROOT}/backups/applied-${TS}"
mkdir -p "$BACKUP_ROOT"

backup_if_exists() {
  local dest="$1"
  if [[ -e "$dest" ]]; then
    local rel="${dest#/}"
    mkdir -p "$BACKUP_ROOT/$(dirname "$rel")"
    cp -a "$dest" "$BACKUP_ROOT/$rel"
    echo "backed up $dest -> $BACKUP_ROOT/$rel"
  fi
}

if [[ ${EUID} -ne 0 ]]; then
  echo "re-executing with sudo..." >&2
  # Prefer interactive TTY sudo; fall back to askpass only when no TTY.
  if [[ -t 0 ]]; then
    exec sudo "$0" "$@"
  else
    exec sudo -A "$0" "$@"
  fi
fi

# A. udev
backup_if_exists /etc/udev/rules.d/99-dynamicgpu-dri-intel.rules
install -d -m 0755 /etc/udev/rules.d
install -m 0644 "$ROOT/udev/99-dynamicgpu-dri-intel.rules" /etc/udev/rules.d/99-dynamicgpu-dri-intel.rules

# Reload rules and trigger DRM devices only (creates symlinks; does not recycle Plasma)
udevadm control --reload-rules
udevadm trigger --subsystem-match=drm --action=add

# B. plasma-workspace env (installed as root into target user home if SUDO_USER set)
if [[ -z "${SUDO_USER:-}" || "${SUDO_USER}" == "root" ]]; then
  echo "Run this script with sudo from the desktop account that owns the Plasma session." >&2
  exit 1
fi
TARGET_USER="$SUDO_USER"
TARGET_HOME=$(getent passwd "$TARGET_USER" | cut -d: -f6)
ENV_DIR="$TARGET_HOME/.config/plasma-workspace/env"
mkdir -p "$ENV_DIR"
backup_if_exists "$ENV_DIR/50-dynamicgpu-intel-compositor.sh"
install -m 0755 "$ROOT/plasma-workspace-env/50-dynamicgpu-intel-compositor.sh" \
  "$ENV_DIR/50-dynamicgpu-intel-compositor.sh"
chown -R "$TARGET_USER:$TARGET_USER" "$TARGET_HOME/.config/plasma-workspace"

# C. SDDM
backup_if_exists /etc/sddm.conf.d/10-dynamicgpu-wayland.conf
install -d -m 0755 /etc/sddm.conf.d
install -m 0644 "$ROOT/sddm.conf.d/10-dynamicgpu-wayland.conf" \
  /etc/sddm.conf.d/10-dynamicgpu-wayland.conf

echo "R0 files installed. Symlinks after trigger:"
ls -la /dev/dri/intel-card /dev/dri/intel-render || true
echo "SDDM not restarted. Plasma session not recycled."
echo "Backups under $BACKUP_ROOT"
