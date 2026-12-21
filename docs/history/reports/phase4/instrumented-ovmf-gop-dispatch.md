# Instrumented OVMF NVIDIA GOP Dispatch Test

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

Date: 2026-12-17

## Result

The isolated diagnostic VM booted with the instrumented OVMF and the NVIDIA GPU and HDMI audio functions attached. QEMU's monitor reported the expected guest PCI devices. This is not enough to determine whether OVMF found or dispatched the physical option ROM, accepted its expired certificate during PCI ROM loading, or installed/initialized NVIDIA GOP.

The diagnostic serial log was created but is owned by root with mode `0600`, so it could not be read from this session. The debugcon log is empty. A QEMU monitor screenshot attempt failed because the VM process could not create a file in the user-owned capture directory. Therefore, no instrumentation trace was available to establish the requested `LoadImage()`, `StartImage()`, Driver Binding, or GOP results. No outcome is inferred from the missing trace.

## Confirmed facts

- Installed package/source identity: `edk2-ovmf 202611-1`; the matching Arch PKGBUILD selects tag `edk2-stable202611`, resolved to commit `556dcfb466e9f05affeaff881d738807f8156d3c`.
- The installed Secure Boot code image `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` SHA-256 is `2df8cc93042f6c8007545f93074895291be243e4c0e8e258591f8b9d19b55574`.
- The instrumented DEBUG/GCC OVMF code image is `/tmp/dynamicgpu-instrumented-ovmf/OVMF_CODE.instrumented.fd`, SHA-256 `0d15903805033f4e503cedf228c104ddf2678c71e78f265521d8c25353a19d7f`. It was built from the matching source commit with the package's IA32/X64, 4 MiB, Secure Boot, and SMM build settings. It is a separate file; installed firmware was not overwritten.
- The extracted signed GOP image `reports/phase4/rtx5060-efi-gop.efi` has SHA-256 `0f948479d0a2e1a94180279932cf88f06edd0a6b70e4119dceaa6cda79fa9f56`.
- The disposable variable store was copied from the Windows VM variable store before boot. The backup SHA-256 is `5d42dc46079851ba35582d8e1d7d8578650ea15b17d0bd4d5ded4f1286fffe07`; the disposable copy after the run is `881489d238ea4559ab75b2d3825beb5d9cb2635279098005907b2dac0f8a9dd0`. The original Windows VM variable store was not used as the diagnostic store.
- The isolated domain XML is `/tmp/dynamicgpu-instrumented-ovmf/dynamicgpu-gopdiag.xml`, SHA-256 `001e74d1b7301ace151de2d8945c4dcb0296e890ea3c495c7c34753ff8130e86`. It configured Q35, Secure Boot, SMM, a QEMU VGA device, and the two NVIDIA PCI functions. It had no disks or network interfaces. QEMU's process arguments confirmed the diagnostic code image and disposable variable store paths.
- The QEMU monitor reported guest PCI function `10de:2d59` at `06:00.0` and audio function `10de:22eb` at `06:00.1`. This confirms guest PCI enumeration only; `info roms` did not show an NVIDIA ROM entry.
- The diagnostic serial log exists at `/tmp/dynamicgpu-instrumented-ovmf/capture/serial.log` (182,289 bytes, `root:root` mode `0600`). The debugcon log at `/tmp/dynamicgpu-instrumented-ovmf/capture/debugcon.log` is empty. The libvirt QEMU log is likewise root-only. No log contents are quoted because they could not be read.
- At last verification, the original `dynamicgpu-win11` domain was shut off, and both physical GPU functions remained bound to `vfio-pci`. No NVMe was attached to the diagnostic domain. Neither the host nor original VM was rebooted.

## Instrumentation and configuration

The separate EDK2 source tree was instrumented to log PCI option-ROM discovery, ROM image metadata/extraction, the `LoadImage()` and `StartImage()` results, the Security2 `FileAuthentication()` result, NVIDIA controller Driver Binding Supported/Start results, and NVIDIA GOP installation and mode queries. The instrumentation filters driver/GOP diagnostics to PCI vendor/device `10de:2d59`; it does not automatically call GOP `SetMode()`.

The QEMU diagnostic domain used a copy of the existing Windows VM variable store and a separate instrumented firmware code image. It did not use the Windows VM's disk, physical NVMe, or network. Its monitor showed QEMU VGA as well as the passed-through NVIDIA function.

