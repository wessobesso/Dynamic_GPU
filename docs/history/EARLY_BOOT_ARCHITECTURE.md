# Early-boot GPU ownership architecture

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../VERIFICATION.md).

**Phase:** 2C  
**Status:** investigation only. No bootloader, initramfs, module, SDDM, KWin, or driver configuration has been applied.  
**Host:** Lenovo Legion 5 16IAX10, Intel Core Ultra 9 275HX + NVIDIA RTX 5060 Laptop (GB206M), Arch Linux, KDE Plasma 6.8.3 Wayland, NVIDIA open 620.70.06.

This document describes the early-boot ownership controller required for DynamicGPU to keep NVIDIA away from desktop processes until the Intel desktop is running, then restore full Linux NVIDIA functionality without restarting KDE, KWin, or Xwayland.

The matching evidence report is `docs/history/reports/phase2/early-boot-investigation.md`.

## Goal

After one installation reboot:

- DynamicGPU owns NVIDIA driver binding from early boot.
- SDDM, KWin, and Xwayland start on Intel.
- After the desktop is running, DynamicGPU binds NVIDIA to the host driver.
- Linux applications keep native NVIDIA rendering through PRIME Render Offload while Linux owns the GPU.
- NVIDIA-connected external displays remain usable while Linux owns the GPU.
- Intel composites the desktop. Intel does not become the permanent renderer for every Linux application.
- Later Windows requests transfer the GPU to VFIO only when it is idle.
- Later Windows release restores the NVIDIA driver without a desktop restart.
- Windows never receives a permanent assignment.
- DynamicGPU never silently kills processes, retries resets, or drops the internal Intel panel.
- If DynamicGPU fails, the Intel desktop still starts and a documented recovery path remains available.

## Why the current session cannot adopt this architecture

The running session already has NVIDIA clients:

- leftover SDDM Xorg PID 780
- `kwin_wayland` PID 930
- Xwayland PID 1086 holding `/dev/dri/card0`
- WirePlumber holding NVIDIA HDMI `controlC0`

NVIDIA DRM currently appears about 0.46 seconds before SDDM starts. The current boot therefore gives the greeter a live NVIDIA DRM device. Converting this session in place would require dropping those handles from already-running processes. That path was not available in earlier investigations. The allowed installation reboot is the first point at which the display stack can start cleanly.

## Exact boot sequence

```text
firmware / kernel
  Intel 0000:00:02.0 is boot_vga
  simpledrm provides the first framebuffer
  IOMMU is already active (DMAR platform opt-in)

initramfs (systemd hook)
  i915 binds Intel and takes fb0
  vfio, vfio_iommu_type1, vfio_pci load
  vfio-pci.ids claims 10de:2d59 and 10de:22eb
  nvidia.ko is absent, so GSP is not started

switch-root
  udev may request nvidia
  softdep loads vfio-pci first
  both NVIDIA functions remain on vfio-pci

dynamicgpu-early.service
  verify GPU and audio are on vfio-pci
  verify Intel DRM and the internal panel exist
  on failure, recover only while no desktop client exists
  never block the Intel desktop indefinitely

sddm.service
  Wayland greeter on Intel only

Plasma session
  KWin starts with Intel DRM only
  Xwayland starts with Intel render/KMS only

dynamicgpu.service
  wait until session KWin and Xwayland are running
  initial Linux grant:
    unbind vfio-pci from audio then GPU, or GPU then audio as power dependency requires
    bind nvidia and snd_hda_intel
    wait for GSP, DRM nodes, and udev seat tags
    wait for KWin to hot-add NVIDIA
  then wait for explicit ownership requests
```

Default ownership after the desktop is running is Linux. Early `vfio-pci` binding is host isolation. It is not a Windows assignment.

Card numbers are unstable. Current mapping is `card0` = NVIDIA and `card1` = Intel. Every later path must use PCI identity `0000:02:00.0` / `0000:02:00.1`, not `cardN`.

