# Phase 4 revised ownership architecture

> **Historical document (status updated 2026-12-20).** Its conclusions about live switching are outdated: switching without a reboot, guest GPU use and guest GPU performance have since been verified on this machine. See the [verification record](../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** design only. Read-only inspection of the live host.  
**Configuration changes:** none  
**Initramfs rebuilt:** no  
**Driver bindings changed:** no  
**Reboot:** no  
**VM started:** no  

This document replaces the earlier live-transfer designs. DynamicGPU will not switch the RTX 5060 between Linux and a Windows VM while KWin, Xwayland, or the user session stay running. Phase 3C already established that live reverse release is unsupported on this host. The reliable design is two reboot-selected operating modes.

Host: Lenovo Legion 5 16IAX10, Intel Core Ultra 9 275HX + NVIDIA RTX 5060 Laptop GB206M, Arch Linux, KDE Plasma Wayland, KWin 6.8.3, NVIDIA open 620.70.06.

## Verdict

**GO for later implementation of this reboot-based dual-mode architecture**, after separate explicit approval of boot configuration changes.

**NO-GO to apply any host change in this task.** This phase is design only.

**NO-GO for live switching** without reboot, logout, or compositor restart. That path remains unsupported.

The architecture is reliable because each mode is established before the desktop starts:

- Linux GPU mode binds `nvidia` and `snd_hda_intel` after switch-root, as a normal Arch NVIDIA boot.
- Windows VM mode binds both IOMMU group 12 functions to `vfio-pci` in initramfs, as the already demonstrated isolation boot.
- Mode changes happen by reboot. They do not unbind a live NVIDIA driver from KWin, Xwayland, leftover SDDM Xorg, or WirePlumber.

Windows 11 passthrough itself is not yet proven on this host. QEMU, libvirt, and OVMF are not installed. The design is GO for the ownership architecture. The first VM start remains a later gated step.

## Why the architecture changed

Confirmed results that this design accepts:

| Result | Status |
| --- | --- |
| Early VFIO isolation of `0000:02:00.0` and `0000:02:00.1` | demonstrated |
| Live VFIO-to-NVIDIA restoration | demonstrated |
| PRIME GLX and Vulkan offload after restoration | demonstrated |
| Live NVIDIA-to-VFIO release while KWin/Xwayland stay up | **NO-GO** |
| KWin live API to drop NVIDIA while `card1` remains present | absent |
| Reliable userspace test that NVIDIA `usage_count == 0` | absent |
| NVIDIA 620.70.06 unbind wait after unlink | can hang |
| Official vGPU, SR-IOV, or MIG on this GPU | unsupported |

The original no-reboot requirement is currently unsupported. This design does not attempt to force it.

## Current host state used by the design

Snapshot taken 2026-12-16 during this read-only investigation.

| Item | Observed value |
| --- | --- |
| Boot | 2026-12-16 18:45, kernel `7.3.4-arch1-2` |
| Command line | `root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` |
| Default GRUB entry | `Arch Linux` → `/boot/initramfs-linux.img` |
| Current default image | VFIO isolation image, rebuilt 2026-12-16 18:42 |
| Recovery image | `/boot/initramfs-linux-pre-vfio.img`, 133 MiB, dated 2026-11-18 |
| Recovery GRUB entry | `Arch Linux pre-VFIO fallback` |
| `/boot` | `/dev/nvme0n1p1`, UUID `@ESP_UUID@`, 708 MiB free |
| Root | UUID `@ROOT_UUID@` |
| Windows | separate disk, EFI UUID `@WINDOWS_ESP_UUID@` |
| GPU now | `0000:02:00.0` on `nvidia`, `driver_override=nvidia` |
| Audio now | `0000:02:00.1` on `snd_hda_intel`, `driver_override=snd_hda_intel` |
| Intel now | `0000:00:02.0` on `i915`, `card0-eDP-1` connected and enabled |
| IOMMU group 12 | only `0000:02:00.0` and `0000:02:00.1` |
| Session | KWin PID 855, Xwayland PID 998, leftover Xorg PID 730, WirePlumber PID 952 |
| SDDM | X11 greeter; leftover rootful Xorg remains after Wayland login |
| Hypervisor stack | `qemu-desktop`, `libvirt`, and `edk2-ovmf` are available in pacman and not installed |
| `nvidia-persistenced` | disabled and inactive |

Current default boot is VM-style isolation. The running session is Linux GPU ownership only because Phase 3 restored the host drivers live. A reboot of the current default `Arch Linux` entry would isolate the GPU again.

Disk names have changed since earlier reports. Use UUIDs, not `nvme0` / `nvme1` names.

## Operating modes

### Mode 1: Linux GPU mode

Intended default.

- Intel `0000:00:02.0` drives KWin and the internal `eDP-1` panel.
- `0000:02:00.0` binds to `nvidia` after switch-root.
- `0000:02:00.1` binds to `snd_hda_intel`.
- NVIDIA PRIME Render Offload is available per application for GLX and Vulkan.
- KWin may open NVIDIA KMS so NVIDIA-connected displays can work.
- Windows does not own the GPU.
- The VM must not start.

This is the historical pre-isolation Arch boot, plus later DynamicGPU verification. It is not a live restoration from VFIO.

### Mode 2: Windows VM mode

Selected only by a separate GRUB entry.

- Initramfs binds both NVIDIA functions to `vfio-pci` before SDDM.
- Intel continues to drive the Linux desktop.
- NVIDIA DRM, `/dev/nvidia*`, and host PRIME are absent.
- After both functions are verified on `vfio-pci`, the Windows VM may receive `0000:02:00.0` and `0000:02:00.1`.
- Linux NVIDIA acceleration is unavailable until the next Linux GPU boot.
- Windows ownership lasts only for that boot and that VM. The next default boot returns the GPU to Linux.

## Architecture diagram

```text
                         firmware / GRUB
                               |
          +--------------------+--------------------+
          |                                         |
   default: Linux GPU mode                   selected: VM mode
   initramfs-linux.img                       initramfs-linux-vfio.img
   no vfio-pci ids                           vfio_pci + ids=10de:2d59,10de:22eb
          |                                         |
          v                                         v
   switch-root                               GPU+audio already on vfio-pci
   udev loads nvidia                         switch-root
   udev loads snd_hda_intel                  nvidia cannot steal bound devices
          |                                         |
          v                                         v
   Intel i915 + NVIDIA host                  Intel i915 only
   SDDM / KWin / Xwayland                    SDDM / KWin / Xwayland on Intel
   PRIME available                           host PRIME unavailable
   optional NVIDIA displays                  NVIDIA outputs dark on Linux
          |                                         |
          v                                         v
   Linux applications                        verify both functions on vfio-pci
                                             then start Windows VM
                                             |
                                             v
                                      guest owns physical GPU
                                      until VM stop + reboot

   recovery, always preserved:
   Arch Linux pre-VFIO fallback -> initramfs-linux-pre-vfio.img
```

Intel `8086:7d67` is never placed in any VFIO ID list.

## Answers to the investigation questions

### 1. Can both modes be selected through separate GRUB entries and initramfs configurations?

**Yes.**

mkinitcpio 42.2 supports alternate config files with `-c`, separate output images with `-g`, and multiple presets. GRUB already boots different ramdisks: the default entry uses `/initramfs-linux.img`, and the fallback entry uses `/initramfs-linux-pre-vfio.img`.

Proposed images:

| Mode | GRUB entry | Initramfs | Kernel command line |
| --- | --- | --- | --- |
| Linux GPU | `Arch Linux` (default) | `/boot/initramfs-linux.img` | unchanged: `root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` |
| Windows VM | `Arch Linux Windows VM mode` | `/boot/initramfs-linux-vfio.img` | same root args plus `dynamicgpu.mode=vm` |
| Recovery | `Arch Linux pre-VFIO fallback` | `/boot/initramfs-linux-pre-vfio.img` | unchanged |

The VM image is the isolation mechanism. `dynamicgpu.mode=vm` is a later userspace marker for verification and VM policy. It is not a substitute for the VFIO initramfs.

Do not select VM mode by adding `vfio-pci.ids=` to the kernel command line. Earlier review already established that command-line IDs are the wrong isolation method on this NVIDIA modesetting host.

A second preset in `/etc/mkinitcpio.d/linux.preset` is required so kernel updates rebuild both operating images. The current pacman hook runs `mkinitcpio -p linux` for this kernel. A manually generated VFIO image that is outside that preset will go stale after the next kernel or `nvidia-open` update.

`/boot` has 708 MiB free. A third 133 MiB image fits.

### 2. Can the default boot mode remain Linux GPU mode while a separate entry selects VFIO?

**Yes. That is the required end state.** It is not the current state.

`GRUB_DEFAULT=0` already selects `Arch Linux`. After implementation, that entry must boot a Linux GPU initramfs. The VM entry is a manual choice, or a one-shot `grub-reboot` selection after explicit confirmation.

The current default image is the opposite: it is the VFIO isolation image. Implementation must change the default image back to a host NVIDIA boot and keep VFIO on the separate image.

### 3. Can the existing fallback initramfs and GRUB configuration be preserved?

**Yes. Preserve both files and the existing fallback menu entry.**

Keep:

- `/boot/initramfs-linux-pre-vfio.img`
- the `Arch Linux pre-VFIO fallback` entry in `/etc/grub.d/40_custom`
- `GRUB_DEFAULT=0`
- the Windows Boot Manager entry
- `GRUB_DISABLE_RECOVERY=true`

Do not overwrite the fallback image with `mkinitcpio -p linux`. Do not enable the stock fallback preset as a replacement for this preserved image.

Important correction to earlier rollback assumptions: the fallback image is no longer a guaranteed Linux NVIDIA boot while `/etc/modprobe.d/dynamicgpu-vfio.conf` remains on the root filesystem.

Verified today:

- the fallback image contains `i915`, empty `MODULES.conf`, no VFIO modules, and no `dynamicgpu-vfio.conf`
- the current root filesystem does contain `/etc/modprobe.d/dynamicgpu-vfio.conf`
- that file sets `options vfio-pci ids=10de:2d59,10de:22eb`
- that file also sets `softdep nvidia pre: vfio-pci` and `softdep snd_hda_intel pre: vfio-pci`
- root udev loads PCI modules through `kmod`, which applies modprobe softdeps and options

After a fallback boot, switch-root still mounts the current root. If udev then loads `nvidia` or `snd_hda_intel`, the softdep can insert `vfio-pci` first with those IDs and claim the still-unbound functions. The preserved fallback still recovers a bootable Intel system if a new ramdisk fails. It must not be described as a reliable NVIDIA restoration path until the global root VFIO IDs and softdeps are removed or gated.

That root-file problem also blocks Linux GPU mode. If the default image stops loading VFIO in initramfs, but the root file remains unchanged, switch-root softdeps can still isolate the GPU. Dual-mode boot therefore requires moving the VFIO IDs out of globally applied `/etc/modprobe.d/`.

### 4. What is the safest transition from Linux GPU mode to VM mode?

**A full reboot into the VM GRUB entry.**

| Transition | Safe on this host? | Why |
| --- | --- | --- |
| Full reboot into VM initramfs | **Yes, preferred** | Isolation already succeeded this way. No live NVIDIA unbind. |
| Logout and stop the complete graphical session | Not sufficient | See question 5. |
| Unload NVIDIA modules after clients exit | Not the supported path | Unbind/unload still depends on unexported NVIDIA usage references and can wait indefinitely. |
| Live unbind while KWin/Xwayland stay up | **No** | Phase 3B/3C NO-GO. |
| Force-unbind or kill desktop processes | **Never** | Violates the safety requirements. |

The same reboot rule applies in reverse. Returning from VM mode to Linux GPU mode is a reboot into the default entry after the VM has stopped. Live VFIO-to-NVIDIA restoration succeeded once, but this architecture does not use live restore as the normal path.

`dynamicgpu boot vm --confirm` may set the next GRUB entry with `grub-reboot`. It must not reboot until a second explicit confirmation. `GRUB_DEFAULT=0` stays unchanged, so a later reboot returns to Linux GPU mode.

### 5. Is a session restart sufficient to guarantee NVIDIA's internal usage_count reaches zero?

**No.**

A logout or KWin restart can close many userspace clients. It does not prove `nvl->usage_count == 0`.

Reasons, from the 620.70.06 inspection:

- `usage_count` is not exported in sysfs, `/proc/driver/nvidia`, or debugfs.
- DRM opens do not increment `usage_count`, but `nvkms_remove()` still requires NVKMS clients to be closed first.
- Kernel `nvidia_dev_get()` references are not the same thing as a visible `/dev/nvidia*` fd.
- `GpuInitOnProbe=2` AUTO keeps an ordinary PCI GPU initialized after probe.
- Empty `lsof`, `fuser`, or `nvidia-smi` output is not a zero-reference proof.
- `nv_pci_remove_helper()` unlinks the GPU, then waits if the count is non-zero. A late put can fail to find the unlinked GPU and wait forever.

A session restart also leaves system processes outside the user session: leftover SDDM Xorg, `nvidia-modprobe` udev actions, and any remaining NVIDIA module state. DynamicGPU must not treat “graphical session stopped” as permission to unbind.

Only a reboot creates a new driver instance with no previous session references. That is why mode changes use reboot.

### 6. What checks can verify GPU and audio ownership before starting the VM?

The VM may start only when every check below passes. Failure of any check refuses `dynamicgpu vm start`.

Identity and group:

```text
0000:02:00.0 vendor:device == 10de:2d59
0000:02:00.1 vendor:device == 10de:22eb
IOMMU group of both functions is the same group
that group contains only those two functions
0000:00:02.0 remains 8086:7d67 on i915
```

Boot and ownership:

```text
/proc/cmdline contains dynamicgpu.mode=vm
driver of 0000:02:00.0 == vfio-pci
driver of 0000:02:00.1 == vfio-pci
/dev/dri/by-path/pci-0000:02:00.0-card does not exist
/dev/dri/by-path/pci-0000:02:00.0-render does not exist
/dev/nvidiactl does not exist
nvidia-smi cannot communicate with an NVIDIA driver
```

Host display:

```text
Intel DRM by-path card and render nodes exist
internal panel is connected and enabled on the Intel device
KWin is running
```

VFIO readiness:

```text
vfio_pci is loaded
/dev/vfio/<group> exists, or the equivalent cdev nodes for both functions exist
no unexpected process already holds the group, unless it is the intended QEMU process after start
libvirt/QEMU XML lists both host devices
```

Negative checks:

```text
refuse if either function is on nvidia, snd_hda_intel, nouveau, or unbound
refuse if only one of the two functions is on vfio-pci
refuse if Intel is not on i915
refuse if the boot is not VM mode
refuse if confirmation is missing
```

`lsof` / `fuser` may be recorded as extra evidence. They are not sufficient by themselves, and they are not a substitute for the driver-binding checks.

Linux GPU mode has a matching verification set: both functions on the host drivers, NVIDIA DRM by-path nodes present, `nvidia-smi` reports the RTX 5060 and GSP firmware, default GL remains Intel, and PRIME offload can use the RTX 5060.

### 7. What recovery mechanism is required if VFIO binding or VM startup fails?

Keep the Intel desktop as the recovery display. Do not reset the GPU automatically. Do not reboot automatically.

| Failure | Required recovery |
| --- | --- |
| VM initramfs fails to boot or internal panel is dark | Reboot and choose `Arch Linux pre-VFIO fallback`, or the default Linux GPU entry if that image is known good. |
| VM boot reaches the desktop, but one or both NVIDIA functions are not on `vfio-pci` | Do not start the VM. Leave Intel running. Report the actual drivers. Reboot into Linux GPU mode or fallback. Do not live-unbind a host-bound GPU. |
| Both functions are on `vfio-pci`, but VM start fails | Stop any partial QEMU process. Leave both functions on `vfio-pci`. Keep the Linux Intel desktop. Do not auto-bind `nvidia` in VM mode. Return to Linux GPU mode by reboot. |
| VM starts, then guest or QEMU crashes | Confirm QEMU no longer holds the group. Leave VFIO binding in place. Reboot to Linux GPU mode when the operator wants host NVIDIA again. |
| Linux GPU boot leaves the GPU on `vfio-pci` | Treat as degraded. Intel desktop may still work. Do not start a VM unless the operator intentionally selected VM mode. Reboot after repairing the Linux GPU image and root modprobe policy. |
| NVIDIA bind succeeds but GSP / `RmInitAdapter` / WPR2 fails | Stop. Keep Intel running. Collect logs. A later reboot or full power cycle is the recovery. Do not retry resets in a loop. |
| Default and VM images both unusable | Boot the preserved fallback image, then restore configs from backup. |

If a VM-mode boot finds the devices unbound before SDDM, a boot-check service may attempt one VFIO bind using IDs stored outside `/etc/modprobe.d`. It must not unbind a device that `nvidia` already claimed after a failed isolation. That case is a failed VM boot, not a live takeover.

Preserve a config backup directory before the first implementation change, as Phase 2D did.

### 8. How should DynamicGPU CLI expose the two modes and report their status?

Keep existing read-only commands. Add mode, boot, verify, and VM commands. Mutating commands require root and an explicit confirmation token.

Proposed surface:

```text
dynamicgpu status
dynamicgpu mode
dynamicgpu inspect
dynamicgpu diagnostics
dynamicgpu verify linux
dynamicgpu verify vm
dynamicgpu boot linux --confirm BOOT-LINUX
dynamicgpu boot vm --confirm BOOT-VM
dynamicgpu vm start --confirm START-VM
dynamicgpu vm stop --confirm STOP-VM
dynamicgpu recover
```

`status` and `mode` remain read-only. They report:

- detected boot mode: `linux`, `vm`, `fallback`, or `unknown`
- requested next boot, if `grub-reboot` has set one
- Intel, GPU, and audio drivers
- IOMMU group membership
- internal panel state
- NVIDIA DRM / `/dev/nvidia*` presence
- whether PRIME is possible
- whether VM start is allowed
- blockers, without attempting repair

`boot linux` and `boot vm` only select the next GRUB entry. They print the required reboot. They reboot only if the operator later confirms reboot separately, or if a future `--reboot --confirm REBOOT` flag is used. They never unbind devices.

`vm start` runs the question 6 checks first. If any check fails, it exits non-zero and starts nothing.

`recover` is advisory in the first implementation: it prints the matching recovery path from question 7. It does not kill processes, reset hardware, or change bindings.

Confirmation tokens are exact strings. Missing or wrong tokens refuse the action.

### 9. Can Linux GPU mode use KWIN_DRM_DEVICES and KWIN_RENDER_NODES to keep KWin Intel-only while preserving PRIME?

**Technically possible for PRIME. Not the default Linux GPU policy.**

PRIME Render Offload uses the NVIDIA userspace driver and render node. It does not require KWin to modeset on NVIDIA. An Intel-only KWin startup policy can therefore preserve PRIME while Linux owns the GPU.

It is not sufficient, and it is not free:

- `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` take effect only when KWin starts.
- `KWIN_DRM_DEVICES` alone is insufficient. GpuManager still opens every render node unless `KWIN_RENDER_NODES` is also set.
- Vulkan enumeration can still open other devices unless separately disabled and then verified.
- `/dev/dri/by-path` names contain colons, and `KWIN_DRM_DEVICES` splits on `:`. A colon-free udev symlink would be required. Card numbers are unstable and must not be used.
- Leftover SDDM Xorg is not constrained by KWin environment variables.
- Intel-only KWin cannot drive displays that exist only as NVIDIA DRM connectors.

Because this architecture no longer needs KWin to release NVIDIA at runtime, Linux GPU mode should leave `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset by default. That lets KWin open NVIDIA KMS and create NVIDIA outputs. Intel remains the compositor GPU because the internal panel is on Intel.

An optional later `linux-render-only` profile may set both variables for users who do not need NVIDIA displays. That profile is not required for reboot-based VM switching, and it must be documented as incompatible with NVIDIA-connected display use.

Do not set session-wide `__NV_PRIME_RENDER_OFFLOAD=1`. Default GL stays Intel. Offload remains per application.

### 10. What are the limitations for NVIDIA-connected external displays?

Current connectors:

| DRM device | PCI | Connectors | Current state |
| --- | --- | --- | --- |
| `card0` | Intel `0000:00:02.0` | `eDP-1`, `DP-1`, `DP-2` | `eDP-1` connected; Intel DP disconnected |
| `card1` | NVIDIA `0000:02:00.0` | `eDP-2`, `DP-3`, `HDMI-A-1` | all disconnected |

Limitations:

- A display that appears only as an NVIDIA connector can be used by Linux only in Linux GPU mode, and only if KWin opened NVIDIA KMS.
- Intel-only `KWIN_DRM_DEVICES` makes those NVIDIA outputs invisible to KWin until KWin restarts with NVIDIA included.
- In VM mode, NVIDIA outputs are unavailable to the Linux desktop. The internal panel must remain on Intel.
- Physical port-to-GPU mapping on this Legion is not fully verified. Some laptop ports may be Intel `DP-1` / `DP-2`. Linux display support must follow the DRM connector that actually appears, identified by PCI path.
- MUX / Advanced Optimus routing is still unknown. If firmware later connects the internal panel to NVIDIA, Intel-primary assumptions fail and the operator must use recovery.
- KWin composites secondary outputs with the primary render device. With the internal panel on Intel, an NVIDIA external display would be scanned out by NVIDIA after a copy from Intel. That is functional and less efficient than compositing on the output GPU.
- This investigation did not connect an external NVIDIA display, so runtime lighting of `HDMI-A-1` or `DP-3` is still unverified.
- Looking Glass or a guest-driven external panel is a later VM display path. It is not required for the ownership architecture.

## Boot-mode flow

### Linux GPU boot

```text
GRUB default: Arch Linux
  load initramfs-linux.img
  do not load vfio_pci ids
  i915 binds Intel
switch-root
  root modprobe policy does not send nvidia through vfio-pci
  udev binds 0000:02:00.0 to nvidia
  udev binds 0000:02:00.1 to snd_hda_intel
dynamicgpu-boot-check.service
  verify host drivers, Intel panel, NVIDIA DRM
SDDM starts
Plasma starts
  KWin opens Intel and, by default, NVIDIA KMS
  applications may use PRIME
dynamicgpu status reports mode=linux
```

### Windows VM boot

```text
operator selects Arch Linux Windows VM mode
  or confirms grub-reboot of that entry
load initramfs-linux-vfio.img
  vfio_pci loads with ids=10de:2d59,10de:22eb
  both unbound NVIDIA functions bind to vfio-pci
  i915 binds Intel
switch-root
  already-bound VFIO devices stay on vfio-pci
dynamicgpu-boot-check.service
  verify both functions on vfio-pci
  if verification fails, mark VM start blocked
SDDM / Plasma start on Intel
dynamicgpu vm start --confirm START-VM
  re-run all VM checks
  start Windows only if both functions are on vfio-pci
```

### Mode change

```text
dynamicgpu boot vm --confirm BOOT-VM
  verify GRUB VM entry and VFIO image exist
  grub-reboot 'Arch Linux Windows VM mode'
  print: reboot required
operator confirms reboot
firmware boots VM mode

dynamicgpu boot linux --confirm BOOT-LINUX
  require VM stopped if currently in VM mode
  grub-reboot 'Arch Linux'
  print: reboot required
```

No mode-change command unbinds PCI devices.

## Ownership state machine

```text
UNKNOWN
  -> DISCOVERING
       |
       +--> LINUX_GPU
       |      host drivers own GPU and audio
       |      PRIME possible
       |      VM start forbidden
       |      boot vm + reboot -> VM_BOOT
       |
       +--> VM_READY
       |      both functions on vfio-pci
       |      Intel desktop up
       |      VM not running
       |      vm start -> VM_RUNNING
       |      boot linux + reboot -> LINUX_BOOT
       |
       +--> VM_RUNNING
       |      QEMU holds IOMMU group 12
       |      Linux PRIME unavailable
       |      vm stop -> VM_READY
       |
       +--> DEGRADED
       |      unexpected binding, missing panel, or failed verification
       |      VM start forbidden
       |      recovery is reboot or fallback
       |
       +--> RECOVERY_REQUIRED
              boot failure, dark internal panel, or inaccessible GPU
```

`LINUX_BOOT` and `VM_BOOT` are reboot transitions. They are not live unbind states.

Daemon restart, if a daemon is added later, must rediscover sysfs state. It must not assume the last requested mode.

## Failure and recovery paths

```text
VM image fails to present Intel panel
  -> reboot fallback or last known good Linux GPU image

VM image boots, VFIO bind incomplete
  -> VM_START blocked
  -> Intel desktop remains
  -> reboot Linux GPU mode after diagnosis
  -> never live-steal from nvidia

VM checks fail
  -> refuse start
  -> print failed checks

VM start fails after checks passed
  -> stop partial guest
  -> leave VFIO binding
  -> reboot to Linux GPU when host NVIDIA is wanted

Linux GPU boot sees vfio-pci
  -> DEGRADED
  -> do not start VM unless this boot was intentional VM mode
  -> repair root modprobe policy and default image

GSP or WPR2 failure after a Linux GPU boot or after a guest
  -> keep Intel
  -> collect NVRM logs
  -> reboot; power cycle if the device stays inaccessible

Internal panel lost
  -> stop
  -> reboot recovery entry
```

Never:

- force-unbind `nvidia`
- kill KWin, Xwayland, SDDM, WirePlumber, or the user session
- start the VM unless both PCI functions are verified on `vfio-pci`
- treat empty `lsof` as unbind proof
- remove the pre-VFIO fallback entry as part of this design

## Required configuration changes

These changes are proposed. They were not applied.

### Preserve first

1. Copy current boot assets to a new backup directory.
2. Keep `/boot/initramfs-linux-pre-vfio.img` untouched.
3. Copy the current proven VFIO image to `/boot/initramfs-linux-vfio.img` before changing the default image.
4. Keep the fallback GRUB entry.

`/boot` currently has room for the extra image.

### Root modprobe policy

The current file `/etc/modprobe.d/dynamicgpu-vfio.conf` cannot remain globally active. `modconf` copies every `/etc/modprobe.d/*.conf` into every image that uses that hook, and the root copy affects every boot after switch-root.

Required end state:

- no VFIO IDs in a globally applied root modprobe file
- no `softdep nvidia pre: vfio-pci` on the Linux GPU path
- VFIO IDs present only inside the VM initramfs, plus an optional VM-mode boot-check helper that reads IDs from `/etc/dynamicgpu/`

Keep `/usr/lib/modprobe.d/nvidia-utils.conf` unchanged. It blacklists `nouveau`, `nova_core`, and `nova_drm`.

Do not blacklist `nvidia`. Linux GPU mode needs the host driver.

### Linux GPU initramfs

`/etc/mkinitcpio.conf` returns to a host boot:

```conf
MODULES=()
HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)
```

Keep `kms` and `i915`. Keep `nvidia.ko` and `snd_hda_intel` out of initramfs, matching the historical host boot. Rebuild `/boot/initramfs-linux.img` only after the root VFIO file is no longer globally active.

### VM initramfs

Create `/etc/mkinitcpio-vfio.conf` with:

```conf
MODULES=(vfio_pci vfio vfio_iommu_type1)
HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block filesystems fsck)
```

The VM image must contain:

- `vfio_pci`, `vfio`, `vfio_iommu_type1`
- `options vfio-pci ids=10de:2d59,10de:22eb`
- `i915`
- the existing Nouveau blacklist
- no `nvidia.ko`
- no `snd_hda_intel`

The IDs file must be injected into the VM image only, for example by a dedicated hook or by building with a temporary modprobe tree. It must not be restored to global `/etc/modprobe.d`.

Do not add Intel IDs.

### Preset

Extend `/etc/mkinitcpio.d/linux.preset` so `mkinitcpio -p linux` builds both operating images:

```text
PRESETS=('default' 'vfio')
default_image="/boot/initramfs-linux.img"
vfio_config="/etc/mkinitcpio-vfio.conf"
vfio_image="/boot/initramfs-linux-vfio.img"
vfio_kver="/boot/vmlinuz-linux"
```

Do not point any preset at `/boot/initramfs-linux-pre-vfio.img`.

### GRUB

Keep `GRUB_DEFAULT=0` and the existing default `Arch Linux` entry.

Add to `/etc/grub.d/40_custom`, without removing the fallback entry:

```sh
menuentry 'Arch Linux Windows VM mode' --class arch --class gnu-linux --class gnu --class os {
	load_video
	set gfxpayload=keep
	insmod gzio
	insmod part_gpt
	insmod fat
	search --no-floppy --fs-uuid --set=root @ESP_UUID@
	echo	'Loading Linux linux ...'
	linux	/vmlinuz-linux root=UUID=@ROOT_UUID@ rw  loglevel=3 quiet dynamicgpu.mode=vm
	echo	'Loading VM VFIO initial ramdisk ...'
	initrd	/intel-ucode.img /initramfs-linux-vfio.img
}
```

Then regenerate `grub.cfg`. Do not change Windows EFI files or firmware boot order.

### Boot check

A later oneshot unit may run before SDDM:

- record boot mode
- verify the expected drivers
- never block the Intel greeter indefinitely
- never start a VM
- never unbind a live desktop GPU

### KWin

Default Linux GPU mode: leave `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset.

Optional later render-only profile: documented separately, not required for this architecture.

### Hypervisor packages

Later VM implementation needs `qemu-desktop` or equivalent, `libvirt`, and `edk2-ovmf`. Those packages are not installed now. Looking Glass is optional and later.

### SDDM

No SDDM change is required for the reboot architecture. The leftover Xorg process is acceptable in Linux GPU mode. In VM mode it cannot claim NVIDIA DRM because that DRM device is absent.

## Implementation phases

These phases are a later plan. None of them is authorized by this document.

### Phase 4A — Boot assets and recovery

- backups
- preserve fallback image and entry
- copy current VFIO image to `initramfs-linux-vfio.img`
- add the VM GRUB entry
- do not reboot yet

### Phase 4B — Linux GPU default boot

- remove global root VFIO IDs and softdeps
- rebuild default initramfs as a host NVIDIA image
- rebuild or confirm the VM image from the VFIO config
- verify both images with `lsinitcpio`
- reboot into default Linux GPU mode
- verify host drivers, Intel panel, PRIME, and default Intel GL

### Phase 4C — VM isolation boot without a guest

- reboot into `Arch Linux Windows VM mode`
- verify both functions on `vfio-pci`
- verify Intel desktop
- verify VM start remains blocked until checks pass
- reboot back to Linux GPU mode

### Phase 4D — Hypervisor install and first guest

- install QEMU/libvirt/OVMF
- define a Windows 11 guest that attaches both PCI functions
- start the guest only after `verify vm` passes
- stop the guest and reboot to Linux GPU mode
- verify host NVIDIA and PRIME return

### Phase 4E — CLI

- implement `mode`, `verify`, `boot`, and gated `vm` commands
- keep confirmation tokens
- keep read-only status as the default

Each reboot in 4B–4D requires separate operator approval.

## Test plan for later approved implementation

1. Read-only baseline: GRUB entries, image checksums, current drivers, Intel panel.
2. After 4A, confirm fallback and copied VFIO image checksums, and confirm `grub.cfg` still contains the fallback and Windows entries.
3. After 4B Linux GPU boot:
   - `0000:00:02.0` = `i915`
   - `0000:02:00.0` = `nvidia`
   - `0000:02:00.1` = `snd_hda_intel`
   - `eDP-1` enabled
   - `nvidia-smi` sees the RTX 5060 and GSP 620.70.06
   - default `glxinfo -B` remains Intel
   - PRIME GLX and Vulkan offload use the RTX 5060
   - `dynamicgpu vm start` is refused
4. After 4C VM boot:
   - both NVIDIA functions = `vfio-pci`
   - Intel panel still enabled
   - no NVIDIA DRM nodes
   - `dynamicgpu vm start` remains refused until the hypervisor exists and confirmation is given
5. After 4D, start the guest only if both functions are on `vfio-pci`. Confirm the guest sees the RTX 5060. Stop the guest. Reboot to Linux GPU mode. Repeat the 4B checks.
6. Confirm the fallback entry still boots.

Abort and recover if the internal panel goes dark, Intel leaves `i915`, or a VM is offered a device that is not on `vfio-pci`.

## Limitations and unresolved risks

- Live switching without reboot remains unsupported.
- Session restart does not prove NVIDIA idle.
- Current default boot is still VFIO isolation.
- Current fallback boot is not a reliable NVIDIA restore while the root VFIO modprobe file remains.
- NVIDIA external display activation is unverified.
- MUX / Advanced Optimus is unknown.
- Windows 11 guest passthrough is untested on this Legion.
- Hypervisor packages are not installed.
- Blackwell GSP after a real guest shutdown plus reboot is untested. A warm reboot is expected to be cleaner than live unbind, and WPR2 failure remains possible.
- Looking Glass is out of scope for this phase.
- The current live session still holds restored NVIDIA state. Implementation must not try to convert that session in place.

## Requirements that remain unsatisfied

This architecture satisfies the revised Phase 4 goals. It does not satisfy the original live-switch goals:

1. GPU transfer without reboot.
2. GPU transfer without restarting KWin, Xwayland, or the user session.
3. A reliable userspace proof that NVIDIA `usage_count == 0`.
4. Safe live unbind of NVIDIA 620.70.06 from the current desktop session.

Those requirements stay out of scope. The design prefers reboot whenever safe driver release cannot be proven.

## GO / NO-GO

**GO** to implement the reboot-based dual-mode architecture later, with backups, preserved fallback, separate initramfs images, gated VM start, and explicit confirmation.

**NO-GO** to change the host in this task.

**NO-GO** for live ownership transfer, forced unbind, automatic process killing, or VM start before both PCI functions are verified on `vfio-pci`.

The first implementation action, after approval, is preservation of the current VFIO image, the fallback image, and the fallback GRUB entry. The default boot may become Linux GPU mode only after the global root VFIO modprobe policy is removed.
