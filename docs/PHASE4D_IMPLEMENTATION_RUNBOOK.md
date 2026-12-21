# Phase 4D implementation runbook

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** final implementation readiness. Read-only inspection of the live host.  
**Host changes:** none  
**Initramfs generated:** no  
**GRUB regenerated:** no  
**Reboot:** no  

This runbook is the exact later procedure for `docs/history/PHASE4C_DETERMINISTIC_BOOT_DESIGN.md`, after the Phase 4B findings in `docs/history/reports/phase4/boot-isolation-audit.md`. It does not authorize applying any step.

## Verdict

**GO to implement later**, after explicit approval of every destructive or reboot-related action in the checklist below.

**NO-GO to change the host, generate images, regenerate GRUB, or reboot in this task.**

**NO-GO to start a VM unless both `0000:02:00.0` and `0000:02:00.1` are verified on `vfio-pci` after a successful VFIO boot.** QEMU, libvirt, and OVMF are not installed.

## Installed versions verified for this runbook

| Component | Version |
| --- | --- |
| mkinitcpio | 42.2-1 |
| systemd | 262.2-1 |
| kernel | `7.3.4-arch1-2` |
| GRUB | 2:2.16-1 |
| ESP | UUID `@ESP_UUID@` on `/boot` |
| Root | UUID `@ROOT_UUID@` |
| Windows EFI | UUID `@WINDOWS_ESP_UUID@` |

## Current host snapshot

Taken 2026-12-16 during this read-only review.

| Item | Observed value |
| --- | --- |
| Live command line | `root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` |
| Intel `0000:00:02.0` | `i915` |
| GPU `0000:02:00.0` | `nvidia`, `driver_override=nvidia` |
| Audio `0000:02:00.1` | `snd_hda_intel`, `driver_override=snd_hda_intel` |
| IOMMU group | `12`, members only `0000:02:00.0` and `0000:02:00.1` |
| Internal panel | `eDP-1` connected |
| Default GRUB entry | `Arch Linux` → `/initramfs-linux.img` |
| Current default image | VFIO isolation image, SHA-256 `66a0baf4945ae0bc475b8707fdd3fd373ddb42b9f345a32bdb99f1bb799df982` |
| Fallback image | `/boot/initramfs-linux-pre-vfio.img`, SHA-256 `59889532e47f81d4d8a04870536ebbb54e4690ff5def99af316933df800e9142` |
| `/boot` free space | 708 MiB |
| `/etc/mkinitcpio.conf` `MODULES` | `(vfio_pci vfio vfio_iommu_type1)` |
| Preset | `PRESETS=('default')` only |
| Global VFIO file | `/etc/modprobe.d/dynamicgpu-vfio.conf` still present, with IDs and softdeps |
| `/etc/dynamicgpu` | absent |
| `/etc/initcpio/install` | empty |
| `/etc/systemd/system` drop-ins | none |
| Live session | host NVIDIA restored; reboot of the current default entry would isolate VFIO again |

A reboot of the current default `Arch Linux` entry is still a VFIO isolation boot. Do not reboot until the Linux GPU image has been built, inspected, and promoted.

## Readiness verification

### 1. Proposed systemd initrd units and dependencies exist

Installed units already present in the current systemd initramfs:

| Unit | Installed path | Initramfs role |
| --- | --- | --- |
| `systemd-modules-load.service` | `/usr/lib/systemd/system/systemd-modules-load.service` | Inserts `/etc/modules-load.d/MODULES.conf` |
| `systemd-udevd.service` | `/usr/lib/systemd/system/systemd-udevd.service` | Processes device events |
| `systemd-udev-trigger.service` | `/usr/lib/systemd/system/systemd-udev-trigger.service` | Runs `udevadm trigger` without `--settle` |
| `systemd-udevd-kernel.socket` | present; `DeferTrigger=yes` | Queues kernel uevents |
| `systemd-udevd-varlink.socket` | present; alias `systemd-udevd-control.socket` | udev control socket |
| `sysinit.target` | present | Wants modules-load, udevd, and udev-trigger |
| `basic.target` | present | Requires `sysinit.target` |
| `initrd-root-device.target` | present | Waits for the root block device |
| `initrd-root-fs.target` | present | Mounts the real root |
| `initrd.target` | present | `Requires=basic.target`, `OnFailure=emergency.target` |
| `initrd-cleanup.service` | present | `After=initrd.target`, isolates switch-root |
| `initrd-switch-root.target` | present | Switch-root path |
| `initrd-switch-root.service` | present | `OnFailure=emergency.target` |
| `emergency.target` | present | Local recovery shell |
| `/etc/initrd-release` | present in the current image | Satisfies initrd `AssertPathExists` and custom `ConditionPathExists` |

Stock ordering on this host, confirmed from the unit files:

- `systemd-modules-load.service`: `DefaultDependencies=no`, `Before=sysinit.target`, no udev ordering
- `systemd-udevd.service`: `Before=sysinit.target`, no modules-load ordering
- `systemd-udev-trigger.service`: `Wants=systemd-udevd.service`, `After=` the udev sockets, no modules-load ordering, `ExecStart=-udevadm trigger --type=all --action=add ...` with no `--settle`

The Phase 4C units do not exist yet. They must be created by this runbook and injected only into the VFIO image:

| Object | Pull-in path |
| --- | --- |
| `dynamicgpu-vfio-ids.service` | `Requires=` from the modules-load drop-in |
| modules-load drop-in | installed on the existing modules-load unit |
| udevd drop-in | installed on the existing udevd unit |
| udev-trigger drop-in | installed on the existing udev-trigger unit |
| `dynamicgpu-vfio-verify.service` | `Requires=` from the `initrd.target` drop-in |
| `initrd.target` drop-in | installed on the existing initrd target |

`add_systemd_unit` in mkinitcpio 42.2 searches only:

```text
/usr/lib/systemd/system
/lib/systemd/system
/etc/systemd/system
/usr/local/lib/systemd/system
```