## Initramfs and early systemd split

The early-boot component belongs in **both** places, with different jobs.

| Location | Required job | Why this host needs it |
| --- | --- | --- |
| Initramfs | Passive isolation | `vfio-pci` is a module. Current initramfs contains `i915`, `xe`, and `nouveau`, and does not contain `nvidia.ko` or `vfio-pci`. NVIDIA currently binds after switch-root, then SDDM starts 0.46 s after `nvidia-drm` appears. An after-root service is too late to prevent that first bind. |
| Early systemd service | Verify, recover, record state | Initramfs can claim the devices. It cannot implement DynamicGPU policy, session wait, or operator recovery. |
| Long-running daemon | Linux grant and later transfers | Bind, unbind, idle checks, and refusal require a privileged process that survives login. |

An early systemd service alone is insufficient. Initramfs isolation alone is insufficient. Both are required.

Do not add `nvidia`, `nvidia_modeset`, `nvidia_uvm`, or `nvidia_drm` to initramfs for this architecture. Early NVIDIA loading would start GSP before the desktop and recreate the current claim race unless VFIO still won. This host currently late-loads NVIDIA after switch-root. Keep that, and keep `kms` so Intel early KMS, Plymouth, and the internal panel continue to work.

Do not rely on `vfio-pci.ids=` as a late kernel command-line option. Arch documentation states that NVIDIA modesetting can bind before late command-line IDs take effect. Put the IDs in modprobe configuration and embed that configuration in the initramfs through the existing `modconf` hook.

## Proposed startup configuration

These files are proposed for a later implementation phase. They were not created.

### Kernel command line

Keep the current command line unless a later test proves an extra IOMMU flag is required:

```text
root=UUID=@ROOT_UUID@ rw loglevel=3 quiet
```

IOMMU is already active without `intel_iommu=on`. Do not add `vfio-pci.ids=` on the command line as the isolation method.

### Initramfs

Proposed `/etc/mkinitcpio.conf` change:

```conf
MODULES=(vfio_pci vfio_iommu_type1 vfio)
HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)
```

Keep `kms` and `modconf`. Keep `i915` in the image. Do not blacklist `nvidia`.

This host currently has only `/boot/initramfs-linux.img`. Before any initramfs regeneration, generate a fallback image or an equivalent recovery boot entry. That recovery image is part of the architecture.

### Modprobe

Proposed `/etc/modprobe.d/dynamicgpu-vfio.conf`:

```conf
options vfio-pci ids=10de:2d59,10de:22eb
softdep nvidia pre: vfio-pci
softdep nvidia_drm pre: vfio-pci
softdep nvidia_modeset pre: vfio-pci
softdep snd_hda_intel pre: vfio-pci
```

`10de:2d59` is the RTX 5060 Laptop GPU. `10de:22eb` is its HDMI/audio function. Both sit in IOMMU group 12. Audio `D0` depends on the GPU function.

Keep the existing `nvidia-utils` blacklist of `nouveau`, `nova_core`, and `nova_drm`. Keep `nvidia-drm.modeset=1`. The current live value is `Y`.

`vfio-pci.ids` is a boot-isolation aid. Runtime switching must use per-device `driver_override` plus explicit bind. After a later unbind, a bare `drivers_probe` can let `vfio-pci` reclaim the same IDs. Linux restore therefore writes `nvidia` or `snd_hda_intel` through an explicit bind after clearing or setting the override.

### SDDM

Current SDDM 0.21 uses `DisplayServer=x11`. After Wayland login it leaves rootful Xorg on tty2. That leftover Xorg initializes `NVIDIA(G0)` and remains an NVIDIA client.

Proposed greeter policy:

```conf
[General]
DisplayServer=wayland
GreeterEnvironment=QT_WAYLAND_SHELL_INTEGRATION=layer-shell

[Wayland]
CompositorCommand=kwin_wayland --drm --no-lockscreen --no-global-shortcuts --locale1
```

