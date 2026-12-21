# Phase 4C deterministic dual-mode boot design

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** design only. Read-only inspection of the live host.  
**Host changes:** none  
**Initramfs rebuilt:** no  
**GRUB regenerated:** no  
**Reboot:** no  

This document corrects the Phase 4A plan using the Phase 4B audit. It defines a systemd initrd sequence that does not treat `systemd-modules-load` completion as proof that PCI coldplug or VFIO bind has completed.

Installed versions used for this design:

| Component | Version |
| --- | --- |
| mkinitcpio | 42.2-1 |
| systemd | 262.2-1 |
| kernel | `7.3.4-arch1-2` |
| GRUB | 2.16 |

## Verdict

**GO to implement this design later**, after separate explicit approval.

**NO-GO to implement anything in this task.**

The design is GO because it uses installed systemd initrd units, adds VFIO-only ordering and verification units, stages image generation, and keeps the VM blocked unless both NVIDIA functions are verified on `vfio-pci`.

## Why the earlier plan was insufficient

Phase 4B established:

- This host uses a systemd mkinitcpio initramfs. Runtime mkinitcpio hooks do not run.
- PCI enumeration happens in the kernel before initramfs userspace.
- `systemd-modules-load.service` and `systemd-udev-trigger.service` currently start together.
- `systemd-udev-trigger.service` runs `udevadm trigger` **without** `--settle`. Trigger completion is not bind completion.
- `systemd-modules-load` completion means the listed modules were inserted. It does not mean udev has finished, and it does not mean both NVIDIA functions are on `vfio-pci`.
- Host `/etc/systemd/system/<unit>.d/*.conf` drop-ins are copied into every image by the mkinitcpio `systemd` hook. VFIO ordering drop-ins must not live there.

Kernel PCI discovery and udev PCI coldplug are different events. This design cannot load `vfio-pci` before kernel enumeration. It can prevent udev driver binding until VFIO is ready, then refuse switch-root unless both functions are verified.

## Target boot modes

| Mode | GRUB entry | Default | Initramfs | Ownership after successful boot |
| --- | --- | --- | --- | --- |
| Linux GPU | `Arch Linux` | yes | `/boot/initramfs-linux.img` | `nvidia` + `snd_hda_intel` |
| VFIO / Windows VM | `Arch Linux VFIO / Windows VM mode` | no | `/boot/initramfs-linux-vfio.img` | `vfio-pci` + `vfio-pci` |
| Recovery | `Arch Linux pre-VFIO fallback` | no | `/boot/initramfs-linux-pre-vfio.img` | preserved image |
| Native Windows | `Windows Boot Manager` | no | Windows EFI | unchanged |

Intel `0000:00:02.0` remains on `i915`. The internal panel remains Intel `eDP-1`.

## 1. VFIO boot ordering

### Required sequence

1. Confirm the VFIO device-ID file is present in the initramfs.
2. Load `vfio`, `vfio_pci`, and `vfio_iommu_type1`.
3. Keep udevd and udev coldplug from starting until that load has succeeded.
4. Start udevd and PCI coldplug.
5. Wait until the udev queue is settled.
6. Verify `0000:02:00.0` and `0000:02:00.1` are both bound to `vfio-pci`.
7. Only then allow `initrd.target` and later switch-root.

`systemd-modules-load` finishing is step 2 only. Steps 4 through 6 are separate.

### Exact units

Installed units already present in the current systemd initramfs:

| Unit | Role |
| --- | --- |
| `systemd-modules-load.service` | Inserts modules listed in `/etc/modules-load.d/MODULES.conf` |
| `systemd-udevd.service` | Starts udevd and processes device events |
| `systemd-udev-trigger.service` | Coldplugs devices with `udevadm trigger` |
| `sysinit.target` | Waits for modules-load and udev-trigger |
| `basic.target` | Waits for `sysinit.target` |
| `initrd-root-device.target` | Waits for the root block device |
| `initrd-root-fs.target` | Mounts the real root |
| `initrd.target` | Initrd default target |
| `initrd-cleanup.service` | Isolates `initrd-switch-root.target` |
| `initrd-switch-root.target` | Switch-root path |

New units and drop-ins, present **only** in the VFIO image:

| Object | Role |
| --- | --- |
| `dynamicgpu-vfio-ids.service` | Fail closed unless the image-local ID file and VFIO modules exist |
| `systemd-modules-load.service.d/dynamicgpu-vfio-order.conf` | Load VFIO modules only after the ID check |
| `systemd-udevd.service.d/dynamicgpu-vfio-order.conf` | Do not start udevd before VFIO modules are loaded |
| `systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf` | Do not coldplug before VFIO modules are loaded |
| `dynamicgpu-vfio-verify.service` | Settle udev, then require both functions on `vfio-pci` |
| `initrd.target.d/dynamicgpu-vfio-verify.conf` | Block initrd completion and switch-root until verification succeeds |

These files must be stored under `/etc/dynamicgpu/initrd/` on the root filesystem and copied into the VFIO image by the custom install hook. They must not be installed into the host `/etc/systemd/system/` tree.

### Ordering diagram

```text
kernel enumerates PCI devices
  0000:02:00.0 and 0000:02:00.1 are present and unbound
        |
        v
systemd starts in initrd
        |
        v
dynamicgpu-vfio-ids.service
  ID file present
  ids=10de:2d59,10de:22eb
  vfio.ko / vfio-pci.ko / vfio_iommu_type1.ko present
        |
        v
systemd-modules-load.service
  inserts vfio, vfio_iommu_type1, vfio_pci
  libkmod applies image-local ids=
  vfio-pci binds still-unbound NVIDIA functions
        |
        +-- failure: udevd and coldplug do not start
        |
        v
systemd-udevd.service
systemd-udev-trigger.service
  PCI and block coldplug
  i915 loads for Intel
  nvidia.ko and snd_hda_intel are absent, so they cannot bind
        |
        v
dynamicgpu-vfio-verify.service
  udevadm settle --timeout=30
  require driver(0000:02:00.0)=vfio-pci
  require driver(0000:02:00.1)=vfio-pci
  require driver(0000:00:02.0)=i915
        |
        +-- failure: initrd.target fails -> emergency.target
        |            switch-root does not occur
        |
        v
sysinit.target / basic.target
initrd-root-device.target
initrd-root-fs.target
initrd.target
initrd-cleanup.service
initrd-switch-root.target
switch-root
        |
        v
root udev may request nvidia
already-bound vfio-pci devices stay bound
later VM start still requires a second userspace verification
```

### Unit file examples

These files are proposed. They were not created.

#### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-ids.service`

Installed in the VFIO image as `/etc/systemd/system/dynamicgpu-vfio-ids.service`.

```ini
[Unit]
Description=DynamicGPU VFIO ID and module preflight
DefaultDependencies=no
Before=systemd-modules-load.service
ConditionPathExists=/etc/initrd-release

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/bin/dynamicgpu-vfio-ids
```

#### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-ids`

```sh
#!/bin/sh
set -eu

conf=/etc/modprobe.d/dynamicgpu-vfio.conf
kver=$(uname -r)

test -r "$conf"
grep -qx 'options vfio-pci ids=10de:2d59,10de:22eb' "$conf"
! grep -q '8086:7d67' "$conf"

test -e "/usr/lib/modules/${kver}/kernel/drivers/vfio/vfio.ko.zst" \
  -o -e "/usr/lib/modules/${kver}/kernel/drivers/vfio/vfio.ko"
test -e "/usr/lib/modules/${kver}/kernel/drivers/vfio/pci/vfio-pci.ko.zst" \
  -o -e "/usr/lib/modules/${kver}/kernel/drivers/vfio/pci/vfio-pci.ko"
test -e "/usr/lib/modules/${kver}/kernel/drivers/vfio/vfio_iommu_type1.ko.zst" \
  -o -e "/usr/lib/modules/${kver}/kernel/drivers/vfio/vfio_iommu_type1.ko"

# Competing host drivers must not be loadable from this initramfs.
! ls /usr/lib/modules/"${kver}"/extramodules/nvidia.ko* >/dev/null 2>&1
! ls /usr/lib/modules/"${kver}"/kernel/sound/hda/controllers/snd-hda-intel.ko* >/dev/null 2>&1
```

The implementation may accept either compressed or uncompressed module names, matching the image that was actually built.

