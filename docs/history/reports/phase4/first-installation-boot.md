# DynamicGPU VM Phase 7: first Windows 11 installation boot

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 20:33 EST  
**Mode:** first libvirt start of `dynamicgpu-win11`  
**VM started:** yes  
**Windows installation continued:** no  
**Host reboot:** no  
**Host PCI bindings altered:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  

The existing guest was started through libvirt. Windows Setup reached the language screen. Installation was stopped there pending confirmation.

## Verdict

**GO. The Windows 11 installer is visible and waiting.**

`dynamicgpu-win11` is running. The installer is on the emulated VGA console, reachable over SPICE at `spice://127.0.0.1:5900`. The RTX 5060 and its HDMI audio function are passed through. Both installation ISOs remain attached. Setup was not advanced past the language screen.

## Display and access method

| Item | Value |
| --- | --- |
| Current installer screen | Windows 11 Setup, **Select language settings** |
| Language defaults | English (United States) |
| Guest video used by Setup | emulated VGA, `1280x800` |
| Graphics backend | SPICE |
| Listen address | `127.0.0.1` |
| Port | `5900` |
| URI | `spice://127.0.0.1:5900` |
| Ticket authentication | disabled |
| `virt-viewer` / `remote-viewer` | not installed on the host |

Access the waiting installer with a SPICE client on the host:

```text
spicy -h 127.0.0.1 -p 5900
```

or, after installing `virt-viewer`:

```text
remote-viewer spice://127.0.0.1:5900
```

A console capture can also be taken with:

```text
virsh -c qemu:///system screenshot dynamicgpu-win11 /tmp/dynamicgpu-win11.ppm
```

The passed-through RTX 5060 is not driving this Setup screen. Windows Setup is using the emulated VGA device. NVIDIA output can appear later, after the guest loads a driver for the passed GPU.

## Pre-start checks

Immediately before `virsh start`:

| Check | Result |
| --- | --- |
| Domain state | shut off |
| GPU `0000:02:00.0` | `vfio-pci` |
| Audio `0000:02:00.1` | `vfio-pci` |
| Intel `0000:00:02.0` | `i915` |
| Windows ISO attached | yes |
| VirtIO ISO attached | yes |
| Guest files readable/writable by `libvirt-qemu` | yes |
| XML references Windows serial `@WINDOWS_NVME_SERIAL@` | no |
| Windows NVMe mounts | none |

## Start result

```text
virsh -c qemu:///system start dynamicgpu-win11
Domain 'dynamicgpu-win11' started
```

| Item | Observed |
| --- | --- |
| Domain ID | 1 |
| State | running |
| QEMU PID | `27707` |
| QEMU user | `libvirt-qemu` |
| `swtpm` PID | `27690` |
| `swtpm` user | `tss` |
| TPM | `--tpm2`, state `/var/lib/libvirt/swtpm/@WIN11_VM_UUID@/tpm2` |
| Boot ID | `@BOOT_ID@` |

## Installation media

Live QEMU command line and XML both keep the requested media attached:

| Device | Path | Role |
| --- | --- | --- |
| SATA CDROM `sda` | `/var/lib/libvirt/images/dynamicgpu-win11/Windows11_Client_x64_en-us_26300_9457.iso` | Windows 11 installation media, boot index 1 |
| SATA CDROM `sdb` | `/var/lib/libvirt/images/dynamicgpu-win11/virtio-win.iso` | VirtIO driver ISO, still attached |
| virtio-blk `vda` | `/var/lib/libvirt/images/dynamicgpu-win11/dynamicgpu-win11.qcow2` | empty 70 GiB guest disk |

The first firmware boot missed the CD key prompt and fell through to the OVMF Boot Manager. The guest was then booted from `UEFI QEMU DVD-ROM QM00001`, and the Windows CD prompt was answered. That only reached Setup. No language, disk, or install action was taken.

## GPU and audio passthrough

Live QEMU devices:

```text
vfio-pci,host=0000:02:00.0,rombar=1  guest 0000:06:00.0
vfio-pci,host=0000:02:00.1           guest 0000:06:00.1
```

| Function | Host driver after start | Guest address |
| --- | --- | --- |
| RTX 5060 `0000:02:00.0` | `vfio-pci` | `0000:06:00.0` |
| HDMI audio `0000:02:00.1` | `vfio-pci` | `0000:06:00.1` |
| Intel iGPU `0000:00:02.0` | `i915` | not assigned |

Host PCI driver bindings were not changed. NVIDIA functions were already on `vfio-pci` before start and remain there while assigned to the guest.

QEMU logged:

```text
warning: vfio_container_dma_map(... ) = -22 (Invalid argument)
0000:02:00.0: PCI peer-to-peer transactions on BARs are not supported.
```

The guest continued booting and Setup appeared. Those messages did not prevent the installer from starting.

## Storage boundary

| Disk | Serial | Action |
| --- | --- | --- |
| Arch NVMe | `@LINUX_NVME_SERIAL@` | guest files used from `/var/lib/libvirt/images/dynamicgpu-win11` |
| Windows NVMe | `@WINDOWS_NVME_SERIAL@` | sysfs identity read only; still unmounted |

Live XML contains no Windows serial and no `/dev/nvme*` path.

## Current stopping point

The guest is running and showing:

```text
Windows 11 Setup
Select language settings
Language to install: English (United States)
Time and currency format: English (United States)
```

**Stopped. Windows installation was not continued.**

Waiting for confirmation before any Setup click, disk selection, driver load, or install action.

## What this phase did not do

- Did not click Next or otherwise continue Windows Setup.
- Did not partition or format any disk.
- Did not load VirtIO drivers in Setup.
- Did not reboot the host.
- Did not change host PCI bindings.
- Did not mount or write Windows NVMe serial `@WINDOWS_NVME_SERIAL@`.
