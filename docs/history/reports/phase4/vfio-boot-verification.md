# Phase 4 VFIO boot verification

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:41  
**Mode:** read-only audit of the live VFIO boot  
**Host changes:** none  
**Files or settings modified:** no  
**PCI bind, unbind, reset, or remove:** no  
**Services or desktop restarted:** no  
**VM started or configured:** no  
**Reboot performed by this task:** no  

This audit verifies the live boot after the operator selected `Arch Linux VFIO / Windows VM mode`.

## Verdict

**GO. VFIO boot mode is verified.**

All ten required checks passed. Both NVIDIA functions are on `vfio-pci`. Intel remains on `i915`. The initramfs verification unit succeeded, and switch-root occurred only after that success.

**NO-GO to start a VM from this audit.** This task did not start or configure a guest. A later hypervisor phase is still required.

## Boot identity

| Item | Observed |
| --- | --- |
| System boot | 2026-12-16 19:39 |
| Boot ID | `@BOOT_ID@` |
| Kernel | `7.3.4-arch1-2` |
| Command line | `BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm` |
| VFIO image | `/boot/initramfs-linux-vfio.img` |
| VFIO image SHA-256 | `8d4ab9d2fff002ab1a81c3f06a1a1160a82b62c7e563730015959e1fdc5aa1d7` |
| Kernel SHA-256 | `be373165e6d54bfee8e95b6ba6ffd7e5726544fbb571893773d45c806ba18ef9` |
| Switch-root | 19:39:38.634981 |

## Check results

| # | Check | Result |
| --- | --- | --- |
| 1 | Kernel command line contains `dynamicgpu.mode=vm` | **PASS** |
| 2 | NVIDIA GPU `0000:02:00.0` bound to `vfio-pci` | **PASS** |
| 3 | NVIDIA audio `0000:02:00.1` bound to `vfio-pci` | **PASS** |
| 4 | Intel iGPU `0000:00:02.0` remains bound to `i915` | **PASS** |
| 5 | IOMMU group 12 contains exactly the two NVIDIA functions | **PASS** |
| 6 | Initramfs VFIO verification service completed successfully | **PASS** |
| 7 | udev coldplug ordering and settle completed without errors | **PASS** |
| 8 | KDE, KWin, and internal `eDP-1` working on Intel | **PASS** |
| 9 | Neither NVIDIA function captured by `nvidia` or `snd_hda_intel` | **PASS** |
| 10 | Relevant boot errors or failed services | **PASS** |

## 1. Kernel command line contains `dynamicgpu.mode=vm`

**PASS**

```text
BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm
```

Kernel log repeats the same command line. `dynamicgpu.mode=vm` is present. No `vfio-pci.ids=` token is present.

## 2. NVIDIA GPU `0000:02:00.0` is bound to `vfio-pci`

**PASS**

```text
02:00.0 VGA compatible controller [10de:2d59]
	Kernel driver in use: vfio-pci
	Kernel modules: nouveau, nvidia_drm, nvidia
```

Sysfs driver is `vfio-pci`. `driver_override` is unset. `/sys/bus/pci/drivers/vfio-pci` lists `0000:02:00.0`.

Journal:

```text
19:39:35.841777  vfio_pci: add [10de:2d59[ffffffff:ffffffff]]
19:39:35         vfio-pci 0000:02:00.0: vgaarb: VGA decodes changed
```

NVIDIA DRM and `/dev/nvidia*` nodes are absent:

```text
/dev/nvidiactl: No such file or directory
/dev/nvidia0: No such file or directory
/dev/dri/by-path/pci-0000:02:00.0-card: No such file or directory
```

`nvidia-smi` cannot communicate with an NVIDIA driver.

## 3. NVIDIA audio `0000:02:00.1` is bound to `vfio-pci`

**PASS**

```text
02:00.1 Audio device [10de:22eb]
	Kernel driver in use: vfio-pci
	Kernel modules: snd_hda_intel
```

