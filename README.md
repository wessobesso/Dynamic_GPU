# DynamicGPU

Modern, dynamically switchable GPU ownership for Linux — targeting NVIDIA GPU passthrough between Arch Linux (KDE Plasma / Wayland) and a Windows 11 VM **without reboot or desktop logout**.

**Current phase: Phase 2 — Reset Diagnostics.**  
Phase 1 discovery remains available and read-only.

## Target platform (initial)

| Component | Value |
|---|---|
| Laptop | Lenovo Legion 5 16IAX10 |
| CPU | Intel Core Ultra 9 275HX |
| iGPU | Intel Graphics |
| dGPU | NVIDIA GeForce RTX 5060 Laptop (Blackwell GB206M) |
| Host | Arch Linux, KDE Plasma, Wayland |
| Guest | Windows 11 via KVM/QEMU/libvirt + VFIO + Looking Glass |

## What works now

**Phase 1 (read-only):** PCI, IOMMU, reset capability advertisement, NVIDIA, DRM.

**Phase 2:** reset discovery, preflight, FLR planning, verification, reporting.  
Hardware FLR is implemented but requires `--confirm`, root, and a passing preflight.  
Bus reset is inspect-only.

## Build

```bash
cargo build --release
```

Binary: `target/release/dynamicgpu`

## Usage

```bash
# Phase 1
dynamicgpu status
dynamicgpu inspect
dynamicgpu diagnostics

# Phase 2 (read-only unless confirmed)
dynamicgpu reset capabilities
dynamicgpu reset preflight
dynamicgpu reset test --method flr
dynamicgpu reset verify
dynamicgpu reset report
```

Confirmed FLR, only after preflight passes:

```bash
sudo dynamicgpu reset test --method flr --confirm RESET-FLR-0000:02:00.0
```

## Project layout

```text
DynamicGPU/
├── crates/dynamicgpu-core/src/reset/   # Phase 2 subsystem
├── crates/dynamicgpu-cli/
├── docs/
└── reports/phase2/
```

## Development phases

1. Hardware Discovery  
2. **Reset Diagnostics** ← current  
3. Dynamic Driver Binding (`nvidia` ↔ `vfio-pci`)  
4. KDE Wayland Integration  
5. Windows VM Integration  
6. Looking Glass  
7. Unified CLI + KDE GUI  

## Safety

Read-only commands never unbind, reset, or unload drivers.  
The confirmed FLR path never kills processes, never retries a failed reset, never falls back to bus reset, and never reboots the laptop.
