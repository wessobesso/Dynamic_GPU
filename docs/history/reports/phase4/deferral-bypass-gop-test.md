# OVMF PCI Option-ROM Deferral Bypass Test

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

Date: 2026-12-17 (America/Toronto)

## Result

The bypass diagnostic VM was created and booted, but the GOP result is **inconclusive pending readable serial trace**. Libvirt/QEMU captured 181,102 bytes of serial output. The file is owned by `root:root`, mode `0600`; the workspace user cannot read or hash it. A narrowly scoped `sudo -n cat` attempt failed because `no_new_privileges` prevents sudo from running as root. No permission changes or broader access attempts were made.

Do not infer success from the built firmware, a nonempty serial file, the visible OVMF screen, or the expected behavior of the patch. Until the serial trace is readable, the stages below are unconfirmed. The debugcon file is readable but zero bytes.

## Firmware and variable-store provenance

| Item | Evidence |
|---|---|
| OVMF CODE | `/tmp/dynamicgpu-instrumented-ovmf/OVMF_CODE.deferral-bypass.instrumented.fd` |
| CODE SHA-256 | `5cd2e97e58072b689fe869a39de2f30dd92fba8852e98cf01e772309fd956e86` (matches expected) |
| VARS source | Existing disposable diagnostic `/tmp/dynamicgpu-instrumented-ovmf/gopdiag_VARS.fd`; not the Windows VM's NVRAM or `dynamicgpu-win11_VARS.original.fd` |
| Source VARS SHA-256 before test | `881489d238ea4559ab75b2d3825beb5d9cb2635279098005907b2dac0f8a9dd0` |
| New VARS file | `/tmp/dynamicgpu-instrumented-ovmf/gopdiag_VARS.deferral-bypass.fd` |
| New VARS SHA-256 before start | `881489d238ea4559ab75b2d3825beb5d9cb2635279098005907b2dac0f8a9dd0` (byte-identical to source) |
| New VARS SHA-256 after firmware boot | `58625cfe5a33bee0a84a799ce224df6126a3f230b95c3ac66167e89325d7a98f` (read-only snapshot at 09:10; live store may continue changing) |

