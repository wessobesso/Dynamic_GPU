# Phase 4D Linux GPU boot verification

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:37  
**Mode:** read-only verification of the live boot  
**Host changes:** none  
**Bindings changed:** no  
**Services restarted:** no  
**Hardware reset:** no  
**VM started:** no  
**Reboot performed by this task:** no  

This report verifies Linux GPU mode after the operator rebooted into the default `Arch Linux` entry.

## Verdict

**GO. Linux GPU boot mode is verified.**

All eight required checks passed on this boot. NVIDIA and HDMI audio are owned by the host drivers. PRIME offload works. The internal panel and KDE are running. No VFIO IDs or VFIO ownership are active.

**NO-GO to start a VM.** This boot is Linux GPU mode, not VFIO mode.

**NO-GO to treat VFIO mode as verified.** The VFIO GRUB entry has not been boot-tested in this task.

## Boot identity

| Item | Observed |
| --- | --- |
| System boot | 2026-12-16 19:36 |
| Boot ID | `@BOOT_ID@` |
| Kernel | `7.3.4-arch1-2` |
| Command line | `BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` |
| `dynamicgpu.mode=vm` | absent |
| `vfio-pci.ids=` | absent |
| Default GRUB entry | `Arch Linux` loads `/vmlinuz-linux` and `/intel-ucode.img /initramfs-linux.img` |
| Default image SHA-256 | `59889532e47f81d4d8a04870536ebbb54e4690ff5def99af316933df800e9142` |
| Kernel SHA-256 | `be373165e6d54bfee8e95b6ba6ffd7e5726544fbb571893773d45c806ba18ef9` |
| Initrd unpack | kernel unpacked an initramfs and later freed 152028K |
| Switch-root | 19:36:16.907 |

The previous session was the 18:45 VFIO isolation boot. This boot started at 19:36 with a new boot ID, so it is a real reboot, not the restored Phase 3 session.

## Required checks

| # | Check | Result |
| --- | --- | --- |
| 1 | Intel GPU bound to `i915` | **PASS** |
| 2 | NVIDIA RTX 5060 bound to `nvidia` | **PASS** |
| 3 | NVIDIA audio bound to `snd_hda_intel` | **PASS** |
| 4 | `nvidia-smi` works | **PASS** |
| 5 | NVIDIA PRIME GLX and Vulkan offload work | **PASS** |
| 6 | Internal display and KDE functioning | **PASS** |
| 7 | No VFIO IDs or VFIO ownership remain active | **PASS** |
| 8 | Booted initramfs and command line match Linux GPU mode | **PASS** |

## 1. Intel GPU is bound to i915

```text
0000:00:02.0 VGA compatible controller [8086:7d67]
	Kernel driver in use: i915
	Kernel modules: i915, xe
```

Sysfs: driver `i915`, `driver_override=(null)`.

Journal:

```text
19:36:15  i915 0000:00:02.0: [drm] Found meteorlake (device ID 7d67)
19:36:16  [drm] Initialized i915 1.6.0 for 0000:00:02.0 on minor 1
19:36:16  i915 0000:00:02.0: [drm] fb0: i915drmfb frame buffer device
```

Intel DRM nodes:

```text
/dev/dri/by-path/pci-0000:00:02.0-card -> card1
/dev/dri/by-path/pci-0000:00:02.0-render -> renderD128
```

## 2. NVIDIA RTX 5060 is bound to nvidia

```text
0000:02:00.0 VGA compatible controller [10de:2d59]
	Kernel driver in use: nvidia
	Kernel modules: nouveau, nvidia_drm, nvidia
```

Sysfs: driver `nvidia`, `driver_override=(null)`.

Journal after switch-root:

```text
19:36:16.907  Switching root.
19:36:17      nvidia: loading out-of-tree module
19:36:17.737  nvidia 0000:02:00.0: enabling device
19:36:19      [drm] Initialized nvidia-drm 0.0.0 for 0000:02:00.0 on minor 0
```

NVIDIA DRM nodes:

```text
/dev/dri/by-path/pci-0000:02:00.0-card -> card0
/dev/dri/by-path/pci-0000:02:00.0-render -> renderD129
/dev/nvidiactl
/dev/nvidia0
```

`nouveau` did not bind. NVIDIA connectors exist:

```text
card0-DP-3 disconnected
card0-HDMI-A-1 disconnected
card0-eDP-2 disconnected
```

No external NVIDIA display is attached. Connector presence is enough for this check.

## 3. NVIDIA audio is bound to snd_hda_intel

```text
0000:02:00.1 Audio device [10de:22eb]
	Kernel driver in use: snd_hda_intel
	Kernel modules: snd_hda_intel
```

Sysfs: driver `snd_hda_intel`, `driver_override=(null)`.

Journal:

```text
19:36:18.978  snd_hda_intel 0000:02:00.1: enabling device
19:36:18.979  snd_hda_intel 0000:02:00.1: Handle vga_switcheroo audio client
```

IOMMU group 12 still contains only `0000:02:00.0` and `0000:02:00.1`.

The desktop default audio sink remains the Intel analog device `alsa_output.pci-0000_80_1f.3.analog-stereo`. That is independent of NVIDIA HDMI audio ownership.

## 4. nvidia-smi works

