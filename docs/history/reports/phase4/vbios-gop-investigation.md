# DynamicGPU VBIOS / GOP investigation

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-17 07:06 EST  
**Mode:** leave VFIO VM mode, return to default Arch GPU mode, then inspect the physical option ROM  
**GPU reset:** no  
**Forced VM stop:** no  
**VM XML, boot configuration, or PCI binding configuration change:** no  
**Manual PCI memory-decode enable:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  
**Code 43 fix attempted:** no  

This report continues the earlier failed VFIO-mode ROM read. The VBIOS is now dumped, parsed, and compared with the current OVMF Secure Boot trust configuration.

## Verdict

The RTX 5060 VBIOS contains a UEFI GOP driver image.

The option ROM has two PCI images:

1. A legacy x86 PC-AT image.
2. An EFI x64 Boot Service Driver image.

The EFI image is compressed. After EFI decompression it is a PE32+ driver whose UTF-16 identity strings include `NVIDIA GPU UEFI Driver`, `nvgop-gb2xx`, and `NVIDIA Graphics Display Controller`. The decompressed image also contains the `EFI_GRAPHICS_OUTPUT_PROTOCOL` GUID.

That EFI image is Authenticode-signed by `Microsoft Windows UEFI Driver Publisher`, issued by `Microsoft Corporation UEFI CA 2011`. The signature verifies against the enrolled OVMF `db` certificate `Microsoft Corporation UEFI CA 2011`. The image Authenticode hash, signing certificate, and issuing CA are absent from the current `dbx`.

Time validity is a separate Secure Boot question. The signing certificate expired on 2025-08-20, the enrolled UEFI CA 2011 expired on 2026-06-27, and the signature has no timestamp. Cryptographic chain verification against `db` succeeded. Whether this OVMF build accepts that expired chain at guest firmware load time was not executed in this task.

## Phase 1 — Leave VM mode

| Step | Result |
| --- | --- |
| `dynamicgpu-win11` before shutdown | running |
| `virsh shutdown dynamicgpu-win11` | accepted |
| Libvirt state after graceful shutdown | `shut off` |
| Force-stop | not used |
| GPU `0000:02:00.0` after shutdown | still `vfio-pci` |
| Audio `0000:02:00.1` after shutdown | still `vfio-pci` |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, unmounted |

The pre-reboot kernel command line was the VFIO entry:

```text
BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm
```

GRUB default is entry 0, `Arch Linux`, which loads `/vmlinuz-linux` and `/intel-ucode.img /initramfs-linux.img` with no `dynamicgpu.mode=vm`. Boot configuration was left unchanged. The host was rebooted so that default entry would run.

## Phase 2 — Linux GPU mode

| Check | Result |
| --- | --- |
| Operating system | Arch Linux |
| Kernel | `7.3.4-arch1-2` |
| Boot ID | `@BOOT_ID@` |
| Command line | `BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` |
| `dynamicgpu.mode=vm` | absent |
| GPU `0000:02:00.0` | `nvidia` |
| Audio `0000:02:00.1` | `snd_hda_intel` |
| Intel iGPU `0000:00:02.0` | `i915` |
| `nvidia-smi` | success, driver `620.70.06`, VBIOS `98.06.2A.40.BC` |
| `dynamicgpu-win11` | shut off |
| Arch NVMe | serial `@LINUX_NVME_SERIAL@` |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, unmounted |

This is the normal default Arch GPU mode, not Windows Boot Manager and not the VFIO entry.

## Phase 3 — ROM read

### Pre-read state

| Item | Value |
| --- | --- |
| Device | `0000:02:00.0`, `10de:2d59`, subsystem `17aa:8015`, rev `a1` |
| Driver | `nvidia` |
| Sysfs ROM node | `/sys/bus/pci/devices/0000:02:00.0/rom`, 524288 bytes |
| Device enable count | `1` |
| Power state | `D0` |
| PCI command | `0x0407`, I/O+ Mem+ BusMaster+ |
| Expansion ROM before read | disabled; ROM BAR read as `0x0` |
| Disabled sysfs read | `Invalid argument` |

Unlike the earlier VFIO-mode attempt, the NVIDIA host driver had memory decode enabled. The documented sysfs ROM toggle was sufficient.

### Read and disable

1. Wrote `1` to the sysfs `rom` file.
2. Read the ROM.
3. Immediately wrote `0` to the sysfs `rom` file.
4. Verified a later ROM read failed with `Invalid argument`.

The read returned 162304 bytes and header `55 aa`. After disable:

- sysfs ROM access is disabled
- `lspci` reports `Expansion ROM at 84000000 [disabled] [size=512K]`
- GPU remains bound to `nvidia`
- VM remains shut off

The ROM BAR address `0x84000000` remained programmed after the read. The ROM enable bit and Expansion ROM decode are disabled.

### Saved artifacts

| File | Size | SHA-256 |
| --- | --- | --- |
| `reports/phase4/rtx5060-0000-02-00.0.rom` | 162304 | `4c05a88d32de74e37df42c487f8fe4e60be7bf8956f32e65e207b471d54c2ee7` |
| `reports/phase4/rtx5060-efi-gop.efi` | 186536 | `0f948479d0a2e1a94180279932cf88f06edd0a6b70e4119dceaa6cda79fa9f56` |

The ROM SHA-256 is `4c05a88d32de74e37df42c487f8fe4e60be7bf8956f32e65e207b471d54c2ee7`.

The ROM ASCII identity string is `Version 98.06.2A.40.BC`, matching `nvidia-smi`.

## PCI option ROM structure

The 162304-byte image is exactly two chained PCI ROM images. There is no trailing image after the last-image flag.

### Image 0 — legacy x86

| Field | Value |
| --- | --- |
| Offset | `0x0` |
| Header | `0xAA55` |
| PCIR offset | `0xCA0` |
| PCIR vendor:device | `10de:2d59` |
| PCIR revision | 0 |
| PCIR length | 24 |
| Class | `030000` |
| Image length | 64000 bytes, 125 × 512 |
| Code revision | `0x0001` |
| Code type | `0x00`, Intel x86 PC-AT compatible |
| Indicator | `0x00`, not last image |

### Image 1 — EFI

| Field | Value |
| --- | --- |
| Offset | `0xFA00` |
| Header | `0xAA55` |
| EFI signature | `0x0EF1` |
| EFI subsystem | `0x0B`, EFI Boot Service Driver |
| EFI machine | `0x8664`, x64 |
| Compression | `1`, EFI compressed |
| EFI image offset | `0x550` |
| PCIR offset | `0x520` |
| PCIR vendor:device | `0000:0000` |
| PCIR revision | 3 |
| PCIR length | 28 |
| Image length | 98304 bytes, 192 × 512 |
| Code type | `0x03`, EFI |
| Indicator | `0x80`, last image |

The compressed EFI payload begins with the standard EFI compression header:

| Field | Value |
| --- | --- |
| Compressed size | 96571 |
| Original size | 186536 |

EFI decompression succeeded and produced an `MZ` PE image. Tiano decompression of the same payload failed, which is consistent with EFI compression rather than Tiano compression.

## EFI image metadata and GOP evidence

The EFI image alone is not treated as proof of GOP. The decompressed PE was inspected separately.

| Field | Value |
| --- | --- |
| Format | PE32+ |
| Machine | `IMAGE_FILE_MACHINE_AMD64` |
| Subsystem | 11, `IMAGE_SUBSYSTEM_EFI_BOOT_SERVICE_DRIVER` |
| Entry point | `0x308` |
| Security directory | offset `0x2D060`, size 2120 |
| Authenticode SHA-256 | `d5aee9859691977ba4e3a1fcfc897f431183ed33527ca591faad7e6fbb6c8781` |

GOP-related metadata found in the decompressed image:

| Evidence | Result |
| --- | --- |
| `EFI_GRAPHICS_OUTPUT_PROTOCOL` GUID `9042a9de-23dc-4a38-96fb-7aded080516a` | present once, offset `0x26EF0` |
| `EFI_EDID_DISCOVERED_PROTOCOL` GUID | present |
| `EFI_EDID_ACTIVE_PROTOCOL` GUID | present |
| `EFI_DRIVER_BINDING_PROTOCOL` GUID | present |
| `EFI_PCI_IO_PROTOCOL` GUID | present |
| UTF-16 `NVIDIA GPU UEFI Driver` | present |
| UTF-16 `nvgop-gb2xx` | present |
| UTF-16 `NVIDIA Graphics Display Controller (xx.xx.xx.xx.xx)` | present |
| Build string `NV-UEFI-BLD-INFO` | present |

Confirmed: the VBIOS contains an EFI x64 Boot Service Driver that identifies itself as an NVIDIA GPU UEFI driver and carries GOP / EDID protocol GUIDs.

Not executed here: loading that driver under OVMF and observing a live GOP handle or framebuffer. Protocol GUID presence is metadata evidence of a GOP driver image. It is not a runtime proof that the driver initializes successfully on this guest.