Custom units stored under `/etc/dynamicgpu/initrd/` cannot be added with `add_systemd_unit`. The VFIO hook must `add_file` those units into `/etc/systemd/system/` inside the image. Drop-ins may use `add_file` or `add_systemd_drop_in`. The systemd hook is sourced first, so `add_systemd_drop_in` is available to the later `dynamicgpu-vfio` hook.

The current initramfs already contains the tools the helper scripts need: `/bin/sh` → busybox, `grep`, `ls`, `uname`, `readlink`, `basename`, `test`, `cat`, and `/usr/bin/udevadm`. Scripts must be POSIX `#!/bin/sh`. `/bin/bash` is absent from the image.

`systemd-analyze verify` of the proposed units reported no ordering cycle. The only verify errors were the helper binaries, which this runbook creates later.

### 2. No dependency cycles or coldplug deadlocks

Proposed DAG:

```text
dynamicgpu-vfio-ids.service
        |
        v
systemd-modules-load.service
        |
        +------------------+
        v                  v
systemd-udevd.service   (modules-load succeeded)
        |
        v
systemd-udev-trigger.service
        |
        v
dynamicgpu-vfio-verify.service
        |
        v
initrd.target
        |
        v
initrd-cleanup.service
        |
        v
initrd-switch-root.target
```

Checked against installed units:

- `systemd-modules-load.service` is `After=systemd-journald.socket` and is not `After=` udevd or udev-trigger.
- `systemd-udevd.service` is `After=` sysusers, hwdb-update, tmpfiles-setup-dev, and the udev sockets. None of those units wait for udevd to finish.
- `systemd-tmpfiles-setup-dev.service` is `Before=systemd-udevd.service`. Delaying udevd does not delay static `/dev` node creation.
- `systemd-hwdb-update.service` is not `After=systemd-udevd.service`.
- `systemd-udev-load-credentials.service` is `Before=systemd-udevd.service` and is only `Wants=` from udevd.
- `sysinit.target` wants udevd and udev-trigger. It does not create a reverse `After=` from modules-load onto udev.
- Verify is `After=` trigger and `Before=initrd.target`. `initrd.target` is `After=basic.target`, and `basic.target` is `After=sysinit.target`. That is a longer path, not a cycle.
- `initrd-cleanup.service` is `After=initrd.target`. Gating `initrd.target` gates switch-root.

Coldplug deadlock review:

- Kernel PCI and NVMe enumeration already happened before initramfs userspace. Delaying udev does not delay enumeration.
- VFIO module insert does not require udev device nodes.
- Kernel uevents queue on `systemd-udevd-kernel.socket` because that socket has `DeferTrigger=yes`. Events are processed after udevd starts.
- Root-device wait remains blocked until udev creates the root UUID node. That is intended. VFIO load on the proven boot finished in tens of milliseconds. `systemd-modules-load` `TimeoutSec=90s` bounds a hung insert.
- If modules-load fails, udevd `Requires=` modules-load, so udevd does not start, the root device does not appear, and switch-root does not occur. That is fail-closed, not a deadlock that proceeds to the desktop.

`systemd-udev-trigger.service` currently ignores trigger command failure because of the `-` prefix. Trigger success is not bind success. Verification therefore runs `udevadm settle --timeout=30` and then reads both PCI driver links.

### 3. VFIO verification checks both PCI functions and fails closed

The verify helper requires all of:

- `udevadm settle --timeout=30` succeeds
- `0000:02:00.0` driver is exactly `vfio-pci`
- `0000:02:00.1` driver is exactly `vfio-pci`
- `0000:00:02.0` driver is exactly `i915`
- both NVIDIA functions share one IOMMU group
- that group contains only those two functions

Any missing device, unbound device, wrong driver, settle timeout, or extra group member exits non-zero. A GPU-only bind or audio-only bind is a failed VFIO boot.

### 4. Failed verification prevents switch-root

Verified from installed units:

- `initrd.target` has `OnFailure=emergency.target` and `OnFailureJobMode=replace-irreversibly`
- the VFIO drop-in adds `Requires=dynamicgpu-vfio-verify.service` and `After=dynamicgpu-vfio-verify.service`
- `initrd-cleanup.service` starts only `After=initrd.target`
- `initrd-parse-etc.service` starts cleanup only on success, after `initrd.target`

If verify fails or is skipped by `ConditionPathExists=`, a `Requires=` unit that is failed or skipped fails `initrd.target`. Cleanup does not isolate `initrd-switch-root.target`. The emergency shell remains available. SDDM and any later VM path do not start.

If the verify unit or `initrd.target` drop-in is missing from a supposed VFIO image, inspection must fail and the image must not be promoted.

### 5. Linux GPU mode contains no VFIO device IDs or configuration

Current isolation is not yet true. The only remaining NVIDIA VFIO ID source on modprobe paths is:

```text
/etc/modprobe.d/dynamicgpu-vfio.conf
```

That file is copied into every image by `modconf` and is read after switch-root. It must be deleted before the Linux GPU image is built.

After the runbook is applied:

- `/etc/mkinitcpio.conf` uses `MODULES=()`
- default `HOOKS` does not include `dynamicgpu-vfio`
- `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` is outside kmod, udev, and `modconf` search paths
- Linux GPU image inspection requires no ID file, no VFIO units, and no VFIO drop-ins
- after switch-root, no root modprobe path may contain `10de:2d59`, `10de:22eb`, or `vfio-pci ids`

Without IDs or `driver_override=vfio-pci`, ordinary PCI modalias lookup does not select `vfio-pci`. Reboot clears the current live `driver_override` values. Implementation must not write VFIO overrides.

