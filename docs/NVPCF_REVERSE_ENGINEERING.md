# NVPCF reverse engineering

**Date:** 2026-12-17  
**Driver artifact:** `artifacts/nvpcf/nvpcf.sys` from NVIDIA notebook package 621.47  
**INF version:** `32.0.16.2067` (`DriverVer = 09/20/2026`)  
**PDB path (string):** `...\drivers\nvpcf\_out\wddm2_amd64_release\nvpcf.pdb`  
**OEM firmware reference:** local host SSDT21 dump (excluded from the public repository)  
**Guest approximate table:** `artifacts/nvpcf/SSDT_NPCF.dsl` (already injected)

## Verdict

`nvpcf.sys` is a KMDF software-device driver that binds to **`ACPI\NVDA0820`**. Device start evaluates the ACPI **`_DSM`** method on that device through **`IOCTL_ACPI_EVAL_METHOD` (`0x32C004`)**, using Microsoft’s complex input-buffer format (`CieA` / `_DSM`).

The only DSM UUID referenced by the driver image is:

| UUID | Endianness in image | File offset | VA |
| --- | --- | --- | --- |
| `36b49710-2483-11e7-9598-0800200c9a66` | Windows GUID byte order | `0x3A6F0` | `0x14003BCF0` |

That matches the Lenovo `NPCF` firmware UUID exactly.

**Confidence: high** for UUID, IOCTL path, revision/function calling convention, and the OEM capability bitmap.  
**Confidence: medium** for which runtime paths are required to clear Code 31 on a *root-enumerated* instance (that path is a failed software-device stand-in, not the ACPI node).  
**Confidence: medium** for classifying every DSM function as safe vs unsafe without live guest tracing.  
**Confidence: low** for the exact purpose of `MmMapIoSpace(0x1C238000, 0x814)` beyond “platform/GPU MMIO candidate.”

## Repository context (what already exists)

| Area | Finding |
| --- | --- |
| DynamicGPU Rust crates | Phase 1 discovery + Phase 2 reset diagnostics only. No VM XML generator, no ACPI injector, no host daemon yet. |
| Ownership model | Documented as reboot-selected Linux GPU vs Windows VFIO modes (`docs/history/PHASE4_REVISED_ARCHITECTURE.md`). At the time, live switching was considered NO-GO; it has since been verified (`docs/VERIFICATION.md`). |
| VM ACPI today | Live `dynamicgpu-win11` injects `-acpitable` for `SSDT1.dat` (battery / Code 43) and `SSDT_NPCF.aml`. |
| Prior reports | `docs/history/reports/phase4/windows-driver-startup-analysis.md`, `nvidia-virtualization-compatibility.md` record early `nvpcf` Code 31 on `ROOT\UNNAMED_DEVICE\0000` while the GPU Code 43 sequence was separate. |
| `nvpcf.sys` in workspace before this work | **Missing.** Obtained from the public 621.47 package. Guest-local copy was not read (no QGA; Windows NVMe not mounted). |

## Driver binding surface

From `nvpcf.inf`:

- Hardware ID: `ACPI\NVDA0820`
- Class: `SoftwareDevice` `{62F9C741-B25A-46CE-B54C-9BCCCE08B6F2}`
- Service: `nvpcf`, demand-start KMDF 1.15
- No `NVDA0820` string inside `nvpcf.sys`; matching is INF/PnP.

When firmware exposes `Device (NPCF)` with `_HID = "NVDA0820"`, Windows creates `ACPI\NVDA0820\NPCF`.  
When firmware does **not**, the NVIDIA installer historically creates a **root-enumerated** stand-in (`ROOT\UNNAMED_DEVICE\0000`) with the same hardware ID filter. That stand-in has no ACPI `_DSM` target and fails `AddDevice` with Code 31 / `0xC0000001`.

User-reported current guest state:

| Instance | ProblemCode | Interpretation |
| --- | --- | --- |
| `ACPI\NVDA0820\NPCF` | 0 | ACPI node present; driver started against real firmware methods |
| `ROOT\UNNAMED_DEVICE\0000` | 31 | Stale software-device instance; expected to remain broken |

