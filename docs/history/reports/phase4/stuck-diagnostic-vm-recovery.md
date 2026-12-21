# Stuck Diagnostic VM: Recovery Assessment

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

Date: 2026-12-17

## Conclusion

`dynamicgpu-gopdiag` is **not currently paused**. Libvirt reports `running (booted)`, QMP reports `status: running` and `running: true`, and QEMU's HMP monitor says `VM status: running`. The QEMU process command line still contains `-S`, but QEMU 11.1.4 documents this as “freeze CPU at startup”; the live QMP state and increasing vCPU time show that startup freeze has been lifted. The earlier interpretation that `-S` meant it was still paused was incorrect.

The strongest evidence-supported explanation for the failed graceful shutdown is that this guest has booted only into OVMF Boot Device Selection. The recovered serial copy ends with “No bootable option or device was found” and “Press any key to enter the Boot Manager Menu.” There is no guest OS or configured guest agent to handle a normal shutdown request. The guest is spending most of its time halted while firmware waits for input, rather than being frozen by QEMU. An ACPI power-button event accepted by QEMU/libvirt therefore did not produce a domain shutdown.

The exact delivery/handling of the previous ACPI event cannot be proven: the live QMP event history is not retained, and the root-only QEMU log could not be read. The evidence establishes that libvirt accepted the request and the domain remained running; it does not establish whether OVMF received or ignored the ACPI event.

## State and ownership at initial assessment

- `virsh domstate dynamicgpu-gopdiag --reason`: `running (booted)`.
- QMP `query-status`: `{"status":"running","running":true}`. HMP `info status`: `VM status: running`.
- QEMU PID `@QEMU_PID@`, started `2026-12-17 08:01:07`, remains present. Process state is `SLl`, not stopped (`T`/`t`). Its command line contains `-S`, but this is only the startup option; it also contains VFIO host devices `0000:02:00.0` and `0000:02:00.1`.
- `domstats` reports vCPU 0 state `1`; its accumulated time increased from 67.33 s to 67.38 s across a three-second observation. `blocking.cur=yes` and `guest_mode.cur=no` indicate the vCPU was mostly blocked/halted during that sample, not paused.
- The recovered serial trace confirms OVMF executed through PCI enumeration, DXE, and BDS. It includes the NVIDIA ROM-dispatch trace and ultimately waits at the Boot Manager prompt. This is positive evidence that firmware execution began.
- The QEMU domain has no block devices or network interfaces (`domblklist --details` and `domiflist` returned empty tables).
- `dynamicgpu-win11` remains `shut off (unknown)`.
- Both host functions remain bound to `vfio-pci`: `0000:02:00.0` (`10de:2d59`) and `0000:02:00.1` (`10de:22eb`). The process/domain configuration still assigns both to this QEMU instance. They are **not released**.

## What happened during the earlier shutdown attempt

The previous `virsh shutdown` returned “Domain ... is being shutdown,” which means libvirt accepted the request; it is not evidence that the guest powered off. Six subsequent state checks remained `running`. No secondary shutdown request or forced stop was performed. The process was then described as paused based on `-S`; that conclusion was not supported by a live QMP status query. Current QMP, libvirt reason, process state, vCPU accounting, and the serial trace show a booted firmware guest that remains running at an input prompt.

The serial evidence is in `serial-readable.log` (historical reference: a local file from the reference laptop, not published), SHA-256 `f789f600e3429d6553679a4056e6ad0ee8d8fc0998d9e1686970f12c24de8082`. Relevant excerpts:

```text
[GOPDIAG] ROM_DISPATCH begin 06:00.0 pci=10DE:2D59 ... native=1 ...
[Security] 3rd party image[0] is deferred to load before EndOfDxe: .../Offset(0xFA00,0x279FF).
[GOPDIAG] SECUREBOOT_VERIFY result ... status=Access Denied authStatus=0
...
[Bds]Booting Windows Boot Manager
BdsDxe: failed to load Boot0009 "Windows Boot Manager" ...: Not Found
BdsDxe: No bootable option or device was found.
BdsDxe: Press any key to enter the Boot Manager Menu.
```

That old serial copy is readable and shows the firmware's state after its boot attempt. The live serial file and `/var/log/libvirt/qemu/dynamicgpu-gopdiag.log` are owned by root with mode `0600`, so they could not be read from this session. `journalctl -u virtqemud` returned no entries in the inspected time range. No privilege escalation or permission change was attempted.

## Recovery options and risks considered before authorization