NVIDIA then loads after switch-root from the root filesystem. Leave `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset so NVIDIA displays remain available. PRIME remains per-application.

### 6. Staged image generation cannot overwrite the known-good image

Current known-good VFIO image is `/boot/initramfs-linux.img`. The runbook copies it first to:

```text
/boot/initramfs-linux-vfio-keep.img
/root/dynamicgpu-phase4d-backup/initramfs-linux.img
```

New images are built only to:

```text
/boot/initramfs-linux-gpu.new
/boot/initramfs-linux-vfio.new
```

Promotion is `mv` of a staging file onto a destination, and only after inspection. Forbidden during first migration:

- `mkinitcpio -p linux`
- `mkinitcpio -P`
- writing `/boot/initramfs-linux.img` before the GPU staging checks pass
- writing `/boot/initramfs-linux-vfio.img` before the VFIO staging checks pass
- writing `/boot/initramfs-linux-vfio-keep.img` except for the initial preservation copy
- writing `/boot/initramfs-linux-pre-vfio.img`

`/boot` has 708 MiB free. Keep plus two staging images need about 398 MiB. mkinitcpio 42.2 also writes `$out.tmp` when space allows.

Do not update packages during implementation. The pacman mkinitcpio hook currently rebuilds only the default preset image, and would replace `/boot/initramfs-linux.img` directly.

### 7. GRUB default, VFIO entry, fallback entry, and Windows entry are preserved

Current `grub.cfg` contains:

```text
set default="0"
menuentry 'Arch Linux' ... initrd /intel-ucode.img /initramfs-linux.img
menuentry 'Arch Linux, with Linux linux' ... same kernel and initrd
menuentry 'Windows Boot Manager (on /dev/nvme0n1p1)'
  search --fs-uuid --set=root @WINDOWS_ESP_UUID@
  chainloader /efi/Microsoft/Boot/bootmgfw.efi
menuentry 'UEFI Firmware Settings'
menuentry 'Arch Linux pre-VFIO fallback' ... initrd /intel-ucode.img /initramfs-linux-pre-vfio.img
```

`/etc/default/grub` stays unchanged, including `GRUB_DEFAULT=0` and `GRUB_DISABLE_OS_PROBER=false`. Do not edit `10_linux` or `30_os-prober`. Append the VFIO entry to `40_custom` after the preserved fallback entry. After `grub-mkconfig`, identify Windows by UUID `@WINDOWS_ESP_UUID@` and the Microsoft EFI path. The disk name in the title may change.

### 8. Rollback works even if the new VFIO image cannot boot

Rollback does not depend on `/boot/initramfs-linux-vfio.img`.

| Failure point | Recovery path |
| --- | --- |
| Before any image promotion | Reboot is still the current VFIO default, or fallback |
| Linux GPU image promoted, VFIO image bad or missing | Default `Arch Linux` entry; fallback entry |
| GRUB regen broken | Restore `/root/dynamicgpu-phase4d-backup/grub.cfg` |
| Default image unbootable | GRUB fallback entry, or edit initrd to `/intel-ucode.img /initramfs-linux-pre-vfio.img` |
| Need the old proven VFIO image | Edit a GRUB entry to load `/intel-ucode.img /initramfs-linux-vfio-keep.img` |
| Full restore | Copy backup configs, default image, and `grub.cfg` back; keep fallback untouched |

After the global VFIO file is removed, fallback becomes a host NVIDIA recovery path. Until that deletion, fallback can still isolate the GPU after switch-root.

Keep `/boot/initramfs-linux-vfio-keep.img` until the first VFIO boot has been verified.

## Exact files to create or modify

Create:

| Path | Purpose |
| --- | --- |
| `/root/dynamicgpu-phase4d-backup/` | Config and image backups |
| `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` | Isolated VFIO ID source |
| `/etc/dynamicgpu/initrd/dynamicgpu-vfio-ids` | Initrd ID and module preflight helper |
| `/etc/dynamicgpu/initrd/dynamicgpu-vfio-verify` | Initrd bind verification helper |
| `/etc/dynamicgpu/initrd/dynamicgpu-vfio-ids.service` | Preflight unit |
| `/etc/dynamicgpu/initrd/dynamicgpu-vfio-verify.service` | Verify unit |
| `/etc/dynamicgpu/initrd/systemd-modules-load.service.d/dynamicgpu-vfio-order.conf` | Load VFIO only after ID check |
| `/etc/dynamicgpu/initrd/systemd-udevd.service.d/dynamicgpu-vfio-order.conf` | Block udevd until VFIO modules load |
| `/etc/dynamicgpu/initrd/systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf` | Block coldplug until VFIO modules load and udevd is up |
| `/etc/dynamicgpu/initrd/initrd.target.d/dynamicgpu-vfio-verify.conf` | Block initrd completion until verify succeeds |
| `/etc/initcpio/install/dynamicgpu-vfio` | VFIO image build hook |
| `/etc/mkinitcpio-vfio.conf` | VFIO image config |

Modify:

| Path | Change |
| --- | --- |
| `/etc/mkinitcpio.conf` | Set `MODULES=()` |
| `/etc/grub.d/40_custom` | Keep fallback; append VFIO entry |
| `/etc/mkinitcpio.d/linux.preset` | After first images are proven, add the `vfio` preset |

Delete:

| Path | Reason |
| --- | --- |
| `/etc/modprobe.d/dynamicgpu-vfio.conf` | Global IDs and softdeps would capture Linux GPU and fallback boots |

Do not create or modify:

- `/etc/systemd/system/` or any host unit drop-in
- `/etc/default/grub`
- `/etc/grub.d/10_linux`
- `/etc/grub.d/30_os-prober`
- `/boot/initramfs-linux-pre-vfio.img`
- `/usr/lib/modprobe.d/nvidia-utils.conf`
- kernel command line VFIO IDs
- live PCI bindings

## Exact file contents

### `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf`

```conf
# DynamicGPU Phase 4D: VFIO IDs for the VFIO initramfs only.
# This path is not read by kmod or udev.
# Intel 8086:7d67 must never appear in this ids list.
options vfio-pci ids=10de:2d59,10de:22eb
```

### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-ids`

