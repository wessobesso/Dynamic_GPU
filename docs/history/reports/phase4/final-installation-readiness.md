# DynamicGPU VM: final installation readiness audit

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 20:30 EST  
**Mode:** read-only inspection after VM storage relocation  
**VM started:** no  
**Configuration modified:** no  
**PCI bindings changed:** no  
**Reboot:** no  

This audit inspects `dynamicgpu-win11` after guest storage was moved to `/var/lib/libvirt/images/dynamicgpu-win11`. Nothing was started, edited, rebound, or rebooted.

## Verdict

**GO for the first Windows installation boot.**

All ten requested checks pass. Relocated VM files sit on Arch NVMe serial `@LINUX_NVME_SERIAL@`. The QCOW2 is clean and exactly 70 GiB. Secure Boot NVRAM and TPM 2.0 remain configured. `libvirt-qemu` can open the guest disk, NVRAM, and both ISOs. Both NVIDIA functions remain on `vfio-pci`, Intel remains on `i915`, the domain XML validates, and the VM is shut off.

The earlier NO-GO for QEMU home-directory access is resolved. Guest storage is no longer under `/home/@HOST_USER@`.

This audit did not start the VM.

## Check results

| # | Check | Result |
| --- | --- | --- |
| 1 | All VM files under `/var/lib/libvirt/images/dynamicgpu-win11` reside on Arch NVMe serial `@LINUX_NVME_SERIAL@` | **PASS** |
| 2 | QCOW2 remains intact, clean, and exactly 70 GiB | **PASS** |
| 3 | OVMF NVRAM and Secure Boot configuration remain valid | **PASS** |
| 4 | TPM 2.0 remains functional | **PASS** |
| 5 | Required files are accessible to QEMU/libvirt/TPM users | **PASS** |
| 6 | Windows and VirtIO ISOs remain attached and readable | **PASS** |
| 7 | Both NVIDIA functions remain bound to `vfio-pci` | **PASS** |
| 8 | Intel remains bound to `i915` | **PASS** |
| 9 | No VM storage references Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | **PASS** |
| 10 | VM definition validates and remains shut off | **PASS** |

## Live host state

| Item | Observed |
| --- | --- |
| Time | 2026-12-16 20:30 EST |
| Boot ID | `@BOOT_ID@` |
| Kernel | `7.3.4-arch1-2` |
| Command line | `BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm` |
| Domain | `dynamicgpu-win11` |
| UUID | `@WIN11_VM_UUID@` |
| State | shut off |
| Autostart | disable |
| Persistent | yes |
| QEMU guest process | none |
| `swtpm` process | none |
| `/dev/vfio/12` | present, unused, `0600 root:root` |
| `/home/@HOST_USER@` | `0700`, no ACL |
| Default NAT network | active, `virbr0` |
| Root free space | 184G |
| Host RAM available | 24 GiB |

The boot ID matches the VFIO session used by the earlier Phase 4 reports.

## 1. Relocated storage identity

Every file in `/var/lib/libvirt/images/dynamicgpu-win11` resolves to `/dev/nvme1n1p2` ext4 UUID `@ROOT_UUID@` on parent disk `/dev/nvme1n1`.

| File | Serial | Model |
| --- | --- | --- |
| `dynamicgpu-win11.qcow2` | `@LINUX_NVME_SERIAL@` | `WDC PC SN730 SDBQNTY-256G-1001` |
| `dynamicgpu-win11_VARS.fd` | `@LINUX_NVME_SERIAL@` | `WDC PC SN730 SDBQNTY-256G-1001` |
| `OVMF_VARS.ms.fd` | `@LINUX_NVME_SERIAL@` | `WDC PC SN730 SDBQNTY-256G-1001` |
| `virtio-win.iso` | `@LINUX_NVME_SERIAL@` | `WDC PC SN730 SDBQNTY-256G-1001` |
| `Windows11_Client_x64_en-us_26300_9457.iso` | `@LINUX_NVME_SERIAL@` | `WDC PC SN730 SDBQNTY-256G-1001` |

Disk names can swap. Identity was taken from serial, model, and filesystem UUID.

`/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` is also on Arch serial `@LINUX_NVME_SERIAL@`.

## 2. QCOW2 integrity and capacity

```text
qemu-img check /var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11.qcow2
No errors were found on the image.
Image end offset: 327680
```

