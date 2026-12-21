# Phase 4A dual-mode boot implementation plan

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** preparation only. Read-only inspection of the live host.  
**Host files edited:** none  
**Initramfs rebuilt:** no  
**GRUB regenerated:** no  
**Driver bindings changed:** no  
**Reboot:** no  

This plan is the exact boot implementation for `docs/history/PHASE4_REVISED_ARCHITECTURE.md`. It does not authorize applying the changes.

Required end state:

| Mode | GRUB entry | Default? | Initramfs | GPU ownership after boot |
| --- | --- | --- | --- | --- |
| Linux GPU | `Arch Linux` | yes | `/boot/initramfs-linux.img` | `nvidia` + `snd_hda_intel` |
| VFIO / Windows VM | `Arch Linux VFIO / Windows VM mode` | no | `/boot/initramfs-linux-vfio.img` | `vfio-pci` + `vfio-pci` |
| Recovery | `Arch Linux pre-VFIO fallback` | no | `/boot/initramfs-linux-pre-vfio.img` | preserved image |

Intel `0000:00:02.0` stays on `i915` in every mode. The internal panel stays on Intel `eDP-1`.

## Verdict

**GO to implement this plan later**, after separate explicit approval of boot configuration changes, image rebuilds, and GRUB regeneration.

**NO-GO to apply any of it in this task.**

The plan is implementable on the installed mkinitcpio 42.2, systemd initramfs, kmod, and GRUB 2.16 stack. Linux GPU mode cannot become reliable until the current global `/etc/modprobe.d/dynamicgpu-vfio.conf` file is removed. VFIO IDs must not be placed on the kernel command line.

## Current host state

Snapshot taken 2026-12-16 during this read-only preparation.

| Item | Observed value |
| --- | --- |
| Kernel | `7.3.4-arch1-2` |
| Live command line | `root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` |
| Default GRUB entry | `Arch Linux` → `/boot/initramfs-linux.img` |
| Current default image | VFIO isolation image, SHA-256 `66a0baf4945ae0bc475b8707fdd3fd373ddb42b9f345a32bdb99f1bb799df982` |
| Fallback image | `/boot/initramfs-linux-pre-vfio.img`, SHA-256 `59889532e47f81d4d8a04870536ebbb54e4690ff5def99af316933df800e9142` |
| `/boot` | UUID `@ESP_UUID@`, 708 MiB free |
| Root | UUID `@ROOT_UUID@` |
| Windows EFI | UUID `@WINDOWS_ESP_UUID@` |
| `GRUB_DEFAULT` | `0` |
| Current `/etc/mkinitcpio.conf` `MODULES` | `(vfio_pci vfio vfio_iommu_type1)` |
| Current preset | `PRESETS=('default')` only |
| Current global VFIO file | `/etc/modprobe.d/dynamicgpu-vfio.conf` |
| `/etc/initcpio/install` | exists and is empty |
| `/etc/mkinitcpio.conf.d` | absent |
| Live session | KWin PID 855; GPU on `nvidia`; audio on `snd_hda_intel`; Intel panel enabled |

Current default boot is still VFIO isolation. The live session owns NVIDIA only because Phase 3 restored the host drivers. A reboot of the current default entry would isolate the GPU again.

Current GRUB entries that must survive:

- `Arch Linux`
- `Arch Linux, with Linux linux`
- `Windows Boot Manager (on /dev/nvme0n1p1)`
- `UEFI Firmware Settings`
- `Arch Linux pre-VFIO fallback`

The Windows entry title currently names `nvme0n1p1`, while the chainload identity is UUID `@WINDOWS_ESP_UUID@`. Preserve the entry by leaving `GRUB_DISABLE_OS_PROBER=false`. After any later `grub-mkconfig`, verify the UUID and Microsoft EFI path, not the disk name in the title.

## Why the VFIO IDs cannot stay global

`modconf` copies every `/etc/modprobe.d/*.conf` into every initramfs that uses that hook. The same directory is also read after switch-root.

The current file does two harmful things for Linux GPU mode:

```conf
options vfio-pci ids=10de:2d59,10de:22eb
softdep nvidia pre: vfio-pci
softdep nvidia_modeset pre: vfio-pci
softdep nvidia_drm pre: vfio-pci
softdep nvidia_uvm pre: vfio-pci
softdep snd_hda_intel pre: vfio-pci
```

If that file remains on the root filesystem:

1. A Linux GPU initramfs built with `modconf` would still contain the IDs.
2. After switch-root, udev `kmod load` of `nvidia` would honor the softdep, insert `vfio-pci` first, apply `ids=`, and claim the still-unbound GPU.
3. The preserved fallback image would also stop being a reliable NVIDIA recovery path, because switch-root still mounts this root filesystem.

`FILES=` cannot isolate the IDs by itself. mkinitcpio copies a `FILES` entry to the same path inside the image. A file stored outside `/etc/modprobe.d` would not be read by kmod. A file stored in `/etc/modprobe.d` would be copied into the Linux GPU image by `modconf`.

Kernel command line `vfio-pci.ids=` is also rejected. Earlier review established that those IDs are read too late on this NVIDIA modesetting host. Phase 4A requirement 2 is therefore implemented by GRUB entry selection of a VFIO-only initramfs, not by a command-line ID list.

## How VFIO ID binding is isolated from Linux GPU mode

Isolation is by image contents and by the absence of a global root policy.

```text
Linux GPU GRUB entry
  loads /boot/initramfs-linux.img
  image MODULES.conf is empty
  image has no /etc/modprobe.d/dynamicgpu-vfio.conf
  image does not load vfio_pci with NVIDIA IDs
  switch-root
  /etc/modprobe.d contains no DynamicGPU VFIO file
  udev loads nvidia and snd_hda_intel normally

VFIO GRUB entry
  loads /boot/initramfs-linux-vfio.img
  image MODULES.conf lists vfio_pci, vfio, vfio_iommu_type1
  custom build hook installs /etc/modprobe.d/dynamicgpu-vfio.conf
    only inside this image
  systemd-modules-load inserts vfio_pci
  libkmod applies ids=10de:2d59,10de:22eb from the image
  unbound 10de:2d59 and 10de:22eb bind to vfio-pci
  nvidia.ko and snd_hda_intel are absent from the image
  switch-root
  already-bound devices stay on vfio-pci
  nvidia cannot steal a bound PCI function
```

The ID file lives on the root filesystem at `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf`. That path is not read by kmod, udev, or `modconf`. Only the VFIO initramfs build hook copies it to `/etc/modprobe.d/dynamicgpu-vfio.conf` inside the VFIO image.

After a successful VFIO boot, the root filesystem still has no global IDs. Isolation survives switch-root because the devices are already bound. After a Linux GPU boot, nothing on the root filesystem asks `vfio-pci` to claim `10de:2d59` or `10de:22eb`.

`dynamicgpu.mode=vm` on the VFIO command line is a later userspace marker. It does not bind devices.

## Kernel command-line differences

`/etc/default/grub` stays unchanged:

```text
GRUB_DEFAULT=0
GRUB_CMDLINE_LINUX_DEFAULT="loglevel=3 quiet"
GRUB_CMDLINE_LINUX=""
```

| Entry | Command line |
| --- | --- |
| `Arch Linux` | `root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet` |
| `Arch Linux, with Linux linux` | same as `Arch Linux` |
| `Arch Linux VFIO / Windows VM mode` | `root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet dynamicgpu.mode=vm` |
| `Arch Linux pre-VFIO fallback` | `root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet` |

Do not add any of these to either Arch command line:

- `vfio-pci.ids=`
- `intel_iommu=`
- `iommu=`
- `module_blacklist=nvidia`
- `rd.driver.pre=vfio-pci`

IOMMU is already active on this host without an explicit flag.

## Proposed file contents

These files are proposed. They were not created.

### 1. Linux GPU `/etc/mkinitcpio.conf`

Change only `MODULES`. Leave `HOOKS`, `FILES`, and `BINARIES` unchanged.

Current:

```conf
MODULES=(vfio_pci vfio vfio_iommu_type1)
```

Proposed:

```conf
MODULES=()
```

Keep:

```conf
BINARIES=()
FILES=()
HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)
```