#### `/etc/dynamicgpu/initrd/systemd-modules-load.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
Requires=dynamicgpu-vfio-ids.service
After=dynamicgpu-vfio-ids.service
```

#### `/etc/dynamicgpu/initrd/systemd-udevd.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
Requires=systemd-modules-load.service
After=systemd-modules-load.service
```

#### `/etc/dynamicgpu/initrd/systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
Requires=systemd-modules-load.service systemd-udevd.service
After=systemd-modules-load.service systemd-udevd.service
```

udevd must be ordered as well as coldplug. udevd can process kernel uevents independently of `systemd-udev-trigger.service`. Ordering only the trigger unit would leave a path for premature PCI binding.

#### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-verify.service`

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

#### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-verify`

```sh
#!/bin/sh
set -eu

udevadm settle --timeout=30

gpu_driver=$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)")
audio_driver=$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)")
intel_driver=$(basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)")

test "$gpu_driver" = vfio-pci
test "$audio_driver" = vfio-pci
test "$intel_driver" = i915

# IOMMU group 12 must still contain only these two functions.
test "$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/iommu_group)")" = \
     "$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/iommu_group)")"
```

The group number is discovered at runtime in the real implementation if it is not stable. The current host group is 12.

#### `/etc/dynamicgpu/initrd/initrd.target.d/dynamicgpu-vfio-verify.conf`

```ini
[Unit]
Requires=dynamicgpu-vfio-verify.service
After=dynamicgpu-vfio-verify.service
```

`initrd.target` already has `OnFailure=emergency.target`. A failed verification therefore stops normal switch-root.

### Why this matches installed systemd and mkinitcpio

- mkinitcpio 42.2 `systemd` hook installs the stock units listed above.
- Custom units are added by the VFIO install hook with `add_file` and `add_systemd_unit`.
- `add_systemd_unit` copies host drop-ins for units it installs. That is why VFIO drop-ins are injected from `/etc/dynamicgpu/initrd/` into the image only.
- `systemd-modules-load.service` is `Type=oneshot` and `RemainAfterExit=yes`. `After=systemd-modules-load.service` therefore means the insert attempt finished.
- `systemd-udev-trigger.service` is also oneshot, but its command is `udevadm trigger` without `--settle`. The verify unit adds the missing settle.
- `initrd-cleanup.service` starts only after `initrd.target`. Gating `initrd.target` gates switch-root.
- `udevadm` is already present in the current systemd initramfs.

### VFIO image contents required by this sequence

`/etc/mkinitcpio-vfio.conf`:

```conf
MODULES=(vfio_pci vfio vfio_iommu_type1)
BINARIES=()
FILES=()
HOOKS=(base systemd autodetect microcode modconf dynamicgpu-vfio kms keyboard sd-vconsole block filesystems fsck)
```

The VFIO image must contain:

- `MODULES.conf` listing `vfio_pci`, `vfio`, `vfio_iommu_type1`
- `/etc/modprobe.d/dynamicgpu-vfio.conf` with only `options vfio-pci ids=10de:2d59,10de:22eb`
- the units and drop-ins above
- `i915.ko`
- the `nouveau` / `nova` blacklist
- no `nvidia.ko`
- no `snd-hda-intel.ko`

The ID source remains `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf`. That path is not read by kmod.

Do not put `vfio-pci.ids=` on the kernel command line.

## 2. Linux GPU boot

Linux GPU mode uses the default image and the default GRUB entry.

Required properties:

- `/etc/mkinitcpio.conf` uses `MODULES=()`
- default `HOOKS` does not include `dynamicgpu-vfio`
- the Linux GPU image contains no VFIO ID file
- the Linux GPU image contains none of the VFIO ordering or verify units
- after switch-root, no root modprobe path contains `vfio-pci ids=10de:2d59,10de:22eb`
- after switch-root, no softdep sends `nvidia` or `snd_hda_intel` through `vfio-pci`

`/etc/mkinitcpio.conf` after correction:

```conf
MODULES=()
BINARIES=()
FILES=()
HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)
```

Boot path:

```text
GRUB default Arch Linux
  /vmlinuz-linux
  /intel-ucode.img /initramfs-linux.img
kernel enumerates PCI
initramfs loads i915 through ordinary udev coldplug
switch-root
root udev loads nvidia for 0000:02:00.0
root udev loads snd_hda_intel for 0000:02:00.1
SDDM / KWin start
Intel drives eDP-1
KWin may open NVIDIA KMS
PRIME remains a per-application choice
```

