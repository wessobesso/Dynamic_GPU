# Phase 2 — Reset Diagnostics

> **Historical document (status updated 2026-12-20).** It describes an early project phase. Commands and limits have changed since; see [USAGE.md](../USAGE.md) and [ARCHITECTURE.md](../ARCHITECTURE.md).

**Status:** Diagnostic subsystem implemented. No hardware FLR has been executed by this implementation pass.  
**Hardware mutations:** Gated. `reset test --method flr` without `--confirm` only writes a plan.

## Goals

1. Discover reset methods without executing them
2. Run read-only preflight
3. Generate an FLR test plan
4. Require explicit confirmation, root, and a passing preflight before any unbind/reset/rebind
5. Keep bus reset non-executable
6. Preserve Phase 1 discovery commands

## Commands

```bash
cargo build --release
./target/release/dynamicgpu reset capabilities
./target/release/dynamicgpu reset preflight
./target/release/dynamicgpu reset test --method flr
./target/release/dynamicgpu reset verify
./target/release/dynamicgpu reset report
./target/release/dynamicgpu reset resources
```

Hardware execution, when later approved:

```bash
sudo ./target/release/dynamicgpu reset test --method flr --confirm RESET-FLR-0000:02:00.0
```

That command still refuses if preflight fails. It never falls back to bus reset and never retries.

## Operation categories

| Category | Examples | Combined automatically? |
|---|---|---|
| Read-only | capabilities, preflight, verify, bus-reset safety | No |
| Planning | FLR plan, confirmation token | No |
| Hardware-changing | unbind, `reset_method=flr`, one sysfs reset, rebind | Only after `--confirm` |

## Current host blockers (expected until the GPU is idle)

On this Legion, KWin/Xorg/Xwayland and other clients currently use the NVIDIA GPU even though NVIDIA connectors are disconnected. Preflight must fail until those clients release the device. DynamicGPU does not kill them.

## Verification is split

These are separate results:

- PCIe reset write / accessibility
- NVIDIA driver bound and initialized
- GSP firmware reported
- GPU operational (`nvidia-smi` memory/telemetry)

A working `nvidia-smi` is **not** treated as proof that WPR2 was cleared.

## Reports

```text
reports/phase2/
  baseline.json
  flr-plan.json
  flr-test-01.json          # only after a confirmed execution attempt
  recovery.json             # only if recovery ran
  phase2-summary.json
  phase2-summary.txt
  bus-reset-safety.json     # if bus reset is requested
  resource-usage.json       # Phase 2A
  resource-usage.txt
  dependency-analysis.json
```

## Next gate

Do not run the confirmed FLR test until preflight can pass with the GPU unused. Do not execute bus reset. Do not start VFIO or VM work.
