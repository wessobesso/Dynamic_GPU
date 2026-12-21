# Phase 2D early VFIO isolation rollback

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** rollback instructions only  
**Host changes applied:** none  
**Current boot state:** unchanged from pre-plan inspection  

This document is the exact rollback path for the Phase 2D isolation experiment described in `docs/history/reports/phase2/early-vfio-change-plan.md`.

No Phase 2D change has been applied yet. If the experiment is never applied, no rollback is required.

## When to roll back

Roll back if any of these happen after the approved experiment:

- the internal panel is dark or unstable
- Intel `0000:00:02.0` is no longer on `i915`
- SDDM or KDE fails to start
- the machine does not reach a usable Arch boot
- GPU or audio binds to `nvidia`, `snd_hda_intel`, `nouveau`, or remains unbound
- the operator wants the pre-experiment NVIDIA boot restored

Successful isolation is not by itself a failure. After a successful isolation boot, Linux NVIDIA rendering is expected to be unavailable until a later phase. Roll back only for boot, display, or binding failure, or when the experiment is finished and the previous configuration must be restored.

## Recovery assets that must exist before the experiment

These files are created during the approved apply sequence. They do not exist today.

| Asset | Path | Purpose |
| --- | --- | --- |
| Pre-change initramfs copy | `/boot/initramfs-linux-pre-vfio.img` | Boot the old ramdisk from GRUB |
| Config backups | `/root/dynamicgpu-phase2d-backup/` | Restore mkinitcpio, modprobe, GRUB, and presets |
| Fallback GRUB entry | `Arch Linux pre-VFIO fallback` | Manual boot of the old ramdisk |

Backup directory contents:

```text
/root/dynamicgpu-phase2d-backup/initramfs-linux.img
/root/dynamicgpu-phase2d-backup/vmlinuz-linux
/root/dynamicgpu-phase2d-backup/intel-ucode.img
/root/dynamicgpu-phase2d-backup/grub.cfg
/root/dynamicgpu-phase2d-backup/mkinitcpio.conf
/root/dynamicgpu-phase2d-backup/linux.preset
/root/dynamicgpu-phase2d-backup/grub.default
/root/dynamicgpu-phase2d-backup/40_custom
/root/dynamicgpu-phase2d-backup/nvidia-utils.conf
```

Do not delete `/boot/initramfs-linux-pre-vfio.img` until rollback is complete and the restored default boot has been verified.

## Fast rollback: boot the preserved image

Use this when the new default boot fails, or when the internal display is unavailable.

1. Power on and open the GRUB menu. The current timeout style is a visible menu with a 5 second timeout.
2. Select `Arch Linux pre-VFIO fallback`.
3. Confirm the internal panel comes up on Intel.
4. After login, restore the configuration files as described below, then rebuild the default initramfs.

The fallback entry uses:

```text
linux  /vmlinuz-linux root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet
initrd /intel-ucode.img /initramfs-linux-pre-vfio.img
```

That ramdisk is the pre-experiment image. It does not load VFIO modules from `MODULES`, and it does not contain `/etc/modprobe.d/dynamicgpu-vfio.conf`. Booting it returns the machine to the current NVIDIA host-driver path after switch-root.

If the GRUB menu is missing the fallback entry, edit the default Arch entry at boot:

1. Highlight `Arch Linux`.
2. Press `e`.
3. Change `initrd /intel-ucode.img /initramfs-linux.img` to `initrd /intel-ucode.img /initramfs-linux-pre-vfio.img`.
4. Boot with Ctrl-x or F10.

Do not change the Windows menu entries. Do not change EFI boot order.

## Full configuration rollback

Perform this from a successful boot, preferably the fallback entry if the default VFIO image is bad.

### 1. Restore configuration files

```text
cp -a /root/dynamicgpu-phase2d-backup/mkinitcpio.conf /etc/mkinitcpio.conf
cp -a /root/dynamicgpu-phase2d-backup/linux.preset /etc/mkinitcpio.d/linux.preset
cp -a /root/dynamicgpu-phase2d-backup/grub.default /etc/default/grub
cp -a /root/dynamicgpu-phase2d-backup/40_custom /etc/grub.d/40_custom
rm -f /etc/modprobe.d/dynamicgpu-vfio.conf
```

Expected restored values:

- `/etc/mkinitcpio.conf` `MODULES=()`
- `/etc/mkinitcpio.conf` `HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)`
- `/etc/modprobe.d/` contains no DynamicGPU file
- `/etc/grub.d/40_custom` contains no fallback menuentry
- `/usr/lib/modprobe.d/nvidia-utils.conf` remains the package file that blacklists `nouveau`

If `/etc/modprobe.d` becomes empty again, leave the empty directory in place. That is the current state.

### 2. Restore or rebuild the default initramfs