This matches public VFIO notes (including Legion NVPCF broker work): a healthy ACPI instance can coexist with a stale root instance.

## ACPI evaluation path (evidence)

### Helper: `0x1400014C0` — DSM evaluate

Signature recovered from prologue + home-register spills:

```text
NTSTATUS DsmEval(
    PVOID  device_ctx,     // rcx
    ULONG  revision,       // edx  -> ACPI Arg1
    ULONG  function,       // r8d  -> ACPI Arg2
    PVOID  input_buffer,   // r9   -> ACPI Arg3 bytes
    PULONG inout_length);  // [rsp+0x28] length in/out
```

Construction of `ACPI_EVAL_INPUT_BUFFER_COMPLEX` at `0x14000161E`:

| Offset | Value | Meaning |
| --- | --- | --- |
| `+0x00` | `0x43696541` (`CieA`) | `ACPI_EVAL_INPUT_BUFFER_COMPLEX_SIGNATURE` |
| `+0x04` | `0x4D53445F` (`_DSM`) | Method name |
| `+0x08` | computed size | Input buffer size field |
| `+0x0C` | `4` | Argument count |
| Arg0 | Type `2` / len `16` + GUID | UUID buffer |
| Arg1 | Type `0` / len `4` + `revision` | Integer |
| Arg2 | Type `0` / len `4` + `function` | Integer |
| Arg3 | Type `2` / len `N` + bytes | Input buffer |

Issued with IOCTL `0x32C004` (`IOCTL_ACPI_EVAL_METHOD`) via helper `0x1400018F0` (builds IRP, calls driver, waits). Output is parsed as `ACPI_EVAL_OUTPUT_BUFFER` argument list; buffer payload copied back to the caller’s buffer; length updated.

**Confidence: high.**

### Call sites (revision, function)

All relative `E8` calls to `0x1400014C0` in `.text`:

| Call site VA | Revision (`edx`) | Function (`r8d`) | Notes | Confidence |
| --- | --- | --- | --- | --- |
| `0x14000A2B2` | `0x100` | `0` | Capability query | high |
| `0x14000B89D` | `0x200` | `0` | Capability query (Lenovo revision) | high |
| `0x14000CB3C` | `0x300` | `0` | Newer revision probe | high |
| `0x14000AD8E` | `0x100` | `2` | Power/policy style buffer | high |
| `0x140019103` | `0x100` | `2` | | high |
| `0x14001D0E8` | `0x100` | `2` | | high |
| `0x140019F03` | `0x200` | `2` | | high |
| `0x140019A1A` | `0x200` | `2` | `r8d=2` set at `0x140019969` | high |
| `0x14001D1AE` | `0x200` | `6` | CPU/platform control path in OEM ASL | high |
| `0x140018BCC` | `0x200` | `7` | Write-ish; OEM returns `Zero` | high |
| `0x14001D317` | `0x200` | `9` | OEM calls EC `SDCT` | high |
| `0x140027C1C` | dynamic | `8` | Revision loaded from prior negotiation | high |
| `0x1400286BF` | dynamic | `10` | OEM returns TPP limit buffer | high |
| `0x140029764` | dynamic | `11` | **Not present in Lenovo SSDT21** (funcs 0–10 only) | high |
| `0x1400097FB` | from caller | from stack | Thin wrapper | medium |
| `0x14001CB15` | from stack | from `ebx` | Generic dispatch | medium |

No call site hardcodes revision `0x200` with function `1`, `3`, `4`, or `5` in the recovered immediate pattern. Those functions still exist in OEM ASL and in the guest approximate SSDT; the driver may reach them through the generic dispatcher or only after capability bits change.

## OEM SSDT21 protocol (firmware ground truth)

Source: local host SSDT21 dump, excluded from the public repository. The protocol table below is retained.

