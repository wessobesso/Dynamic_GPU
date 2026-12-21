# DynamicGPU VM: final read-only pre-installation verification

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 20:25 EST  
**Mode:** read-only inspection  
**VM started:** no  
**Configuration modified:** no  
**PCI bindings changed:** no  
**Reboot:** no  

This verification inspects `dynamicgpu-win11` immediately before the first Windows installation boot. The guest remains shut off.

## Verdict

**NO-GO for the first Windows installation boot.**

The eleven requested checks pass. The QCOW2 is clean and exactly 70 GiB, Secure Boot firmware and Microsoft keys are in place, TPM 2.0 and `swtpm` are available, both NVIDIA functions remain on `vfio-pci`, Intel remains on `i915`, both ISOs are attached, guest storage stays on Arch NVMe serial `@LINUX_NVME_SERIAL@`, and the VM is shut off.

The first boot is still blocked by QEMU file access. Arch libvirt runs QEMU as `libvirt-qemu`. `/home/@HOST_USER@` is mode `0700`, so that user cannot read the QCOW2, NVRAM, Windows ISO, or VirtIO ISO. A start attempt would fail before Windows Setup.

Earlier reports treated the QEMU process as root. That host assumption is incorrect for this Arch libvirt package and is corrected here.

## Requested checks

| # | Check | Result |
| --- | --- | --- |
| 1 | `qemu-img check` on the QCOW2 | **PASS** |
| 2 | Virtual capacity is exactly 70 GiB | **PASS** |
| 3 | Disk is dynamically allocated on Arch NVMe serial `@LINUX_NVME_SERIAL@` | **PASS** |
| 4 | Secure Boot OVMF firmware and enrolled Microsoft keys | **PASS** |
| 5 | OVMF NVRAM configuration | **PASS** |
| 6 | TPM 2.0 configuration and `swtpm` availability | **PASS** |
| 7 | GPU `0000:02:00.0` and audio `0000:02:00.1` on `vfio-pci` | **PASS** |
| 8 | Intel `0000:00:02.0` on `i915` | **PASS** |
| 9 | Windows ISO and VirtIO ISO attachments | **PASS** |
| 10 | No VM storage references Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | **PASS** |
| 11 | VM remains shut off | **PASS** |
| — | QEMU user can open guest storage | **FAIL** |

## Live host state

| Item | Observed |
| --- | --- |
| Time | 2026-12-16 20:25 EST |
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

The boot ID matches the VFIO session used by the earlier Phase 4 reports.

## 1. QCOW2 integrity

```text
qemu-img check /home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2
No errors were found on the image.
Image end offset: 327680
```

| Item | Observed |
| --- | --- |
| Format | qcow2, compat 1.1 |
| Backing file | none |
| Corrupt flag | false |
| Dirty flag | false |
| SHA-256 | `5f410fcdaf87b27013fae3379ab46a1e856fb65de12810f8ad49ca1c6385985c` |
| Inode | `@QCOW2_INODE@` |

The image is not open by any process.

## 2. Virtual capacity

| Item | Observed |
| --- | --- |
| Virtual size | 70 GiB (`75161927680` bytes) |
| Exact 70 GiB | yes, `70 * 1024^3` |
| Greater than 64 GB | yes |
| Greater than 64 GiB | yes |

Libvirt disk XML stores the file path. Capacity lives in the QCOW2 metadata. The inactive XML still points at this 70 GiB image.

## 3. Dynamic allocation and Arch NVMe identity

