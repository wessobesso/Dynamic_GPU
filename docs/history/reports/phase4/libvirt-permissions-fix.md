# DynamicGPU VM: libvirt file-access fix

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 20:28 EST  
**Mode:** dedicated guest storage and narrow `libvirt-qemu` ACLs  
**VM started:** no  
**Reboot:** no  
**PCI bindings changed:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  
**`/home/@HOST_USER@` mode:** `0700`  

This change removes the first-boot file-access blocker. Arch libvirt runs QEMU as `libvirt-qemu`. That user could not traverse `/home/@HOST_USER@`, so it could not open the guest disk, NVRAM, or ISOs.

## Verdict

**GO. `libvirt-qemu` can now read and write the required guest files.**

The home directory remains `0700` and is still inaccessible to `libvirt-qemu`. Guest storage now lives in `/var/lib/libvirt/images/dynamicgpu-win11` on Arch NVMe serial `@LINUX_NVME_SERIAL@`. The domain XML points at those dedicated paths. The VM remains shut off.

## Why home ACLs were rejected

A first ACL attempt added `user:libvirt-qemu:--x` on `/home/@HOST_USER@`. That let `libvirt-qemu` traverse the home directory, but POSIX ACL mask handling changed the displayed mode from `0700` to `0710`.

That violated the requirement to preserve `/home/@HOST_USER@` as `0700`. The home and file ACLs were removed immediately. `stat` and `getfacl` then showed `/home/@HOST_USER@` back at `0700` with no named ACL entries.

The implemented fix is a dedicated storage directory outside the home tree.

## Confirmed storage boundary

| Role | Identity | Current name | Action |
| --- | --- | --- | --- |
| Guest storage | Arch NVMe serial `@LINUX_NVME_SERIAL@` | `/dev/nvme1n1` | Files moved or hard-linked on this disk |
| Off-limits | Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | `/dev/nvme0n1` | Identity read from sysfs only |

Windows partitions remained unmounted. No file on serial `@WINDOWS_NVME_SERIAL@` was opened for write.

## Dedicated storage arrangement

New directory:

```text
/var/lib/libvirt/images/dynamicgpu-win11
```

`/var/lib` is on `/dev/nvme1n1p2`, UUID `@ROOT_UUID@`, Arch serial `@LINUX_NVME_SERIAL@`.

| File | Action | Inode | Owner |
| --- | --- | --- | --- |
| `dynamicgpu-win11.qcow2` | moved from `/home/@HOST_USER@/VMs/dynamicgpu-win11` | `@QCOW2_INODE@` unchanged | `@HOST_USER@:@HOST_USER@` |
| `dynamicgpu-win11_VARS.fd` | moved | `@VARS_INODE@` unchanged | `@HOST_USER@:@HOST_USER@` |
| `OVMF_VARS.ms.fd` | moved | unchanged content | `@HOST_USER@:@HOST_USER@` |
| `virtio-win.iso` | moved | unchanged content | `@HOST_USER@:@HOST_USER@` |
| `Windows11_Client_x64_en-us_26300_9457.iso` | hard link from Downloads | `@WINDOWS_ISO_INODE@`, link count 2 | `@HOST_USER@:@HOST_USER@` |

The QCOW2 was renamed on the same filesystem. It was not recreated. `qemu-img check` still reports no errors, virtual size remains 70 GiB, and SHA-256 remains `5f410fcdaf87b27013fae3379ab46a1e856fb65de12810f8ad49ca1c6385985c`.

The Windows ISO remains in `/home/@HOST_USER@/Downloads` as the original inode. Libvirt now uses the dedicated hard link, so `libvirt-qemu` never needs Downloads access.

`/home/@HOST_USER@/VMs/dynamicgpu-win11` now contains only the saved XML copy.

## Narrow ACLs

`/home/@HOST_USER@` has no ACL and remains:

```text
0700 @HOST_USER@:@HOST_USER@
```

Dedicated directory and files:

| Path | ACL for `libvirt-qemu` | Purpose |
| --- | --- | --- |
| `/var/lib/libvirt/images/dynamicgpu-win11` | `rwx` | list, create, and replace files in this directory only |
| `dynamicgpu-win11.qcow2` | `rw-` | guest disk writes |
| `dynamicgpu-win11_VARS.fd` | `rw-` | OVMF NVRAM writes |
| `OVMF_VARS.ms.fd` | `r--` | NVRAM template reads |
| `virtio-win.iso` | `r--` | VirtIO media reads |
| `Windows11_Client_x64_en-us_26300_9457.iso` | `r--` | Windows media reads |