| Item | Value |
| --- | --- |
| Device | `\_SB.NPCF` |
| `_HID` | `NVDA0820` |
| `_UID` | `NPCF` |
| DSM UUID | `36b49710-2483-11e7-9598-0800200c9a66` |
| Required revision | `Arg1 == 0x0200` else `0x80000001` |
| Gate | `\_SB.PC00.RP01.PXSX.NPCS != 0` |
| `NPCS` location | `SystemMemory` region at **host PA `0x63D69018`** (never map this into the guest) |
| Func 0 bitmap | `Buffer { 0x07, 0x07, 0x00, 0x00 }` → functions **0,1,2,8,9,10** |

### Function summary (OEM)

| Func | I/O | Hardware dependence | Proxy posture |
| --- | --- | --- | --- |
| 0 | Out 4 bytes | None | Static / safe |
| 1 | Out 14 bytes | Static table | Static / safe |
| 2 | In/out ~0x31 | May call `EC0.SGPS`; reads policy Names (`ACBT`, `ATPP`, …) | Virtualize with host snapshot |
| 3 | Out 0x3D | Static | Static / safe |
| 4 | Out 0x32 | Static | Static / safe |
| 5 | In/out 0x28 | Subcommands; stores `CUSL`/`CUCT` | Mostly virtual; validate subcommand |
| 6 | In/out 0x11 | **`SystemIO` at `IOBS`** + `Notify` on processors when `INC6==1` | **Unsafe to forward**; reject or no-op carefully |
| 7 | In fields only | Returns `Zero` | Accept and ignore payload |
| 8 | Out 0x16 | Static | Static / safe |
| 9 | In `CPTD` | Calls **`EC0.SDCT`** | **Unsafe to forward blindly** |
| 10 | Out 8 bytes | Uses `TPPL` Name | Static or host-provided limit |
| 11+ | — | Not in SSDT21 | Return `0x80000002` unless new OEM table documents it |

## Non-ACPI hardware touch in `nvpcf.sys`

Imports include `MmMapIoSpace`, `ZwOpenSection`, `ZwMapViewOfSection`, `HalGetBusDataByOffset`, `HalSetBusDataByOffset`.

Observed `MmMapIoSpace` call at `0x140003538`:

```text
ecx = 0x1C238000   ; physical address candidate
edx = 0x814        ; length
r8d = 0            ; cache type
; gated on dword [rbp+0x180] == 2
```

**Confidence: high** that the driver *can* map a fixed physical window.  
**Confidence: low** that this path is required for ACPI `NPCF` AddDevice success. Treat as GPU/platform MMIO and **block under VFIO ownership** until proven otherwise.

`\\Device\\PhysicalMemory` appears as a UTF-16 string in the image; no high-confidence call-graph binding was completed in this pass.

## Why approximate `SSDT_NPCF.aml` did not “finish” Code 31

1. Injecting Lenovo-compatible AML creates `ACPI\NVDA0820\NPCF`. That can start cleanly (ProblemCode 0) while **`ROOT\UNNAMED_DEVICE\0000` stays Code 31**.
2. The approximate SSDT is **not** a faithful port: it omits EC/`NPCS` gating, returns canned buffers, and does not provide live AC/policy updates.
3. AML alone cannot talk to a host daemon. Live Dynamic Boost-style data needs a guest-visible transport (UART/IO port, ivshmem, etc.).

## Missing evidence (explicit)

| Item | Status |
| --- | --- |
| Guest-local `C:\Windows\System32\drivers\nvpcf.sys` byte-identical check | Not performed (no guest agent; NVMe off-limits) |
| Live ACPI trace of which functions run at AddDevice | Not captured |
| Confirmation that Dynamic Boost is enabled in NVIDIA Control Panel | Not captured this session |
| Exact semantics of DSM function 11 | Unknown; not in SSDT21 |
| Meaning of PA `0x1C238000` on this Legion | Unknown |

## Method notes

Tools: `objdump`, `strings`, Capstone via Python, `pefile`, binary GUID/`E8` scanning.  
Behavior was **not** inferred from strings alone; UUID use, IOCTL constant, and call-site immediates come from disassembly and cross-references.