Weston is not installed. `layer-shell-qt` 6.8.3 is installed. SDDM documents Wayland greeter support as experimental. `plasmalogin.service` is installed and disabled; it is an optional later alternative, not a current dependency.

If NVIDIA is already on `vfio-pci` when the greeter starts, greeter KWin sees only Intel. The greeter compositor exits at login.

Keeping the X11 greeter and adding `AutoAddGPU false` would still leave leftover Xorg. That does not satisfy this architecture.

### KWin and Xwayland

Leave `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset.

Intel-only values would keep KWin off a later NVIDIA DRM `add`. NVIDIA-connected displays would then require a KWin restart.

Expected session start while NVIDIA remains isolated:

- KWin opens Intel DRM only
- KWin selects Intel as primary because the internal panel is on Intel
- Xwayland uses Intel `renderD128` for glamor
- Xwayland receives a DRM lease device only for Intel

When the daemon later binds NVIDIA:

- udev emits DRM `add` for the NVIDIA card and render node
- KWin 6.8.3 `DrmBackend` adds the GPU
- `GpuManager` opens the NVIDIA render node
- KWin advertises a new `wp_drm_lease_device_v1` global
- Xwayland binds that global if it is running
- applications open `/dev/dri/renderD*` and `/dev/nvidia*`

Do not set session-wide `__NV_PRIME_RENDER_OFFLOAD=1`. PRIME remains a per-application choice.

## Proposed systemd units

These units are proposed. They were not installed.

### `dynamicgpu-early.service`

```ini
[Unit]
Description=DynamicGPU early NVIDIA isolation check
DefaultDependencies=no
After=systemd-udev-trigger.service systemd-modules-load.service local-fs.target
Before=display-manager.service sddm.service
Wants=systemd-udev-trigger.service
Conflicts=shutdown.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/bin/dynamicgpu boot isolate-check
TimeoutStartSec=20
# Isolation failure must still leave an Intel greeter possible.
SuccessExitStatus=0 2

[Install]
WantedBy=multi-user.target
```

`display-manager.service` is an alias of `sddm.service` on this host. The early unit must finish, or time out into recovery, before that greeter starts.

Do not use `systemd-udev-settle.service`. Wait for the specific PCI devices and Intel DRM node.

Exit status policy:

| Result | Meaning | Desktop |
| --- | --- | --- |
| 0 | GPU and audio isolated, Intel DRM present | Start SDDM |
| 2 | Isolation incomplete, Intel DRM present | Start SDDM, record degraded state, leave NVIDIA unused if possible |
| other / timeout | Unexpected failure | Still allow SDDM after the timeout path; never hang without a display |

### `dynamicgpu.service`

```ini
[Unit]
Description=DynamicGPU ownership daemon
After=dynamicgpu-early.service systemd-logind.service
Wants=dynamicgpu-early.service

[Service]
Type=notify
ExecStart=/usr/bin/dynamicgpu daemon
Restart=on-failure
RestartSec=2
WatchdogSec=30

[Install]
WantedBy=multi-user.target
```

The daemon is a system service because bind and unbind require privileges. It must not restart SDDM, KWin, Xwayland, or the user session.

The initial Linux grant happens only after session KWin and Xwayland are running. A greeter-time grant would let session KWin open NVIDIA at startup and recreate the current ownership problem.

### Drop-in for SDDM

```ini
[Unit]
After=dynamicgpu-early.service
Wants=dynamicgpu-early.service
```

SDDM currently starts after `systemd-user-sessions.service`, `getty@tty1.service`, `plymouth-quit.service`, and `systemd-logind.service`. Plymouth is installed and ran on this boot. Isolation must leave Intel KMS intact so Plymouth and the greeter still have the internal panel.

## Service dependency graph

```text
initramfs vfio-pci claim
        │
        ▼