Do not add `nvidia`, `nvidia_drm`, `nvidia_modeset`, `nvidia_uvm`, or `snd_hda_intel` to the Linux GPU image. Those modules currently bind after switch-root, which is the required Linux GPU path. Do not remove `kms`. Intel `i915` must remain available in initramfs.

Do not create `/etc/mkinitcpio.conf.d/` for this change. Default builds read that directory. The VFIO build uses `-c` and would ignore it.

### 2. VFIO ID source file

Create `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf`:

```conf
# DynamicGPU Phase 4A: VFIO IDs for the VFIO initramfs only.
# This path is not read by kmod or udev.
# Intel 8086:7d67 must never appear in this ids list.
options vfio-pci ids=10de:2d59,10de:22eb
```

Do not add softdeps to this file. Softdeps are not the isolation mechanism. Global softdeps would also be unnecessary after the IDs are removed from `/etc/modprobe.d`.

Keep `/usr/lib/modprobe.d/nvidia-utils.conf` unchanged. It blacklists `nouveau`, `nova_core`, and `nova_drm`, and it already contains `softdep nvidia post: nvidia-uvm nvidia-drm`.

### 3. VFIO image build hook

Create `/etc/initcpio/install/dynamicgpu-vfio`:

```bash
#!/usr/bin/env bash

build() {
    local src='/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf'

    if [[ ! -r "$src" ]]; then
        error 'DynamicGPU VFIO id file is missing: %s' "$src"
        return 1
    fi

    add_file "$src" '/etc/modprobe.d/dynamicgpu-vfio.conf' 644
    add_module vfio_pci
    add_module vfio
    add_module vfio_iommu_type1
}

help() {
    cat <<HELPEOF
Install DynamicGPU VFIO ID configuration into this initramfs only.
HELPEOF
}
```

mkinitcpio searches `/etc/initcpio/install` before `/usr/lib/initcpio/install`. The hook name in `HOOKS` is `dynamicgpu-vfio`.

This host uses the `systemd` hook, not the busybox `udev` runtime. A matching `/etc/initcpio/hooks/dynamicgpu-vfio` runtime script is not required and must not be relied on. Early VFIO loading comes from `MODULES` plus `systemd-modules-load.service`, which is the same mechanism that already succeeded in Phase 2D.

Make the install hook readable by mkinitcpio. Mode `644` is sufficient; it is sourced, not executed as a boot script.

### 4. VFIO `/etc/mkinitcpio-vfio.conf`

Create a complete alternate config. Do not inherit from `/etc/mkinitcpio.conf` by comment reference.

```conf
# DynamicGPU Phase 4A VFIO / Windows VM initramfs
MODULES=(vfio_pci vfio vfio_iommu_type1)
BINARIES=()
FILES=()
HOOKS=(base systemd autodetect microcode modconf dynamicgpu-vfio kms keyboard sd-vconsole block filesystems fsck)
```

Place `dynamicgpu-vfio` after `modconf`. `modconf` will copy the cleaned `/etc/modprobe.d` and `/usr/lib/modprobe.d`. The custom hook then adds the VFIO ID file that `modconf` must not see on the root filesystem.

When this file is built with `mkinitcpio -c /etc/mkinitcpio-vfio.conf`, mkinitcpio 42.2 sets `_optconfd=0`. Drop-ins are not applied. The systemd hook sources `$_f_config`, so `MODULES.conf` inside the VFIO image comes from this alternate file.

Keep `nvidia.ko` and `snd_hda_intel` out of this image. Keep `kms` so Intel early KMS still works.

### 5. Preset `/etc/mkinitcpio.d/linux.preset`

Replace the current preset with:

```text
# mkinitcpio preset file for the 'linux' package

ALL_kver="/boot/vmlinuz-linux"

PRESETS=('default' 'vfio')

default_image="/boot/initramfs-linux.img"

vfio_config="/etc/mkinitcpio-vfio.conf"
vfio_image="/boot/initramfs-linux-vfio.img"
vfio_kver="/boot/vmlinuz-linux"
```

`default` continues to use `/etc/mkinitcpio.conf` because `default_config` and `ALL_config` remain unset.

