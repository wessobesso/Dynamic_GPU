# Instrumented OVMF GOP Load Rejection Analysis

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

Date: 2026-12-17
EDK2 source commit: `556dcfb466e9f05affeaff881d738807f8156d3c`

## Root-cause assessment

The observed `EFI_ACCESS_DENIED` is very unlikely to be rejection of the NVIDIA signature by `db`/`dbx` or because the signer expired. The strongest source-level explanation is EDK2's **third-party image deferral gate** in `SecurityStubDxe`: before EndOfDxe, a non-firmware-volume image is queued for deferred loading and `FileAuthentication()` returns `EFI_ACCESS_DENIED` immediately, before the Secure Boot verifier handlers run.

That conclusion is strongly supported by the configuration and database inspection:

- `OvmfPkgIa32X64.dsc` sets `PcdOptionRomImageVerificationPolicy` to `0x00`. `SecurityPkg.dec` defines `0x00` as “Always trust the image.” The Secure Boot verification handler returns success immediately for `ALWAYS_EXECUTE` and therefore does not inspect `db`, `dbx`, or certificate validity for this option-ROM image under that policy.
- The Security2 stub calls `Defer3rdPartyImageLoad()` before dispatching any Security2 handlers. For a file outside an FV, that function returns `EFI_ACCESS_DENIED` while `mEndOfDxe` is false; after EndOfDxe it returns success. This status is returned by `Security2StubAuthenticate()` as-is.
- The diagnostic VM's disposable `db` includes the exact Microsoft Corporation UEFI CA 2011 certificate that issued the signed NVIDIA GOP. The image Authenticode digest and known signer/CA certificate hashes are absent from the disposable `dbx` entries.

The remaining limitation is runtime proof: the serial capture is still root-owned and unreadable in this session. The trace summary does not include the SecurityStub debug line that reports whether the image was deferred before EndOfDxe. Therefore the exact branch taken cannot be stated as independently confirmed from the runtime trace. The best-supported root cause is the EndOfDxe deferral check; a readable capture containing the `[Security] 3rd party image ... EndOfDxe: is deferred to load before EndOfDxe` line would close that last gap. The trace's `SECUREBOOT_VERIFY` label is broader than its name suggests: the instrumentation logs the return of the *entire* Security2 `FileAuthentication()` callback, which includes this deferral gate.

## Exact load/authentication path

The relevant flow in this build is:

1. `ProcessOpRomImage()` calls `gBS->LoadImage()` for the PCI ROM image path.
2. DXE Core obtains the image bytes using the PCI ROM device path and calls `gSecurity2->FileAuthentication()`.
3. `SecurityStubDxe`'s `Security2StubAuthenticate()` first calls `Defer3rdPartyImageLoad(File, BootPolicy)` whenever `FileBuffer != NULL`. If that returns an EFI error, it returns immediately without calling `ExecuteSecurity2Handlers()`.
4. Otherwise, the security manager executes the registered verify, defer, measure, and connection-policy handlers. The Secure Boot image verifier's option-ROM policy is set to `ALWAYS_EXECUTE` (`0`), so `DxeImageVerificationHandler()` returns `EFI_SUCCESS` before parsing or checking the signature.
5. If Security2 returns `EFI_ACCESS_DENIED`, DXE Core's `LoadImage()` propagates it and does not create an image handle. `ProcessOpRomImage()` therefore does not call `StartImage()` for that attempt.

The Security2 call is instrumented in Image.c (historical reference: `/tmp/dynamicgpu-instrumented-ovmf/edk2/MdeModulePkg/Core/Dxe/Image/Image.c:1281`, in a temporary EDK2 checkout that was not kept). Its diagnostic label does not isolate the DxeImageVerificationLib handler. The pre-handler gate is in SecurityStub.c (historical reference: `/tmp/dynamicgpu-instrumented-ovmf/edk2/MdeModulePkg/Universal/SecurityStubDxe/SecurityStub.c:140`, in a temporary EDK2 checkout that was not kept); the EndOfDxe branch and exact `EFI_ACCESS_DENIED` return are in Defer3rdPartyImageLoad.c (historical reference: `/tmp/dynamicgpu-instrumented-ovmf/edk2/MdeModulePkg/Universal/SecurityStubDxe/Defer3rdPartyImageLoad.c:351`, in a temporary EDK2 checkout that was not kept). The option-ROM policy value is in OvmfPkgIa32X64.dsc (historical reference: `/tmp/dynamicgpu-instrumented-ovmf/edk2/OvmfPkg/OvmfPkgIa32X64.dsc:680`, in a temporary EDK2 checkout that was not kept); policy value meanings are in SecurityPkg.dec (historical reference: `/tmp/dynamicgpu-instrumented-ovmf/edk2/SecurityPkg/SecurityPkg.dec:388`, in a temporary EDK2 checkout that was not kept).

