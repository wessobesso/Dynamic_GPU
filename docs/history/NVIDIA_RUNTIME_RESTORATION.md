# NVIDIA runtime restoration

> **Historical document (status updated 2026-12-20).** Its conclusions about live switching are outdated: switching without a reboot, guest GPU use and guest GPU performance have since been verified on this machine. See the [verification record](../VERIFICATION.md).

**Phase:** 3  
**Status:** investigation and test preparation only. No PCI bind, unbind, reset, driver load/unload, desktop restart, or configuration change has been performed.  
**Host:** Lenovo Legion 5 16IAX10, Intel Core Ultra 9 275HX + NVIDIA RTX 5060 Laptop GB206M, Arch Linux, KWin 6.8.3, NVIDIA open 620.70.06.

This document describes how Linux can take the NVIDIA GPU and its audio function back from early-boot VFIO isolation without restarting KDE, KWin, Xwayland, logging out, or rebooting.

The matching evidence report is `docs/history/reports/phase3/runtime-restoration-investigation.md`.

Source-code support is not the same as verified runtime behavior. Every restoration step below is prepared for a later approved test. None of it has been executed on this isolated boot.

## Current verified state

Early VFIO isolation succeeded on this boot.

| Item | Observed value |
| --- | --- |
| Session | Plasma Wayland, `kwin_wayland` PID 855, Xwayland PID 998 on `:1` |
| Intel | `0000:00:02.0` on `i915`, DRM `card0` / `renderD128`, `eDP-1` connected and enabled |
| GPU | `0000:02:00.0` `10de:2d59` on `vfio-pci`, currently idle in `D3cold` |
| Audio | `0000:02:00.1` `10de:22eb` on `vfio-pci`, currently idle in `D3cold` |
| IOMMU group | 12, both NVIDIA functions |
| NVIDIA DRM | absent |
| `/dev/nvidia*` | absent |
| `nvidia-smi` | cannot communicate with the NVIDIA driver |
| Vulkan / EGL / GLX | Intel only |
| KWin | DRM backend, atomic modesetting on GPU 0 only, renderer Mesa Intel ARL |
| Xwayland DRM fds | Intel `card0` and `renderD128` only |
| Wayland lease globals | one `wp_drm_lease_device_v1` |
| VFIO users | none; `/dev/vfio/12`, `vfio0`, and `vfio1` are unused |
| `KWIN_DRM_DEVICES` / `KWIN_RENDER_NODES` | no override files found |
| Leftover SDDM | rootful Xorg PID 730 still running on VT2, Intel modesetting only |

This boot never started GSP. udev loaded `nvidia` after switch-root, and NVRM refused the GPU because it was already bound to `vfio-pci`. The NVIDIA modules then unloaded.

## Restoration goal

Return both PCI functions to the Linux host drivers while the current Plasma session stays alive:

1. Unbind `vfio-pci` from audio and GPU.
2. Bind `0000:02:00.0` to `nvidia`.
3. Bind `0000:02:00.1` to `snd_hda_intel`.
4. Wait for NVIDIA DRM and `/dev/nvidia*` nodes.
5. Observe whether KWin hot-adds the GPU.
6. Verify PRIME Render Offload.
7. Verify NVIDIA connector creation, and external-display activation if a monitor is connected.
8. Confirm KWin and Xwayland still hold Intel as their primary device and remain running.

Default ownership after a successful restore is Linux. This is not a VM start and not a later release back to VFIO.

## Why a bare unbind is unsafe on this host

`vfio-pci` claimed both functions at initramfs load because of:

```text
options vfio-pci ids=10de:2d59,10de:22eb
```

Those IDs were added to the live `vfio-pci` dynamic ID table. The kernel logged:

```text
vfio_pci: add [10de:2d59[ffffffff:ffffffff]]
vfio_pci: add [10de:22eb[ffffffff:ffffffff]]
```

`/sys/module/vfio_pci/parameters/ids` is empty after boot because that parameter is init-only. The dynamic IDs remain for the lifetime of the loaded module.

Kernel PCI ABI:

- `driver_override` overrides both static and dynamic ID matching.
- Writing `driver_override` does not unbind the current driver and does not load the named driver.
- `remove_id` removes a dynamic ID and stops further autoprobe of that ID.

If VFIO is unbound while the dynamic IDs remain and `driver_override` is unset, `vfio-pci` can reclaim the device. `drivers_probe` or a udev reprobe is not a safe restore method on this boot.