Sysfs driver is `vfio-pci`. `/sys/bus/pci/drivers/vfio-pci` lists `0000:02:00.1`.

Journal:

```text
19:39:35.866752  vfio_pci: add [10de:22eb[ffffffff:ffffffff]]
```

`snd_hda_intel` is loaded, but it is bound to the Intel audio controller `0000:80:1f.3`, not to `0000:02:00.1`.

## 4. Intel iGPU `0000:00:02.0` remains bound to `i915`

**PASS**

```text
00:02.0 VGA compatible controller [8086:7d67]
	Kernel driver in use: i915
	Kernel modules: i915, xe
```

Sysfs driver is `i915`. Intel DRM nodes exist:

```text
/dev/dri/by-path/pci-0000:00:02.0-card -> card0
/dev/dri/by-path/pci-0000:00:02.0-render -> renderD128
```

Journal:

```text
19:39:36  i915 0000:00:02.0: [drm] Found meteorlake (device ID 7d67)
19:39:38  i915 0000:00:02.0: [drm] fb0: i915drmfb frame buffer device
```

## 5. IOMMU group 12 contains exactly the two NVIDIA functions

**PASS**

```text
/sys/kernel/iommu_groups/12/devices:
0000:02:00.0
0000:02:00.1
```

Both NVIDIA functions report IOMMU group 12. Intel `0000:00:02.0` is in group 0. Group 12 has exactly two members.

`/dev/vfio/12` exists, which matches the isolated group.

## 6. Initramfs VFIO verification service completed successfully

**PASS**

Installed unit name in the booted VFIO image:

```text
etc/systemd/system/dynamicgpu-vfio-verify.service
```

Companion preflight unit:

```text
etc/systemd/system/dynamicgpu-vfio-ids.service
```

The verify unit file in the image is:

```ini
[Unit]
Description=DynamicGPU VFIO bind verification
DefaultDependencies=no
Requires=systemd-modules-load.service systemd-udev-trigger.service
After=systemd-modules-load.service systemd-udev-trigger.service
Before=initrd.target
ConditionPathExists=/etc/initrd-release

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/bin/dynamicgpu-vfio-verify
```

After switch-root, `systemctl status dynamicgpu-vfio-verify.service` reports that the unit could not be found. That is expected: these units exist only in the initramfs. The boot journal is the live record.

Preflight logs:

```text
19:39:35.822879  Starting DynamicGPU VFIO ID and module preflight...
19:39:35.822924  Finished DynamicGPU VFIO ID and module preflight.
19:39:35.823099  dynamicgpu-vfio-ids: ID file and VFIO modules are present
```

Verify logs:

```text
19:39:35.999697  Starting DynamicGPU VFIO bind verification...
19:39:38.581521  dynamicgpu-vfio-verify: gpu=vfio-pci audio=vfio-pci intel=i915
19:39:38.583413  dynamicgpu-vfio-verify: both NVIDIA functions are bound to vfio-pci
19:39:38.583765  Finished DynamicGPU VFIO bind verification.
19:39:38.595924  dynamicgpu-vfio-verify.service: Deactivated successfully.
```

`initrd.target` completed only after verify finished:

```text
19:39:38.583765  Finished DynamicGPU VFIO bind verification.
19:39:38.583860  Reached target Initrd Default Target.
19:39:38.634981  Switching root.
```

## 7. udev coldplug ordering and settle completed without errors

**PASS**

Observed initrd order:

```text
19:39:35.822879  Starting DynamicGPU VFIO ID and module preflight...
19:39:35.822924  Finished DynamicGPU VFIO ID and module preflight.
19:39:35.822927  Starting Load Kernel Modules...
19:39:35.812464  Inserted module 'vfio'
19:39:35.812469  Inserted module 'vfio_iommu_type1'
19:39:35.841777  vfio_pci: add [10de:2d59]
19:39:35.866752  vfio_pci: add [10de:22eb]
19:39:35.867501  Inserted module 'vfio_pci'
19:39:35.868205  Finished Load Kernel Modules.
19:39:35.868695  Starting Rule-based Manager for Device Events and Files...
19:39:35.891853  Started Rule-based Manager for Device Events and Files.
19:39:35.892260  Starting Coldplug All udev Devices...
19:39:35.998918  Finished Coldplug All udev Devices.
19:39:35.999697  Starting DynamicGPU VFIO bind verification...
19:39:38.581521  dynamicgpu-vfio-verify: gpu=vfio-pci audio=vfio-pci intel=i915
19:39:38.583765  Finished DynamicGPU VFIO bind verification.
19:39:38.634981  Switching root.
```

