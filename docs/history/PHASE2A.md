# Phase 2A — NVIDIA Resource Dependency Investigation

> **Historical document (status updated 2026-12-20).** It describes an early project phase. Commands and limits have changed since; see [USAGE.md](../USAGE.md) and [ARCHITECTURE.md](../ARCHITECTURE.md).

**Mode:** read-only  
**System changes:** none

## Purpose

Explain why FLR preflight fails while the KDE session is running, without killing processes, unloading modules, unbinding devices, or changing displays.

## Command

```bash
./target/release/dynamicgpu reset resources
```

## Reports

- `reports/phase2/resource-usage.json`
- `reports/phase2/resource-usage.txt`
- `reports/phase2/dependency-analysis.json`

The reports separate:

- direct GPU device access
- DRM device access
- GPU rendering dependencies
- display scanout dependencies
- audio dependencies
- kernel module dependencies

Module `refcnt` is not treated as a process count.
Mapped NVIDIA EGL libraries are not treated as active GPU ownership by themselves.