Clearing `driver_override` to an empty string is also unsafe here. Empty override returns the device to standard matching, and `vfio-pci` still matches `10de:2d59` / `10de:22eb`.

The restore path must set a positive override before unbind:

```text
0000:02:00.0 -> nvidia
0000:02:00.1 -> snd_hda_intel
```

`remove_id` is an alternative reclaim guard. The first manual test should use `driver_override`, because it is per-device and does not change the boot isolation ID table.

## Power and bind order

Verified this boot:

```text
pci 0000:02:00.1: D0 power state depends on 0000:02:00.0
```

Audio has no `reset` node and no `reset_method`. The GPU advertises `flr bus`.

Required order:

1. Set overrides on both functions.
2. Unbind audio from `vfio-pci` first.
3. Unbind GPU from `vfio-pci` second.
4. Load the NVIDIA host stack.
5. Bind the GPU to `nvidia` first.
6. Wait until the GPU is on `nvidia` and preferably in `D0`.
7. Bind audio to `snd_hda_intel`.

Do not bind audio while the GPU is still on VFIO or unbound.

## Implicit VFIO reset versus an extra PCI reset

Linux `vfio_pci_core_enable()` and `vfio_pci_core_disable()` attempt a function reset when reset is supported. This investigation did not observe a `resetting` / `reset done` pair in the current kernel log, so the actual VFIO reset behavior on this GB206M GPU is unverified.

The first restoration test must not write `/sys/bus/pci/devices/0000:02:00.0/reset`. An extra FLR or bus reset is a separate experiment. Phase 2 already gated FLR, and bus reset remains unsafe because the GPU and audio share a bus and an IOMMU group.

If VFIO unbind itself resets the GPU, that reset is part of the driver release path. The first test should record whether a reset message appears. It should not add a second reset.

## GSP and Blackwell constraints

Verified on earlier host-owned boots:

- Open driver 620.70.06
- GPU firmware 620.70.06
- `/usr/lib/firmware/nvidia/620.70.06/gsp_ga10x.bin` is present
- `/usr/lib/firmware/nvidia/gb206` symlinks to `gb202`

Verified on this isolated boot:

- GSP never started
- No `NVRM: loading NVIDIA UNIX Open Kernel Module` success path occurred after the failed probes
- The GPU has not been used by a guest

The first restore is therefore a first GSP boot after VFIO isolation, not a post-guest handback.

Published Blackwell reports describe stale WPR2 after incomplete GSP shutdown, including guest cases where FLR did not recover the device. Those reports are not proof of this Legion GPU. They do mean:

- the first restore must watch for `unexpected WPR2 already up`, `RmInitAdapter failed`, and Xid 119/154
- a failed GSP init must leave the Intel desktop running
- the first test must not retry resets in a loop
- if GSP does not come back, recovery is rebind to `vfio-pci` if the device is still usable, otherwise reboot; a power cycle may be required if WPR2 stays latched

`NVreg_EnableGpuFirmware=18` remains unexplained. Do not use it as a restore control.

## Host driver load and DRM creation

Required modules, all present on disk and currently unloaded except `nvidia_wmi_ec_backlight`:

- `nvidia`
- `nvidia_modeset`
- `nvidia_drm` with default `modeset=1`
- `nvidia_uvm`

`nvidia-utils` already contains:

```text
softdep nvidia post: nvidia-uvm nvidia-drm
```

`/etc/modprobe.d/dynamicgpu-vfio.conf` currently contains:

```text
softdep nvidia pre: vfio-pci
softdep nvidia_drm pre: vfio-pci
softdep nvidia_modeset pre: vfio-pci
softdep nvidia_uvm pre: vfio-pci
softdep snd_hda_intel pre: vfio-pci
```

Those softdeps do not prevent a later host bind. They only change module load order. `vfio-pci` is already loaded.

`/usr/lib/udev/rules.d/60-nvidia.rules` runs `nvidia-modprobe -c0 -u` when `nvidia_drm` appears and `/dev/nvidia-uvm` is absent. The restore procedure should still run `nvidia-modprobe` if the device nodes do not appear.

NVIDIA DRM nodes must be identified by PCI path, not by `cardN`:

```text
/dev/dri/by-path/pci-0000:02:00.0-card
/dev/dri/by-path/pci-0000:02:00.0-render
```

Current numbering is Intel = `card0`. After restore, NVIDIA is expected to become a new card node. That expected number is not a verified result.