NVIDIA display functionality remains available because Linux GPU mode leaves `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset. PRIME does not require KWin to composite on NVIDIA, but NVIDIA-connected displays do require KWin to open NVIDIA KMS.

Linux GPU mode must refuse VM start. Host NVIDIA ownership is not VFIO ownership.

## 3. Safe image generation

Never overwrite the only known-good image.

### Preservation names

| File | Purpose |
| --- | --- |
| `/boot/initramfs-linux.img` | Current default image. Today this is the known-good VFIO image. |
| `/boot/initramfs-linux-pre-vfio.img` | Preserved pre-VFIO fallback. Never a rebuild target. |
| `/boot/initramfs-linux-vfio-keep.img` | Byte-identical copy of the current known-good VFIO image. |
| `/boot/initramfs-linux-gpu.new` | Staging path for the Linux GPU image. |
| `/boot/initramfs-linux-vfio.new` | Staging path for the new VFIO image. |
| `/root/dynamicgpu-phase4c-backup/` | Config and image backups. |

`/boot` currently has enough free space for the extra images. Staging still writes to a temporary name first.

### Generation sequence

1. Record hashes of the current default image, fallback image, kernel, and GRUB files.
2. Copy the current default image to `/boot/initramfs-linux-vfio-keep.img` and verify with `cmp`.
3. Confirm the fallback image hash is unchanged.
4. Install the isolated VFIO source files under `/etc/dynamicgpu/`.
5. Remove the global `/etc/modprobe.d/dynamicgpu-vfio.conf` file.
6. Build the Linux GPU image to `/boot/initramfs-linux-gpu.new`.
7. Inspect the staging image. Promote it to `/boot/initramfs-linux.img` only if every Linux GPU image check passes.
8. Build the VFIO image to `/boot/initramfs-linux-vfio.new`.
9. Inspect the staging image. Promote it to `/boot/initramfs-linux-vfio.img` only if every VFIO image check passes.
10. Keep `/boot/initramfs-linux-vfio-keep.img` until the first VFIO boot has been verified.
11. Update GRUB only after both promoted images exist and have passed inspection.

Do not use `mkinitcpio -p linux` for the first migration. That preset command rebuilds and replaces destination images directly. Use explicit `-g` staging paths.

Later kernel updates may use the preset only after both images have been proven, and the operator still inspects the rebuilt images before reboot.

### Promotion rule

```text
build -> staging path
inspect staging path
if any check fails:
    leave current /boot destinations unchanged
    do not regenerate GRUB
if all checks pass:
    mv staging path to the destination name
```

mkinitcpio already writes `image.tmp` when space allows. Staging adds a second barrier: a successfully built but wrong image still does not replace a destination until inspection passes.

## 4. GRUB

`/etc/default/grub` stays unchanged:

```text
GRUB_DEFAULT=0
GRUB_CMDLINE_LINUX_DEFAULT="loglevel=3 quiet"
GRUB_CMDLINE_LINUX=""
GRUB_DISABLE_OS_PROBER=false
```

Do not edit `/etc/grub.d/10_linux` or `/etc/grub.d/30_os-prober`.

### Default Linux GPU entry

Generated by `10_linux`:

```text
menuentry 'Arch Linux'
  linux  /vmlinuz-linux root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet
  initrd /intel-ucode.img /initramfs-linux.img
```

The advanced entry `Arch Linux, with Linux linux` uses the same kernel and initrd.

### Separate VFIO entry

Add to `/etc/grub.d/40_custom`, after the preserved fallback entry:

```sh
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

`dynamicgpu.mode=vm` is a userspace marker. It does not bind devices.

### Preserved fallback

Keep the existing entry unchanged:

```text
menuentry 'Arch Linux pre-VFIO fallback'
  linux  /vmlinuz-linux root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet
  initrd /intel-ucode.img /initramfs-linux-pre-vfio.img
```

### Preserved Windows Boot Manager

Leave os-prober enabled. After `grub-mkconfig`, verify:

```text
search --fs-uuid --set=root @WINDOWS_ESP_UUID@
chainloader /efi/Microsoft/Boot/bootmgfw.efi
```

The menu title may mention a disk name. The UUID and EFI path are the identity checks.