## Possible `EFI_ACCESS_DENIED` sources in this path

### Security2 callback, before registered verification handlers

`Defer3rdPartyImageLoad()` returns `EFI_ACCESS_DENIED` if all of the following hold: `FileBuffer` is non-NULL (the caller invokes it in this case), the device path is not in a firmware volume, and EndOfDxe has not yet been signaled. This is independent of Secure Boot variables and certificate validity.

### DxeImageVerificationLib handler

In general, its `EFI_ACCESS_DENIED` returns include:

- Verification policy `NEVER_EXECUTE` (`1`).
- A non-NULL SecureBoot mode that requires checking, but `FileBuffer == NULL`.
- Authentication failure at the end of the verifier under a deny policy: invalid/non-PE image structure, malformed or unusable Authenticode data, failed image hashing, a signature that cannot be authenticated by an allowed `db` certificate, or a revocation/hash hit in `dbx`.

For the built diagnostic OVMF configuration, the option-ROM PCD is `ALWAYS_EXECUTE` (`0`), which exits successfully before those database/signature paths. The PCD's only other source-tree write in the inspected tree is a platform-specific AMD SEV runtime override; the diagnostic guest is configured as the ordinary Q35 OVMF platform, not AMD SEV. Thus the DxeImageVerificationLib `NEVER_EXECUTE`, `db`, `dbx`, certificate, and Authenticode checks do not explain the reported PCI option-ROM callback denial for this configuration.

DXE Core later also checks legacy Security authentication state after Security2 succeeds. That is a separate callback from the instrumented `SECUREBOOT_VERIFY result` line. It can reject an image whose extraction authentication status marks a signed image as failed/not tested. No such later legacy-state failure is included in the supplied trace summary, and it cannot explain a Security2 return logged as `EFI_ACCESS_DENIED`.

## Disposable varstore and image comparison

The diagnostic domain XML points its NVRAM device to `/tmp/dynamicgpu-instrumented-ovmf/gopdiag_VARS.fd`; this is the disposable copy. It was parsed read-only using `virt-fw-vars 26.12-1` and the Python `virt.firmware` parser. No variable was edited.

### Varstore outputs

```text
virt-fw-vars -i /tmp/dynamicgpu-instrumented-ovmf/gopdiag_VARS.fd -p
SecureBootEnable    : bool: ON
PK                  : blob: 1575 bytes
KEK                 : blob: 3066 bytes
db                  : blob: 7636 bytes
dbx                 : blob: 14072 bytes
```

The varstore has `CustomMode=off` and `VendorKeysNv=0x01`. The raw persistent store does not contain the volatile UEFI global variable `SecureBoot`; therefore the exact runtime value of that volatile variable is not directly present in this file. The configured Secure Boot enable flag is ON, a PK is enrolled, and the diagnostic XML requests Secure Boot firmware.

```text
varstore SHA-256: 881489d238ea4559ab75b2d3825beb5d9cb2635279098005907b2dac0f8a9dd0
PK payload SHA-256: 485aca0cb5f875572c905e6f19ec0a249cf438b005a3e27257ac4bd3f56777bd (1 X.509 entry)
KEK payload SHA-256: cc3a5dbc7b3aec3b60c0da33510bf93f402479bbf445dc360e6111afa70c6342 (2 X.509 entries)
db payload SHA-256: 82569e1d45ff5fd40ab861e562113421410649e436f6bb0b6445310cf7a8c018 (5 X.509 entries)
dbx payload SHA-256: 967563eb50e93c64d4c16553d248a81a93f52521c309354f1492e052f63d8edb (292 SHA-256 entries; 0 X.509 entries)
```