| Item | Observed |
| --- | --- |
| Path | `/var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11.qcow2` |
| Format | qcow2, compat 1.1 |
| Virtual size | 70 GiB (`75161927680` bytes) |
| Exact 70 GiB | yes |
| File size | `263264` bytes |
| Allocated size | `204800` bytes (`200` KiB) |
| Backing file | none |
| Corrupt flag | false |
| Dirty flag | false |
| Inode | `@QCOW2_INODE@` |
| SHA-256 | `5f410fcdaf87b27013fae3379ab46a1e856fb65de12810f8ad49ca1c6385985c` |
| `qemu-img map` | entire 70 GiB range unallocated |

The inode and hash match the post-resize image. The disk remains dynamically allocated and was not open during the audit.

## 3. OVMF NVRAM and Secure Boot

| Item | Observed |
| --- | --- |
| Loader | `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` |
| Loader flags | `readonly='yes' secure='yes' type='pflash'` |
| Loader SHA-256 | `cc150d941d4f1d39e596dedc545384a66ccfb3c9ba5cf9bc3a54d8d427d4d88f` |
| Guest NVRAM | `/var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` |
| Template | `/var/lib/libvirt/images/dynamicgpu-win11/OVMF_VARS.ms.fd` |
| NVRAM SHA-256 | `e531530459a56f1d95492cffdda1089a726fee24d6706c5da82c42d1cba7954c` |
| Template SHA-256 | `e531530459a56f1d95492cffdda1089a726fee24d6706c5da82c42d1cba7954c` |
| Guest matches template | yes |
| SMM | `<smm state='on'/>` |

`virt-fw-vars --print --verbose` reported:

| Store | Enrolled certificate or value |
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
| CustomMode | off |

Inactive XML:

```xml
<os>
  <type arch='x86_64' machine='pc-q35-11.1'>hvm</type>
  <loader readonly='yes' secure='yes' type='pflash' format='raw'>/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd</loader>
  <nvram template='/var/lib/libvirt/images/dynamicgpu-win11/OVMF_VARS.ms.fd' templateFormat='raw' format='raw'>/var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11_VARS.fd</nvram>
</os>
```

Live Secure Boot runtime was not observed, because the VM was not started. Offline inspection of the enrolled variable store remains valid after relocation.

## 4. TPM 2.0

| Item | Observed |
| --- | --- |
| Model | `tpm-crb` |
| Backend | emulator |
| Version | `2.0` |
| Package | `swtpm 0.10.2-2` |
| Binary | `/usr/bin/swtpm` |
| Setup helper | `/usr/bin/swtpm_setup` |
| Emulator version | `TPM emulator version 0.10.2` |
| TPM 2.0 socket support | `swtpm socket --tpm2 --help` succeeded |
| TPM user | `tss` uid `972` |
| State directory | `/var/lib/libvirt/swtpm` `0711 root:root` |
| `tss` can traverse state directory | yes |
| `tss` can execute `/usr/bin/swtpm` | yes |
| Per-VM TPM state | not created yet |

No `swtpm` process is expected while the domain is shut off. Libvirt creates TPM 2.0 state on first start. This audit did not launch `swtpm` against persistent guest state.

```xml
<tpm model='tpm-crb'>
  <backend type='emulator' version='2.0'/>
</tpm>
```

## 5. File access for QEMU, libvirt, and TPM users

Arch libvirt runs QEMU as `libvirt-qemu` uid `958`. TPM emulation uses `tss`.

`runuser -u libvirt-qemu` results:

| Check | Result |
| --- | --- |
| List `/var/lib/libvirt/images/dynamicgpu-win11` | pass |
| Read QCOW2 | pass |
| Open QCOW2 read/write | pass |
| Read NVRAM | pass |
| Open NVRAM read/write | pass |
| Read NVRAM template | pass |
| Read Windows ISO | pass |
| Read VirtIO ISO | pass |
| Read OVMF Secure Boot code | pass |
| List `/home/@HOST_USER@` | denied |
| Execute `/usr/bin/qemu-system-x86_64` | pass |
| Read `/dev/kvm` | pass |

Write-open checks did not change file contents. QCOW2 and NVRAM hashes remained unchanged afterward.

`/home/@HOST_USER@` remains `0700`. Guest operation no longer depends on home-directory access.