| Item | Observed |
| --- | --- |
| Path | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` |
| File size | `263264` bytes |
| Allocated size | `204800` bytes (`200` KiB) |
| `qemu-img map` | entire 70 GiB range unallocated, zero, not present |
| Filesystem | `/dev/nvme1n1p2` ext4 UUID `@ROOT_UUID@` |
| Parent disk | `/dev/nvme1n1` |
| Model | `WDC PC SN730 SDBQNTY-256G-1001` |
| Serial | `@LINUX_NVME_SERIAL@` |
| Root free space | 184G |

The virtual size is 70 GiB and the allocated size is 200 KiB, so the disk is dynamically allocated. Disk names can swap; identity was taken from serial and filesystem UUID.

## 4. Secure Boot OVMF firmware and Microsoft keys

| Item | Observed |
| --- | --- |
| Loader | `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` |
| Loader flags | `readonly='yes' secure='yes' type='pflash'` |
| Loader SHA-256 | `cc150d941d4f1d39e596dedc545384a66ccfb3c9ba5cf9bc3a54d8d427d4d88f` |
| QEMU firmware descriptor | `50-edk2-ovmf-x86_64-secure-4m.json` |
| Descriptor features | `requires-smm`, `secure-boot` |
| SMM | `<smm state='on'/>` |
| Package | `edk2-ovmf 202608-1` |

`virt-fw-vars --print --verbose` on the guest NVRAM reported:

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

The Microsoft UEFI CA and Option ROM CA entries are present for later Secure Boot loading of signed GPU option ROM code. Live Secure Boot runtime was not observed, because the VM was not started.

The definition uses explicit loader and NVRAM paths. Arch firmware descriptors advertise Secure Boot without `enrolled-keys`, and their NVRAM template is the empty stock VARS file.

## 5. OVMF NVRAM configuration

| Item | Observed |
| --- | --- |
| Guest NVRAM | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` |
| Template | `/home/@HOST_USER@/VMs/dynamicgpu-win11/OVMF_VARS.ms.fd` |
| Size | `540672` bytes each |
| Guest NVRAM SHA-256 | `e531530459a56f1d95492cffdda1089a726fee24d6706c5da82c42d1cba7954c` |
| Template SHA-256 | `e531530459a56f1d95492cffdda1089a726fee24d6706c5da82c42d1cba7954c` |
| Guest matches template | yes |
| Guest differs from empty stock `/usr/share/edk2/x64/OVMF_VARS.4m.fd` | yes |
| Stock VARS SHA-256 | `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e` |
| Filesystem serial | `@LINUX_NVME_SERIAL@` |

The enrolled guest NVRAM already exists, so a later successful start would reuse it rather than copy the empty Arch stock template.

Inactive XML:

```xml
<os>
  <type arch='x86_64' machine='pc-q35-11.1'>hvm</type>
  <loader readonly='yes' secure='yes' type='pflash' format='raw'>/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd</loader>
  <nvram template='/home/@HOST_USER@/VMs/dynamicgpu-win11/OVMF_VARS.ms.fd' templateFormat='raw' format='raw'>/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd</nvram>
</os>
```

The saved XML `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.xml` matches the inactive dump. `virt-xml-validate` accepted both the inactive dump and the defined XML.

## 6. TPM 2.0 and swtpm

| Item | Observed |
| --- | --- |
| Model | `tpm-crb` |
| Backend | emulator |
| Version | `2.0` |
| Package | `swtpm 0.10.2-2` |
| Binary | `/usr/bin/swtpm` |
| Setup helper | `/usr/bin/swtpm_setup` |
| Emulator version string | `TPM emulator version 0.10.2` |
| `swtpm` process | none |
| Persistent swtpm state | none yet |

No `swtpm` process is expected while the domain is shut off. Libvirt creates the TPM state on first start.

Inactive XML:

```xml
<tpm model='tpm-crb'>
  <backend type='emulator' version='2.0'/>
</tpm>
```

## 7. NVIDIA GPU and audio VFIO ownership

| Function | ID | Driver | IOMMU group |
| --- | --- | --- | --- |
| `0000:02:00.0` | `10de:2d59` | `vfio-pci` | 12 |
| `0000:02:00.1` | `10de:22eb` | `vfio-pci` | 12 |

IOMMU group 12 contains exactly those two functions. Both are assigned in the inactive XML as managed vfio hostdevs to guest `0000:06:00.0` and `0000:06:00.1`. The GPU hostdev has `<rom bar='on'/>`.

`vfio`, `vfio_pci`, and `vfio_iommu_type1` are loaded. No QEMU process holds the group.

## 8. Intel iGPU ownership

| Function | ID | Driver | IOMMU group |
| --- | --- | --- | --- |
| `0000:00:02.0` | `8086:7d67` | `i915` | 0 |

Intel is not assigned to the guest. The host display stack remains on `i915`.

## 9. Installation ISO attachments