## Unknowns and limitations

- The trace does not establish whether PCI option-ROM dispatch reached the NVIDIA image.
- There is no readable `SECUREBOOT_VERIFY` result from this run. Consequently, this run does not confirm expired-certificate acceptance/rejection along PCI ROM dispatch, despite the separate earlier manual EFI-shell test.
- `LoadImage()`, `StartImage()`, Driver Binding, GOP protocol installation, and GOP mode query outcomes remain unknown.
- PCI enumeration and BAR assignment are not evidence that the NVIDIA GOP executed or initialized.

## Cleanup state

A graceful `virsh shutdown dynamicgpu-gopdiag` request was issued, but the domain still reported `running` on subsequent checks. It was not force-stopped. The diagnostic QEMU process was still present at last observation. The original Windows VM remained shut off. No further diagnostic or instrumented GPU experiments were performed.

The serial log permission issue and the guest's failure to complete the graceful shutdown request need to be resolved before this test can yield a conclusive firmware trace. The next safe step is to arrange access to the already-created diagnostic log and obtain an approved, non-forced way to end the diagnostic VM; no further test boot is warranted until then.

## Trace interpretation against EDK2 source

Source was inspected in `/tmp/dynamicgpu-instrumented-ovmf/edk2` at the exact commit `556dcfb466e9f05affeaff881d738807f8156d3c`. The source tree contains the diagnostic instrumentation changes described above. The serial file remains unreadable in this environment (`root:root`, mode `0600`); consequently the lines around serial log lines 229–257 could not be independently inspected here. The statements below distinguish source-derived conclusions from the trace facts supplied in the follow-up request.

### Confirmed from source and supplied trace summary

- In the instrumentation, `native=%d` prints the `NativeOnly` boolean passed to `ProcessOpRomImage()`; it is not an indicator of Secure Boot mode, trust, or a device ROM's “native execution” state. See PciOptionRomSupport.c, ProcessOpRomImage (historical reference: `/tmp/dynamicgpu-instrumented-ovmf/edk2/MdeModulePkg/Bus/Pci/PciBusDxe/PciOptionRomSupport.c:658`, in a temporary EDK2 checkout that was not kept).
- `PciDeviceSupport.c` first calls `ProcessOpRomImage(PciIoDevice, TRUE)`. If it returns `EFI_NOT_FOUND`, it calls `ProcessOpRomImage(PciIoDevice, FALSE)`. See PciDeviceSupport.c (historical reference: `/tmp/dynamicgpu-instrumented-ovmf/edk2/MdeModulePkg/Bus/Pci/PciBusDxe/PciDeviceSupport.c:325`, in a temporary EDK2 checkout that was not kept).
- `ProcessOpRomImage()` starts with `RetStatus = EFI_NOT_FOUND`. A `LoadImage()` error records the device path but does not change `RetStatus`. It only sets `RetStatus = EFI_SUCCESS` after both `LoadImage()` and `StartImage()` succeed. Thus Secure Boot rejecting the first image with `EFI_ACCESS_DENIED` leaves the function's return value as `EFI_NOT_FOUND`, which triggers the second, foreign-image scan. This is a fallback scan, not a retry with Secure Boot disabled.
- The source's architecture filter compares `EFI_IMAGE_MACHINE_TYPE_SUPPORTED(machine)` with `NativeOnly`: native pass accepts supported machine types; non-native pass accepts machine types that are not supported. The macro for an X64 DXE image defines supported as `machine == EFI_IMAGE_MACHINE_X64`. The `native=0` call therefore does not select the same X64 EFI image that was considered by the `native=1` call.
- The second scan still uses the same `LoadImage()` path and therefore does not bypass Secure Boot. `MdeModulePkg/Core/Dxe/Image/Image.c` calls Security2 `FileAuthentication()` for the loaded image source; the `native` flag is not passed to that function. A Secure Boot result of `Success` only records the Security2 callback result for that specific `LoadImage()` attempt; by itself it does not prove `LoadImage()` succeeded, nor that `StartImage()` was called.
- In `ProcessOpRomImage()`, `StartImage()` is called only in the `else` branch after successful `LoadImage()`. The inserted `START_IMAGE begin` event is the direct marker that it was called. Driver Binding and GOP events are separate markers; a verification-success event does not imply either.
- The checked-in ROM dump `reports/phase4/rtx5060-0000-02-00.0.rom` is 162,304 bytes, SHA-256 `4c05a88d32de74e37df42c487f8fe4e60be7bf8956f32e65e207b471d54c2ee7`. Its PCIR chain contains a 64,000-byte legacy PCAT image followed by one 98,304-byte EFI image at offset 64,000. That EFI header is X64 (`0x8664`), compressed, and final in the chain. The extracted signed GOP EFI file is 0f948479d0a2e1a94180279932cf88f06edd0a6b70e4119dceaa6cda79fa9f56 (SHA-256). The PCAT image is skipped by `ProcessOpRomImage()` because its code type is not EFI. The non-native pass should skip the only EFI image in this saved ROM.
- The earlier isolated EFI-shell test documented in [ovmf-expired-certificate-acceptance-test.md](ovmf-expired-certificate-acceptance-test.md) loaded and started this extracted image with Secure Boot enabled, Microsoft UEFI CA 2011 trusted, and the image/signer absent from that test's `dbx`. That supports the conclusion that certificate expiry alone is not necessarily rejected by this OVMF build, but it does not establish what happened in the diagnostic VM's first verification attempt.

