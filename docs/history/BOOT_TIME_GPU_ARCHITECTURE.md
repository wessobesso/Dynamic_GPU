# Boot-time GPU architecture

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../VERIFICATION.md).

**Phase:** 2B  
**Status:** investigation only. No boot, SDDM, KWin, or driver configuration has been applied.  
**Host:** Intel Core Ultra 9 275HX + NVIDIA RTX 5060 Laptop (GB206M), Arch Linux, KDE Plasma 6.8.3 Wayland, NVIDIA open 620.70.06.

This document describes the boot-time architecture required for DynamicGPU to keep Linux GPU functionality while allowing later VFIO transfers without restarting KDE, KWin, or Xwayland.

The matching evidence report is `docs/history/reports/phase2/boot-architecture-investigation.md`.

## Goal

After one installation reboot:

- Linux applications can use native NVIDIA rendering through PRIME Render Offload whenever Linux owns the GPU.
- NVIDIA-connected external displays remain usable by Linux while Linux owns the GPU.
- Intel is the desktop compositor GPU. It is not the permanent renderer for every Linux application.
- Later GPU transfers leave KDE, KWin, and Xwayland running.
- A lightweight systemd daemon manages ownership.
- Windows never receives a permanent assignment of the GPU.
- DynamicGPU never silently kills processes, restarts the desktop, or drops the internal Intel panel.

## Architecture

The running session cannot be converted in place. KWin, Xwayland, and leftover SDDM Xorg already hold NVIDIA. The first installation reboot is the point at which the display stack starts cleanly.

```text
boot
  └─ vfio-pci claims 0000:02:00.0 and 0000:02:00.1
       └─ SDDM Wayland greeter starts on Intel only
            └─ Plasma KWin starts on Intel only
                 └─ Xwayland starts with Intel DRM only
                      └─ dynamicgpu daemon
                           ├─ host grant: unbind vfio-pci, bind nvidia, wait for DRM add
                           │    KWin hot-adds NVIDIA, Xwayland binds the new lease device
                           │    applications open NVIDIA render nodes and use PRIME
                           └─ VFIO grant: require NVIDIA clients idle, wait for KWin/Xwayland drop
                                unbind nvidia, bind vfio-pci, start VM
```

Default ownership after login should be Linux, once the daemon has rebound the NVIDIA driver. Early `vfio-pci` binding is host isolation. It is not a Windows assignment.

## Why Intel-only KWin environment variables are the wrong boot policy

`KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` are read when KWin starts.

- If either list omits NVIDIA, KWin ignores a later NVIDIA DRM `add`.
- NVIDIA-connected displays then cannot appear until KWin restarts.
- That violates the requirement that Linux can use NVIDIA outputs while it owns the GPU.

Leave both variables unset. Make NVIDIA DRM absent at compositor start by binding `vfio-pci` first. When the daemon later binds `nvidia`, KWin can hot-add the GPU.

Card numbers are unstable across boot and rebind. Current mapping is `card0` = NVIDIA and `card1` = Intel. Any future path must use PCI identity, not `cardN`.

## Proposed startup configuration

These are proposed files for a later implementation phase. They were not created.

### Kernel and initramfs

IOMMU is already active on this host without an explicit cmdline flag. Keep that.

`nvidia.ko` is not in the current initramfs. `i915` is. `vfio-pci` is available as a module and is not loaded.

Proposed:

- `/etc/mkinitcpio.conf` `MODULES` includes `vfio_pci vfio_iommu_type1 vfio`
- keep the existing `kms` and `modconf` hooks
- regenerate initramfs
- keep `nvidia-drm.modeset=1` (driver default on this host is already enabled)

Do not blacklist `nvidia`. The daemon must be able to bind it after boot.

Do not rely on `vfio-pci.ids=` only as a late kernel argument. Arch documentation states that NVIDIA modesetting can bind before late cmdline IDs take effect. Put the IDs in modprobe configuration and load `vfio-pci` before `nvidia`.

Proposed `/etc/modprobe.d/dynamicgpu-vfio.conf`:

```conf
options vfio-pci ids=10de:2d59,10de:22eb
softdep nvidia pre: vfio-pci
softdep nvidia_drm pre: vfio-pci
softdep nvidia_modeset pre: vfio-pci
softdep snd_hda_intel pre: vfio-pci
```

`10de:2d59` is the RTX 5060 Laptop GPU. `10de:22eb` is its HDMI/audio function. Both sit in IOMMU group 12 and must move together.

### SDDM

Current SDDM 0.21 uses `DisplayServer=x11`. After a Wayland login it leaves rootful Xorg running on tty2. That leftover Xorg initializes `NVIDIA(G0)` and remains an NVIDIA client.

Proposed greeter policy:

- switch SDDM to a Wayland greeter
- use KWin, because Weston is not installed
- `layer-shell-qt` 6.8.3 is installed

Proposed `/etc/sddm.conf.d/10-dynamicgpu-wayland.conf`:

```conf
[General]
DisplayServer=wayland
GreeterEnvironment=QT_WAYLAND_SHELL_INTEGRATION=layer-shell

[Wayland]
CompositorCommand=kwin_wayland --drm --no-lockscreen --no-global-shortcuts --locale1
```

If NVIDIA is already on `vfio-pci` when the greeter starts, the greeter KWin sees only Intel. The greeter compositor exits at login, so it does not remain as a session client.

Keeping the X11 greeter and adding `AutoAddGPU false` would still leave a leftover Xorg process. That does not satisfy the boot architecture.

### KWin and Xwayland

No KWin wrapper is required if NVIDIA DRM is absent at session start and `KWIN_DRM_DEVICES` remains unset.

