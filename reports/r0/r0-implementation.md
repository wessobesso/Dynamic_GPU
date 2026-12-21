# R0 — Configuration implemented (not activated)

> **Historical document (status updated 2026-12-20).** The switching it plans or gates has since been carried out and verified on this machine, including guest GPU use. See the [verification record](../../docs/VERIFICATION.md).

**Date:** 2026-12-17 19:32–19:39 EST  
**Status:** **IMPLEMENTED / NOT ACTIVATED / NOT PROVEN**  
**Authority:** GO from `reports/r0/intel-only-session-audit.md`  
**Constraint honored:** No logout, no KWin/SDDM restart, no reboot, no GPU bind/unbind, no initramfs/bootloader/kernel/NVIDIA/VM/NVMe/SSDT1 changes.

---

## Verdict

R0 host policy files are installed and udev Intel DRM symlinks exist. The **live** Plasma session (KWin PID 846) and SDDM (still X11 greeter + leftover Xorg on VT2) were **not** recycled, so compositor Intel-only policy is **not** active yet. Full proof still requires one controlled logout/login under **HOST_OWNED** (NVIDIA on native driver).

---

## 1. Files created or modified

| Path | Action | Purpose |
| --- | --- | --- |
| `/etc/udev/rules.d/99-dynamicgpu-dri-intel.rules` | **Created** | Colon-free `/dev/dri/intel-{card,render}` → Intel PCI `0000:00:02.0` |
| `/dev/dri/intel-card` | **Created** (udev) | Symlink → `card0` (Intel `8086:7d67`) |
| `/dev/dri/intel-render` | **Created** (udev) | Symlink → `renderD128` (same Intel) |
| `/home/@HOST_USER@/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh` | **Created** | Plasma/KWin session Intel-only env (user scope) |
| `/etc/sddm.conf.d/10-dynamicgpu-wayland.conf` | **Created** | SDDM Wayland greeter + greeter Intel lockdown |

**Staged sources (repo):**

| Staged path |
| --- |
| `host/r0/udev/99-dynamicgpu-dri-intel.rules` |
| `host/r0/plasma-workspace-env/50-dynamicgpu-intel-compositor.sh` |
| `host/r0/sddm.conf.d/10-dynamicgpu-wayland.conf` |
| `host/r0/install-r0.sh` |
| `host/r0/rollback-r0.sh` |

Installed files **byte-match** staged sources (`diff` clean).

**Not modified:** `/etc/environment` (empty KEY=VAL section), initramfs, bootloader, kernel cmdline, NVIDIA modules/drivers, VFIO ownership, libvirt/VM config, Windows NVMe, `SSDT1.dat`, X11 greeter packages (`sddm`, `xorg-server` remain installed).

---

## 2. Exact configuration contents

### A. `/etc/udev/rules.d/99-dynamicgpu-dri-intel.rules`

```text
# DynamicGPU R0: colon-free Intel iGPU DRM symlinks for KWin env vars.
# Match PCI BDF 0000:00:02.0 (verified Intel 8086:7d67), not a fixed cardN index.
# Do not use /dev/dri/by-path names containing ':' — KWIN_DRM_DEVICES splits on ':'.

ACTION=="remove", GOTO="dynamicgpu_dri_intel_end"

SUBSYSTEM=="drm", KERNEL=="card[0-9]*", KERNELS=="0000:00:02.0", SYMLINK+="dri/intel-card"
SUBSYSTEM=="drm", KERNEL=="renderD[0-9]*", KERNELS=="0000:00:02.0", SYMLINK+="dri/intel-render"

LABEL="dynamicgpu_dri_intel_end"
```

### B. `~/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh`

```sh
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
```

**Scope note:** User Plasma session only (not `/etc/environment.d`). NVIDIA ICDs/drivers remain installed system-wide.

**R1 override contract:** Broker must clear `__EGL_VENDOR_LIBRARY_FILENAMES` and `VK_DRIVER_FILES` (or replace with NVIDIA ICD paths) for authorized apps; do not inherit compositor lockdown.

**Verified paths before reference:**

| Variable | Path | Exists |
| --- | --- | --- |
| `__EGL_VENDOR_LIBRARY_FILENAMES` | `/usr/share/glvnd/egl_vendor.d/50_mesa.json` | Yes (`libEGL_mesa.so.0`) |
| `VK_DRIVER_FILES` | `/usr/share/vulkan/icd.d/intel_icd.json` | Yes (`libvulkan_intel.so`) |

### C. `/etc/sddm.conf.d/10-dynamicgpu-wayland.conf`

```ini
# DynamicGPU R0: SDDM Wayland greeter via kwin_wayland.
# weston is NOT installed on this host; default CompositorCommand would fail.
# X11 greeter packages remain installed — remove this file to roll back to X11.
#
# Activation requires restarting SDDM (NOT done by R0 implement step).

[General]
DisplayServer=wayland
GreeterEnvironment=QT_WAYLAND_SHELL_INTEGRATION=layer-shell,KWIN_DRM_DEVICES=/dev/dri/intel-card,KWIN_RENDER_NODES=/dev/dri/intel-render,KWIN_DISABLE_VULKAN=1,__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json,VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json

[Wayland]
CompositorCommand=kwin_wayland --drm --no-lockscreen --no-global-shortcuts --locale1
```

**Pre-checks (this host):**