The diagnostic store was parsed before boot with `virt-fw-vars`; no variables were edited. It reported `SecureBootEnable: ON`, `CustomMode: off`, `VendorKeysNv: 0x01`, PK (1,575 bytes), KEK (3,066 bytes), `db` (7,636 bytes), and `dbx` (14,072 bytes). The `db` includes Microsoft Corporation UEFI CA 2011, which issued the NVIDIA GOP signer. The `dbx` contains 292 SHA-256 entries and no X.509 entries; prior read-only analysis found no NVIDIA image digest or signer/issuer hash match. Payload hashes and certificate listing are preserved in [instrumented-ovmf-secureboot-rejection-analysis.md](instrumented-ovmf-secureboot-rejection-analysis.md#varstore-outputs).

The raw store does not contain the volatile runtime UEFI `SecureBoot` variable. The persistent Secure Boot enable flag is ON, a PK is enrolled, and the domain uses `secure="yes"`; the runtime variable itself was not independently observed in this run.

**Secure Boot verification caveat:** the OVMF build's `PcdOptionRomImageVerificationPolicy` is `0x00` (`ALWAYS_EXECUTE`/always trust). This patch preserves that setting. Secure Boot remains configured and its keys remain enrolled, but the PCI option-ROM policy skips the `db`/`dbx` Authenticode verification path. Therefore even a Security2 `Success` in the trace would not prove that Secure Boot cryptographically verified the NVIDIA ROM.

## Domain and preflight

- New domain: `dynamicgpu-gopdiag-bypass`
- UUID: `@GOPDIAG_BYPASS_VM_UUID@`
- Machine: `pc-q35-11.1`; SMM enabled; secure pflash CODE; 8 GiB RAM; same diagnostic PCI topology.
- Firmware: patched CODE above; disposable VARS above.
- Serial: `/tmp/dynamicgpu-instrumented-ovmf/capture-bypass/serial.log`
- Debugcon: `/tmp/dynamicgpu-instrumented-ovmf/capture-bypass/debugcon.log`
- Host PCI `0000:02:00.0` -> guest `0000:06:00.0`; host `0000:02:00.1` -> guest `0000:06:00.1`.
- No disks or network interfaces. `domblklist --details` and `domiflist` were empty. Full live XML checks found no NVMe path, physical drive, virtual disk, or Windows NVRAM path.
- Both original domains were shut off; no QEMU processes were present before start. Both GPU functions were bound to `vfio-pci` in IOMMU group 12.
- The new XML passed `virt-xml-validate` and explicit path/device assertions before start.

Saved pre-boot XML:

- [Live libvirt XML](deferral-bypass-gop-test-preboot-live.xml), SHA-256 `0b7d8c6b1e598c640849bb35a83590698be2ddf1c66cf466e27f3de6a355ebb0`
- [Input XML](deferral-bypass-gop-test-preboot.xml), SHA-256 `8119636897aa518b9d595633f5c74f1103bdf84d9d5c21690be8f9b07513364b`

## Run and observable state

`virsh start dynamicgpu-gopdiag-bypass` succeeded. QEMU PID `65073` ran the expected patched CODE, disposable VARS, and both VFIO functions. QMP `query-status` returned `running: true`; libvirt reported `running (booted)`. The VM reached OVMF Boot Device Selection and is waiting at the boot-manager prompt. A read-only QMP screen capture showed:

```text
BdsDxe: failed to load Boot0009 "Windows Boot Manager" ...: Not Found
BdsDxe: No bootable option or device was found.
BdsDxe: Press any key to enter the Boot Manager Menu.
```

The `Boot0009` entry is a stale NVRAM boot option. The domain has no disk attached; this trace does not indicate access to a physical NVMe. The screenshot is `deferral-bypass-gop-test-screen.jpg` (historical reference: a local file from the reference laptop, not published), SHA-256 `cefed37000be538ec245897d50377561b55dc664c11be7bbca5e8a2c3d3eedb7`.

The serial file stopped growing at 181,102 bytes, timestamp 09:08:16.812. Its size and existence confirm output was captured, but its contents could not be read. The debugcon file is 0 bytes (SHA-256 `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`).

## GOP stages (guest GPU `06:00.0`)

| Stage | Result | Evidence status |
|---|---|---|
| `[GOPDIAG] PCI_ROM_DEFERRAL_BYPASS` | Unknown | Serial contents inaccessible; marker not confirmed |
| Security2 callback/result | Unknown | Serial contents inaccessible |
| `LoadImage()` | Unknown | Serial contents inaccessible |
| `StartImage()` | Unknown | Serial contents inaccessible |
| NVIDIA Driver Binding | Unknown | Serial contents inaccessible |
| GOP protocol installation | Unknown | Serial contents inaccessible |
| GOP mode query | Unknown | Serial contents inaccessible |
| GOP initialized successfully? | **Not established** | No stage result can be inferred from the screenshot or file size |
| Did Secure Boot cryptographically verify the ROM? | **No, under this build's option-ROM policy** | `PcdOptionRomImageVerificationPolicy=ALWAYS_EXECUTE`; db/dbx signature validation is skipped for PCI option-ROM images |

The serial trace must be inspected to correlate the bypass marker with the Security2 callback, image load/start statuses, Driver Binding, GOP install, and GOP mode query. The bypass marker alone would only show that the special path matched.

## Shutdown and current ownership

After the trace stopped growing and read-only QMP/screen evidence was collected, `virsh shutdown dynamicgpu-gopdiag-bypass` returned “Domain ... is being shutdown.” Six checks over 30 seconds continued to report `running (booted)`. The VM was left running; **no destroy, QMP quit, signal, reset, unbind, or rebind was performed**.

At the last check:

- `dynamicgpu-gopdiag-bypass`: running, QEMU PID `65073`.
- `dynamicgpu-gopdiag` and `dynamicgpu-win11`: shut off.
- Both GPU functions remain assigned to PID 65073 and bound to `vfio-pci`.
- Kernel messages during initial VFIO assignment show automatic resets of `0000:02:00.0` and `.1`, all followed by `reset done`. No related kernel error/failure was observed in the captured interval.
- No physical NVMe was accessed, no original VM/NVRAM/config was changed, and no installed firmware or boot configuration was changed.

## Limitation and next step

The trace cannot be analyzed further from this session because the serial file is root-owned mode `0600` and `no_new_privileges` blocks `sudo`. The exact failure point, whether the deferral exception matched, and whether NVIDIA GOP initialized are therefore unresolved.

Please provide a readable copy of `/tmp/dynamicgpu-instrumented-ovmf/capture-bypass/serial.log` at `reports/phase4/deferral-bypass-gop-test-serial.log` (preserve the original). Once available, correlate all listed events and update this report. The diagnostic VM is still running and retains the GPU assignment; do not force-stop it without explicit approval.