Coldplug started only after `Finished Load Kernel Modules`. That is the required ordering. On the earlier unordered isolation boot, modules-load and coldplug started in the same millisecond.

`systemd-udev-trigger.service` finished without error. The verify helper then ran `udevadm settle --timeout=30`. Settle is not a separate systemd unit in this image. The verify service started at 19:39:35.999697 and finished at 19:39:38.583765, about 2.6 seconds later, which is consistent with waiting for the udev queue while `i915` probed. No settle timeout, trigger failure, or udevd failure appears in the initrd window.

`i915` probed after VFIO bind and after coldplug started, then verify confirmed Intel was on `i915`.

## 8. KDE, KWin, and the internal eDP-1 display are working on Intel

**PASS**

| Item | Observed |
| --- | --- |
| Session | Wayland, KDE, active |
| SDDM | PID 717 |
| KWin | `kwin_wayland` PID 852, wrapper PID 848 |
| plasmashell | PID 863 |
| Internal panel | `card0-eDP-1` connected and enabled |
| KScreen | `eDP-1` enabled, connected, 2560x1600@240, scale 1.5 |
| DRM path | only Intel `pci-0000:00:02.0-card` |

The internal display is on the Intel device. NVIDIA DRM nodes are absent, so KWin cannot be driving `eDP-1` from NVIDIA.

## 9. Neither NVIDIA function was captured by the NVIDIA driver or `snd_hda_intel`

**PASS**

Current drivers remain:

```text
0000:02:00.0  vfio-pci
0000:02:00.1  vfio-pci
```

After switch-root the NVIDIA module loaded and refused the GPU:

```text
19:39:39  NVRM: GPU 0000:02:00.0 is already bound to vfio-pci.
19:39:39  NVRM: No NVIDIA devices probed.
```

There is no journal line showing `nvidia 0000:02:00.0` enabling the device, and no line showing `snd_hda_intel 0000:02:00.1`. `nouveau` did not bind.

`nvidia-smi` was run as a read-only probe and failed because the NVIDIA driver does not own the GPU. Bindings remained `vfio-pci` afterward.

## 10. Relevant boot errors or failed services

**PASS**

```text
systemctl --failed
0 loaded units listed.
```

No failed systemd units are present.

Relevant VFIO and initrd units succeeded:

- `dynamicgpu-vfio-ids.service`
- `systemd-modules-load.service`
- `systemd-udevd.service`
- `systemd-udev-trigger.service`
- `dynamicgpu-vfio-verify.service`
- `initrd.target`

Journal priority `err` on this boot:

```text
virt/tdx: TDX not supported by the host platform
NVRM: GPU 0000:02:00.0 is already bound to vfio-pci.
```

The NVRM messages are expected on a successful VFIO boot. They show the NVIDIA driver did not take the GPU.

Other boot messages that are not VFIO failures:

- missing `regulatory.db`
- NVIDIA module signature taint
- absent optional desktop D-Bus units such as `home1`, `resolve1`, `bluez`, and ModemManager
- KDE portal registration warnings

None of those messages changed PCI ownership or blocked KDE on Intel.

## Overall GO / NO-GO

**GO** for VFIO boot verification. Both NVIDIA functions are on `vfio-pci`, Intel and the internal display remain on `i915`, and the deterministic initrd sequence completed successfully.

**NO-GO** to start a Windows VM from this audit. VM start remains a later, separately approved action.