### Unresolved trace questions

- The follow-up summary reports `native=0` and a Security2 verification result of `Success`, but this cannot be correlated to the non-native scan of the saved VBIOS: source filtering and the ROM chain show there is no second EFI image in that ROM for that pass to load. The full `ROM_IMAGE`, device path, `SECUREBOOT_VERIFY`, `LOAD_IMAGE`, and `START_IMAGE` context at serial lines 229–257 is required to determine whether the success belongs to another image/load, another ROM buffer, another PCI device instance, or a mistaken event pairing. No second ROM image or successful second load is asserted here.
- Without the corresponding `START_IMAGE begin` and `START_IMAGE result` lines, it is not established whether `StartImage()` was reached on any second attempt. The supplied summary does not include those events.
- There is no readable `DRIVER_BINDING_SUPPORTED`, `DRIVER_BINDING_START`, `GOP_INSTALL`, `GOP_INITIAL_QUERY`, or `GOP_QUERY_MODE` evidence available in this session. NVIDIA driver binding and GOP installation/initialization remain unconfirmed.
- The `EFI_ACCESS_DENIED` callback status does not identify the reason by itself. In this EDK2 verifier, `EFI_ACCESS_DENIED` is the reject result for policy/authentication failure. Reasons can include a signing chain not allowed by the active `db`, an image or signer revoked by `dbx`, malformed or unverifiable Authenticode data, or image-verification policy. The previous shell test demonstrates expiry alone did not prevent acceptance under its disposable variables, so expiry by itself is a weak explanation for the first denial. The diagnostic VM's exact active `db`/`dbx` contents, image hash entry status, callback `authStatus`, and verifier diagnostics are not available here; no single cause can be assigned.
- The instrumentation's `[GOPDIAG] SECUREBOOT_VERIFY result` status is the return from the Security2 callback in the DXE image loader, before the loader's subsequent image-format, architecture, and other load steps. A `Success` there is not equivalent to overall `LoadImage()` success.

### Evidence needed to close the analysis

The serial log must be made readable to the workspace session by an administrator or supplied as a readable copy. Preserve the original and record its hash before analysis. Include the complete ordered trace surrounding the indicated lines, especially `ROM_DISPATCH`, every `ROM_IMAGE`, `ROM_EXTRACT`, the Security2 begin/result pair with `authStatus`, `LOAD_IMAGE` begin/result, `START_IMAGE` begin/result, and all NVIDIA Driver Binding/GOP events. Until then, the source explains the expected fallback semantics, but the apparent second verification-success event cannot be attributed to that fallback image.

## Follow-up read attempt

On 2026-12-17, a direct unprivileged read of `/tmp/dynamicgpu-instrumented-ovmf/capture/serial.log` lines 229–257 again returned `Permission denied`. No privilege escalation, permission change, VM operation, firmware/NVRAM access, or additional host-device inspection was attempted in this follow-up. The discrepancy remains unresolved. Still missing is a readable copy of the complete ordered trace around those lines, including the ROM buffer/controller/offset/size and device path for each `SECUREBOOT_VERIFY` event, its paired `LOAD_IMAGE`/`START_IMAGE` results, and the surrounding ROM dispatch and driver/GOP events. No definitive attribution or success claim is added.