## KWin and Xwayland

### Source-code support

KWin 6.8.3 `DrmBackend::initialize()` opens every seat DRM GPU unless `KWIN_DRM_DEVICES` is set. `handleUdevEvent()` adds a later primary DRM node on the same seat and calls `updateOutputs()`. If `KWIN_DRM_DEVICES` is set, unmatched hotplug events are ignored.

KWin 6.8.3 `GpuManager` opens render nodes on udev `add` unless `KWIN_RENDER_NODES` is set.

KWin 6.8.3 stops Xwayland only when a removed render device is Xwayland’s linux-dmabuf main device. Adding a GPU does not take that stop path.

Installed `libkwin.so.6.8.3` contains `adding GPU %s`, `Removing GPU`, `KWIN_DRM_DEVICES`, `KWIN_RENDER_NODES`, and `wp_drm_lease_device_v1`.

NVIDIA README chapter 39 requires DRM KMS for accelerated Xwayland. `nvidia_drm.modeset` defaults to enabled on this host.

### Verified runtime behavior on this isolated boot

- KWin started with only Intel DRM.
- Support information reports one DRM GPU and Intel rendering.
- Xwayland holds only Intel DRM nodes.
- Only one DRM lease global is advertised.
- No NVIDIA client exists in KWin or Xwayland.

### Not yet verified

- KWin actually hot-adds the NVIDIA DRM device after a live bind
- KWin creates NVIDIA outputs after that add
- Xwayland binds a second `wp_drm_lease_device_v1` without crashing
- Xwayland GLX/EGL PRIME works after the late NVIDIA bind
- leftover SDDM Xorg, which has `AutoAddGPU` and `AutoBindGPU` enabled, leaves the NVIDIA DRM device alone

The first manual test is the runtime proof for those points.

## PRIME Render Offload

Verified now: PRIME cannot work. There is no NVIDIA driver, render node, or Vulkan ICD device.

Verified on earlier host-owned boots: PRIME worked while `nvidia` owned the GPU.

Expected after restore, untested:

```text
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B
__NV_PRIME_RENDER_OFFLOAD=1 __VK_LAYER_NV_optimus=NVIDIA_only vulkaninfo --summary
```

`prime-run` is not installed. Use the NVIDIA environment variables directly. Do not set session-wide offload.

Default GL must remain Intel. Offload is per application.

## External displays

Verified on earlier host-owned boots: NVIDIA connectors existed and were disconnected. Intel owns the internal panel.

Verified now: only Intel connectors exist. No NVIDIA DRM means no NVIDIA HDMI/DP sysfs nodes.

Source support says KWin will create outputs after a GPU add. Runtime activation of an NVIDIA-connected display is unverified. If no external monitor is connected during the first test, the test can still verify that NVIDIA connector nodes appear and remain disconnected. Actual scanout requires a connected display.

Do not change KWin output configuration as part of the first restore unless a connected NVIDIA display appears and the operator explicitly continues.

## Leftover SDDM Xorg

SDDM 0.21 still uses `DisplayServer=x11`. After Wayland login, Xorg PID 730 remains on VT2 with `-noreset`.

This boot, that Xorg added only Intel `/dev/dri/card0` and used modesetting. NVIDIA DRM did not exist.

Xorg defaults on this host:

```text
Automatically adding GPU devices
Automatically binding GPU devices
```

If NVIDIA DRM appears, leftover Xorg may open it. That would restore NVIDIA to Linux and also recreate an extra NVIDIA client. The first test must record whether this happens. It must not restart SDDM or Xorg.

This leftover Xorg is a later VFIO-release problem. It is not a reason to skip observing the first restore, provided the Intel desktop stays up and the test records the new client.

## Dependencies

| Dependency | Current state | Why restore needs it |
| --- | --- | --- |
| Root privileges | required for sysfs bind/unbind | unprivileged writes are denied |
| Both functions on `vfio-pci` | verified | restore starts from isolation |
| No VFIO users | verified | unbind must not race a VM or `/dev/vfio` client |
| `driver_override` writable | present, currently `(null)` | prevents VFIO reclaim |
| `nvidia*.ko` on disk | present | host bind target |
| `snd_hda_intel` already loaded for Intel HDA | verified, bound to `0000:80:1f.3` | audio bind target |
| `nvidia-drm.modeset=1` | driver default | DRM nodes and Xwayland acceleration |
| `nvidia-modprobe` | installed | `/dev/nvidia*` creation |
| GSP firmware 620.70.06 | present | first NVIDIA probe |
| Intel desktop alive | verified | restore must not depend on NVIDIA for the internal panel |
| `KWIN_DRM_DEVICES` unset | no override files found | otherwise KWin ignores NVIDIA hot-add |
| GRUB fallback image | present from Phase 2D | recovery if the machine becomes unusable |