```sh
#!/bin/sh
set -eu

conf=/etc/modprobe.d/dynamicgpu-vfio.conf
kver=$(uname -r)
moddir=/usr/lib/modules/${kver}

test -r "$conf"
grep -qx 'options vfio-pci ids=10de:2d59,10de:22eb' "$conf"
! grep -q '8086:7d67' "$conf"
! grep -q 'softdep' "$conf"

test -e "${moddir}/kernel/drivers/vfio/vfio.ko.zst" \
  -o -e "${moddir}/kernel/drivers/vfio/vfio.ko"
test -e "${moddir}/kernel/drivers/vfio/pci/vfio-pci.ko.zst" \
  -o -e "${moddir}/kernel/drivers/vfio/pci/vfio-pci.ko"
test -e "${moddir}/kernel/drivers/vfio/vfio_iommu_type1.ko.zst" \
  -o -e "${moddir}/kernel/drivers/vfio/vfio_iommu_type1.ko"

! ls "${moddir}"/extramodules/nvidia.ko* >/dev/null 2>&1
! ls "${moddir}"/extramodules/nvidia-drm.ko* >/dev/null 2>&1
! ls "${moddir}"/extramodules/nvidia-modeset.ko* >/dev/null 2>&1
! ls "${moddir}"/kernel/sound/hda/controllers/snd-hda-intel.ko* >/dev/null 2>&1

echo "dynamicgpu-vfio-ids: ID file and VFIO modules are present"
```

### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-verify`

```sh
#!/bin/sh
set -eu

udevadm settle --timeout=30

gpu_driver=$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)")
audio_driver=$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)")
intel_driver=$(basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)")

echo "dynamicgpu-vfio-verify: gpu=${gpu_driver} audio=${audio_driver} intel=${intel_driver}"

test "$gpu_driver" = vfio-pci
test "$audio_driver" = vfio-pci
test "$intel_driver" = i915

gpu_group=$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/iommu_group)")
audio_group=$(basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/iommu_group)")
test "$gpu_group" = "$audio_group"

group_count=$(ls /sys/kernel/iommu_groups/"${gpu_group}"/devices | wc -l)
test "$group_count" -eq 2
test -e /sys/kernel/iommu_groups/"${gpu_group}"/devices/0000:02:00.0
test -e /sys/kernel/iommu_groups/"${gpu_group}"/devices/0000:02:00.1

echo "dynamicgpu-vfio-verify: both NVIDIA functions are bound to vfio-pci"
```

### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-ids.service`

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

### `/etc/dynamicgpu/initrd/dynamicgpu-vfio-verify.service`

Installed in the VFIO image as `/etc/systemd/system/dynamicgpu-vfio-verify.service`.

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

### `/etc/dynamicgpu/initrd/systemd-modules-load.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
Requires=dynamicgpu-vfio-ids.service
After=dynamicgpu-vfio-ids.service
```

### `/etc/dynamicgpu/initrd/systemd-udevd.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
Requires=systemd-modules-load.service
After=systemd-modules-load.service
```

udevd must be ordered, not only coldplug. udevd can process queued kernel events independently of `systemd-udev-trigger.service`. The udev sockets may listen early; `DeferTrigger=yes` keeps the daemon itself from starting until the ordered service starts.

### `/etc/dynamicgpu/initrd/systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
Requires=systemd-modules-load.service systemd-udevd.service
After=systemd-modules-load.service systemd-udevd.service
```

### `/etc/dynamicgpu/initrd/initrd.target.d/dynamicgpu-vfio-verify.conf`

```ini
[Unit]
Requires=dynamicgpu-vfio-verify.service
After=dynamicgpu-vfio-verify.service
```

### `/etc/initcpio/install/dynamicgpu-vfio`

```bash
#!/usr/bin/env bash

build() {
    local src='/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf'
    local initrd_src='/etc/dynamicgpu/initrd'

    if [[ ! -r "$src" ]]; then
        error 'DynamicGPU VFIO id file is missing: %s' "$src"
        return 1
    fi

    add_file "$src" '/etc/modprobe.d/dynamicgpu-vfio.conf' 644
    add_module vfio_pci
    add_module vfio
    add_module vfio_iommu_type1

    add_binary "${initrd_src}/dynamicgpu-vfio-ids" /usr/bin/dynamicgpu-vfio-ids 755
    add_binary "${initrd_src}/dynamicgpu-vfio-verify" /usr/bin/dynamicgpu-vfio-verify 755

    add_file "${initrd_src}/dynamicgpu-vfio-ids.service" \
        /etc/systemd/system/dynamicgpu-vfio-ids.service 644
    add_file "${initrd_src}/dynamicgpu-vfio-verify.service" \
        /etc/systemd/system/dynamicgpu-vfio-verify.service 644

    add_file "${initrd_src}/systemd-modules-load.service.d/dynamicgpu-vfio-order.conf" \
        /etc/systemd/system/systemd-modules-load.service.d/dynamicgpu-vfio-order.conf 644
    add_file "${initrd_src}/systemd-udevd.service.d/dynamicgpu-vfio-order.conf" \
        /etc/systemd/system/systemd-udevd.service.d/dynamicgpu-vfio-order.conf 644
    add_file "${initrd_src}/systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf" \
        /etc/systemd/system/systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf 644
    add_file "${initrd_src}/initrd.target.d/dynamicgpu-vfio-verify.conf" \
        /etc/systemd/system/initrd.target.d/dynamicgpu-vfio-verify.conf 644
}

help() {
    cat <<HELPEOF
Install DynamicGPU VFIO IDs and systemd initrd ordering into this image only.
HELPEOF
}
```

Mode `644` is sufficient for the hook; mkinitcpio sources it. Do not create a runtime hook. This host boots a systemd initramfs.

### `/etc/mkinitcpio-vfio.conf`

```conf
# DynamicGPU Phase 4D VFIO / Windows VM initramfs
MODULES=(vfio_pci vfio vfio_iommu_type1)
BINARIES=()
FILES=()
HOOKS=(base systemd autodetect microcode modconf dynamicgpu-vfio kms keyboard sd-vconsole block filesystems fsck)
```

`mkinitcpio -c /etc/mkinitcpio-vfio.conf` disables `/etc/mkinitcpio.conf.d` drop-ins. Place `dynamicgpu-vfio` after `modconf`.

### `/etc/mkinitcpio.conf`

Change only the `MODULES` line. Leave `HOOKS`, `FILES`, and `BINARIES` unchanged.

```conf
MODULES=()
BINARIES=()
FILES=()
HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)
```

### `/etc/mkinitcpio.d/linux.preset`

Install this only after both staged images have been inspected and promoted. Do not add the fallback or keep images.

```text
# mkinitcpio preset file for the 'linux' package