```text
NVIDIA-SMI 620.70.06              KMD Version: 620.70.06     CUDA UMD Version: 13.5
GPU  Name                 Persistence-M | Bus-Id          Disp.A
  0  NVIDIA GeForce RTX 5060 ...    Off | 00000000:02:00.0 Off
```

`nvidia-smi -q`:

```text
Product Name                                       : NVIDIA GeForce RTX 5060 Laptop GPU
VBIOS Version                                      : 98.06.2A.40.BC
GSP Firmware Version                               : 620.70.06
Bus Id                                             : 00000000:02:00.0
```

`/proc/driver/nvidia/version` reports NVIDIA UNIX Open Kernel Module 620.70.06.

KWin and Xwayland are using the NVIDIA device, which is expected on this hybrid host:

```text
805   /usr/lib/Xorg
920   /usr/bin/kwin_wayland
```

## 5. NVIDIA PRIME GLX and Vulkan offload work

Default GL remains Intel:

```text
OpenGL vendor string: Intel
OpenGL renderer string: Mesa Intel(R) Graphics (ARL)
```

PRIME GLX uses the RTX 5060:

```text
DISPLAY=:1 __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B
OpenGL vendor string: NVIDIA Corporation
OpenGL renderer string: NVIDIA GeForce RTX 5060 Laptop GPU/PCIe/SSE2
```

Default Vulkan enumerates Intel first, then NVIDIA. PRIME Vulkan enumerates the RTX 5060 as GPU0:

```text
GPU0:
	vendorID           = 0x10de
	deviceID           = 0x2d59
	deviceName         = NVIDIA GeForce RTX 5060 Laptop GPU
	driverName         = NVIDIA
	driverInfo         = 620.70.06
```

The NVIDIA Optimus layer still also listed the Intel GPU as GPU1. The required offload result is that the RTX 5060 is selected as the first Vulkan device, which it is.

## 6. Internal display and KDE are functioning

| Item | Observed |
| --- | --- |
| Session | Wayland, KDE, active |
| SDDM | running |
| KWin | `kwin_wayland` PID 920, wrapper PID 916 |
| plasmashell | PID 931 |
| Xwayland | `:1` |
| Internal panel | `card1-eDP-1` connected and enabled |
| KScreen | `eDP-1` enabled, connected, 2560x1600@240, scale 1.5 |
| `KWIN_DRM_DEVICES` | unset |
| `KWIN_RENDER_NODES` | unset |

The internal panel is on the Intel device. NVIDIA `eDP-2` is disconnected. KDE started after NVIDIA and audio bound to the host drivers.

## 7. No VFIO IDs or VFIO ownership remain active

Root modprobe paths contain no NVIDIA VFIO IDs:

```text
grep -R "10de:2d59|10de:22eb|vfio-pci ids" /etc/modprobe.d /usr/lib/modprobe.d
# no matches
```

The isolated source file `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` still exists. That path is not a kmod, udev, or `modconf` search path.

Live ownership:

| Device | Driver | Override |
| --- | --- | --- |
| `0000:00:02.0` | `i915` | unset |
| `0000:02:00.0` | `nvidia` | unset |
| `0000:02:00.1` | `snd_hda_intel` | unset |

No `vfio` modules are loaded. `/sys/bus/pci/drivers/vfio-pci` has no bound devices. The journal has no `vfio_pci: add [10de:2d59]` or `vfio_pci: add [10de:22eb]`.

`/dev/vfio/vfio` exists as a device node. That node is not VFIO ownership of either NVIDIA function.

DynamicGPU initrd units are absent on this boot, as required for Linux GPU mode:

```text
Unit dynamicgpu-vfio-ids.service could not be found.
Unit dynamicgpu-vfio-verify.service could not be found.
```

## 8. Booted initramfs and kernel command line match Linux GPU mode

Command line:

```text
BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet
```

This matches the default `Arch Linux` entry. It does not contain `dynamicgpu.mode=vm`.

Default image evidence:

- GRUB default entry loads `/initramfs-linux.img`
- `/boot/initramfs-linux.img` SHA-256 is `59889532e47f81d4d8a04870536ebbb54e4690ff5def99af316933df800e9142`
- that image contains `MODULES.conf` and no `vfio` or `dynamicgpu` files
- this boot loaded `i915` in initramfs and loaded `nvidia` / `snd_hda_intel` only after switch-root
- VFIO modules were not inserted
- DynamicGPU VFIO units did not run

Initrd journal:

```text
19:36:14.815  Starting Load Kernel Modules...
19:36:14.815  Starting Coldplug All udev Devices...
19:36:14.815  Finished Load Kernel Modules.
19:36:14.878  Finished Coldplug All udev Devices.
19:36:16.907  Switching root.
```

Linux GPU mode does not require VFIO ordering. The observed sequence is ordinary systemd initramfs coldplug, then host NVIDIA bind after switch-root.

## Remaining items

- VFIO / Windows VM mode has not been boot-verified.
- The VM must not start unless a later VFIO boot proves both `0000:02:00.0` and `0000:02:00.1` are on `vfio-pci`.
- NVIDIA external-display activation remains unobserved because no external monitor is attached.
- Keep `/boot/initramfs-linux-vfio-keep.img` until the first VFIO boot is verified.

## Next action

The next approved action is a reboot into `Arch Linux VFIO / Windows VM mode`, followed by VFIO boot verification. Do not start a VM on this Linux GPU boot.
