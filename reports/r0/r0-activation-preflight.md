# R0 activation preflight — STOP

> **Historical document (status updated 2026-12-20).** The switching it plans or gates has since been carried out and verified on this machine, including guest GPU use. See the [verification record](../../docs/VERIFICATION.md).

**Date:** 2026-12-17 ~19:45 EST  
**Mode:** Phase 1 read-only  
**Decision:** **STOP — do not activate**

## Gate failure

| Requirement | Observed |
| --- | --- |
| NVIDIA on native driver (HOST_OWNED) | **FAIL** — `0000:02:00.0` (`10de:2d59`) bound to **`vfio-pci`** |
| Audio function | `0000:02:00.1` (`10de:22eb`) also **`vfio-pci`** |
| `/dev/nvidia*` | Absent |
| NVIDIA DRM nodes | Absent (no `card1` / `renderD129` / by-path for `02:00.0`) |
| Boot mode | `dynamicgpu.mode=vm` on cmdline |

Activation and §5 negative-control proof require HOST_OWNED. Per task rule: if NVIDIA is on vfio-pci, **do not activate R0**.

## What is ready (not blocking STOP)

| Item | Status |
| --- | --- |
| R0 files present + match staged sources | Pass |
| `udevadm verify` | Pass |
| `/dev/dri/intel-{card,render}` → Intel `0000:00:02.0` | Pass |
| Rollback script syntax + scope (no PCI/VM) | Pass (not executed) |
| Conflicting env outside R0 | None |
| Live session | Wayland active; KWin **without** R0 env yet; SDDM live greeter still X11 (conf on disk says wayland, not applied) |

## Not done

Phases 2–3 (logout/login, §5 validation) — **blocked**.
