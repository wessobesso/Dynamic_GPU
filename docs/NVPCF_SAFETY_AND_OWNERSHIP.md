# NVPCF safety and ownership

**Date:** 2026-12-17  
**Applies to:** `nvpcf-proxy` daemon, guest NPCF AML, libvirt wiring

## Hard prohibitions

1. **Never** map host physical address `0x63D69018` (or any host PA) into the guest.
2. **Never** expose `/dev/mem`, `/dev/port`, or raw EC device nodes to the guest.
3. **Never** blindly forward Embedded Controller methods (`SGPS`, `SDCT`, etc.).
4. **Never** execute DSM function 6’s `SystemIO` write/`Notify` storm in the guest.
5. **Never** call `MmMapIoSpace`-style GPU register access from the host proxy while VFIO owns the device.
6. **Never** modify `SSDT1` battery content as part of NVPCF work.
7. **Never** alter boot/kernel/initramfs/GPU bind configuration as part of this feature.
8. **Never** mount or write the native Windows NVMe.

## Ownership model (DynamicGPU)

This host supports **runtime switching**, verified in [VERIFICATION.md](VERIFICATION.md). Reboot-selected modes remain an optional fallback. The same ownership states apply to both:

| Mode | GPU driver | VM GPU | Proxy policy |
| --- | --- | --- | --- |
| Linux GPU | `nvidia` + `snd_hda_intel` | must not start with hostdevs | Refuse all usable mailbox budgets (`LINUX_OWNED`) |
| Windows VM | `vfio-pci` | `dynamicgpu-win11` owns both functions | Serve allowlisted **non-GPU** reads; no GPU MMIO |
| Transition | unbound / rebound | VM stopped or starting | `OWNER=QUIESCED`; reject hardware ops |

Ownership coordination is required so a running proxy cannot outlive a switch. Proxy behavior during runtime switching has not been separately verified.

### Quiesce protocol

1. Host mode change begins → daemon sets `OWNER=QUIESCED`.
2. In-flight UART responses complete or time out (≤ 150 ms).
3. Daemon drops any cached firmware handles that touch GPU/EC write paths.
4. Mode change completes → set `WINDOWS_OWNED` or `LINUX_OWNED` and rebuild cache.
5. First guest snapshot after resume must not use pre-transition samples older than 2 s.

## Safe vs unsafe operations

### Safe on host while Windows owns the GPU (VFIO)

These do **not** require NVIDIA driver or GPU BAR access:

| Source | Example | Use |
| --- | --- | --- |
| sysfs power | `/sys/class/power_supply/*/online` | `AC_ONLINE` |
| ACPI integer Names via `acpi_call` **read** of `\_SB.NPCF.*` | `ACBT`,`ATPP`,`AMAT`,`AMIT`,`DBAC`,`DBDC` | Power budgets |
| ACPI EC **read-only** temps if allowlisted | `CPUT`,`GPDT` (platform-specific paths) | Temperatures |

Each path must be allowlisted by absolute ACPI pathname. Unexpected paths → hard error, no fallback scan.

### Unsafe / forbidden while Windows owns the GPU

| Operation | Why |
| --- | --- |
| Read/write NVIDIA sysfs under `0000:02:00.0` | Conflicts with VFIO |
| `nvidia-smi`, NVML, `/dev/nvidia*` | Host driver should be absent; do not invent access |
| PCI config writes, FLR, power state changes | Guest owns device reset semantics |
| EC writes (`SDCT`, policy setters) | Side effects on shared platform firmware |
| Mapping PA `0x1C238000` or GPU BARs from proxy | Driver-private MMIO candidate; not validated |

### While Linux owns the GPU

- Do not service guest DSM implications that assume VFIO passthrough is active.
- Fixture and live modes both clear usable power/temp bits under `LINUX_OWNED`; AML UPDT rejects.
- Never let a leftover QEMU chardev session drive EC writes against a host gaming session.

## AML safety

Guest `_DSM` must:

- Gate on UUID + revision `0x0200`.
- Return `0x80000002` for func 6 and unknown funcs.
- Treat mailbox failure as `0x80000002`, not as zeroed “success” power budgets that imply AC when offline.
- Avoid `OperationRegion (SystemMemory, ...)`.
- Avoid `OperationRegion (SystemIO, ...)` except the dedicated UART ports reserved in the domain XML.

## Daemon validation checklist

On every snapshot build (live mode; Phase C fixture only covers a subset):

- [x] Phase D: Only `WINDOWS_OWNED` may set usable power flags; `LINUX_OWNED`/`QUIESCED`/`ERROR` clear them
- [ ] AC sysfs value ∈ `{0,1}` (live only)
- [x] Phase C: Budget fields are constants within `0..0xFFFF` / `{0,1}`
- [ ] Temp fields ∈ `1..125` or clear temp valid bit (live only)
- [x] Phase C: No ACPI/EC/GPU access paths exist in the fixture daemon
- [ ] Sample timestamp ≤ 2 s (live only; not implemented in fixture)
- [x] Phase C: Log `seq`, flags/owner, and disconnect/send failures

## Threat model

| Actor | Capability | Risk | Control |
| --- | --- | --- | --- |
| Guest ring-0 (`nvpcf`) | ACPI eval, UART I/O | Probe host via proxy | Allowlist + no PA leakage |
| Guest usermode | Limited | Indirect via driver | Driver already scoped to ACPI device |
| Compromised guest | Malicious AML if tables replaced | Broader I/O | Host controls `-acpitable` images; Secure Boot separate topic |
| Host process bug | Over-broad `acpi_call` | EC damage | Path allowlist + no write API in Phase C–D |
| Ownership race | Dual control of GPU | Hang/reset | Quiesce + VFIO exclusivity |

## Rollback

1. Shut down the VM.
2. Restore libvirt XML to battery-only or previous known-good ACPI set (`SSDT1.dat` required for Code 43).
3. Stop `nvpcf-proxy`.
4. Confirm GPU bind mode via existing DynamicGPU/status procedures.

Do not roll back by deleting `ACPI\NVDA0820\NPCF` from Windows to “clear” warnings.
