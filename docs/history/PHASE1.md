# Phase 1 — Hardware Discovery

> **Historical document (status updated 2026-12-20).** It describes an early project phase. Commands and limits have changed since; see [USAGE.md](../USAGE.md) and [ARCHITECTURE.md](../ARCHITECTURE.md).

**Status:** Implemented (read-only diagnostic tool)  
**Mutations:** None  

## Goals

1. Establish Rust workspace (`dynamicgpu-core`, `dynamicgpu-cli`)
2. Identify Linux discovery interfaces
3. Implement PCI / IOMMU / reset capability / NVIDIA / DRM discovery
4. Emit structured text + JSON reports
5. Document unknowns

## How to test

```bash
cargo build --release
./target/release/dynamicgpu status
./target/release/dynamicgpu inspect
./target/release/dynamicgpu diagnostics --format json -o reports/phase1.json
```

Re-run after connecting an external display or changing firmware GPU mode to refresh connector routing data.

## Observed on target host (initial capture)

Captured during first development session on the Legion 5 16IAX10 — re-run `inspect` for live values.

| Fact | Observation |
|---|---|
| NVIDIA VGA | `0000:02:00.0` — `10de:2d59` GB206M RTX 5060 Laptop |
| NVIDIA Audio | `0000:02:00.1` — `10de:22eb`, driver `snd_hda_intel` |
| Intel VGA | `0000:00:02.0` — `8086:7d67`, driver `i915` |
| IOMMU group 12 | Contains **only** `02:00.0` + `02:00.1` (good isolation) |
| Reset methods (VGA) | `flr bus` advertised; audio has **no** reset node |
| Parent bridge | `0000:00:06.0` (PCIe root port) |
| DRM | `card0`=NVIDIA (`renderD129`), `card1`=Intel (`renderD128`) — render nodes are matched by PCI device, not card index |
| Internal panel | Intel `eDP-1` connected/enabled; NVIDIA `eDP-2` disconnected |
| NVIDIA driver | Open Kernel Module **620.70.06**, modules loaded |
| Device nodes | `/dev/nvidia0`, `nvidiactl`, `nvidia-modeset`, `nvidia-uvm` present |
| GSP param | `NVreg_EnableGpuFirmware=18` (value meaning not interpreted yet) |
| PCIe link | Current 2.5 GT/s ×8; max advertised 32.0 GT/s ×16 (idle/ASPM likely) |
| VFIO | `vfio-pci` not loaded |
| Cmdline | No `intel_iommu=` / `vfio-pci.ids=`; IOMMU still active (platform opt-in) |
| Virt stack | libvirt/QEMU/Looking Glass not installed yet (expected for Phase 1) |

## Exit criteria for Phase 1

- [x] Project builds
- [x] `dynamicgpu status|inspect|diagnostics` work without root
- [x] Report includes PCI IDs, IOMMU, reset methods, DRM, NVIDIA info
- [x] Unknowns documented
- [x] No GPU mutation code paths in Phase 1 commands

## Next phase gate

> Passed on the reference machine. See [VERIFICATION.md](../VERIFICATION.md).

Do **not** start automated passthrough until Phase 2 establishes that reset + NVIDIA re-init is reliable on this Blackwell laptop GPU.