dynamicgpu-early.service
        │
        ▼
sddm.service / display-manager.service
        │
        ▼
Plasma KWin + Xwayland on Intel
        │
        ▼
dynamicgpu.service initial Linux grant
        │
        ▼
wait for explicit Windows or Linux requests
```

## Runtime ownership sequences

### Initial Linux grant after desktop start

1. Confirm the internal panel is still on Intel.
2. Confirm session KWin and Xwayland are running and hold no NVIDIA DRM nodes.
3. Unbind `vfio-pci` from `0000:02:00.1` and `0000:02:00.0`.
4. Clear or set `driver_override` so the host drivers can bind.
5. Bind `nvidia` to the GPU and `snd_hda_intel` to the audio function.
6. Wait for GSP readiness, NVIDIA DRM nodes, and udev seat tags.
7. Wait for KWin to add the GPU.
8. If validation is enabled, confirm PRIME works for a test client.
9. If an NVIDIA connector is connected, confirm KWin created the output.
10. Enter `HOST_OWNED` and wait.

No reset is used on this first grant if NVIDIA never probed the device during boot.

### Grant GPU to VFIO

1. Require an explicit request.
2. Refuse if any application still uses NVIDIA. Report the clients. Do not kill them.
3. Refuse if an NVIDIA-connected display is in use, unless the user has accepted that the external display will leave Linux.
4. Wait until KWin, Xwayland, and audio clients have dropped NVIDIA handles.
5. Unbind NVIDIA audio and GPU.
6. Set `driver_override=vfio-pci` and bind both functions.
7. Start the VM only after both functions are bound.

KWin 6.8.3 stops Xwayland only if the removed render device is Xwayland’s linux-dmabuf main device. On this laptop that main device should remain Intel. NVIDIA removal must leave that path unused. This is source-backed and untested.

### Restore NVIDIA after Windows release

1. Require an explicit request or a completed guest release.
2. Confirm the VM no longer owns the device.
3. If the GPU is idle and a reset is required, perform one documented reset. Do not retry. Do not fall back to bus reset.
4. Bind `nvidia` and `snd_hda_intel`.
5. Wait for GSP readiness. `nvidia-smi` success alone is not GSP proof; use the GSP firmware field and kernel logs.
6. Wait for KWin to hot-add NVIDIA again.
7. If GSP or PCI access fails, leave the GPU isolated, keep the Intel desktop running, and report that a power cycle may be required.

## Audio ownership

The audio function must follow the same ownership transitions as the GPU.

Verified:

- `0000:02:00.0` and `0000:02:00.1` are the only members of IOMMU group 12.
- Audio has no sysfs `reset` node.
- Audio `D0` depends on `0000:02:00.0`.
- Current host driver is `snd_hda_intel`.
- WirePlumber currently holds `/dev/snd/controlC0`.

Implications:

- Boot isolation must claim audio as well as the GPU. Otherwise `snd_hda_intel` can bind after switch-root and later block VFIO.
- Linux grant must restore HDMI audio with the GPU.
- VFIO transfer must move both functions. A GPU-only transfer leaves the IOMMU group incomplete.
- WirePlumber release is a later runtime blocker. The daemon must refuse a busy audio transfer. It must not kill WirePlumber.

## PRIME compatibility

PRIME Render Offload requires the NVIDIA host driver. It does not require KWin to composite on NVIDIA.

Verified today, with NVIDIA host-bound:

- default Xwayland GLX uses Intel
- `DISPLAY=:1 __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B` uses the RTX 5060
- default Wayland EGL uses Mesa/Intel
- Vulkan sees both Intel and NVIDIA
- NVIDIA Xwayland acceleration requires DRM KMS; current `nvidia-drm.modeset` is `Y`

After boot isolation and before the Linux grant, host PRIME cannot run. After the grant, PRIME can run only if `nvidia`, `nvidia_drm` with modeset, and the NVIDIA render node return.

Xwayland NVIDIA GLX currently works while Xwayland also holds NVIDIA `card0` for DRM leasing. Whether Xwayland GLX still works when Xwayland never held that card is expected, because GLX talks to the NVIDIA userspace driver, and is untested.

## External displays

The internal panel is Intel `eDP-1`. NVIDIA exposes `eDP-2`, `DP-3`, and `HDMI-A-1`, currently disconnected.

When Linux owns the GPU, KWin must open NVIDIA KMS to drive those outputs. Intel-only `KWIN_DRM_DEVICES` would prevent that after a later hot-add.

KWin 6.8.3 composites every output with the primary render device. On this laptop that primary device is Intel while the internal panel remains connected. NVIDIA outputs would be scanned out by the NVIDIA GPU after a copy from Intel. That preserves display function. It is less efficient than compositing on the GPU that owns the external panel.

If an NVIDIA display is connected at transfer time, that display will disappear from Linux. The daemon must say so before the transfer. The internal panel must remain on Intel.

MUX / Advanced Optimus routing is still unknown. If firmware later connects the internal panel to NVIDIA, Intel-primary assumptions change.

During greeter and the brief isolated window after login, NVIDIA outputs are unavailable. They become candidates only after the Linux grant and KWin hot-add.

## GSP and Blackwell reset constraints

Verified on this host:

- Driver is NVIDIA UNIX Open Kernel Module 620.70.06.
- `nvidia-smi -q` reports GSP Firmware Version 620.70.06.
- `/proc/driver/nvidia/gpus/0000:02:00.0/information` reports GPU Firmware 620.70.06.
- Versioned firmware files exist at `/usr/lib/firmware/nvidia/620.70.06/gsp_ga10x.bin`.
- `/usr/lib/firmware/nvidia/gb206` is a symlink to `gb202`, which currently contains 570.144 firmware used by the in-tree path.
- GPU advertises reset methods `flr` and `bus`. Bus reset remains non-executable.
- Audio has no reset node.
- Phase 2 has executed no FLR.

Constraints:

- Blackwell initialization depends on GSP. A successful first boot of the NVIDIA driver today does not prove re-init after VFIO.
- Published Blackwell reports show WPR2 remaining up after incomplete GSP shutdown. Those reports include desktop and other laptop parts. They are not proof of this GB206M Legion behavior.
- FLR advertisement is not proof that FLR clears this laptop GPU.
- Initial isolation before any NVIDIA probe avoids a first-boot GSP cycle. Later restore after VFIO is a different and unverified path.
- DynamicGPU must not retry resets. One failed restore leaves the Intel desktop running and the GPU unavailable until a documented recovery or power cycle.

`NVreg_EnableGpuFirmware` currently reads `18`. Do not invent semantics for that value. The local README documents `0` as disable and `1` as explicit enable, and states GSP is used by default.

## Recovery design

### If isolation fails before SDDM

1. Keep Intel DRM and the internal panel as the display path.
2. If NVIDIA or audio was claimed after switch-root and no userspace client exists, unbind that host driver and bind `vfio-pci` once.
3. If that recover bind fails, start SDDM anyway on Intel and mark the GPU degraded.
4. Do not reset the GPU during this recovery.
5. Do not kill Plymouth, SDDM, or any later desktop process.

### If the daemon crashes after boot

1. Leave PCI binding in the last successful state.
2. Leave the Intel desktop running.
3. systemd restarts the daemon.
4. On restart, rediscover actual drivers from sysfs. Do not assume the previous requested state.
5. Do not auto-transfer to Windows.
6. If the GPU is stranded on `vfio-pci`, Linux NVIDIA remains unavailable until the daemon or an operator performs a Linux grant.

### If Linux grant or later restore fails

1. Stop. Do not retry the reset.
2. Keep KWin, Xwayland, and the internal panel running.
3. Prefer leaving the GPU on `vfio-pci` over leaving it half-bound.
4. Report whether PCI config space is readable and whether GSP came up.
5. If the device is inaccessible, report that a complete power cycle may be required. Do not reboot automatically.

### Operator recovery

The host currently has no fallback initramfs. Implementation must add one before changing the default image.

Documented operator paths:

- GRUB edit of the default entry
- boot the fallback initramfs
- mask `dynamicgpu-early.service` and `dynamicgpu.service`
- `systemctl isolate rescue.target` or emergency shell if the graphical target fails
- reverse the proposed modprobe, initramfs, and SDDM files, then regenerate initramfs

Masking the DynamicGPU units must return the machine to a normal Intel+NVIDIA boot after the isolation files are removed. Until those files are removed, masking the daemon leaves NVIDIA isolated and Linux without NVIDIA rendering. That is recoverable, and it is not a silent desktop restart.

## Verification procedures

These procedures are for a later approved test. They were not run.

### After isolation-only boot

1. Internal panel remains lit on Intel `eDP-1`.
2. `0000:00:02.0` remains on `i915`.
3. `0000:02:00.0` and `0000:02:00.1` are on `vfio-pci`.
4. No NVIDIA DRM card or render node exists.
5. SDDM is a Wayland greeter. No leftover rootful Xorg exists after login.
6. Session KWin and Xwayland hold only Intel DRM nodes.
7. `nvidia-smi` reports no GPU, or the daemon has not yet granted Linux.

### After initial Linux grant

1. KWin PID and Xwayland PID are unchanged.
2. NVIDIA DRM nodes exist and are identified by PCI path, not by remembered `cardN`.
3. KWin has added the NVIDIA GPU.
4. PRIME GLX offload reports the RTX 5060.
5. Wayland EGL default remains Intel unless an application requests offload.
6. If an external NVIDIA display is connected, KWin lists that output and the panel is usable.
7. Internal panel remains on Intel.

### After a later VFIO transfer

1. Transfer was refused if any NVIDIA client remained.
2. KWin and Xwayland PIDs are unchanged.
3. Internal panel remains usable.
4. Both IOMMU group 12 functions are on `vfio-pci`.
5. Host PRIME is unavailable, as expected.

### After restore

1. One reset at most was attempted, and only if required.
2. NVIDIA and audio host drivers are bound.
3. GSP firmware version is present.
4. KWin hot-added NVIDIA again without restarting.
5. PRIME works again.

## Limitations

- Hot-add and hot-remove of this NVIDIA GPU have not been tested on this host.
- KWin 6.8.3 source supports GPU add and GPU remove without quitting. Live unbind order versus open file descriptors is unverified.
- Xwayland lease teardown on `global_remove` is upstream behavior. Current 24.1.15 was not tested through a live GPU add or remove.
- SDDM Wayland greeter support is experimental.
- Applications with live NVIDIA contexts block transfer. DynamicGPU must refuse.
- WirePlumber currently holds NVIDIA HDMI audio.
- Blackwell GSP re-init after VFIO is unverified on this GB206M laptop.
- No fallback initramfs currently exists.
- Early isolation means Linux does not own NVIDIA until the daemon rebinds it.
- Community VFIO guides still restart Xwayland or KWin. Those guides do not satisfy this architecture.

## Implementation gate

Do not implement ownership automation until a later approved test proves, on this host:

1. After isolation boot, KWin and Xwayland start with Intel only.
2. Binding `nvidia` after the desktop starts causes KWin to add the GPU while KWin and Xwayland stay running.
3. PRIME Render Offload works after that hot-add.
4. A connected NVIDIA output appears in the running session.
5. Returning the GPU to VFIO drops KWin and Xwayland NVIDIA handles without restarting either process.
6. The internal panel remains lit throughout.
7. Recovery still reaches an Intel greeter if the daemon or isolation check fails.