No other home path received an ACL. Ownership of the moved files stayed `@HOST_USER@:@HOST_USER@`.

POSIX ACL display makes the dedicated directory appear as `0770` and the mutable files as `0664`. The named entries are limited to `libvirt-qemu`. Other users still have no access to the dedicated directory (`other::---`).

## Domain XML update

The inactive definition was redefined with dedicated paths only. `virt-xml-validate` accepted the result. The XML contains no `/home/@HOST_USER@/` path and no Windows NVMe reference.

| Role | Path |
| --- | --- |
| QCOW2 | `/var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11.qcow2` |
| NVRAM | `/var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` |
| NVRAM template | `/var/lib/libvirt/images/dynamicgpu-win11/OVMF_VARS.ms.fd` |
| Windows ISO | `/var/lib/libvirt/images/dynamicgpu-win11/Windows11_Client_x64_en-us_26300_9457.iso` |
| VirtIO ISO | `/var/lib/libvirt/images/dynamicgpu-win11/virtio-win.iso` |
| Firmware code | `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` |

Secure Boot loader settings, SMM, TPM 2.0, PCI hostdevs, and boot order were left unchanged. Enrolled NVRAM SHA-256 remains `e531530459a56f1d95492cffdda1089a726fee24d6706c5da82c42d1cba7954c`.

## Access verification as `libvirt-qemu`

Actual process checks were run with `runuser -u libvirt-qemu`.

| Check | Result |
| --- | --- |
| Traverse or list `/home/@HOST_USER@` | denied |
| Read old home XML path | denied |
| Read Downloads Windows ISO path | denied |
| List dedicated storage directory | pass |
| Read QCOW2 | pass |
| Read NVRAM | pass |
| Read NVRAM template | pass |
| Read Windows ISO | pass |
| Read VirtIO ISO | pass |
| Open QCOW2 read/write | pass |
| Open NVRAM read/write | pass |
| Create and remove a probe file in the dedicated directory | pass |
| Write Windows ISO, VirtIO ISO, or NVRAM template | denied, as intended |

The write-open checks used `open(..., 'r+b')` and did not change file contents. After verification, QCOW2 and NVRAM hashes matched the pre-move values.

## TPM state

The guest TPM remains:

```xml
<tpm model='tpm-crb'>
  <backend type='emulator' version='2.0'/>
</tpm>
```

Libvirt default `swtpm_user` is `tss`. Persistent TPM state is created by libvirt on first start under `/var/lib/libvirt/swtpm`, which is outside `/home/@HOST_USER@`.

| Check | Result |
| --- | --- |
| `tss` exists | yes, uid `972` |
| `tss` can traverse `/var/lib/libvirt/swtpm` | yes |
| `libvirt-qemu` can traverse `/var/lib/libvirt/swtpm` | yes |
| Per-VM TPM state directory | not created yet, VM shut off |

No TPM directory permission change was required.

## Host state after the change

| Item | Observed |
| --- | --- |
| Boot ID | `@BOOT_ID@` |
| Domain state | shut off |
| QEMU guest process | none |
| Intel `0000:00:02.0` | `i915` |
| GPU `0000:02:00.0` | `vfio-pci` |
| Audio `0000:02:00.1` | `vfio-pci` |
| `/home/@HOST_USER@` | `0700`, no ACL |
| Dedicated files serial | `@LINUX_NVME_SERIAL@` |

## What this change did not do

- Did not start the VM.
- Did not reboot.
- Did not change PCI bindings.
- Did not open or leave `/home/@HOST_USER@` more permissive than `0700`.
- Did not grant `libvirt-qemu` access to the rest of the home directory.
- Did not recreate the QCOW2.
- Did not touch Windows NVMe serial `@WINDOWS_NVME_SERIAL@`.

## GO / NO-GO

**GO.** The libvirt file-access blocker is resolved. `libvirt-qemu` can read the Windows ISO, VirtIO ISO, and NVRAM template, and can read/write the QCOW2 and NVRAM in dedicated storage. `/home/@HOST_USER@` remains `0700`.

**NO-GO to start the VM from this step.** The guest remains defined and shut off. Start was not requested.