PK is `Windows OEM Devices PK` (certificate SHA-256 `2f569e8edaf9657dc4951c29598725255c7f821472db71374211fe44d082546f`). KEK contains `Microsoft Corporation KEK CA 2011` and `Microsoft Corporation KEK 2K CA 2023`.

`db` contains:

- Microsoft Windows Production PCA 2011 — `e8e95f0733a55e8bad7be0a1413ee23c51fcea64b3c8fa6a786935fddcc71961`
- Windows UEFI CA 2023 — `076f1fea90ac29155ebf77c17682f75f1fdd1be196da302dc8461e350a9ae330`
- Microsoft Corporation UEFI CA 2011 — `48e99b991f57fc52f76149599bff0a58c47154229b9f8d603ac40d3500248507`
- Microsoft UEFI CA 2023 — `f6124e34125bee3fe6d79a574eaa7b91c0e7bd9d929c1a321178efd611dad901`
- Microsoft Option ROM UEFI CA 2023 — `e5be3e64c6e66a281457ecdece0d6d0787577aad2a3a0144262c10c14ba8d8f1`

The NVIDIA GOP signer is Microsoft Windows UEFI Driver Publisher (certificate SHA-256 `0c3c16d5ddd33ed278a2fb0a3777458677b26ae901f49841f5f145906d2be7b5`), issued by Microsoft Corporation UEFI CA 2011. A read-only chain comparison found that the PKCS#7 signer chain links to the exact CA certificate in this disposable `db`. Earlier cryptographic signature verification also succeeded.

```text
NVIDIA GOP file SHA-256:         0f948479d0a2e1a94180279932cf88f06edd0a6b70e4119dceaa6cda79fa9f56
NVIDIA GOP Authenticode SHA-256: d5aee9859691977ba4e3a1fcfc897f431183ed33527ca591faad7e6fbb6c8781
Authenticode hash in db:   False
Authenticode hash in dbx:  False
Signer cert hash in dbx:   False
UEFI CA 2011 hash in dbx:  False
```

`dbx` consists only of SHA-256 signature lists, not X.509 revocation certificates. None of the image digest, signer certificate fingerprint, or issuing CA fingerprint is present. Expiry is therefore not implicated by the active database contents. In addition, the option-ROM verification policy bypasses those database checks in this OVMF configuration.

## Why the isolated shell test succeeded

The shell test loaded the same signed EFI file as a file from test media after firmware boot had progressed to the UEFI Shell. By then EndOfDxe had been signaled, so the third-party-image deferral check allowed the load to continue. The file's signer chain was accepted by the enrolled Microsoft UEFI CA 2011 certificate in that test's `db`; the prior report confirms the shell loaded and started the driver. That path and point in the boot lifecycle differ from PCI option-ROM dispatch. PCI ROM dispatch can encounter the separate SecurityStub deferral rule before the verifier; an Access Denied status there is not evidence that the certificate failed Secure Boot validation.

## Confirmed evidence vs. remaining uncertainty

**Confirmed from source/configuration and saved variable contents:** the OVMF option-ROM verification PCD is `ALWAYS_EXECUTE`; SecurityStub has a prior non-FV third-party deferral gate that returns `EFI_ACCESS_DENIED` before EndOfDxe; the diagnostic `db` trusts the issuing UEFI CA 2011 certificate; and the saved `dbx` does not revoke the image digest or its signer/issuer certificates.

**Not confirmed from the runtime trace:** whether `mEndOfDxe` was false during the reported callback failure. The serial log remains root-owned and unreadable without privilege escalation, which was not attempted for this investigation. The supplied trace summary does not include the SecurityStub debug line or a direct EndOfDxe marker. Thus the rejection is not conclusively proven to be that branch, although it is the source-level path matching the observed Security2 `EFI_ACCESS_DENIED` while excluding the configured verifier's db/dbx policy as the cause.

To close the last runtime gap, a readable copy of the existing trace should include the `[Security] 3rd party image ... EndOfDxe` line adjacent to the `SECUREBOOT_VERIFY` result. No VM or GPU action is needed for that log review.
