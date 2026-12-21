# DynamicGPU VM Phase 6: Windows 11 requirements fix

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 20:22 EST  
**Mode:** inactive guest disk expansion and Secure Boot configuration  
**VM started:** no  
**Reboot:** no  
**Physical partitions or disks modified:** no  
**PCI bindings changed:** no  
**Virtual disk recreated or overwritten:** no  

This phase expands the existing QCOW2 in place, enrolls Microsoft Secure Boot keys into guest NVRAM, and updates the inactive libvirt definition. The VM remains shut off.

## Verdict

**GO. The two Phase 5 Windows 11 installation blockers are resolved.**

The existing virtual disk is now 70 GiB on the same inode and Arch NVMe path. Guest firmware now uses Secure Boot-capable OVMF with enrolled Microsoft keys. TPM 2.0 remains enabled. The inactive XML matches that configuration. No storage path references Windows NVMe serial `@WINDOWS_NVME_SERIAL@`.

**NO-GO to treat this as a VM start.** This phase did not start the guest.

## Confirmed storage boundary

| Role | Identity | Current name | Action |
| --- | --- | --- | --- |
| Guest files | Arch NVMe serial `@LINUX_NVME_SERIAL@` | `/dev/nvme1n1` | QCOW2 grown in place; NVRAM written here |
| Off-limits | Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | `/dev/nvme0n1` | Identity read from sysfs only |

Windows partitions remained unmounted. No physical disk was partitioned, formatted, or resized.

## 1. QCOW2 expansion from 25 GiB to 70 GiB

The VM was shut off and the image was not open. Expansion used `qemu-img resize` on the existing file. The disk was not recreated.

| Item | Before | After |
| --- | --- | --- |
| Path | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` | same path |
| Inode | `@QCOW2_INODE@` | `@QCOW2_INODE@` |
| Format | qcow2 | qcow2 |
| Virtual size | 25 GiB (`26843545600` bytes) | 70 GiB (`75161927680` bytes) |
| File size | `197008` bytes | `263264` bytes |
| Allocated size | 196 KiB | 200 KiB |
| Backing file | none | none |
| `qemu-img check` | no errors | no errors |
| SHA-256 | `a29ea2d5b04cf5160136e3aeb3ab08039eec0fedb6dc152519df3e5de3f15041` | `5f410fcdaf87b27013fae3379ab46a1e856fb65de12810f8ad49ca1c6385985c` |
| Filesystem | `/dev/nvme1n1p2` UUID `@ROOT_UUID@` | same |
| Disk serial | `@LINUX_NVME_SERIAL@` | same |

The inode and path stayed the same, so this is the original image with a larger virtual size. Metadata hash changed because the QCOW2 header and L1 table grew. The guest had never been started, so there was no installed Windows payload to migrate.

70 GiB is larger than both 64 decimal GB (`64000000000` bytes) and 64 GiB (`68719476736` bytes). That satisfies the Microsoft Windows 11 storage minimum of 64 GB.

Libvirt disk XML identifies a file path, not a capacity. Capacity lives in the QCOW2 metadata. The inactive XML still points at the same resized image.

## 2. OVMF Secure Boot with enrolled Microsoft keys

Arch `edk2-ovmf` ships Secure Boot-capable code, but not a pre-enrolled variable store. The stock `/usr/share/edk2/x64/OVMF_VARS.4m.fd` contained no PK, KEK, db, or Microsoft certificates.

Compatible firmware selected:

| Role | Path | SHA-256 |
| --- | --- | --- |
| Secure Boot code | `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` | `cc150d941d4f1d39e596dedc545384a66ccfb3c9ba5cf9bc3a54d8d427d4d88f` |
| Enrolled NVRAM template | `/home/@HOST_USER@/VMs/dynamicgpu-win11/OVMF_VARS.ms.fd` | `e531530459a56f1d95492cffdda1089a726fee24d6706c5da82c42d1cba7954c` |
| Guest NVRAM | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` | `e531530459a56f1d95492cffdda1089a726fee24d6706c5da82c42d1cba7954c` |

`virt-firmware` `26.10-2` was installed from Arch extra. Keys were enrolled offline with:

```text
virt-fw-vars --input /usr/share/edk2/x64/OVMF_VARS.4m.fd \
  --output /home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd \
  --enroll-microsoft --microsoft-db all --microsoft-kek all --secure-boot
```

`virt-fw-vars --print --verbose` after enrollment and after `virsh define` reported:

| Store | Enrolled certificate |
| --- | --- |
| PK | `Windows OEM Devices PK` |
| KEK | `Microsoft Corporation KEK CA 2011` |
| KEK | `Microsoft Corporation KEK 2K CA 2023` |
| db | `Microsoft Windows Production PCA 2011` |
| db | `Windows UEFI CA 2023` |
| db | `Microsoft Corporation UEFI CA 2011` |
| db | `Microsoft UEFI CA 2023` |
| db | `Microsoft Option ROM UEFI CA 2023` |
| SecureBootEnable | ON |

The Microsoft UEFI CA and Option ROM CA entries are required so a later Secure Boot guest can load signed NVIDIA option ROM code from the passed-through GPU.

SMM was enabled because OVMF Secure Boot requires it:

```xml
<smm state='on'/>
```

Live Secure Boot runtime was not observed, because the VM was not started. Offline inspection of the enrolled variable store is the pre-start verification.

### Firmware autoselection note

The first `virsh define` attempts that kept `firmware='efi'` failed with `Unable to find 'efi' firmware that is compatible with the current configuration`. Arch firmware descriptors advertise `secure-boot` but not `enrolled-keys`, and they still point the NVRAM template at the empty stock VARS file.

The successful definition uses explicit loader and NVRAM paths instead of firmware autoselection. That keeps the enrolled Microsoft variable store from being replaced by the empty Arch template.

## 3. TPM 2.0 remains enabled

| Item | Observed |
| --- | --- |
| Model | `tpm-crb` |
| Backend | emulator |
| Version | `2.0` |
| Package `swtpm` | still installed |
| swtpm process | none, VM shut off |

The TPM block was left unchanged.

## 4. Inactive libvirt XML

`virt-xml-validate` accepted the updated inactive dump. Relevant firmware, disk, and TPM sections:

```xml
<os>
  <type arch='x86_64' machine='pc-q35-11.1'>hvm</type>
  <loader readonly='yes' secure='yes' type='pflash' format='raw'>/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd</loader>
  <nvram template='/home/@HOST_USER@/VMs/dynamicgpu-win11/OVMF_VARS.ms.fd' templateFormat='raw' format='raw'>/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd</nvram>
</os>
...
<smm state='on'/>
...
<disk type='file' device='disk'>
  <driver name='qemu' type='qcow2' discard='unmap'/>
  <source file='/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2'/>
  <target dev='vda' bus='virtio'/>
  ...
</disk>
...
<tpm model='tpm-crb'>
  <backend type='emulator' version='2.0'/>
</tpm>
```

Unchanged and still present:

- 8 vCPUs, 8 GiB RAM, Q35 `pc-q35-11.1`
- Windows ISO and VirtIO ISO attachments
- GPU `0000:02:00.0` and audio `0000:02:00.1` hostdevs
- VirtIO NAT on network `default`

Canonical inactive XML is saved at `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.xml`. The defined copy is `/etc/libvirt/qemu/dynamicgpu-win11.xml`.

## 5. No Windows NVMe references

The inactive XML and defined XML contain none of:

- serial `@WINDOWS_NVME_SERIAL@`
- `nvme0`
- `/dev/nvme*`
- model `SDFPMSL-1T00-1101`
- NTFS UUID `@WINDOWS_OS_UUID@`

Every guest storage path used by this phase resolves to `/dev/nvme1n1p2` on Arch serial `@LINUX_NVME_SERIAL@`:

| Path |
| --- |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/OVMF_VARS.ms.fd` |
| `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso` |
| `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` |

## Host state after the change

| Item | Observed |
| --- | --- |
| Boot ID | `@BOOT_ID@` |
| Command line | still `dynamicgpu.mode=vm` |
| Domain state | shut off |
| QEMU guest process | none |
| Intel `0000:00:02.0` | `i915` |
| GPU `0000:02:00.0` | `vfio-pci` |
| Audio `0000:02:00.1` | `vfio-pci` |
| Arch root free space | 184G |

## What this phase did not do

- Did not start the VM.
- Did not reboot.
- Did not modify physical partitions or disks.
- Did not change PCI bindings.
- Did not recreate or overwrite the QCOW2.
- Did not shrink the virtual disk.

## Remaining install notes

These are install steps, not remaining Phase 5 blockers:

1. Windows Setup still needs `viostor\w11\amd64\` from the VirtIO ISO to see the virtio-blk disk.
2. A later start must re-check that both NVIDIA functions are still on `vfio-pci`.
3. Secure Boot runtime can be confirmed only after the guest firmware actually boots.

## GO / NO-GO

**GO.** Disk capacity and Secure Boot enrollment now meet the Windows 11 requirements identified in the pre-boot audit.

**NO-GO** to start the VM from this phase. The guest remains defined and shut off.