| Media | Path | Target | Boot order | SHA-256 |
| --- | --- | --- | --- | --- |
| Windows 11 ISO | `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso` | SATA `sda` CDROM, readonly | 1 | `bd4307df32bc8af33b39ccecb1174aeb345386630f89a2b86c7a4e36b55ea650` |
| VirtIO ISO | `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso` | SATA `sdb` CDROM, readonly | none | `303f7ae40dad495d6ae474fdc571df58958a4dbc5c37a522d80f9a203867949d` |
| Guest disk | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` | virtio `vda` | 2 | `5f410fcdaf87b27013fae3379ab46a1e856fb65de12810f8ad49ca1c6385985c` |

| Item | Windows ISO | VirtIO ISO |
| --- | --- | --- |
| Size | `9047330816` bytes | `877373440` bytes |
| `file(1)` | ISO 9660 bootable `CCCOMA_X64FRE_EN-US_DV9` | ISO 9660 `virtio-win-0.1.302` |
| Filesystem serial | `@LINUX_NVME_SERIAL@` | `@LINUX_NVME_SERIAL@` |

The VirtIO ISO still contains `viostor/w11/amd64/` and `vioscsi/w11/amd64/`. `viostor/w11/amd64/viostor.inf` is a hard link to `amd64/w11/viostor.inf` (`2997` bytes). Windows Setup will need `viostor\w11\amd64\` to see the virtio-blk disk. That is an install step after a successful start.

Both ISO hashes match the earlier storage and definition reports.

## 10. Windows NVMe serial boundary

Windows disk identity, read from sysfs only:

| Item | Observed |
| --- | --- |
| Current name | `/dev/nvme0n1` |
| Model | `WD PC SN7100S SDFPMSL-1T00-1101` |
| Serial | `@WINDOWS_NVME_SERIAL@` |
| Mounts | none |

The inactive XML, defined XML, and `/home/@HOST_USER@/VMs/dynamicgpu-win11` contain none of:

- serial `@WINDOWS_NVME_SERIAL@`
- `nvme0`
- `/dev/nvme*`
- model `SDFPMSL-1T00-1101`
- NTFS UUID `@WINDOWS_OS_UUID@`

Every guest file used by the domain resolves to `/dev/nvme1n1p2` on Arch serial `@LINUX_NVME_SERIAL@`:

| Path | Serial |
| --- | --- |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` | `@LINUX_NVME_SERIAL@` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso` | `@LINUX_NVME_SERIAL@` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` | `@LINUX_NVME_SERIAL@` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/OVMF_VARS.ms.fd` | `@LINUX_NVME_SERIAL@` |
| `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso` | `@LINUX_NVME_SERIAL@` |
| `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` | `@LINUX_NVME_SERIAL@` |

## 11. VM remains shut off

| Item | Observed |
| --- | --- |
| `virsh list --all` | `dynamicgpu-win11` shut off |
| `virsh domstate` | shut off |
| QEMU guest process | none |
| Guest files open | none |

## First-boot blocker: QEMU cannot open guest storage

`/etc/libvirt/qemu.conf` has no active `user`, `group`, `dynamic_ownership`, or `namespaces` setting. The Arch libvirt package default QEMU identity is `libvirt-qemu`. The installed driver contains that user name, `qemu.conf` documents `#user = "libvirt-qemu"`, and the host account exists:

| Item | Observed |
| --- | --- |
| QEMU user | `libvirt-qemu` uid `958` |
| Groups | `libvirt-qemu`, `kvm` |
| `/home/@HOST_USER@` | `drwx------ @HOST_USER@:@HOST_USER@` |
| ACL on `/home/@HOST_USER@` | owner only |
| `runuser -u libvirt-qemu -- test -x /home/@HOST_USER@` | failed |
| `runuser -u libvirt-qemu -- test -r` QCOW2, NVRAM, Windows ISO, VirtIO ISO | failed |
| `runuser -u root -- test -r` QCOW2, Windows ISO, OVMF code | succeeded |

Dynamic ownership can relabel the image files after libvirt opens them. It does not grant `libvirt-qemu` execute permission on `/home/@HOST_USER@`. The QEMU process would still be unable to traverse the home directory.

This is a start blocker. The guest definition, disk, firmware, TPM, PCI ownership, and ISO attachments can be correct and the first boot can still fail with a permission error.

## Remaining install notes after the access blocker is cleared

1. Re-check that both NVIDIA functions are still on `vfio-pci` immediately before start.
2. Windows Setup loads `viostor\w11\amd64\` from the VirtIO ISO when the virtio-blk disk is not listed.
3. Secure Boot runtime can be confirmed only after guest firmware actually boots.
4. `swtpm` state is created on first start.

## What this verification did not do

- Did not start the VM.
- Did not reboot.
- Did not modify guest files, XML, firmware, NVRAM, or permissions.
- Did not change PCI bindings.
- Did not mount or open the Windows NVMe for write.

## GO / NO-GO

**GO for the eleven requested configuration and host-state checks.** Disk integrity, 70 GiB capacity, dynamic allocation on Arch serial `@LINUX_NVME_SERIAL@`, Secure Boot enrollment, NVRAM, TPM 2.0, VFIO ownership, Intel `i915`, ISO attachments, storage boundary, and shut-off state all pass.

**NO-GO for the first Windows installation boot.** `libvirt-qemu` cannot read the guest disk, NVRAM, or ISOs under `/home/@HOST_USER@` mode `0700`. Clear that access blocker, then re-verify, before any start attempt.