## Secure Boot compatibility

### Current OVMF trust configuration

The guest NVRAM is `/var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11_VARS.fd`.

| Item | Value |
| --- | --- |
| `SecureBootEnable` | ON |
| PK | Windows OEM Devices PK |
| db | Microsoft Windows Production PCA 2011; Windows UEFI CA 2023; Microsoft Corporation UEFI CA 2011; Microsoft UEFI CA 2023; Microsoft Option ROM UEFI CA 2023 |
| dbx | 292 SHA-256 entries |

### ROM signature

| Field | Value |
| --- | --- |
| Signed object | decompressed EFI PE |
| Digest | SHA-256 Authenticode |
| Signer | Microsoft Windows UEFI Driver Publisher |
| Issuer | Microsoft Corporation UEFI CA 2011 |
| Signer serial | `0x3300000065ddc878ba53b94fb5000100000065` |
| Signer validity | 2024-08-22 through 2025-08-20 |
| Timestamp / countersignature | absent |
| `sbverify` against enrolled UEFI CA 2011 | Signature verification OK |
| `sbverify` against Option ROM UEFI CA 2023 | failed |
| `sbverify` against the other enrolled db CAs | failed |

### dbx check

None of these are present in the current dbx:

- EFI Authenticode hash `d5aee9859691977ba4e3a1fcfc897f431183ed33527ca591faad7e6fbb6c8781`
- signer certificate SHA-256 `0c3c16d5ddd33ed278a2fb0a3777458677b26ae901f49841f5f145906d2be7b5`
- UEFI CA 2011 SHA-256 `48e99b991f57fc52f76149599bff0a58c47154229b9f8d603ac40d3500248507`
- raw ROM SHA-256
- raw decompressed EFI SHA-256

### Compatibility assessment

Confirmed compatible with the enrolled trust list in the chain and revocation sense:

- the image is signed
- the issuer is enrolled in `db`
- `sbverify` accepts the signature against that enrolled CA
- the image and certificates are not in `dbx`

Confirmed time facts that can still cause Secure Boot rejection:

- signing certificate expired on 2025-08-20
- enrolled `Microsoft Corporation UEFI CA 2011` expired on 2026-06-27
- current date is 2026-12-17
- the Authenticode signature has no timestamp

UEFI image verification commonly checks certificate `notBefore` / `notAfter`. If this OVMF build enforces those dates, the current chain is outside its validity window. That runtime decision was not observed, because the VM was left shut off and no guest firmware load of this ROM was performed.

`Microsoft Option ROM UEFI CA 2023` is enrolled, but this ROM is not signed by that CA.

## Confirmed findings

1. Graceful Windows shutdown succeeded. The VM is shut off.
2. The host rebooted into default Arch Linux, not VFIO mode and not Windows Boot Manager.
3. GPU is bound to `nvidia`; audio is bound to `snd_hda_intel`; `nvidia-smi` works.
4. The sysfs ROM toggle succeeded in this host-driver state.
5. ROM access was disabled after the read.
6. ROM SHA-256 is `4c05a88d32de74e37df42c487f8fe4e60be7bf8956f32e65e207b471d54c2ee7`.
7. The VBIOS contains a legacy x86 image and an EFI x64 image.
8. The EFI image is compressed, decompresses to an EFI Boot Service Driver, and contains GOP protocol metadata and NVIDIA GOP identity strings.
9. The EFI image is signed by Microsoft Windows UEFI Driver Publisher under Microsoft Corporation UEFI CA 2011.
10. That CA is enrolled in the current OVMF `db`, and the image is not in `dbx`.

## Unknowns

1. Whether OVMF will load and start this GOP driver during a guest boot.
2. Whether Secure Boot on this OVMF build accepts the expired UEFI CA 2011 chain.
3. Whether a successful guest GOP start would make the RTX 5060 the POSTed adapter in the current secondary-GPU VM layout.
4. Runtime GOP framebuffer behavior. That requires a later authorized guest firmware observation.

## Live state after collection

| Check | Result |
| --- | --- |
| Host | Arch Linux, default GRUB entry |
| GPU `0000:02:00.0` | `nvidia` |
| Audio `0000:02:00.1` | `snd_hda_intel` |
| ROM sysfs access | disabled |
| Expansion ROM | disabled |
| `dynamicgpu-win11` | shut off |
| Arch NVMe | serial `@LINUX_NVME_SERIAL@` |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, untouched |