This preset membership matters. The kernel pacman hook runs `mkinitcpio -p linux`, which rebuilds every name in `PRESETS`. A VFIO image that exists only as a manual `mkinitcpio -g` output would go stale after the next kernel or `nvidia-open` update.

Do not add the preserved fallback image to any preset.

Do not enable the stock `fallback` preset as a substitute for `/boot/initramfs-linux-pre-vfio.img`.

### 6. Remove the global VFIO file

Delete:

```text
/etc/modprobe.d/dynamicgpu-vfio.conf
```

After deletion, `/etc/modprobe.d` should contain no DynamicGPU file. Leave the empty directory in place.

This deletion is mandatory before rebuilding the Linux GPU image. If the file remains, `modconf` will copy it into `initramfs-linux.img`.

### 7. GRUB `/etc/grub.d/40_custom`

Keep the existing fallback entry unchanged. Append the VFIO entry after it. Keep the file executable. Keep the `exec tail -n +3 $0` line.

Proposed full file:

```sh
#!/bin/sh
exec tail -n +3 $0
# This file provides an easy way to add custom menu entries.  Simply type the
# menu entries you want to add after this comment.  Be careful not to change
# the 'exec tail' line above.

menuentry 'Arch Linux pre-VFIO fallback' --class arch --class gnu-linux --class gnu --class os {
	load_video
	set gfxpayload=keep
	insmod gzio
	insmod part_gpt
	insmod fat
	search --no-floppy --fs-uuid --set=root @ESP_UUID@
	echo	'Loading Linux linux ...'
	linux	/vmlinuz-linux root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet
	echo	'Loading pre-VFIO initial ramdisk ...'
	initrd	/intel-ucode.img /initramfs-linux-pre-vfio.img
}

menuentry 'Arch Linux VFIO / Windows VM mode' --class arch --class gnu-linux --class gnu --class os {
	load_video
	set gfxpayload=keep
	insmod gzio
	insmod part_gpt
	insmod fat
	search --no-floppy --fs-uuid --set=root @ESP_UUID@
	echo	'Loading Linux linux ...'
	linux	/vmlinuz-linux root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet dynamicgpu.mode=vm
	echo	'Loading VFIO initial ramdisk ...'
	initrd	/intel-ucode.img /initramfs-linux-vfio.img
}
```

Do not edit `/etc/grub.d/10_linux`, `/etc/grub.d/30_os-prober`, or `/etc/default/grub`. The default `Arch Linux` entry continues to load `/boot/initramfs-linux.img`. After the Linux GPU rebuild, that filename becomes the host NVIDIA image.

Leave `GRUB_DISABLE_RECOVERY=true`. Leave Windows firmware entries alone.

## Why VFIO modules are early enough

The proven Phase 2D path is reused, with the ID file relocated:

1. `MODULES=(vfio_pci vfio vfio_iommu_type1)` adds those modules and their dependencies to the VFIO image.
2. The systemd hook writes the successfully added names to `/etc/modules-load.d/MODULES.conf`.
3. Initramfs `systemd-modules-load.service` explicitly loads that list before switch-root.
4. `vfio_pci` hard-depends on `vfio-pci-core` and `vfio`, so libkmod pulls those dependencies.
5. libkmod applies the image-local `options vfio-pci ids=...` on first insert.
6. `pci_add_dynid()` binds matching unbound devices.
7. `nvidia.ko` and `snd_hda_intel` are absent, so udev cannot bind the host drivers in initramfs.
8. The existing `nouveau` blacklist remains in the image through `modconf`.

Limits that remain true:

- `MODULES` does not serialize load order against udev.
- `ids=` cannot steal a device that is already bound.
- `ids=` apply only at first insertion of `vfio_pci`.
- Softdeps are not required for this path and are omitted.

The implementation must verify the rebuilt VFIO image, then verify both PCI functions after a later approved VFIO boot. Isolation is expected, not assumed.

`vfio_iommu_type1` is kept for continuity with the working image. On this kernel, `vfio-pci` bind does not require it.

## Safe migration sequence

