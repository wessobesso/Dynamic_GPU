# Unknowns and unverified capabilities

Items below are **not** assumed solved unless marked resolved. They concern the reference machine; other hardware is covered in [COMPATIBILITY.md](../COMPATIBILITY.md).

**Resolved since this list was written** (see [VERIFICATION.md](../VERIFICATION.md)):

- Guest GPU initialization, use and performance were personally verified by the project owner.
- The host NVIDIA driver re-initialized after all six logged VM sessions (items 3 and 5).
- The desktop survived every switch without a session restart. Moving KWin's own rendering to NVIDIA remains untested (item 8).
- libvirt and QEMU are installed and in use (items 12 and 13). Looking Glass remains unverified.

## Reset and firmware

1. **Does FLR work on this RTX 5060 Laptop?**  
   sysfs lists `flr` and `bus`. That is advertising, not proof. Phase 2 can execute a confirmed FLR only after preflight passes; that test has not been run yet.

2. **Does bus reset work without stranding the device?**  
   Especially with multi-function (VGA + audio) in one IOMMU group.

3. **GSP / WPR2 retention after reset or guest ownership**  
   Known problem area on Blackwell ([open-gpu-kernel-modules#1442](https://github.com/NVIDIA/open-gpu-kernel-modules/issues/1442)). Laptop behavior may differ from desktop 50-series reports.

4. **Reset timing / firmware readiness delays**  
   How long after reset before NVIDIA open modules can re-init GSP successfully.

5. **Whether a clean guest shutdown changes re-init success**  
   Deferred until Phase 5; Phase 2 tests host-only reset cycles first.

## Display / Optimus

6. **MUX / Advanced Optimus mode on this Legion**  
   Dual eDP (Intel connected, NVIDIA disconnected) suggests hybrid routing; whether firmware can switch the panel to NVIDIA is unknown.

7. **Which physical ports are hard-wired to NVIDIA vs Intel**  
   Needs an external monitor plugged in and a fresh `inspect` run.

8. **KWin primary DRM hot-switch without session restart**  
   Session survival with Intel while NVIDIA is gone ≠ unrestricted NVIDIA desktop rendering. Must be investigated in Phase 4.

## Driver / host

9. **Meaning of `NVreg_EnableGpuFirmware=18`**  
   Present on this host with open modules 620.70.06. Do not invent semantics; confirm against NVIDIA open-gpu-kernel-modules docs/source before relying on it in reset logic. `rm_firmware_active` currently reads `(null)`.

10. **PCIe Gen1 link at idle**  
    Current link 2.5 GT/s ×8 vs max 32.0 GT/s ×16. Whether runtime resumes under load is unverified; relevance to passthrough QoS.

11. **Audio function reset strategy**  
    `02:00.1` has no `reset` node; group-level reset behavior must be characterized in Phase 2.

## Virtualization (original entries)

12. Looking Glass, OVMF, Windows 11 guest GPU init — resolved, except Looking Glass.  
13. libvirt/QEMU not installed on the host at Phase 1 start — resolved.

## Rule

When implementing later phases: if a capability is still listed here as unknown, **investigate or test** — do not hardcode a desktop-GPU workaround as if it were verified on this laptop.
