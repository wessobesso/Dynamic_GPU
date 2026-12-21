# Phase 4 Windows 11 VM readiness audit

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:43  
**Mode:** read-only inspection  
**VM started:** no  
**Configuration modified:** no  
**PCI bind, unbind, reset, or remove:** no  
**Reboot:** no  

This audit inspects the current VFIO boot and searches for an existing Windows 11 guest definition. No VM was started.

## Verdict

**NO-GO. The Windows 11 VM is not ready.**

The host is in verified VFIO mode, and both NVIDIA functions are idle on `vfio-pci`. There is no VM definition, no OVMF firmware, no guest disk, no Looking Glass configuration, and no QEMU/libvirt stack.

Host isolation is ready. Guest launch is not.

## Live host state

| Item | Observed |
| --- | --- |
| Command line | `root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm` |
| GPU `0000:02:00.0` | `vfio-pci`, ID `10de:2d59` |
| Audio `0000:02:00.1` | `vfio-pci`, ID `10de:22eb` |
| Intel `0000:00:02.0` | `i915` |
| IOMMU group 12 | exactly `0000:02:00.0` and `0000:02:00.1` |
| `/dev/vfio/12` | present, unused |
| QEMU process | none |
| IOMMU | Intel DMAR enabled, default domain translated |

This boot satisfies the ownership prerequisite for a later VM. It does not create a guest.

## VM definition and firmware

**No VM definition exists.**

Searched and absent:

| Object | Result |
| --- | --- |
| `/etc/libvirt` | absent |
| `/etc/libvirt/qemu` | absent |
| `/var/lib/libvirt/qemu` | absent |
| `~/.config/libvirt` | absent |
| `~/.local/share/libvirt` | absent |
| user `VMs` / `vms` directories | absent |
| libvirt domain XML | none found |
| `virsh` | not installed |
| `qemu-system-x86_64` | not installed |
| `libvirtd` / `virtqemud` | unit files not found |

OVMF/UEFI firmware is not installed:

| Path | Result |
| --- | --- |
| `/usr/share/edk2-ovmf` | absent |
| `/usr/share/edk2` | absent |
| `/usr/share/OVMF` | absent |
| `/usr/share/qemu/edk2-x86_64-code.fd` | absent |
| package `edk2-ovmf` | not installed |

No guest firmware, NVRAM, or Secure Boot key set exists for a Windows 11 VM.

Host firmware facts that matter later:

| Item | Observed |
| --- | --- |
| Host firmware | UEFI, GRUB 2.16 |
| Host Secure Boot | disabled |
| Host TPM2 | present, `/dev/tpm0` |

Windows 11 still needs guest UEFI and a TPM. Those would have to come from OVMF and `swtpm`. Neither is installed.

## GPU and audio passthrough

The physical devices are isolated, but they are not assigned to any VM.

| Function | PCI ID | Current driver | Assigned to a VM |
| --- | --- | --- | --- |
| GPU | `0000:02:00.0` `10de:2d59` | `vfio-pci` | no VM exists |
| Audio | `0000:02:00.1` `10de:22eb` | `vfio-pci` | no VM exists |

There is no hostdev entry, no QEMU `-device vfio-pci` command line, and no running hypervisor holding `/dev/vfio/12`.

A later guest must receive both functions together. Group 12 contains only those two devices, so a correct definition would attach both. That definition has not been written.

## Exclusive assignment

**Not applicable as a VM assignment. Host exclusivity is currently true.**

| Check | Result |
| --- | --- |
| Both functions on `vfio-pci` | yes |
| Host `nvidia` owning the GPU | no |
| Host `snd_hda_intel` owning NVIDIA audio | no |
| Any process using `/dev/vfio/12` | no |
| Any VM exclusively owning the functions | no VM exists |

The functions are reserved by VFIO and idle. They are not exclusively assigned to a Windows guest because no guest is defined.

`/dev/vfio/12` is `0600 root:root`. `/dev/kvm` is `0666 root:kvm`. User `@HOST_USER@` is not in group `kvm`. A later libvirt/QEMU setup needs an explicit device-access policy. The current permissions are not a guest configuration.

## CPU and memory allocation

**No VM CPU or memory allocation exists.**

Host resources available for a later definition:

| Resource | Host value |
| --- | --- |
| CPU | Intel Core Ultra 9 275HX |
| Logical CPUs | 24 |
| Topology | 1 socket, 24 cores, 1 thread per core |
| NUMA | 1 node |
| RAM | 30 GiB total, about 25 GiB available |
| Swap | none |
| Static hugepages | 0 |
| Current memlock | 8192 KiB |

No vCPU count, pinning, emulator thread, RAM size, hugepage reservation, or memory backing file is configured.

## Virtual display and Looking Glass

**No virtual display or Looking Glass configuration exists.**