## First manual restoration test

This sequence is prepared only. Do not run it until the operator explicitly approves the restoration test.

### Preflight

```text
# Session must stay up
echo "$XDG_SESSION_TYPE $WAYLAND_DISPLAY $DISPLAY"
pgrep -a kwin_wayland
pgrep -a Xwayland

# Bindings
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"

# Expected:
# i915
# vfio-pci
# vfio-pci

# Intel panel
cat /sys/class/drm/card0-eDP-1/status

# No NVIDIA DRM yet
ls /dev/dri/by-path
ls /dev/nvidia* 2>/dev/null || true

# No VFIO users
fuser -v /dev/vfio/12 /dev/vfio/devices/vfio0 /dev/vfio/devices/vfio1

# Overrides currently empty
cat /sys/bus/pci/devices/0000:02:00.0/driver_override
cat /sys/bus/pci/devices/0000:02:00.1/driver_override
```

Abort if either NVIDIA function is not on `vfio-pci`, if any VFIO node is open, if the Intel panel is not connected, or if KWin/Xwayland are not running.

### Restore commands

Run as root. Do not write any `reset` node.

```text
GPU=0000:02:00.0
AUD=0000:02:00.1

# 1. Prevent vfio-pci reclaim before unbind
echo nvidia > /sys/bus/pci/devices/$GPU/driver_override
echo snd_hda_intel > /sys/bus/pci/devices/$AUD/driver_override

# 2. Unbind audio first, then GPU
echo $AUD > /sys/bus/pci/drivers/vfio-pci/unbind
echo $GPU > /sys/bus/pci/drivers/vfio-pci/unbind

# 3. Load the host stack. nvidia_drm.modeset stays at the driver default.
modprobe nvidia
modprobe nvidia_modeset
modprobe nvidia_drm
modprobe nvidia_uvm
modprobe snd_hda_intel

# 4. Bind GPU first so audio can enter D0
echo $GPU > /sys/bus/pci/drivers/nvidia/bind

# 5. Wait for DRM, then create device nodes if udev did not
#    timeout and poll; do not restart the desktop
for i in $(seq 1 30); do
  [ -e /dev/dri/by-path/pci-0000:02:00.0-card ] && break
  sleep 1
done
nvidia-modprobe -c0 -u

# 6. Bind audio only after the GPU is on nvidia
echo $AUD > /sys/bus/pci/drivers/snd_hda_intel/bind
```

Leave `driver_override` set to the host driver names for the rest of the restored session. Do not clear them.

### Immediate verification

```text
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
# Expected: nvidia / snd_hda_intel / i915

ls -l /dev/dri/by-path/pci-0000:02:00.0-card /dev/dri/by-path/pci-0000:02:00.0-render
ls -l /dev/nvidiactl /dev/nvidia0 /dev/nvidia-modeset /dev/nvidia-uvm
nvidia-smi
cat /proc/driver/nvidia/version
cat /proc/driver/nvidia/gpus/0000:02:00.0/information

journalctl -b -k | grep -E 'vfio|nvidia|NVRM|GSP|WPR2|Xid|02:00|snd_hda_intel'

qdbus6 org.kde.KWin /KWin supportInformation | grep -E 'Atomic Mode Setting|OpenGL renderer'
wayland-info | grep wp_drm_lease_device_v1
ls -l /proc/$(pgrep -n Xwayland)/fd | grep dri
kscreen-doctor -o
ls /sys/class/drm/
cat /proc/asound/cards

# Default renderer must stay Intel
glxinfo -B | grep -E 'OpenGL renderer|Device'
eglinfo -B | grep -E 'renderer|Vendor'

# PRIME, per application
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __VK_LAYER_NV_optimus=NVIDIA_only vulkaninfo --summary | grep -E 'deviceName|vendorID|deviceID'

# Session still alive
pgrep -a kwin_wayland
pgrep -a Xwayland
cat /sys/class/drm/card0-eDP-1/status
```

Pass criteria for the first test:

1. Internal panel stays lit on Intel.
2. KWin and Xwayland PIDs are unchanged.
3. GPU is on `nvidia`.
4. Audio is on `snd_hda_intel`.
5. NVIDIA DRM card and render nodes exist.
6. `nvidia-smi` sees the RTX 5060 and reports GSP firmware.
7. No WPR2 / `RmInitAdapter` failure.
8. Record whether KWin now reports two DRM GPUs.
9. Record whether a second DRM lease global appears.
10. Record whether PRIME GLX/Vulkan offload uses the RTX 5060.
11. Record whether NVIDIA connectors appear.
12. Record whether leftover SDDM Xorg opens the new NVIDIA DRM node.
13. Default GL/Vulkan remain Intel.

Items 8–12 are observations. They are the unverified runtime questions. A restore that binds the drivers but fails hot-add is a partial result, not a silent success.

## Risks

| Risk | Why it matters | First-test handling |
| --- | --- | --- |
| VFIO reclaim | dynamic IDs remain after boot | set `driver_override` before unbind |
| Audio D0 dependency | audio cannot power on without the GPU | unbind audio first; bind GPU first |
| Implicit VFIO unbind reset | kernel VFIO disable path may reset the function | do not add a second sysfs reset; record kernel log |
| GSP / WPR2 failure | Blackwell init can fail after dirty firmware state | watch NVRM logs; do not retry resets |
| GSP never started this boot | first restore is a cold GSP boot after VFIO | still treat GSP failure as possible |
| KWin hot-add untested | source supports add; runtime unproven | observe support information and journal |
| Xwayland lease add untested | historical KWin lease races existed | watch Xwayland PID and lease globals |
| Leftover SDDM Xorg AutoAddGPU | Xorg may claim NVIDIA DRM | observe; do not restart SDDM |
| WirePlumber audio pickup | new HDMI audio node will appear | expected; do not kill WirePlumber |
| No external monitor connected | display activation cannot be proven | verify connector creation only |
| Card number change | Intel is currently `card0` | use PCI by-path names |
| Internal panel loss | restore must not disturb Intel KMS | abort and recover if `eDP-1` drops |
| Failed bind leaves devices unbound | Linux then has neither VFIO nor NVIDIA | rebind `vfio-pci` with override, or reboot |

## Recovery procedures

Keep the Intel session running. Do not restart KWin, Xwayland, SDDM, or log out unless the display stack itself has died.

### NVIDIA bind failed, devices unbound

```text
echo vfio-pci > /sys/bus/pci/devices/0000:02:00.0/driver_override
echo vfio-pci > /sys/bus/pci/devices/0000:02:00.1/driver_override
echo 0000:02:00.0 > /sys/bus/pci/drivers/vfio-pci/bind
echo 0000:02:00.1 > /sys/bus/pci/drivers/vfio-pci/bind
```

Then re-check that both functions are on `vfio-pci` and that the Intel desktop is still usable.

### NVIDIA bound, but GSP or DRM failed

Do not issue FLR or bus reset in the first recovery attempt. Collect:

```text
journalctl -b -k | grep -E 'NVRM|GSP|WPR2|Xid|nvidia|02:00'
nvidia-smi
ls /dev/dri/by-path
```

If the Intel desktop is still usable, stop and report. A later approved recovery may unbind NVIDIA only after confirming no NVIDIA clients remain. That later unbind is not part of this preparation phase.

### Internal panel lost or session unusable

Reboot. If the default VFIO image is bad, use the GRUB entry `Arch Linux pre-VFIO fallback`. That fallback is a full rollback to the pre-isolation NVIDIA boot, not a runtime restore.

### Power-cycle case

If NVRM reports stale WPR2 and the GPU will not initialize, a warm reboot may be insufficient on Blackwell. A full power cycle is the documented last resort from published reports. That has not been tested on this Legion.

## What this document does not authorize

- No unbind or bind in the investigation phase
- No PCI reset
- No driver load or unload
- No desktop restart
- No VM start
- No configuration change
- No automatic daemon

The first manual restoration test requires a separate explicit approval.

## Verdict for the first manual restoration test

**GO**, with the preflight, `driver_override` restore sequence, no extra PCI reset, and observation checklist in this document.

The isolated session is in the required starting state: Intel owns the desktop, both NVIDIA functions are unused VFIO devices, and KWin/Xwayland hold no NVIDIA DRM handles. Runtime hot-add, PRIME, leftover Xorg behavior, and GSP first-init after VFIO remain unproven until that test is run.
