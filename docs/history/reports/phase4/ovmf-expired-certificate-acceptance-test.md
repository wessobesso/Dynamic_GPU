# OVMF expired NVIDIA GOP certificate acceptance test

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Run date:** 2026-12-17 (America/Toronto)  
**Purpose:** Check whether installed OVMF Secure Boot accepts and starts the extracted NVIDIA EFI GOP driver with its expired signing chain.  
**Host reboot, existing Windows VM start/change, original NVRAM modification, host boot change, NVMe access, and physical GPU access:** none.

## Result

The installed `edk2-ovmf 202611-1` Secure Boot firmware accepted the extracted NVIDIA GOP EFI image and started its driver entry point when Secure Boot was enabled and the Microsoft UEFI CA 2011 trust anchor was enrolled. UEFI Shell's loaded driver list showed `NVIDIA GPU UEFI Driver` / `nvgop-gb2xx` after the shell `load -nc` command.

This confirms acceptance despite the image signer certificate's 2025-08-20 expiration. It is consistent with EDK2's Authenticode verifier disabling X.509 certificate time checks. The firmware was a RELEASE image and emitted no explicit Secure Boot verification diagnostic; acceptance is established by the successful load/start and driver registration, rather than a firmware log line.

The GOP protocol handle dump showed only the emulated QEMU VGA console handles. The NVIDIA driver could not install a GOP handle because this isolated test had no NVIDIA PCI device. This test does not establish PCI option ROM dispatch or hardware GOP initialization.

## Confirmed environment and hashes

| Item | Value |
| --- | --- |
| Host package | `edk2-ovmf 202611-1`, package build date 2026-12-02 |
| QEMU | `qemu-system-x86 11.1.4-1` |
| Firmware code | `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` |
| Original firmware code SHA-256 | `2df8cc93042f6c8007545f93074895291be243e4c0e8e258591f8b9d19b55574` |
| Disposable firmware code SHA-256 | same as original |
| Original default VARS SHA-256 | `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e` |
| Disposable default VARS template SHA-256 | same as original |
| Disposable Secure Boot VARS SHA-256 | `247f6af7cace03d4ce434f55140c766e18ca0f2359f070425d7764d375044569` |
| NVIDIA EFI image SHA-256 | `0f948479d0a2e1a94180279932cf88f06edd0a6b70e4119dceaa6cda79fa9f56` |
| NVIDIA EFI Authenticode SHA-256 | `d5aee9859691977ba4e3a1fcfc897f431183ed33527ca591faad7e6fbb6c8781` |
| Shell package | Arch `edk2-shell 202611-1`, `Shell_Full.efi` |
| Shell file SHA-256 | `f6f0b79435470243b6b3d2aab10f0e7c0d56d37c71906787e785163a6b7e6728` |
| Shell Authenticode SHA-256 enrolled in disposable `db` | `992d9043635e2cf6e8b3a65ac34d24b7fd12e5a7a210193cc6e3f02c1a6860c9` |

The NVIDIA image signer is Microsoft Windows UEFI Driver Publisher, issued by Microsoft Corporation UEFI CA 2011. The signer expired 2025-08-20, the signature has no timestamp, and prior report analysis found the image and signer absent from the Windows VM's `dbx`.

## Isolation and configuration

The test used direct QEMU, not libvirt:

- Machine: `pc-q35-11.1`, TCG acceleration, 1 GiB RAM.
- Secure Boot code: disposable byte-for-byte copy of the installed `OVMF_CODE.secboot.4m.fd`, attached read-only.
- Variable store: disposable copy of installed `OVMF_VARS.4m.fd`; Microsoft test keys and shell allowlist hash were enrolled only in a further disposable copy. `SecureBootEnable` was ON, Microsoft Corporation UEFI CA 2011 was in `db`, and the test `dbx` did not contain the NVIDIA image or signer.
- Test media: QEMU FAT directory backed only by files under `/tmp/dynamicgpu-ovmf-expiry-test/`.
- Devices: QEMU-emulated chipset, SATA test media, and standard emulated VGA. No VFIO device, physical PCI device, network interface, or physical block device was attached. `-nodefaults` was used; no host NVMe paths were passed to QEMU.
- The shell itself is unsigned. Its Authenticode image digest was added to the disposable `db` so that the test harness could start under Secure Boot. This does not whitelist the NVIDIA image.
- The shell ran `load -nc fs0:\rtx5060-efi-gop.efi`, listed loaded drivers, dumped GOP protocol handles, then shut down the test VM. QEMU exited after guest shutdown.

The disposable setup used the same Microsoft UEFI CA 2011 trust anchor relevant to the NVIDIA signer, but it did not reuse the Windows VM's NVRAM. That VM's exact `db`/`dbx` byte contents therefore were not reproduced.

## Evidence and interpretation

The captured UEFI Shell screen is `ovmf-expired-certificate-test-screen.png` (historical reference: a local file from the reference laptop, not published). It shows the NVIDIA driver row and the GOP protocol handle dump.

- The first boot attempt was blocked before `startup.nsh`: OVMF displayed `Access Denied -- rejected probably by Secure Boot`. That test copy had the shell's ordinary SHA-256 hash enrolled, which is not the PE/COFF Authenticode digest Secure Boot checks.
- After adding the shell's Authenticode digest to a fresh disposable VARS copy, OVMF started the shell under Secure Boot.
- The shell reached `startup.nsh`, ran the NVIDIA `load -nc` command, and listed a loaded driver named `NVIDIA GPU UEFI Driver` with module `nvgop-gb2xx`. This confirms the firmware `LoadImage()` verification and the image `StartImage()` entry point succeeded for the NVIDIA EFI image.
- `dh -p 9042A9DE-23DC-4A38-96FB-7ADED080516A` showed the QEMU VGA Graphics Output handles only. No NVIDIA GOP handle is expected without a physical NVIDIA PCI function.
- The test VM shut down itself via the shell script. No QEMU test process remained at collection time.

## Confirmed vs. not established

**Confirmed:** This installed OVMF Secure Boot build accepts and starts the expired NVIDIA EFI GOP image under a test variable store that trusts Microsoft UEFI CA 2011 and does not revoke the image.

**Not established:** Exact acceptance with every byte of the Windows VM's live `db` and `dbx`; NVIDIA option-ROM discovery/dispatch from PCI; NVIDIA GOP handle installation on a matching PCI function; hardware initialization or framebuffer setup. Those require a separate GPU-attached firmware test and are not performed here.
