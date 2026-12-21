# Disposable OVMF PCI Option-ROM Deferral Bypass

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

Date: 2026-12-17
EDK2 commit: `556dcfb466e9f05affeaff881d738807f8156d3c` (`edk2-stable202611`)

## Result

A separate DEBUG/GCC OVMF CODE image was built successfully with a narrowly scoped PCI option-ROM exception in `Defer3rdPartyImageLoad()`. The exception applies only when the image path has PciBusDxe's terminal media-relative-offset node, that node resolves as the remainder after locating a PCI I/O controller, the controller exposes both `EFI_PCI_IO_PROTOCOL` with a valid ROM image and `EFI_LOAD_FILE2_PROTOCOL`, and the offset range is within that ROM. A trace marker reports the PCI BDF and ROM range when the exception is used.

The installed OVMF and existing instrumented OVMF CODE images were not overwritten. No VM was started, stopped, or modified. No VARS file, XML file, or boot configuration was changed. GPU, host NVMe, and PCI state were not accessed for this build.

## Source behavior inspected

At this exact commit, `Security2StubAuthenticate()` calls `Defer3rdPartyImageLoad()` for images with a non-NULL buffer and returns any error from it before running registered Security2 handlers. `Defer3rdPartyImageLoad()` previously exempted firmware-volume images only; all other pre-EndOfDxe images were queued and returned `EFI_ACCESS_DENIED`.

PciBusDxe constructs a PCI option-ROM image path by appending a terminal `MEDIA_RELATIVE_OFFSET_RANGE_DP` node to the PCI controller's device path. Its `PciIoDevice` controller handle exposes `EFI_PCI_IO_PROTOCOL` and `EFI_LOAD_FILE2_PROTOCOL`; the LoadFile2 implementation validates the option-ROM header and extracts the requested image range. This gives the security stub a concrete source marker and protocol association, so the change does not rely on a broad “all PCI paths” or “all LoadFile2” exemption.

## Patch

The complete focused diff is [instrumented-ovmf-deferral-bypass.patch](instrumented-ovmf-deferral-bypass.patch). It:

- Adds `IsPciOptionRomImage()` to `Defer3rdPartyImageLoad.c`.
- Uses `LocateDevicePath()` to require that the PCI I/O controller is the exact device-path prefix preceding the terminal ROM range node.
- Requires the same controller to expose PCI I/O with a non-NULL ROM image and in-range end offset, as well as LoadFile2.
- Returns success from the deferral gate for that specific image class and emits `[GOPDIAG] PCI_ROM_DEFERRAL_BYPASS` with BDF and offsets.
- Adds the two consumed protocol GUIDs to `SecurityStubDxe.inf` so the protocol references link.
- Leaves `Security2StubAuthenticate()` ordering and all other deferral branches unchanged.

`git diff --check` passed for both patch files.

## Build

The build used a separate detached worktree at the exact commit, with the existing GOP instrumentation changes applied and the bypass patch layered on top. No installed firmware path was used as an output.

```text
Platform: OvmfPkg/OvmfPkgIa32X64.dsc
Architectures: IA32, X64
Target/toolchain: DEBUG / GCC
Defines: FD_SIZE_4MB, NETWORK_HTTP_BOOT_ENABLE, NETWORK_IP6_ENABLE,
         TPM_ENABLE, TPM1_ENABLE, TPM2_ENABLE, NETWORK_TLS_ENABLE,
         SECURE_BOOT_ENABLE, SMM_REQUIRE, DEBUG_ON_SERIAL_PORT
Result: - Done -
Build end time: 08:44:03, Dec. 17, 2026
Build total time: 00:00:25
```

Full command output is preserved in `instrumented-ovmf-deferral-bypass-build.log` (historical reference: a local file from the reference laptop, not published). The build log contains LTO serial-compilation warnings, but no build error; the final FV assembly completed.

```text
Alternative CODE: /tmp/dynamicgpu-instrumented-ovmf/OVMF_CODE.deferral-bypass.instrumented.fd
Size: 3,653,632 bytes
SHA-256: 5cd2e97e58072b689fe869a39de2f30dd92fba8852e98cf01e772309fd956e86

Previous instrumented CODE SHA-256:
0d15903805033f4e503cedf228c104ddf2678c71e78f265521d8c25353a19d7f

Installed OVMF CODE SHA-256:
2df8cc93042f6c8007545f93074895291be243e4c0e8e258591f8b9d19b55574
```

## Why this should address the suspected gate

The PCI ROM LoadImage path is `PciDevice->DevicePath + MEDIA_RELATIVE_OFFSET_RANGE_DP`. That path resolves to the same controller handle which advertises PCI I/O and LoadFile2, and its range is checked against that controller's ROM size. For a matching path, `Defer3rdPartyImageLoad()` now returns success instead of queueing and returning `EFI_ACCESS_DENIED`; `Security2StubAuthenticate()` then continues into its usual registered Security2 handlers. The new marker lets a later serial trace confirm the exception actually matched.

This is a test of the suspected *deferral timing* gate only. It does not make `StartImage()` or GOP initialization succeed automatically, and it does not relax other deferral cases.

## Security implications

- The exception covers every PCI option-ROM image matching this PciBusDxe protocol/device-path form, not just the RTX 5060. A malicious or faulty PCI option-ROM driver could therefore execute before EndOfDxe. This change intentionally removes the timing barrier for that class and is for disposable diagnostics only.
- The Secure Boot build setting and option-ROM verification PCD were preserved. In this OVMF platform DSC, `PcdOptionRomImageVerificationPolicy` is `0x00` (“Always trust”); therefore the existing verifier policy already skips db/dbx signature checks for PCI option-ROM images. This patch does not change that policy or add signature checks. Secure Boot remains configured by the disposable VARS state, but this experiment must not be described as a signed-ROM verification test.
- No other third-party image class is exempted. Network/PXE LoadFile images and filesystem images continue through the existing deferral behavior.

## Proposed diagnostic procedure (not executed)

1. In a later, separately approved test window, create a new domain such as `dynamicgpu-gopdiag-bypass` by copying the existing diagnostic-domain definition. Do not edit or reuse the original `dynamicgpu-win11` definition or its NVRAM.
2. Create a new disposable VARS file, for example `/tmp/dynamicgpu-instrumented-ovmf/gopdiag_VARS.deferral-bypass.fd`, from the preserved pre-test VARS backup. Keep the source backup and current diagnostic VARS untouched. Record the new file's hash before boot.
3. In that new domain only, point the secure, read-only pflash code loader to `/tmp/dynamicgpu-instrumented-ovmf/OVMF_CODE.deferral-bypass.instrumented.fd` and the NVRAM entry to the new disposable VARS path. Retain Q35, Secure Boot, SMM, serial/debugcon logging, and the same guest PCI placement. Keep disks and networks absent.
4. Before any later boot, re-audit the domain XML and verify both NVMe devices are absent. Starting a domain with VFIO GPU functions may trigger GPU initialization/reset as part of device assignment; do not perform that test under the current no-reset/no-GPU-operation constraint without explicit authorization.
5. If authorized, capture the full serial trace and confirm the sequence for guest `06:00.0`: `PCI_ROM_DEFERRAL_BYPASS`, Security2 result, `LOAD_IMAGE`, `START_IMAGE`, Driver Binding, GOP install, and GOP mode query. The bypass marker alone proves only that the path matched. Use a graceful guest shutdown and do not alter the original VM or its VARS.

This proposed procedure has not been executed. No new VM, VARS file, or XML file was created for it.