## 6. ISO attachments

| Media | Path | Target | Boot | Readable by `libvirt-qemu` | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| Windows 11 ISO | `/var/lib/libvirt/images/dynamicgpu-win11/Windows11_Client_x64_en-us_26300_9457.iso` | SATA `sda`, readonly | order 1 | yes | `bd4307df32bc8af33b39ccecb1174aeb345386630f89a2b86c7a4e36b55ea650` |
| VirtIO ISO | `/var/lib/libvirt/images/dynamicgpu-win11/virtio-win.iso` | SATA `sdb`, readonly | none | yes | `303f7ae40dad495d6ae474fdc571df58958a4dbc5c37a522d80f9a203867949d` |

| Item | Windows ISO | VirtIO ISO |
| --- | --- | --- |
| Size | `9047330816` bytes | `877373440` bytes |
| `file(1)` | ISO 9660 bootable `CCCOMA_X64FRE_EN-US_DV9` | ISO 9660 `virtio-win-0.1.302` |
| Link count | 2, hard link of the Downloads original | 1 |

The VirtIO ISO still contains `viostor/w11/amd64/viostor.inf` and `vioscsi/w11/amd64/vioscsi.inf`. Windows Setup will need `viostor\w11\amd64\` to see the virtio-blk disk. That is an install step after start.

Both ISO hashes match the earlier storage reports.

## 7. NVIDIA VFIO ownership

| Function | ID | Driver | IOMMU group |
| --- | --- | --- | --- |
| `0000:02:00.0` | `10de:2d59` | `vfio-pci` | 12 |
| `0000:02:00.1` | `10de:22eb` | `vfio-pci` | 12 |

IOMMU group 12 contains exactly those two functions. Both are assigned in the inactive XML as managed vfio hostdevs. No QEMU process holds the group.

## 8. Intel iGPU ownership

| Function | ID | Driver | IOMMU group |
| --- | --- | --- | --- |
| `0000:00:02.0` | `8086:7d67` | `i915` | 0 |

Intel is not assigned to the guest.

## 9. Windows NVMe serial boundary

Windows disk identity, read from sysfs only:

| Item | Observed |
| --- | --- |
| Current name | `/dev/nvme0n1` |
| Model | `WD PC SN7100S SDFPMSL-1T00-1101` |
| Serial | `@WINDOWS_NVME_SERIAL@` |
| Mounts | none |

The inactive XML, defined XML, relocated storage directory, and leftover XML directory contain none of:

- serial `@WINDOWS_NVME_SERIAL@`
- `nvme0`
- `/dev/nvme*`
- model `SDFPMSL-1T00-1101`
- NTFS UUID `@WINDOWS_OS_UUID@`

The inactive XML also contains no `/home/@HOST_USER@/` storage path.

## 10. Domain validation and shut-off state

| Item | Observed |
| --- | --- |
| `virt-xml-validate` inactive dump | accepted |
| `virt-xml-validate` defined XML | accepted |
| Saved XML matches inactive dump | yes |
| Inactive dump SHA-256 | `fb65562c60441fe718c469954345f087bdf7378edc10e24031bd91adb76fb49f` |
| `virsh list --all` | `dynamicgpu-win11` shut off |
| `virsh domstate` | shut off |
| QEMU guest process | none |
| Guest files open | none |

Unchanged guest resources: 8 vCPUs, 8 GiB RAM, Q35 `pc-q35-11.1`, VirtIO NAT on network `default`.

## Install notes

These are start and Setup steps, not current audit failures:

1. Re-check that both NVIDIA functions are still on `vfio-pci` immediately before start.
2. Windows Setup loads `viostor\w11\amd64\` from the VirtIO ISO when the virtio-blk disk is not listed.
3. Secure Boot runtime and TPM state can be confirmed only after the guest starts.
4. The guest disk is empty; Setup will create the Windows partitions inside the QCOW2.

## What this audit did not do

- Did not start the VM.
- Did not reboot.
- Did not modify guest files, XML, firmware, NVRAM, ACLs, or permissions.
- Did not change PCI bindings.
- Did not mount or write the Windows NVMe.

## GO / NO-GO

**GO.** The relocated `dynamicgpu-win11` definition is ready for the first Windows installation boot.

The VM remains shut off. This audit did not start it.