Do not run this sequence until the operator explicitly approves host boot changes. Do not reboot until image and GRUB verification pass. Do not change live PCI bindings. The current session can stay up through the file and image work.

### Step 0. Confirm the live baseline

```text
cat /proc/cmdline
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
cat /sys/class/drm/card0-eDP-1/status
sha256sum /boot/initramfs-linux.img /boot/initramfs-linux-pre-vfio.img /boot/vmlinuz-linux
```

Abort if Intel is not on `i915` or the internal panel is not connected.

### Step 1. Create backups

```text
install -d -m 700 /root/dynamicgpu-phase4a-backup
cp -a /boot/initramfs-linux.img /root/dynamicgpu-phase4a-backup/
cp -a /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4a-backup/
cp -a /boot/vmlinuz-linux /root/dynamicgpu-phase4a-backup/
cp -a /boot/intel-ucode.img /root/dynamicgpu-phase4a-backup/
cp -a /boot/grub/grub.cfg /root/dynamicgpu-phase4a-backup/
cp -a /etc/mkinitcpio.conf /root/dynamicgpu-phase4a-backup/
cp -a /etc/mkinitcpio.d/linux.preset /root/dynamicgpu-phase4a-backup/
cp -a /etc/default/grub /root/dynamicgpu-phase4a-backup/
cp -a /etc/grub.d/40_custom /root/dynamicgpu-phase4a-backup/
cp -a /etc/modprobe.d/dynamicgpu-vfio.conf /root/dynamicgpu-phase4a-backup/
cp -a /usr/lib/modprobe.d/nvidia-utils.conf /root/dynamicgpu-phase4a-backup/
sha256sum /root/dynamicgpu-phase4a-backup/*
```

Confirm the backup hashes of the two initramfs images match the live files.

### Step 2. Preserve the current working VFIO image under the new name

The current `/boot/initramfs-linux.img` is the proven isolation image. Copy it before any rebuild:

```text
cp -a /boot/initramfs-linux.img /boot/initramfs-linux-vfio.img
cmp /boot/initramfs-linux.img /boot/initramfs-linux-vfio.img
```

Also confirm the preserved fallback image is unchanged:

```text
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4a-backup/initramfs-linux-pre-vfio.img
```

`/boot` has room for the extra 133 MiB image.

### Step 3. Install the isolated VFIO configuration

Create, in this order:

1. `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf`
2. `/etc/initcpio/install/dynamicgpu-vfio`
3. `/etc/mkinitcpio-vfio.conf`
4. the updated `/etc/mkinitcpio.d/linux.preset`

Do not rebuild yet.

### Step 4. Remove global VFIO capture

```text
rm -f /etc/modprobe.d/dynamicgpu-vfio.conf
```

Confirm:

```text
ls -la /etc/modprobe.d
test ! -e /etc/modprobe.d/dynamicgpu-vfio.conf
grep -R "10de:2d59\|vfio-pci ids" /etc/modprobe.d /usr/lib/modprobe.d || true
```

The only remaining ID source on disk should be `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf`.

### Step 5. Convert the default mkinitcpio config to Linux GPU mode

Set `MODULES=()` in `/etc/mkinitcpio.conf`. Leave `HOOKS` unchanged. Do not add the `dynamicgpu-vfio` hook to the default config.

### Step 6. Rebuild both operating images

```text
mkinitcpio -p linux
```

That command must build both `default` and `vfio`. Do not run `mkinitcpio -P` unless a later review adds another preset file. Do not regenerate the preserved fallback image.

If the VFIO rebuild fails, keep `/boot/initramfs-linux-vfio.img` from Step 2. That copy is still a valid isolation image, including the old global ID file inside the copied image. Repair the new VFIO config before replacing it.

### Step 7. Verify both rebuilt images before touching GRUB

Linux GPU image:

```text
lsinitcpio /boot/initramfs-linux.img | grep -E 'vfio|dynamicgpu-vfio|nvidia.ko|snd-hda-intel|i915.ko|MODULES.conf|nvidia-utils.conf'
```

Extract and read:

```text
etc/modules-load.d/MODULES.conf
etc/modprobe.d/
usr/lib/modprobe.d/nvidia-utils.conf
```

Required Linux GPU results:

- `MODULES.conf` is empty
- `etc/modprobe.d/dynamicgpu-vfio.conf` is absent
- no `vfio-pci.ko`
- `i915.ko` is present
- `nvidia.ko` is absent
- `snd-hda-intel.ko` is absent
- `nvidia-utils.conf` still blacklists `nouveau`

VFIO image:

Required VFIO results:

- `MODULES.conf` lists `vfio_pci`, `vfio`, and `vfio_iommu_type1`
- `vfio-pci.ko`, `vfio-pci-core.ko`, `vfio.ko`, and `vfio_iommu_type1.ko` are present
- `etc/modprobe.d/dynamicgpu-vfio.conf` exists and contains exactly `options vfio-pci ids=10de:2d59,10de:22eb`
- that image file contains no `softdep` lines
- `i915.ko` is present
- `nvidia.ko` is absent
- `snd-hda-intel.ko` is absent
- `nvidia-utils.conf` still blacklists `nouveau`
- Intel ID `8086:7d67` is absent from the VFIO conf

Also confirm:

```text
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4a-backup/initramfs-linux-pre-vfio.img
```

Stop if any required result fails. Do not regenerate GRUB on a bad image set.

### Step 8. Add the GRUB entry and regenerate GRUB

Update `/etc/grub.d/40_custom` as specified. Then:

```text
grub-mkconfig -o /boot/grub/grub.cfg
```

Verify `/boot/grub/grub.cfg` contains all of:

```text
menuentry 'Arch Linux'
initrd	/intel-ucode.img /initramfs-linux.img
menuentry 'Arch Linux VFIO / Windows VM mode'
initrd	/intel-ucode.img /initramfs-linux-vfio.img
dynamicgpu.mode=vm
menuentry 'Arch Linux pre-VFIO fallback'
initrd	/intel-ucode.img /initramfs-linux-pre-vfio.img
Windows Boot Manager
search --fs-uuid --set=root @WINDOWS_ESP_UUID@
chainloader /efi/Microsoft/Boot/bootmgfw.efi
UEFI Firmware Settings
```

Confirm `GRUB_DEFAULT=0` is unchanged. Confirm the default `Arch Linux` entry does not contain `dynamicgpu.mode=vm` and does not load the VFIO image.

Do not reboot in the same unattended step. The first reboot of each mode is a separate approved test.

### Step 9. First approved boots

These boots are not part of this preparation task.

1. Reboot the default `Arch Linux` entry and run the Linux GPU verification commands.
2. If that boot fails, use the fallback entry.
3. Only after Linux GPU mode is verified, reboot `Arch Linux VFIO / Windows VM mode` and run the VFIO verification commands.
4. Do not start a VM in Phase 4A. VM start remains blocked until both functions are verified on `vfio-pci` and a later hypervisor phase exists.

## Rollback

### Fast recovery if a new image fails to boot

1. Open the GRUB menu.
2. Select `Arch Linux pre-VFIO fallback`.
3. If the fallback entry is missing, edit the default entry and change the initrd line to `/intel-ucode.img /initramfs-linux-pre-vfio.img`.

After the global VFIO file is removed, that fallback image again becomes a host NVIDIA recovery path, because switch-root no longer applies VFIO IDs or softdeps. Until that file is removed, fallback recovery can still isolate the GPU.

If the new Linux GPU image is bad and the operator wants the previous isolation default, the GRUB VFIO entry can boot `/boot/initramfs-linux-vfio.img`. Immediately after Step 2, that file is a copy of the current proven image.

### Full configuration rollback

From a successful boot:

```text
cp -a /root/dynamicgpu-phase4a-backup/mkinitcpio.conf /etc/mkinitcpio.conf
cp -a /root/dynamicgpu-phase4a-backup/linux.preset /etc/mkinitcpio.d/linux.preset
cp -a /root/dynamicgpu-phase4a-backup/40_custom /etc/grub.d/40_custom
cp -a /root/dynamicgpu-phase4a-backup/dynamicgpu-vfio.conf /etc/modprobe.d/dynamicgpu-vfio.conf
cp -a /root/dynamicgpu-phase4a-backup/initramfs-linux.img /boot/initramfs-linux.img
cp -a /root/dynamicgpu-phase4a-backup/grub.cfg /boot/grub/grub.cfg
rm -f /etc/mkinitcpio-vfio.conf
rm -f /etc/initcpio/install/dynamicgpu-vfio
rm -f /etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf
rm -f /boot/initramfs-linux-vfio.img
```