Expected session start:

- KWin opens Intel DRM only
- KWin selects Intel as primary because the internal panel is on Intel
- Xwayland uses Intel `renderD128` for glamor
- Xwayland receives a DRM lease device only for Intel

When the daemon later binds NVIDIA:

- udev emits DRM `add` for the NVIDIA card and render node
- KWin 6.8.3 `DrmBackend` adds the GPU and its outputs
- `GpuManager` opens the NVIDIA render node
- KWin advertises a new `wp_drm_lease_device_v1` global
- Xwayland binds that global if it is running
- applications can open `/dev/dri/renderD*` and `/dev/nvidia*`

Do not set session-wide `__NV_PRIME_RENDER_OFFLOAD=1`. That would push ordinary applications onto NVIDIA and make later idle-GPU transfer harder. PRIME remains a per-application choice.

### systemd services

Proposed units, not installed:

| Unit | Role |
| --- | --- |
| `dynamicgpu-isolate.service` | Early boot: confirm `0000:02:00.0` and `0000:02:00.1` are on `vfio-pci` before the display manager. Recover to a safe Intel desktop if isolation fails. |
| `dynamicgpu.service` | Privileged background daemon. Owns bind/unbind, reset policy, and transfer refusal. Starts at boot and remains running. |
| `sddm.service` | Unchanged unit. Starts after isolation. |
| user Plasma session | Starts normally. Daemon talks to the session; it does not replace KWin. |

The daemon must start before `display-manager.service` for isolation, and must remain available after login for host/VFIO grants.

## Runtime ownership sequence

### Grant GPU to Linux

1. Confirm the internal panel is still on Intel.
2. Unbind `vfio-pci` from GPU and audio.
3. Bind `nvidia` and `snd_hda_intel`.
4. Wait for NVIDIA DRM nodes, udev seat tags, and GSP readiness.
5. Wait for KWin to add the GPU.
6. Confirm PRIME works for a test client if validation is enabled.
7. If an NVIDIA connector is connected, confirm KWin created the output.

### Grant GPU to VFIO

1. Refuse the transfer if any application still uses NVIDIA. Report the clients. Do not kill them.
2. Ask the user to close those applications.
3. Wait until KWin and Xwayland have dropped NVIDIA handles.
4. Unbind NVIDIA audio and GPU.
5. Bind both functions to `vfio-pci`.
6. Start the VM only after both functions are bound.

KWin 6.8.3 stops Xwayland only if the removed render device is Xwayland’s linux-dmabuf main device. On this laptop that main device should remain Intel. NVIDIA removal must not take that path. This is source-backed and untested.

## PRIME compatibility

PRIME Render Offload requires the NVIDIA host driver. It does not require KWin to composite on NVIDIA.

Verified today, with NVIDIA host-bound:

- default Xwayland GLX uses Intel
- `DISPLAY=:1 __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B` uses the RTX 5060
- default Wayland EGL uses Mesa/Intel
- Vulkan sees both Intel and NVIDIA

After VFIO bind, host PRIME cannot continue. After handback, PRIME can continue only if `nvidia`, `nvidia_drm` with modeset, and the NVIDIA render node return.

Xwayland NVIDIA GLX currently works while Xwayland also holds NVIDIA `card0` for DRM leasing. Whether Xwayland GLX still works when Xwayland never held that card is expected, because GLX talks to the NVIDIA userspace driver, and is untested.

## External displays

The internal panel is Intel `eDP-1`. NVIDIA exposes `eDP-2`, `DP-3`, and `HDMI-A-1`, currently disconnected.

When Linux owns the GPU, KWin must open NVIDIA KMS to drive those outputs. Intel-only `KWIN_DRM_DEVICES` would prevent that after a later hot-add.

KWin 6.8.3 composites every output with the primary render device. On this laptop that primary device is Intel while the internal panel remains connected. NVIDIA outputs would be scanned out by the NVIDIA GPU after a copy from Intel. That preserves display function. It is less efficient than compositing on the GPU that owns the external panel.

If an NVIDIA display is connected at transfer time, that display will disappear from Linux. The daemon must say so before the transfer. The internal panel must remain on Intel.

MUX / Advanced Optimus routing is still unknown. If firmware later connects the internal panel to NVIDIA, Intel-primary assumptions change.

## Limitations

- Hot-add and hot-remove of this NVIDIA GPU have not been tested on this host.
- KWin 6.8.3 source supports GPU add and secondary GPU remove without quitting. Fake udev `remove` remains unofficial. Real driver unbind/rebind is the intended signal, and the order versus open file descriptors is unverified.
- Community VFIO guides still restart Xwayland or KWin. Those guides do not satisfy this architecture.
- Applications with live NVIDIA contexts block transfer. DynamicGPU must refuse, not kill.
- WirePlumber currently holds NVIDIA HDMI `controlC0`. Audio handoff is a separate remaining blocker.
- Blackwell GSP re-init after VFIO handback is unverified.
- Early `vfio-pci` isolation means Linux does not own NVIDIA until the daemon rebinds it. If the daemon fails, the GPU stays unavailable to Linux until recovery.
- SDDM Wayland greeter support is documented as experimental.

## Implementation gate

Do not implement bind/unbind automation until a later approved test proves, on this host:

1. After isolation boot, KWin and Xwayland start with Intel only.
2. Binding `nvidia` causes KWin to add the GPU and Xwayland to remain running.
3. PRIME Render Offload works after that hot-add.
4. A connected NVIDIA output appears in the running session.
5. Returning the GPU to VFIO drops KWin and Xwayland NVIDIA handles without restarting either process.
6. The internal panel remains lit throughout.