ALL_kver="/boot/vmlinuz-linux"

PRESETS=('default' 'vfio')

default_image="/boot/initramfs-linux.img"

vfio_config="/etc/mkinitcpio-vfio.conf"
vfio_image="/boot/initramfs-linux-vfio.img"
vfio_kver="/boot/vmlinuz-linux"
```

Later kernel updates may use `mkinitcpio -p linux` only after this preset is installed and both rebuilt images are inspected before reboot.

### `/etc/grub.d/40_custom`

Keep the file executable. Keep the `exec tail` line. Keep the fallback entry unchanged. Append the VFIO entry.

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

`dynamicgpu.mode=vm` is a userspace marker. It does not bind devices. Do not add `vfio-pci.ids=` to any command line.

## Exact command sequence

Run these only after explicit approval. Stop at the first failed check. Do not reboot in the same unattended step as image generation.

Privileged commands need root. The current session may stay up through file and image work. Do not change live PCI bindings.

### Step 0. Confirm the live baseline

```bash
cat /proc/cmdline
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
cat /sys/class/drm/card*-eDP-1/status
ls /sys/kernel/iommu_groups/12/devices
sha256sum /boot/initramfs-linux.img /boot/initramfs-linux-pre-vfio.img /boot/vmlinuz-linux /boot/intel-ucode.img /boot/grub/grub.cfg
df -h /boot
```

Expected:

```text
i915
nvidia
snd_hda_intel
connected
0000:02:00.0
0000:02:00.1
66a0baf4945ae0bc475b8707fdd3fd373ddb42b9f345a32bdb99f1bb799df982  /boot/initramfs-linux.img
59889532e47f81d4d8a04870536ebbb54e4690ff5def99af316933df800e9142  /boot/initramfs-linux-pre-vfio.img
```

Abort if Intel is not on `i915`, the internal panel is not connected, or `/boot` has less than 450 MiB free.

### Step 1. Create backups

```bash
install -d -m 700 /root/dynamicgpu-phase4d-backup
cp -a /boot/initramfs-linux.img /root/dynamicgpu-phase4d-backup/
cp -a /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4d-backup/
cp -a /boot/vmlinuz-linux /root/dynamicgpu-phase4d-backup/
cp -a /boot/intel-ucode.img /root/dynamicgpu-phase4d-backup/
cp -a /boot/grub/grub.cfg /root/dynamicgpu-phase4d-backup/
cp -a /etc/mkinitcpio.conf /root/dynamicgpu-phase4d-backup/
cp -a /etc/mkinitcpio.d/linux.preset /root/dynamicgpu-phase4d-backup/
cp -a /etc/default/grub /root/dynamicgpu-phase4d-backup/
cp -a /etc/grub.d/40_custom /root/dynamicgpu-phase4d-backup/
cp -a /etc/modprobe.d/dynamicgpu-vfio.conf /root/dynamicgpu-phase4d-backup/
cp -a /usr/lib/modprobe.d/nvidia-utils.conf /root/dynamicgpu-phase4d-backup/
sha256sum /root/dynamicgpu-phase4d-backup/*
cmp /boot/initramfs-linux.img /root/dynamicgpu-phase4d-backup/initramfs-linux.img
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4d-backup/initramfs-linux-pre-vfio.img
```

Expected: both `cmp` commands succeed with no output.

### Step 2. Preserve the current known-good VFIO image

```bash
cp -a /boot/initramfs-linux.img /boot/initramfs-linux-vfio-keep.img
cmp /boot/initramfs-linux.img /boot/initramfs-linux-vfio-keep.img
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4d-backup/initramfs-linux-pre-vfio.img
sha256sum /boot/initramfs-linux-vfio-keep.img
```

Expected keep hash:

```text
66a0baf4945ae0bc475b8707fdd3fd373ddb42b9f345a32bdb99f1bb799df982  /boot/initramfs-linux-vfio-keep.img
```

Do not copy the current image onto `/boot/initramfs-linux-vfio.img` yet. That destination is reserved for the inspected rebuilt VFIO image. The keep image is the bootable preservation copy.

### Step 3. Install isolated VFIO sources

Create the directories and files listed above under `/etc/dynamicgpu/` and `/etc/initcpio/install/dynamicgpu-vfio`, plus `/etc/mkinitcpio-vfio.conf`.

```bash
install -d -m 755 /etc/dynamicgpu/modprobe.d /etc/dynamicgpu/initrd
install -d -m 755 /etc/dynamicgpu/initrd/systemd-modules-load.service.d
install -d -m 755 /etc/dynamicgpu/initrd/systemd-udevd.service.d
install -d -m 755 /etc/dynamicgpu/initrd/systemd-udev-trigger.service.d
install -d -m 755 /etc/dynamicgpu/initrd/initrd.target.d
chmod 755 /etc/dynamicgpu/initrd/dynamicgpu-vfio-ids /etc/dynamicgpu/initrd/dynamicgpu-vfio-verify
chmod 644 /etc/initcpio/install/dynamicgpu-vfio /etc/mkinitcpio-vfio.conf
```

Confirm the sources exist and the host systemd tree is still free of DynamicGPU units:

```bash
test -r /etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf
test -x /etc/dynamicgpu/initrd/dynamicgpu-vfio-ids
test -x /etc/dynamicgpu/initrd/dynamicgpu-vfio-verify
test ! -e /etc/systemd/system/dynamicgpu-vfio-ids.service
test ! -e /etc/systemd/system/systemd-udevd.service.d/dynamicgpu-vfio-order.conf
grep -qx 'options vfio-pci ids=10de:2d59,10de:22eb' /etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf
! grep -q softdep /etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf
```

Do not rebuild yet. Do not copy these units into `/etc/systemd/system/`.

### Step 4. Remove global VFIO capture

```bash
rm -f /etc/modprobe.d/dynamicgpu-vfio.conf
test ! -e /etc/modprobe.d/dynamicgpu-vfio.conf
grep -R "10de:2d59\|10de:22eb\|vfio-pci ids\|softdep nvidia pre: vfio-pci\|softdep snd_hda_intel pre: vfio-pci" \
  /etc/modprobe.d /usr/lib/modprobe.d /run/modprobe.d /usr/local/lib/modprobe.d || true
```

Expected: the `grep -R` command prints nothing.

The current default image still contains the old ID file. Until that image is replaced, a reboot of `Arch Linux` still isolates VFIO.

### Step 5. Convert the default mkinitcpio config to Linux GPU mode

Set `MODULES=()` in `/etc/mkinitcpio.conf`. Leave `HOOKS` unchanged.

```bash
grep -n '^MODULES=\|^HOOKS=' /etc/mkinitcpio.conf
```

Expected:

```text
MODULES=()
HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)
```

### Step 6. Build the Linux GPU image to a staging path

```bash
rm -f /boot/initramfs-linux-gpu.new
mkinitcpio -c /etc/mkinitcpio.conf -g /boot/initramfs-linux-gpu.new
```

Do not write `/boot/initramfs-linux.img` in this step.

Inspect:

```bash
lsinitcpio /boot/initramfs-linux-gpu.new | grep -E 'vfio|dynamicgpu-vfio|nvidia.ko|snd-hda-intel|i915.ko|MODULES.conf|modprobe.d|dynamicgpu-vfio-order|dynamicgpu-vfio-ids|dynamicgpu-vfio-verify'
mkdir -p /tmp/dg-p4d-gpu
(cd /tmp/dg-p4d-gpu && lsinitcpio -x /boot/initramfs-linux-gpu.new)
echo '--- MODULES.conf ---'
cat /tmp/dg-p4d-gpu/etc/modules-load.d/MODULES.conf
echo '--- image modprobe ---'
ls /tmp/dg-p4d-gpu/etc/modprobe.d
grep -R "10de:2d59\|10de:22eb\|vfio-pci ids\|dynamicgpu" /tmp/dg-p4d-gpu/etc/modprobe.d /tmp/dg-p4d-gpu/usr/lib/modprobe.d || true
echo '--- units ---'
ls /tmp/dg-p4d-gpu/etc/systemd/system 2>/dev/null || true
find /tmp/dg-p4d-gpu/etc/systemd/system -name '*dynamicgpu*' -o -name '*vfio-order*'
grep -E 'blacklist nouveau|blacklist nova_core|blacklist nova_drm' /tmp/dg-p4d-gpu/usr/lib/modprobe.d/nvidia-utils.conf
```

Linux GPU staging pass conditions:

- `MODULES.conf` contains no `vfio_pci`, `vfio`, or `vfio_iommu_type1`
- no `etc/modprobe.d/dynamicgpu-vfio.conf`
- no `10de:2d59` or `10de:22eb`
- no `dynamicgpu-vfio-ids.service`
- no `dynamicgpu-vfio-verify.service`
- no `dynamicgpu-vfio-order.conf`
- `i915.ko.zst` present
- `nvidia.ko` absent
- `snd-hda-intel.ko` absent
- `nouveau` blacklist present

If any check fails, leave `/boot/initramfs-linux.img` unchanged and stop.

### Step 7. Promote the Linux GPU image

Only after every Linux GPU staging check passes:

```bash
mv /boot/initramfs-linux-gpu.new /boot/initramfs-linux.img
cmp /boot/initramfs-linux-vfio-keep.img /root/dynamicgpu-phase4d-backup/initramfs-linux.img
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4d-backup/initramfs-linux-pre-vfio.img
sha256sum /boot/initramfs-linux.img /boot/initramfs-linux-vfio-keep.img
```

Expected: keep and fallback hashes remain the backup hashes. The new default image hash must differ from the keep hash.

At this point the default GRUB entry loads Linux GPU mode. Do not reboot until GRUB has been regenerated and inspected, unless recovery is required.

### Step 8. Build the VFIO image to a staging path

```bash
rm -f /boot/initramfs-linux-vfio.new
mkinitcpio -c /etc/mkinitcpio-vfio.conf -g /boot/initramfs-linux-vfio.new
```

Inspect:

```bash
lsinitcpio /boot/initramfs-linux-vfio.new | grep -E 'vfio|dynamicgpu-vfio|nvidia.ko|snd-hda-intel|i915.ko|MODULES.conf|modprobe.d|dynamicgpu-vfio-order|dynamicgpu-vfio-ids|dynamicgpu-vfio-verify'
mkdir -p /tmp/dg-p4d-vfio
(cd /tmp/dg-p4d-vfio && lsinitcpio -x /boot/initramfs-linux-vfio.new)
echo '--- MODULES.conf ---'
cat /tmp/dg-p4d-vfio/etc/modules-load.d/MODULES.conf
echo '--- ID file ---'
cat /tmp/dg-p4d-vfio/etc/modprobe.d/dynamicgpu-vfio.conf
echo '--- drop-ins ---'
cat /tmp/dg-p4d-vfio/etc/systemd/system/systemd-modules-load.service.d/dynamicgpu-vfio-order.conf
cat /tmp/dg-p4d-vfio/etc/systemd/system/systemd-udevd.service.d/dynamicgpu-vfio-order.conf
cat /tmp/dg-p4d-vfio/etc/systemd/system/systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf
cat /tmp/dg-p4d-vfio/etc/systemd/system/initrd.target.d/dynamicgpu-vfio-verify.conf
echo '--- units ---'
cat /tmp/dg-p4d-vfio/etc/systemd/system/dynamicgpu-vfio-ids.service
cat /tmp/dg-p4d-vfio/etc/systemd/system/dynamicgpu-vfio-verify.service
ls -l /tmp/dg-p4d-vfio/usr/bin/dynamicgpu-vfio-ids /tmp/dg-p4d-vfio/usr/bin/dynamicgpu-vfio-verify
```

Expected `MODULES.conf`:

```text
vfio_pci
vfio
vfio_iommu_type1
```

Expected ID file:

```text
options vfio-pci ids=10de:2d59,10de:22eb
```

VFIO staging pass conditions:

- `MODULES.conf` lists the three VFIO modules
- ID file contains exactly `options vfio-pci ids=10de:2d59,10de:22eb`
- ID file contains no Intel ID and no softdep
- ids, verify, and all four drop-ins are present
- helper binaries are executable
- `vfio-pci.ko.zst`, `vfio.ko.zst`, and `vfio_iommu_type1.ko.zst` are present
- `nvidia.ko`, `nvidia-drm.ko`, `nvidia-modeset.ko`, and `snd-hda-intel.ko` are absent
- `i915.ko.zst` is present
- `nouveau` blacklist is present

If any check fails, do not create or replace `/boot/initramfs-linux-vfio.img`. The keep image remains the known-good VFIO ramdisk.

### Step 9. Promote the VFIO image

```bash
mv /boot/initramfs-linux-vfio.new /boot/initramfs-linux-vfio.img
cmp /boot/initramfs-linux-vfio-keep.img /root/dynamicgpu-phase4d-backup/initramfs-linux.img
sha256sum /boot/initramfs-linux-vfio.img /boot/initramfs-linux-vfio-keep.img
```

The rebuilt VFIO image hash will differ from the keep hash because the ID file no longer contains softdeps and the image now contains the ordering units.

### Step 10. Add the VFIO GRUB entry and regenerate GRUB

Update `/etc/grub.d/40_custom` as specified. Confirm it is executable.

```bash
chmod 755 /etc/grub.d/40_custom
grub-mkconfig -o /boot/grub/grub.cfg
grep -n "menuentry \|linux[[:space:]]\|initrd[[:space:]]\|@WINDOWS_ESP_UUID@\|bootmgfw\|dynamicgpu.mode\|set default" /boot/grub/grub.cfg
grep -n '^GRUB_DEFAULT=' /etc/default/grub
```

Expected GRUB pass:

- `set default="0"`
- `GRUB_DEFAULT=0`
- default `Arch Linux` loads `/vmlinuz-linux` and `/initramfs-linux.img`
- default command line has no `dynamicgpu.mode=vm`
- VFIO entry loads `/initramfs-linux-vfio.img` and contains `dynamicgpu.mode=vm`
- fallback entry still loads `/initramfs-linux-pre-vfio.img`
- Windows entry still searches UUID `@WINDOWS_ESP_UUID@` and chainloads `/efi/Microsoft/Boot/bootmgfw.efi`
- `UEFI Firmware Settings` remains present

If GRUB inspection fails, restore the backup `grub.cfg` and `40_custom`.

### Step 11. Install the dual-image preset

Only after both promoted images and GRUB have passed inspection:

```bash
# write the preset contents from this runbook
cat /etc/mkinitcpio.d/linux.preset
```

Expected: `PRESETS=('default' 'vfio')`. Do not run `mkinitcpio -p linux` in this first migration.

### Step 12. First approved boot: Linux GPU mode

This reboot is a separate approval.

```bash
# after reboot of the default Arch Linux entry
cat /proc/cmdline
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
ls -l /dev/dri/by-path/pci-0000:02:00.0-card /dev/nvidiactl
nvidia-smi
cat /sys/class/drm/card*-eDP-1/status
grep -R "10de:2d59\|10de:22eb\|vfio-pci ids" /etc/modprobe.d /usr/lib/modprobe.d /run/modprobe.d || true
journalctl -b -k | grep -E 'vfio_pci: add|NVRM|nvidia|snd_hda_intel|i915'
glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __VK_LAYER_NV_optimus=NVIDIA_only vulkaninfo --summary | grep deviceName
```

Expected:

```text
# no dynamicgpu.mode=vm
i915
nvidia
snd_hda_intel
# nvidia-smi reports RTX 5060
connected
# grep -R of VFIO IDs prints nothing
# default GL remains Intel
# PRIME uses the RTX 5060
```

If this boot fails, use `Arch Linux pre-VFIO fallback`. Do not start a VM.

### Step 13. Second approved boot: VFIO mode

Only after Linux GPU mode is verified.

```bash
# after reboot of Arch Linux VFIO / Windows VM mode
cat /proc/cmdline
systemctl status dynamicgpu-vfio-ids.service dynamicgpu-vfio-verify.service --no-pager
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
lspci -nnk -s 02:00.0
lspci -nnk -s 02:00.1
ls /dev/dri/by-path/pci-0000:02:00.0-card /dev/nvidiactl
cat /sys/class/drm/card*-eDP-1/status
journalctl -b -o short-precise | grep -E 'dynamicgpu-vfio|Load Kernel Modules|Coldplug All udev Devices|vfio_pci: add|initrd.target|Switching root'
```

Expected:

```text
# command line contains dynamicgpu.mode=vm
# both DynamicGPU units succeeded
i915
vfio-pci
vfio-pci
# NVIDIA DRM and /dev/nvidiactl absent
connected
```

Journal order must be:

```text
dynamicgpu-vfio-ids
Finished Load Kernel Modules
Finished Coldplug All udev Devices
dynamicgpu-vfio-verify
Switching root
```

`Finished Load Kernel Modules` must appear before `Finished Coldplug All udev Devices`. `systemd-modules-load` finishing is not itself proof that both functions are bound.

If only one NVIDIA function is on `vfio-pci`, the boot failed. Do not start a VM.

## Failure handling during later boots

The VM must never start unless both functions are verified on `vfio-pci`. Initrd verification is necessary and not sufficient. Userspace must verify again immediately before any later VM start.

### VFIO modules fail to load

`dynamicgpu-vfio-ids.service` or `systemd-modules-load.service` fails. udevd and udev-trigger do not start because they `Require` modules-load. Root-device discovery fails. `initrd.target` does not complete. Switch-root does not occur. Recovery is reboot to Linux GPU mode or fallback.

### One NVIDIA function fails to bind

Verify sees any result other than both functions on `vfio-pci` and Intel on `i915`. Verify fails. `initrd.target` fails. Switch-root does not occur. A partial bind is a failed VFIO boot.

### PCI coldplug starts prematurely

Inspection must refuse to promote a VFIO image that lacks the udevd or udev-trigger drop-ins. If premature coldplug still occurs, verify fails unless both functions still ended on `vfio-pci`. Switch-root remains gated. VM start remains forbidden.

### Verification fails

No switch-root, no SDDM, no VM. Reboot to a known-good entry.

### VFIO image is missing or corrupt

The VFIO GRUB entry fails to boot. Default Linux GPU, fallback, and the keep image remain available. Edit the VFIO initrd line to `/intel-ucode.img /initramfs-linux-vfio-keep.img` if the old proven image is required.

## Rollback commands

### Fast recovery if a new image fails to boot

1. Open the GRUB menu.
2. Select `Arch Linux pre-VFIO fallback`.
3. If the default Linux GPU image is bad and fallback is missing, edit a GRUB entry and set:
   ```text
   initrd /intel-ucode.img /initramfs-linux-pre-vfio.img
   ```
4. If the new VFIO image cannot boot and the old isolation image is required, edit a GRUB entry and set:
   ```text
   initrd /intel-ucode.img /initramfs-linux-vfio-keep.img
   ```

These recoveries do not need the new VFIO image.

### Full configuration rollback from a successful boot

```bash
cp -a /root/dynamicgpu-phase4d-backup/mkinitcpio.conf /etc/mkinitcpio.conf
cp -a /root/dynamicgpu-phase4d-backup/linux.preset /etc/mkinitcpio.d/linux.preset
cp -a /root/dynamicgpu-phase4d-backup/40_custom /etc/grub.d/40_custom
cp -a /root/dynamicgpu-phase4d-backup/dynamicgpu-vfio.conf /etc/modprobe.d/dynamicgpu-vfio.conf
cp -a /root/dynamicgpu-phase4d-backup/initramfs-linux.img /boot/initramfs-linux.img
cp -a /root/dynamicgpu-phase4d-backup/grub.cfg /boot/grub/grub.cfg
rm -f /etc/mkinitcpio-vfio.conf
rm -f /etc/initcpio/install/dynamicgpu-vfio
rm -rf /etc/dynamicgpu
rm -f /boot/initramfs-linux-vfio.img
rm -f /boot/initramfs-linux-vfio-keep.img
rm -f /boot/initramfs-linux-gpu.new
rm -f /boot/initramfs-linux-vfio.new
cmp /boot/initramfs-linux.img /root/dynamicgpu-phase4d-backup/initramfs-linux.img
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4d-backup/initramfs-linux-pre-vfio.img
```

Keep `/boot/initramfs-linux-pre-vfio.img`. Keep the backup directory until the restored boot is verified. If the backup `grub.cfg` is stale after a later kernel change, restore `40_custom` and regenerate GRUB instead of copying the old `grub.cfg`.

Restored default boot is again the current VFIO isolation image.

## Approval checklist

Every item below requires a separate explicit approval before it is performed. This task approves none of them.

### Destructive or host-mutating actions

- [ ] Create `/root/dynamicgpu-phase4d-backup/` and copy boot, GRUB, mkinitcpio, and VFIO files into it
- [ ] Copy the current default image to `/boot/initramfs-linux-vfio-keep.img`
- [ ] Create `/etc/dynamicgpu/` sources, the mkinitcpio hook, and `/etc/mkinitcpio-vfio.conf`
- [ ] Delete `/etc/modprobe.d/dynamicgpu-vfio.conf`
- [ ] Set `MODULES=()` in `/etc/mkinitcpio.conf`
- [ ] Generate `/boot/initramfs-linux-gpu.new`
- [ ] Promote the Linux GPU staging image onto `/boot/initramfs-linux.img`
- [ ] Generate `/boot/initramfs-linux-vfio.new`
- [ ] Promote the VFIO staging image onto `/boot/initramfs-linux-vfio.img`
- [ ] Modify `/etc/grub.d/40_custom`
- [ ] Run `grub-mkconfig -o /boot/grub/grub.cfg`
- [ ] Replace `/etc/mkinitcpio.d/linux.preset` with the dual-image preset
- [ ] Delete staging leftovers after successful promotion
- [ ] Full rollback copies and deletions, if recovery is required

### Reboot-related actions

- [ ] Reboot into default Linux GPU mode after image and GRUB inspection
- [ ] Reboot into VFIO mode after Linux GPU mode is verified
- [ ] Reboot into fallback or a manually edited keep/fallback initrd if a new image fails
- [ ] Reboot after full rollback

### Explicitly not approved by this runbook

- [ ] Start a VM
- [ ] Change live PCI bindings or `driver_override`
- [ ] Force-unbind NVIDIA
- [ ] Kill desktop processes
- [ ] Overwrite `/boot/initramfs-linux-pre-vfio.img`
- [ ] Put VFIO IDs on the kernel command line
- [ ] Install VFIO drop-ins into host `/etc/systemd/system/`
- [ ] Run `mkinitcpio -p linux` during the first migration

## Remaining risks

- Kernel PCI enumeration still happens before VFIO modules load. This runbook controls driver bind, not enumeration.
- `vfio-pci.ids=` still applies only at first `vfio_pci` insert.
- `nouveau` must remain blacklisted.
- A future hook or module-path change could put competing drivers into the VFIO image. Inspection remains mandatory.
- Fallback recovery becomes a reliable NVIDIA path only after the global root VFIO file is removed.
- NVIDIA external-display activation and MUX routing remain unverified.
- This runbook does not install a hypervisor or start a guest.

## GO / NO-GO

**GO** to implement this runbook later, with VFIO-only initrd units, staged image promotion, preserved recovery images, and fail-closed verification before switch-root and before any VM start.

**NO-GO** to implement, rebuild, regenerate GRUB, or reboot in this task.

**NO-GO** to start a VM unless both `0000:02:00.0` and `0000:02:00.1` are verified on `vfio-pci` after a successful VFIO boot.