Keep `/boot/initramfs-linux-pre-vfio.img`. Keep `/root/dynamicgpu-phase4a-backup/` until the restored boot is verified.

Then reboot the restored default entry. Expected current-state restore:

- default image again isolates VFIO
- fallback entry remains
- Windows Boot Manager remains

If the backup `grub.cfg` is stale after a later kernel change, regenerate GRUB from the restored `40_custom` instead of copying the old `grub.cfg`.

## Verification commands

These commands are for later approved boots. They are not run by this preparation task.

### Common checks, both modes

```text
cat /proc/cmdline
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
readlink -f /sys/bus/pci/devices/0000:02:00.0/iommu_group
ls /sys/kernel/iommu_groups/12/devices
ls -l /dev/dri/by-path
cat /sys/class/drm/card*-eDP-1/status
cat /sys/class/drm/card*-eDP-1/enabled
```

Pass conditions common to both modes:

1. Intel `0000:00:02.0` is on `i915`.
2. Internal panel is connected and enabled on the Intel device.
3. IOMMU group 12 still contains only `0000:02:00.0` and `0000:02:00.1`.
4. KWin starts.

### Linux GPU mode

Expected command line: no `dynamicgpu.mode=vm`.

```text
# Expected drivers:
# 0000:00:02.0 i915
# 0000:02:00.0 nvidia
# 0000:02:00.1 snd_hda_intel

ls -l /dev/dri/by-path/pci-0000:02:00.0-card /dev/dri/by-path/pci-0000:02:00.0-render
ls -l /dev/nvidiactl /dev/nvidia0
nvidia-smi
cat /proc/driver/nvidia/version
grep -E 'vfio_pci: add|10de:2d59|10de:22eb' <(journalctl -b -k) || true

# Default renderer stays Intel
glxinfo -B | grep -E 'OpenGL renderer|Device'

# PRIME, per application
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __VK_LAYER_NV_optimus=NVIDIA_only vulkaninfo --summary | grep -E 'deviceName|vendorID|deviceID'

# NVIDIA connectors exist for later display use
ls /sys/class/drm | grep -E 'card[0-9]+-(HDMI|DP|eDP)'
```

Linux GPU pass criteria:

1. GPU is on `nvidia`.
2. Audio is on `snd_hda_intel`.
3. NVIDIA DRM by-path nodes exist.
4. `nvidia-smi` reports the RTX 5060 and GSP firmware.
5. Default GL remains Intel.
6. PRIME GLX and Vulkan offload use the RTX 5060.
7. NVIDIA DRM connectors exist. Lighting an external NVIDIA display remains a separate observation if no monitor is attached.
8. Journal does not show `vfio_pci: add [10de:2d59]` or `vfio_pci: add [10de:22eb]`.

KWin should be left with `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset so NVIDIA-connected displays remain available.

### VFIO / Windows VM mode

Expected command line contains `dynamicgpu.mode=vm`.

```text
# Expected drivers:
# 0000:00:02.0 i915
# 0000:02:00.0 vfio-pci
# 0000:02:00.1 vfio-pci