| Check | Result |
| --- | --- |
| SDDM version | `0.21.0-7` — `DisplayServer=wayland` is a documented valid value (experimental) |
| Default greeter compositor | `weston --shell=kiosk` in `/usr/lib/sddm/sddm.conf.d/default.conf` |
| `weston` installed? | **No** — therefore `CompositorCommand=kwin_wayland ...` is required |
| `kwin_wayland` flags | `--drm`, `--no-lockscreen`, `--no-global-shortcuts`, `--locale1` all present |
| `layer-shell-qt` | Installed; plugin `/usr/lib/qt6/plugins/wayland-shell-integration/liblayer-shell.so` |
| `sddm-helper-start-wayland` | Present under `/usr/lib/sddm/` |
| X11 recovery | Leave file in place only until verified; remove conf → SDDM returns to package default `DisplayServer=x11`. X11 packages **not** removed. |

---

## 3. Backups and rollback

### Backups

| Backup tree | Contents |
| --- | --- |
| `host/r0/backups/applied-20261217T193912/` | Pre-install copy of plasma env (re-installed over earlier user copy). **No prior `/etc` files existed** to back up (`/etc/sddm.conf` and `/etc/sddm.conf.d/` were absent; no prior udev rule). |

Empty/partial stamp dirs from failed auth attempts: `applied-20261217T193242`, `T193321`, `T193540`, `T193548` (safe to ignore).

### Rollback (exact)

```bash
# Preferred: scripted rollback (does not restart SDDM/Plasma)
sudo @DYNAMICGPU_ROOT@/host/r0/rollback-r0.sh
```

Manual equivalent:

```bash
sudo rm -f /etc/udev/rules.d/99-dynamicgpu-dri-intel.rules
sudo rm -f /etc/sddm.conf.d/10-dynamicgpu-wayland.conf
rm -f /home/@HOST_USER@/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=drm --action=add
sudo rm -f /dev/dri/intel-card /dev/dri/intel-render
# To fully drop Wayland greeter policy from a future boot/login: restart SDDM later
# (not required for file rollback; do not run during this implement step)
```

**Recovery path if Wayland greeter fails after activation:** boot to TTY, remove `/etc/sddm.conf.d/10-dynamicgpu-wayland.conf`, `systemctl restart sddm` → package default X11 greeter.

---

## 4. Validation results

| Check | Result |
| --- | --- |
| `udevadm verify` on installed rule | **Success: 1 / Fail: 0** |
| `/dev/dri/intel-card` | → `card0` → PCI `0000:00:02.0` vendor `0x8086` device `0x7d67` |
| `/dev/dri/intel-render` | → `renderD128` → same Intel PCI |
| Symlink names contain `:` | **No** |
| Mesa EGL JSON | Present at referenced path |
| Intel Vulkan ICD | Present at referenced path |
| SDDM keys vs `default.conf` | `DisplayServer`, `GreeterEnvironment`, `CompositorCommand` are valid keys; values match installed SDDM 0.21 semantics |
| Conflicting env elsewhere | **None** outside R0 plasma env + SDDM greeter env (`/etc/environment` has no GPU vars; no `/etc/environment.d`) |
| Live session disrupted? | **No** — session 2 active Wayland; KWin 846 / plasmashell 857 still running; SDDM still on X11 greeter; Xorg PID 729 still on VT2 |
| KWin live env has R0 vars? | **No** — D-Bus `supportInformation` “Environment variables” section empty of `KWIN_*` / EGL / VK lockdown (policy not yet inherited) |
| NVIDIA PCI ownership | Unchanged: `0000:02:00.0` → **`vfio-pci`** |
| Idempotent reinstall | `install-r0.sh` backs up then overwrites; safe to re-run |

---

## 5. Remaining activation and verification steps

**Do not claim R0 complete until these pass.**

### Activation (next controlled step)

1. Prefer a boot/session where `0000:02:00.0` is on **`nvidia`** (**HOST_OWNED**), so hot-add blocking can be proven. Current VFIO boot cannot fully prove R0.
2. One **controlled logout/login** (or equivalent new Plasma session). Optionally restart SDDM once to pick up Wayland greeter — only after accepting greeter change risk; X11 recovery documented above.
3. Do **not** bind/unbind GPU as part of R0 activation.

### Post-login verification (from audit §5)

1. Root: confirm KWin environ contains `KWIN_DRM_DEVICES`, `KWIN_RENDER_NODES`, `KWIN_DISABLE_VULKAN`, Mesa `__EGL_VENDOR_LIBRARY_FILENAMES`, Intel `VK_DRIVER_FILES`.
2. `qdbus6 … supportInformation` → Atomic Mode Setting **GPU 0 only**; Intel OpenGL vendor/renderer; no GPU 1.
3. `wayland-info -i wp_drm_lease_device_v1` → only Intel card.
4. Root FD audit of `kwin_wayland` / `Xwayland` → no NVIDIA `card*` / `renderD*` / `/dev/nvidia*`.
5. Prefer no `libEGL_nvidia` in compositor maps when EGL filter is active.
6. Negative control with NVIDIA DRM present under HOST_OWNED: KWin still ignores it.

### After R0 proven

- Implement R1 broker that **overrides** EGL/VK lockdown for authorized NVIDIA apps (contract documented in plasma env comments).
- Do not start R2 exclusive handoff experiments until R0 verification passes on HOST_OWNED.

---

## Honesty statement

**R0 is implemented on disk and udev symlinks are live. R0 is not activated for the compositor/greeter session and is not proven under HOST_OWNED.** Next step: one controlled logout/login, then verification checklist above.