| Item | Result |
| --- | --- |
| Looking Glass client | not installed |
| Looking Glass files | none found |
| `/dev/shm/looking-glass*` | absent |
| package `looking-glass` | not installed; not found in configured pacman repos |
| SPICE/QXL/virtio-gpu guest display | no VM XML |
| IVSHMEM device | no VM XML |

The Linux desktop is currently on Intel `eDP-1`. That is the host display path. It is not a guest display path.

## Storage and Windows boot configuration

**No guest storage or Windows VM boot configuration exists.**

No qcow2, raw guest image, or VM disk XML was found.

Native Windows is still present on the second disk. NVMe names can change across boots, so UUID is the identity:

| Disk / partition | UUID / identity | Role |
| --- | --- | --- |
| Current Linux disk | root `@ROOT_UUID@`, ESP `@ESP_UUID@` | Arch host |
| Windows EFI | `@WINDOWS_ESP_UUID@` | native Windows Boot Manager |
| Windows MSR | `@WINDOWS_MSR_UUID@` | Microsoft reserved |
| Windows OS | `@WINDOWS_OS_UUID@` | NTFS Basic data |
| Windows recovery | `@WINDOWS_RECOVERY_UUID@` | NTFS |

Those Windows partitions are not mounted. Empty historical mount points exist at `/mnt/windows`, `/mnt/winefi`, and `/mnt/winre`.

No VM is configured to boot that native Windows disk, and no separate guest installer or guest system disk is defined.

Passing the native Windows disk through to a guest would be a later design choice with a hard safety rule: the same NTFS volume must not be mounted by Linux and Windows at the same time, and native Windows Boot Manager must remain recoverable. No such passthrough is configured now.

Linux root has about 193 GiB free. That is host free space, not an allocated guest disk.

## Conflicts, missing dependencies, and unsafe settings

### Missing dependencies

These packages are available in `extra` and are not installed:

| Package | Version available | Purpose |
| --- | --- | --- |
| `qemu-desktop` | 11.1.3-1 | hypervisor |
| `libvirt` | 12.9.0-1 | VM definition and lifecycle |
| `edk2-ovmf` | 202608-1 | guest UEFI firmware |
| `swtpm` | 0.10.2-2 | Windows 11 TPM |

Looking Glass is not installed. The package name `looking-glass` was not found in the configured pacman repositories.

Also missing:

- libvirt domain XML
- OVMF code and NVRAM
- guest disk
- guest Windows 11 installation
- Looking Glass host/guest configuration
- VFIO device access policy for a non-root hypervisor user

### Conflicts

| Item | Status |
| --- | --- |
| Host NVIDIA driver owning the GPU | no conflict; GPU is on `vfio-pci` |
| Native Windows disk mounted by Linux | no; partitions are unmounted |
| Running QEMU guest | none |
| Intel GPU in the VFIO group | no; Intel is group 0 on `i915` |

No active device conflict exists. The conflict is absence of a guest stack.

### Unsafe settings

No VM XML exists, so there are no unsafe guest settings to quote. The unsafe conditions are the missing pieces:

1. There is nothing that would attach both `0000:02:00.0` and `0000:02:00.1`.
2. There is no UEFI firmware for a Windows 11 guest.
3. There is no TPM emulator.
4. There is no guest disk or verified Windows boot path inside a VM.
5. `/dev/vfio/12` is root-only, and the desktop user is not in `kvm`.
6. Native Windows remains a separate boot target. A later disk-passthrough design must not mount or overwrite that disk from Linux while Windows is using it.

Starting a VM now is impossible with the installed software, and it remains forbidden until a definition exists and is audited.

## Blockers

1. QEMU is not installed.
2. libvirt is not installed.
3. OVMF/UEFI firmware is not installed.
4. `swtpm` is not installed.
5. No VM definition exists.
6. No guest storage or Windows VM boot configuration exists.
7. No virtual display or Looking Glass configuration exists.
8. No CPU or memory allocation exists.
9. Both NVIDIA functions are isolated on `vfio-pci`, but they are not assigned to any guest.
10. A Looking Glass package is not available from the configured repositories under the name `looking-glass`.

## What is ready

- VFIO boot mode is active.
- Both NVIDIA functions are on `vfio-pci`.
- IOMMU group 12 is isolated to those two functions.
- Intel remains on `i915`.
- `/dev/kvm` and `/dev/vfio/12` exist.
- Native Windows Boot Manager remains a separate GRUB target.

Those items make a later VM implementation possible. They do not make the current host VM-ready.

## GO / NO-GO

**NO-GO** to start or treat as ready a Windows 11 VM.

**GO** only for the already verified VFIO host ownership state. Guest definition, firmware, storage, display, and hypervisor installation remain later work and were not performed by this audit.