lspci -nnk -s 02:00.0
lspci -nnk -s 02:00.1
ls /dev/dri/by-path/pci-0000:02:00.0-card /dev/dri/by-path/pci-0000:02:00.0-render
ls /dev/nvidiactl
nvidia-smi
journalctl -b -k | grep -E 'vfio_pci: add|10de:2d59|10de:22eb|nvidia|nouveau'
ls /dev/vfio
```

VFIO pass criteria:

1. Both NVIDIA functions are on `vfio-pci`.
2. Intel remains on `i915`.
3. Internal panel remains enabled.
4. NVIDIA DRM nodes are absent.
5. `/dev/nvidia*` is absent.
6. `nvidia-smi` cannot communicate with an NVIDIA driver.
7. Journal shows `vfio_pci: add [10de:2d59]` and `vfio_pci: add [10de:22eb]`.
8. `nouveau` did not bind.

VM start remains forbidden unless every VFIO pass criterion is true. Phase 4A does not start a VM. QEMU, libvirt, and OVMF are not installed.

If only one of the two functions is on `vfio-pci`, the boot failed. Do not start a VM. Reboot Linux GPU mode or fallback.

## What this plan does not change

| Item | Keep |
| --- | --- |
| `/etc/default/grub` | unchanged |
| `/etc/grub.d/10_linux` | unchanged |
| `/etc/grub.d/30_os-prober` | unchanged |
| Windows EFI files and firmware boot order | unchanged |
| `/boot/initramfs-linux-pre-vfio.img` | unchanged |
| `/usr/lib/modprobe.d/nvidia-utils.conf` | unchanged |
| SDDM, KWin, Xwayland | unchanged |
| Live PCI bindings | unchanged until a later approved reboot |
| NVIDIA driver blacklist | do not add |

Pacman will not rebuild these images merely because `/etc/modprobe.d/dynamicgpu-vfio.conf` or `/etc/initcpio/install/dynamicgpu-vfio` changed. The pacman mkinitcpio hook watches `/usr/lib/modprobe.d/` and `/usr/lib/initcpio/*`, not those `/etc` paths. The implementation must run `mkinitcpio -p linux` explicitly. Later kernel updates will rebuild both images only if `linux.preset` contains `PRESETS=('default' 'vfio')`.

## Unresolved configuration risks

1. **systemd-modules-load versus udev race.** The two units are not ordered. Isolation still depends on `nvidia.ko` and `snd_hda_intel` being absent from the VFIO image, and on post-boot verification.
2. **`ids=` apply only at first `vfio_pci` insert.** If the VFIO image lacks the ID file, a later root file cannot repair that boot. The implementation therefore refuses to treat a missing image-local ID file as success.
3. **No root safety-net IDs after switch-root.** This is required for Linux GPU mode. A failed VFIO initramfs bind will not be rescued by a global softdep. The VFIO boot must be verified before any VM start.
4. **Copied VFIO image versus rebuilt VFIO image.** Step 2 preserves the proven image. Step 6 replaces it with a rebuilt image whose ID file no longer contains softdeps. The rebuilt image must be inspected before it is trusted.
5. **Fallback image age.** The preserved fallback is dated 2026-11-18 and is paired with the current `/boot/vmlinuz-linux`. It remains the boot recovery image. It is not rebuilt by this plan.
6. **Pacman hook coverage.** Changes under `/etc/dynamicgpu`, `/etc/initcpio`, `/etc/mkinitcpio-vfio.conf`, and `/etc/mkinitcpio.conf` do not by themselves trigger an initramfs rebuild.
7. **GRUB regeneration side effects.** `grub-mkconfig` may rewrite the Windows entry title if os-prober sees different disk names. The UUID and EFI path must be rechecked.
8. **Current default image is still VFIO.** Until this plan is applied, a reboot of `Arch Linux` isolates the GPU. Implementation must not reboot until the Linux GPU image has been rebuilt and verified on disk.
9. **NVIDIA external display activation** is still unverified on this host.
10. **MUX / Advanced Optimus** routing remains unknown. If the internal panel ever appears on NVIDIA, Intel-primary recovery assumptions fail.

## GO / NO-GO

**GO** to implement this dual-mode boot plan later, using the backups, isolated VFIO ID hook, separate images, preserved fallback, and verification commands in this document.

**NO-GO** to edit host configuration, rebuild initramfs, regenerate GRUB, change bindings, or reboot in this task.

**NO-GO** to start a VM from this plan. VFIO boot verification is necessary and not sufficient for guest start. Both PCI functions must be on `vfio-pci`, and the hypervisor stack is not installed.

The first implementation action, after approval, is backup of the current default VFIO image, the preserved fallback image, GRUB files, and the global VFIO modprobe file. The default boot may become Linux GPU mode only after that global file is removed and the rebuilt default image is verified to contain no VFIO IDs.
