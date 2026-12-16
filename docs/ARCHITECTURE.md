# Architecture

**Current phase: 2 — Reset Diagnostics**

## Workspace

| Crate | Role |
|---|---|
| `dynamicgpu-core` | Hardware discovery, reset diagnostics, types, reports |
| `dynamicgpu-cli` | User-facing `dynamicgpu` binary |

Core remains free of hardcoded “this is always an RTX 5060” control flow. Device-specific facts are **discovered** and recorded in the report. Future hardware backends will plug into Core via traits; Phase 1 only implements Linux sysfs/procfs discovery.

## Planned full system (later phases)

```text
DynamicGPU
├── Core          — state machine, ownership, transitions, config, logging
├── Hardware      — PCI, IOMMU, reset engine, firmware diagnostics, power
├── Host          — NVIDIA driver mgr, DRM/KMS, KWin, display recovery
├── VFIO          — bind/unbind, reset orchestration, validation
├── Virtualization— libvirt, QEMU, VM lifecycle, Looking Glass
├── Diagnostics   — hardware / reset / driver / display reports
├── Interface     — CLI (now), KDE GUI (later)
└── Tests
```

## State machine (not executed in Phase 1)

States from the master spec (`UNKNOWN` → `DISCOVERING` → `HOST_OWNED` → … → `HOST_OWNED`, plus `ERROR` / `RECOVERY_REQUIRED` / …) will live in Core. Phase 1 only performs the informational equivalent of `DISCOVERING`.

## Privileged operations

Phase 1 and Phase 2 read-only commands need no privileges beyond reading sysfs/procfs.

Phase 2 hardware FLR writes sysfs and therefore requires root plus `--confirm`. A dedicated privileged helper remains a later hardening step; the unprivileged CLI still cannot mutate hardware.

Reset code lives in `crates/dynamicgpu-core/src/reset/` and is split into discovery, preflight, executor, recovery, verification, and reporting.