Preferred restore of the exact pre-change image:

```text
cp -a /boot/initramfs-linux-pre-vfio.img /boot/initramfs-linux.img
cmp /boot/initramfs-linux-pre-vfio.img /boot/initramfs-linux.img
```

Alternate rebuild from the restored config:

```text
mkinitcpio -p linux
```

Use the copy restore when the goal is to recover the exact previous image. Use the rebuild when the restored config is in place and a fresh image is acceptable.

Do not rebuild while `/etc/mkinitcpio.conf` or `/etc/modprobe.d/dynamicgpu-vfio.conf` still contain the experiment changes.

### 3. Restore GRUB

If the backup `grub.cfg` is still valid for the current kernel and ESP:

```text
cp -a /root/dynamicgpu-phase2d-backup/grub.cfg /boot/grub/grub.cfg
```

Otherwise regenerate from restored templates:

```text
grub-mkconfig -o /boot/grub/grub.cfg
```

Confirm the default Arch entry again uses:

```text
initrd  /intel-ucode.img /initramfs-linux.img
```

Confirm the fallback entry is gone after a full rollback. Keep the fallback entry until the restored default boot has succeeded once, if the operator wants one extra recovery boot.

### 4. Reboot the restored default entry

Reboot and choose `Arch Linux`.

Verify:

```text
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
# Expected after full rollback:
# i915
# nvidia
# snd_hda_intel

ls /dev/dri/by-path/pci-0000:00:02.0-card
ls /dev/dri/by-path/pci-0000:02:00.0-card
nvidia-smi
cat /proc/cmdline
lsmod | grep -E '^vfio' || echo 'vfio modules not loaded'
```

Pass criteria for full rollback:

1. Internal panel is lit on Intel.
2. GPU is on `nvidia`.
3. Audio is on `snd_hda_intel`.
4. NVIDIA DRM nodes exist again.
5. `nvidia-smi` sees the RTX 5060.
6. Command line is unchanged from the pre-experiment value.
7. Default initramfs no longer contains VFIO modules or `dynamicgpu-vfio.conf`.

### 5. Optional cleanup after a verified rollback

Only after the restored default boot is verified:

```text
rm -f /boot/initramfs-linux-pre-vfio.img
```

Keep `/root/dynamicgpu-phase2d-backup/` until the operator no longer needs the copied files.

## Emergency cases

### Internal panel dark on the VFIO image

1. Reboot.
2. Boot `Arch Linux pre-VFIO fallback`, or edit the GRUB `initrd` line to use `/initramfs-linux-pre-vfio.img`.
3. Do not continue with the VFIO image.
4. Perform the full configuration rollback.

### Fallback image missing or GRUB menu broken

1. Use a live USB if the installed system cannot boot.
2. Mount the Arch root and ESP.
3. Restore `/boot/initramfs-linux.img` from `/root/dynamicgpu-phase2d-backup/initramfs-linux.img` or from `/boot/initramfs-linux-pre-vfio.img`.
4. Restore `/etc/mkinitcpio.conf`, remove `/etc/modprobe.d/dynamicgpu-vfio.conf`, and restore `/etc/grub.d/40_custom`.
5. If needed, chroot and run `mkinitcpio -p linux` and `grub-mkconfig -o /boot/grub/grub.cfg`.

Arch root UUID remains `@ROOT_UUID@`. ESP UUID remains `@ESP_UUID@`.

### Windows boot entry disturbed

This experiment must not change Windows. If the GRUB menu loses `Windows Boot Manager (on /dev/nvme0n1p1)`, regenerate GRUB from the restored `/etc/default/grub` and `/etc/grub.d` files. Do not rewrite the Windows EFI binary.

Firmware boot menu can still start `Windows Boot Manager` directly from `Boot0000` or `Boot0003`.

### Isolation succeeded, but NVIDIA must be used before a later grant phase exists

Phase 2D has no DynamicGPU daemon and no approved host-driver rebind procedure. The supported way to get Linux NVIDIA back after this experiment is full rollback and reboot into the pre-VFIO configuration.

Do not live-unbind `vfio-pci` as an informal substitute for rollback during this phase.

## What rollback does not do

- It does not reset the GPU.
- It does not start or stop a virtual machine.
- It does not kill desktop processes to force a driver change.
- It does not modify Windows.
- It does not require SDDM, KWin, or Xwayland configuration changes, because Phase 2D does not change those files.

## Current-task status

No rollback action is required now. The host remains on:

- GPU driver `nvidia`
- audio driver `snd_hda_intel`
- Intel driver `i915`
- default image `/boot/initramfs-linux.img`
- no `/boot/initramfs-linux-pre-vfio.img`
- no `/etc/modprobe.d/dynamicgpu-vfio.conf`
