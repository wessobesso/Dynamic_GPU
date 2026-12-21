# Instrumented OVMF Capture and VM Shutdown Status

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

Date: 2026-12-17

## Confirmed evidence

- The exact diagnostic libvirt domain is `dynamicgpu-gopdiag`, UUID `@GOPDIAG_VM_UUID@`. It is distinct from `dynamicgpu-win11` (UUID `@WIN11_VM_UUID@`). `dynamicgpu-gopdiag` uses QEMU PID @QEMU_PID@. At last inspection, `dynamicgpu-gopdiag` and QEMU both reported `running`; `dynamicgpu-win11` reported `shut off`.
- The QEMU guest-agent ping could not run because no guest agent is configured. This says nothing about guest responsiveness. QEMU's `query-status` reported `running`, which confirms the VM process is running, not that a guest OS is responsive.
- A graceful `virsh shutdown` request had already been issued in the prior turn. It had not completed by this inspection. No repeated or alternative shutdown command was sent.
- `/tmp/dynamicgpu-instrumented-ovmf/capture/serial.log`: 182,289 bytes, mode `0600`, owner `root:root`. It could not be read, hashed, or copied from this session.
- `/var/log/libvirt/qemu/dynamicgpu-gopdiag.log`: 4,635 bytes, mode `0600`, owner `root:root`. It could not be read, hashed, or copied from this session.
- The narrow `sudo -n` read/stat attempt failed because the execution process has the `no_new_privileges` flag. Requesting elevated command execution was also rejected by the environment's `approval policy is Never`. No permissions were changed and no unrelated files were accessed.
- `/tmp/dynamicgpu-instrumented-ovmf/capture/debugcon.log` is readable, zero bytes, SHA-256 `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`. A byte-for-byte copy is preserved at `debugcon.log` (historical reference: a local file from the reference laptop, not published), also zero bytes. The original remains unchanged.
- The available QEMU/libvirt shutdown modes are `acpi`, `agent`, `initctl`, `signal`, and `paravirt`. ACPI is the graceful request already sent. Agent mode cannot work without a guest agent. The guest is an EFI diagnostic environment with no guest OS, so initctl and paravirtual guest shutdown mechanisms are not applicable. No `signal` mode was used; it is not needed to establish a graceful guest shutdown and could act on the guest/QEMU beyond the currently pending ACPI request. No force-stop mechanism was used.
- Both `0000:02:00.0` and `0000:02:00.1` still resolve to `/sys/bus/pci/drivers/vfio-pci`. No GPU reset or PCI rebind was performed in this recovery step. The diagnostic domain configuration has no disk devices, and no physical NVMe was accessed.

## Event analysis

The readable debugcon capture contains no events. The serial and QEMU logs contain the likely trace material but could not be inspected due to the privilege boundary. Therefore there is no confirmed evidence from this recovery that OVMF discovered or dispatched the NVIDIA option ROM, performed Secure Boot authentication, called `LoadImage()` or `StartImage()`, ran NVIDIA Driver Binding, or installed/initialized GOP. Missing or inaccessible messages are not treated as evidence of success or failure.

## Unresolved questions

- What events are recorded in the root-owned serial and QEMU logs, including the instrumented option-ROM, Secure Boot, image load/start, Driver Binding, and GOP messages?
- Is the guest firmware UI responsive to input, or is the guest stalled? The QEMU process is running, but there is no guest-agent channel and no readable serial trace in this environment.
- Will the already-requested ACPI shutdown ever complete?

## Recommended next steps

1. Have an administrator or host session without `no_new_privileges` read only the two named root-owned files and copy them to `reports/phase4/instrumented-ovmf-capture/`, preserving the originals and recording hashes and sizes. Do not broaden permissions.
2. Continue to observe the existing domain's ACPI shutdown request. If it remains running, stop here and have the owner decide how to handle the guest. Do not use `virsh destroy`, signals, process termination, reset, or unbinding.
3. Do not start another VM or GPU experiment until log analysis and safe shutdown are resolved.