All Arch entries use ESP-relative paths and ESP UUID `@ESP_UUID@`. Kernel path is `/vmlinuz-linux`. Microcode path is `/intel-ucode.img`.

## 5. Failure handling

The VM must never start unless both functions are verified on `vfio-pci`. Initrd verification is necessary and not sufficient. Userspace must verify again immediately before VM start.

### VFIO modules fail to load

`dynamicgpu-vfio-ids.service` or `systemd-modules-load.service` fails.

- udevd and udev-trigger do not start, because they `Require` modules-load.
- Root device discovery is delayed or blocked.
- `initrd.target` does not complete.
- switch-root does not occur.
- systemd enters `emergency.target` because `initrd.target` has `OnFailure=emergency.target`.

Recovery: reboot and choose Linux GPU mode or the pre-VFIO fallback. Do not start a VM.

### One NVIDIA function fails to bind

Coldplug and settle finish, but `dynamicgpu-vfio-verify.service` sees any result other than both functions on `vfio-pci` and Intel on `i915`.

- verify unit fails
- `initrd.target` fails
- switch-root does not occur
- emergency shell is the local recovery path
- VM start is impossible because the desktop and hypervisor have not started

A partial bind, GPU-only bind, or audio-only bind is a failed VFIO boot.

### PCI coldplug starts prematurely

This is a design failure, not an accepted race.

If a future image lacks the udevd or udev-trigger drop-ins, inspection must fail and the image must not be promoted. If a promoted image is later found without those drop-ins, that VFIO image is untrusted.

If premature coldplug occurs on a boot:

- competing drivers may bind if present
- verification fails unless both functions still ended on `vfio-pci`
- switch-root is blocked by the verify unit
- VM start remains forbidden

The design does not rely on hoping that coldplug loses the race.

### Verification fails

Any failed check in `dynamicgpu-vfio-verify.service` fails closed:

- no switch-root
- no SDDM
- no VM
- operator reboots to a known-good entry

A later userspace check after a successful VFIO boot is still required. If that check fails, `dynamicgpu vm start` refuses.

### VFIO image is missing or corrupt

GRUB cannot load `/initramfs-linux-vfio.img`, or the kernel cannot unpack it.

- the VFIO entry fails to boot
- the default Linux GPU entry remains available
- the fallback entry remains available
- `/boot/initramfs-linux-vfio-keep.img` remains available for manual GRUB edit until the new VFIO image is proven

If the default Linux GPU image is missing or corrupt, use the fallback entry. Do not boot a VFIO image as an accidental default.

### Linux GPU boot sees VFIO ownership

That is a failed Linux GPU boot. Do not start a VM unless the operator intentionally selected VFIO mode and both functions are verified. Repair the default image and root modprobe policy, then reboot.

## Verification commands

These commands are for later approved implementation. They were not run as mutations.

### Staging image inspection

Linux GPU staging image:

```text
lsinitcpio /boot/initramfs-linux-gpu.new | grep -E 'vfio|dynamicgpu-vfio|nvidia.ko|snd-hda-intel|i915.ko|MODULES.conf|modprobe.d|systemd'
```

Pass conditions:

- no `etc/modprobe.d/dynamicgpu-vfio.conf`
- no `dynamicgpu-vfio-ids.service`
- no `dynamicgpu-vfio-verify.service`
- no VFIO ordering drop-ins
- `i915.ko` present
- `nvidia.ko` absent
- `snd-hda-intel.ko` absent

VFIO staging image:

```text
lsinitcpio /boot/initramfs-linux-vfio.new | grep -E 'vfio|dynamicgpu-vfio|nvidia.ko|snd-hda-intel|i915.ko|MODULES.conf|modprobe.d|systemd'
```

Pass conditions:

- `MODULES.conf` lists the three VFIO modules
- ID file contains exactly `options vfio-pci ids=10de:2d59,10de:22eb`
- ID file contains no Intel ID and no softdep
- ids, udevd, udev-trigger, and initrd.target drop-ins are present
- verify and ids units are present
- `nvidia.ko` and `snd-hda-intel.ko` are absent
- `i915.ko` is present
- `nouveau` blacklist is present

Preservation:

```text
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4c-backup/initramfs-linux-pre-vfio.img
cmp /boot/initramfs-linux-vfio-keep.img /root/dynamicgpu-phase4c-backup/initramfs-linux.img
```