1. **ACPI shutdown (`virsh shutdown`)** — already accepted once and did not stop the domain. It sends a virtual power-button request; in this no-OS OVMF state there is no operating-system shutdown handler. Repeating the same request without new evidence is unlikely to help, so no retry was made.
2. **Guest-agent, initctl, or paravirtual shutdown** — not applicable to the current firmware-only guest. No guest agent is configured, and there is no guest OS/init process or paravirtual shutdown handler.
3. **Resume** — not applicable: the live VM is already running. `virsh resume` would be unnecessary. No resume was issued.
4. **Suspend or save** — would not be a clean shutdown and may preserve VFIO device state rather than safely release it. It is not recommended for this GPU diagnostic domain.
5. **Libvirt forced stop (`virsh destroy`) or QMP `quit`** — would terminate QEMU and release its host-device ownership, but it is a force stop. VFIO/libvirt teardown may invoke an automatic device reset or managed host-device cleanup; that could reinitialize the physical GPU or alter its binding. This requires explicit approval and was not performed.
6. **Host reboot, PCI reset, or manual rebind/unbind** — unnecessary for the diagnosis and outside the authorized actions. None was performed.

## Recovery recommendation before authorization

The least disruptive path would normally be to let the guest handle ACPI poweroff, but the guest is at firmware BDS with no OS and one accepted power-button request did not complete. There is no supported graceful guest shutdown mechanism evident for this state. To release the GPU, the remaining practical option is a libvirt forced stop of `dynamicgpu-gopdiag`, with the understanding that QEMU/VFIO teardown can trigger automatic PCI reset/reinitialization or managed device cleanup.

**Approval required before any action at that time:** authorize `virsh -c qemu:///system destroy dynamicgpu-gopdiag`. No such command, QMP quit, signal, resume, second shutdown request, reset, or rebind had been issued at the time of the initial assessment. The user later explicitly authorized the exact destroy command; it was revalidated and executed as documented below.

## Safety status at initial assessment

- GPU ownership remains with QEMU PID @QEMU_PID@; the GPU is **not available** for another experiment.
- No other VM was started or modified.
- No physical NVMe was accessed.
- During the initial read-only investigation, no QEMU control action was taken other than read-only status/statistics queries.
- The Windows VM, its disk, and its NVRAM were not accessed or modified.

## Authorized termination outcome (2026-12-17)

The user explicitly authorized only `virsh -c qemu:///system destroy dynamicgpu-gopdiag`. Immediately before execution, the domain UUID was reconfirmed as `@GOPDIAG_VM_UUID@`; it was `running (booted)`; PID `@QEMU_PID@` was the QEMU process named `dynamicgpu-gopdiag`; `dynamicgpu-win11` was shut off; and the live domain XML plus QEMU arguments showed both `0000:02:00.0` and `0000:02:00.1` assigned to this domain. All identity/ownership checks matched.

The authorized command returned:

```text
Domain 'dynamicgpu-gopdiag' destroyed
```

Post-termination verification:

- `virsh list --all`: both `dynamicgpu-gopdiag` and `dynamicgpu-win11` are `shut off`.
- `virsh domstate dynamicgpu-gopdiag --reason`: `shut off (destroyed)`.
- PID `@QEMU_PID@` no longer exists; `ps -C qemu-system-x86_64` returned no QEMU processes.
- Neither NVIDIA PCI function is assigned to a QEMU process.
- `0000:02:00.0` and `0000:02:00.1` remain bound to `vfio-pci`.

The kernel journal records an automatic VFIO reset during teardown:

```text
09:00:43 vfio-pci 0000:02:00.0: resetting
09:00:43 vfio-pci 0000:02:00.1: resetting
09:00:43 vfio-pci 0000:02:00.0: reset done
09:00:43 vfio-pci 0000:02:00.1: reset done
09:00:43 pcieport 0000:00:06.0: pciehp: Slot(0): Link Down/Up ignored
09:00:44 vfio-pci 0000:02:00.0: Enabling HDA controller
09:00:57 vfio-pci 0000:02:00.0: Enabling HDA controller
```

These resets were initiated automatically by VFIO/libvirt teardown; no manual reset or rebind was performed. The reset completed for both functions. No related kernel `error` or `fail` messages appeared in the inspected teardown interval. The PCIe hotplug line says the link down/up event was ignored; it was not accompanied by a reset failure. The two “Enabling HDA controller” notices are recorded as observed, without inferring additional state from them.

No VM was started afterward. The GPU is no longer owned by QEMU and is available for a later diagnostic test, subject to its current `vfio-pci` binding and a fresh preflight. No NVMe, VM XML, NVRAM, firmware, or boot configuration was accessed or modified during this authorized termination.
