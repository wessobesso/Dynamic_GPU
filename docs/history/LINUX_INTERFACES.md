# Linux interfaces used for discovery and reset diagnostics

> **Historical document (status updated 2026-12-20).** It describes an early project phase. Commands and limits have changed since; see [USAGE.md](../USAGE.md) and [ARCHITECTURE.md](../ARCHITECTURE.md).

Phase 1 and Phase 2 inspection are **read-only**. The confirmed FLR executor is the only path that may write driver bind/unbind, `reset_method`, or `reset`.

## PCI

| Path | Purpose |
|---|---|
| `/sys/bus/pci/devices/<BDF>/` | Device directory |
| `vendor`, `device`, `subsystem_*`, `class`, `revision` | Identity |
| `driver` (symlink) | Bound driver |
| `iommu_group` (symlink) | Group membership |
| `reset` | Presence only — **never written** |
| `reset_method` | Supported reset methods (`flr`, `bus`, …) |
| `current_link_speed`, `current_link_width`, `max_link_*` | PCIe link |
| `power_state`, `power/runtime_*` | Power |
| `resource` | BAR map |
| `uevent` | Modalias / driver hints |

Kernel ABI reference: [sysfs-bus-pci](https://www.kernel.org/doc/Documentation/ABI/testing/sysfs-bus-pci)

## IOMMU

| Path | Purpose |
|---|---|
| `/sys/kernel/iommu_groups/<id>/devices/` | Group members |

## DRM / KMS

| Path | Purpose |
|---|---|
| `/sys/class/drm/cardN` | DRM card |
| `/sys/class/drm/cardN-<connector>` | Connector `status`, `enabled`, `modes` |
| `/dev/dri/*` | Device nodes (existence) |

## NVIDIA

| Path | Purpose |
|---|---|
| `/sys/module/nvidia/version` | Module version |
| `/sys/module/nvidia/parameters/*` | Including GSP-related params |
| `/proc/driver/nvidia/version` | Driver banner (open vs proprietary) |
| `/proc/driver/nvidia/gpus/<BDF>/information` | Per-GPU model, VBIOS, firmware |
| `/proc/modules` | Loaded `nvidia*` modules |
| `/dev/nvidia*` | Userspace device node presence |

## Host context

| Path / env | Purpose |
|---|---|
| `/proc/cmdline` | IOMMU/VFIO boot parameters |
| `/proc/version`, `/proc/sys/kernel/osrelease` | Kernel |
| `/etc/os-release` | Distro |
| `XDG_SESSION_TYPE`, `WAYLAND_DISPLAY`, `KWIN_DRM_DEVICES` | Session / KWin |

## Phase 2 additional read-only interfaces

| Path / tool | Purpose |
|---|---|
| `/sys/bus/pci/devices/<BDF>/config` | PCI ID accessibility |
| `/proc/*/fd` and `nvidia-smi` | GPU client detection |
| `journalctl -k` | GSP / WPR2 / NVRM messages |
| `/sys/module/nvidia*/refcnt` | Whether DRM/modeset modules are idle |
| `/dev/dri/cardN` matched by PCI device | NVIDIA DRM holders |
| parent bridge + sibling PCI devices | Bus-reset safety report |

## Confirmed FLR writes (not used unless `--confirm` is supplied)

- `/sys/bus/pci/drivers/<drv>/unbind` and `bind`
- `/sys/bus/pci/devices/<BDF>/reset_method` (`flr` only)
- `/sys/bus/pci/devices/<BDF>/reset`

## Still out of scope

- Bus reset execution
- VFIO bind
- libvirt / QEMU lifecycle
- Looking Glass
- Killing GPU client processes
- Automatic reboot