### GRUB inspection

```text
grep -n "menuentry \|linux\t\|initrd\t\|@WINDOWS_ESP_UUID@\|bootmgfw\|dynamicgpu.mode" /boot/grub/grub.cfg
```

Pass:

- default entry loads `/initramfs-linux.img` and has no `dynamicgpu.mode=vm`
- VFIO entry loads `/initramfs-linux-vfio.img` and has `dynamicgpu.mode=vm`
- fallback entry loads `/initramfs-linux-pre-vfio.img`
- Windows entry still uses UUID `@WINDOWS_ESP_UUID@`
- `GRUB_DEFAULT=0`

### VFIO boot inspection

```text
cat /proc/cmdline
systemctl status dynamicgpu-vfio-ids.service dynamicgpu-vfio-verify.service --no-pager
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
journalctl -b -o short-precise | grep -E 'dynamicgpu-vfio|Load Kernel Modules|Coldplug All udev|vfio_pci: add|initrd.target|Switching root'
```

Pass:

- command line contains `dynamicgpu.mode=vm`
- both verify units succeeded
- journal order is ID check, modules-load, coldplug, verify, switch-root
- both NVIDIA functions are `vfio-pci`
- Intel is `i915`

### Linux GPU boot inspection

```text
cat /proc/cmdline
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
grep -R "10de:2d59\|10de:22eb\|vfio-pci ids" /etc/modprobe.d /usr/lib/modprobe.d /run/modprobe.d || true
nvidia-smi
glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __VK_LAYER_NV_optimus=NVIDIA_only vulkaninfo --summary | grep deviceName
```

Pass:

- no `dynamicgpu.mode=vm`
- GPU `nvidia`, audio `snd_hda_intel`, Intel `i915`
- no VFIO ID file on root modprobe paths
- default GL remains Intel
- PRIME uses the RTX 5060

## Rollback

Fast recovery:

1. Open the GRUB menu.
2. Boot `Arch Linux pre-VFIO fallback`, or edit a failed entry to load a known-good image.
3. If the new VFIO image is bad, boot `/boot/initramfs-linux-vfio-keep.img` by editing the VFIO entry initrd line.

Full rollback from a successful boot:

```text
cp -a /root/dynamicgpu-phase4c-backup/mkinitcpio.conf /etc/mkinitcpio.conf
cp -a /root/dynamicgpu-phase4c-backup/linux.preset /etc/mkinitcpio.d/linux.preset
cp -a /root/dynamicgpu-phase4c-backup/40_custom /etc/grub.d/40_custom
cp -a /root/dynamicgpu-phase4c-backup/dynamicgpu-vfio.conf /etc/modprobe.d/dynamicgpu-vfio.conf
cp -a /root/dynamicgpu-phase4c-backup/initramfs-linux.img /boot/initramfs-linux.img
cp -a /root/dynamicgpu-phase4c-backup/grub.cfg /boot/grub/grub.cfg
rm -f /boot/initramfs-linux-vfio.img
rm -f /boot/initramfs-linux-vfio-keep.img
rm -f /boot/initramfs-linux-gpu.new
rm -f /boot/initramfs-linux-vfio.new
```

Keep the pre-VFIO fallback image. Keep the backup directory until the restored boot is verified.

## Remaining risks

- Kernel PCI enumeration still happens before VFIO modules load. The design controls driver bind, not enumeration.
- `vfio-pci.ids=` still applies only at first module insert.
- `nouveau` must remain blacklisted.
- A future hook or module-path change could put `nvidia.ko` or `snd_hda_intel` into the VFIO image. Inspection remains mandatory.
- Fallback recovery becomes a reliable NVIDIA path only after the global root VFIO file is removed.
- NVIDIA external-display activation and MUX routing remain unverified.
- This design does not install QEMU, libvirt, or a Windows guest.

## GO / NO-GO

**GO** to implement this deterministic design later, with VFIO-only initrd units, staged image promotion, preserved recovery images, and fail-closed verification before switch-root and before any VM start.

**NO-GO** to implement, rebuild, regenerate GRUB, or reboot in this task.

**NO-GO** to start a VM unless both `0000:02:00.0` and `0000:02:00.1` are verified on `vfio-pci` after a successful VFIO boot.
