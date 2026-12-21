# DynamicGPU Code 43 investigation

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 21:31 EST  
**Mode:** read-only investigation of Windows Code 43 on the passed-through RTX 5060  
**Host changes:** none  
**PCI bind, unbind, reset, or remove:** no  
**VM reset or reboot:** no  
**Host reboot:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  

Windows reports Code 43 on the RTX 5060. Filtering the guest System log for `nvlddmkm` returned no events. This report inspects the host QEMU log, kernel journal, GPU initialization history, reset support, guest PCI configuration, and VM XML.

## Verdict

**The host VFIO assignment is intact. The GPU is not currently usable by the guest driver.**

Both NVIDIA functions remain bound to `vfio-pci` and assigned to `dynamicgpu-win11`. Host AER counters are zero. VFIO resets completed successfully. No host NVIDIA, GSP, or PCIe error explains Code 43 by itself.

The strongest host-side anomalies are:

1. QEMU logged a VFIO DMA map failure at VM start for an 8 GiB region at IOVA `0x38000000000`.
2. Both NVIDIA functions currently report 32-bit DMA masks.
3. The GPU memory BARs are currently disabled on the host and unmapped in the guest.

Those findings are consistent with a guest driver that enumerated the GPU, then stopped it. They do not by themselves prove the original Code 43 cause. No change was made.

## Investigation boundary

| Item | Observed |
| --- | --- |
| Domain | `dynamicgpu-win11`, running, ID 1 |
| QEMU PID | `27707` |
| Boot ID | `@BOOT_ID@` |
| Kernel | `7.3.4-arch1-2` |
| Command line | `dynamicgpu.mode=vm` |
| GPU `0000:02:00.0` | `vfio-pci` |
| Audio `0000:02:00.1` | `vfio-pci` |
| Intel `0000:00:02.0` | `i915` |
| Guest display used by the current console | still the emulated VGA / SPICE path |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, identity read only, unmounted |

The guest console currently shows Device Manager properties for **NVIDIA GeForce RTX 5060 Laptop GPU**. That confirms Windows enumerated the passed device and loaded a named display driver. This investigation did not click Device Manager, change guest settings, or collect guest Event Viewer data beyond the user-reported `nvlddmkm` filter result.

## 1. Full QEMU log for this VM boot

Log path: `/var/log/libvirt/qemu/dynamicgpu-win11.log`  
Size: 6625 bytes  
Last modified: 2026-12-16 20:34 EST  
Unchanged after that timestamp.

The log contains one start sequence:

```text
2026-12-17 01:31:40.535+0000: Starting external device: TPM Emulator
2026-12-17 01:31:40.577+0000: starting up libvirt version: 12.9.0, qemu version: 11.1.3, kernel: 7.3.4-arch1-2
```

Relevant QEMU command-line GPU and hypervisor settings:

```text
-cpu host,...,hv-vendor-id=DynamicGPU,...,kvm=off
-device vfio-pci,host=0000:02:00.0,bus=pci.6,multifunction=on,addr=0x0,rombar=1
-device vfio-pci,host=0000:02:00.1,bus=pci.6,addr=0x0.0x1
-device VGA,id=video0
```

After QEMU started, the log contains only these device messages:

```text
2026-12-17T01:31:44.502791Z qemu-system-x86_64: warning: vfio_container_dma_map(0x558ba2fff710, 0x38000000000, 0x200000000, 0x7f70c0000000) = -22 (Invalid argument)
0000:02:00.0: PCI peer-to-peer transactions on BARs are not supported.
2026-12-17 01:34:37.574+0000: Domain id=1 is tainted: custom-monitor
```

Interpretation:

| Log line | Meaning |
| --- | --- |
| `vfio_container_dma_map(... 0x38000000000, 0x200000000 ...) = -22` | VFIO refused an 8 GiB DMA map at IOVA `0x38000000000`. `0x200000000` is exactly 8 GiB, the current size of GPU BAR 1. Guest root port `pci.6` also uses prefetchable window `0x38000000000-0x38201ffffff`. |
| `PCI peer-to-peer transactions on BARs are not supported` | Common VFIO warning for NVIDIA BARs. The VM continued to boot. |
| `tainted: custom-monitor` | Later monitor commands were issued. This investigation also used the monitor for read-only `info pci`, `info mtree`, and QOM queries. |

The QEMU log contains no later VFIO map errors, no ROM load failure, and no device-assignment abort. The DMA map warning occurred once, at first assignment.

## 2. Kernel journal: vfio-pci, NVIDIA, GSP, PCIe

This boot started at 19:39:35 EST in VFIO mode.

### VFIO bind

```text
19:39:35.841777  vfio_pci: add [10de:2d59[ffffffff:ffffffff]]
19:39:35.841634  vfio-pci 0000:02:00.0: vgaarb: VGA decodes changed
19:39:35.866752  vfio_pci: add [10de:22eb[ffffffff:ffffffff]]
19:39:35.866627  vfio-pci 0000:02:00.0: Enabling HDA controller
```

Initramfs verification previously recorded both NVIDIA functions on `vfio-pci` before switch-root.

### NVIDIA / GSP on this boot

The NVIDIA module loaded after switch-root and did not probe the GPU:

```text
19:39:39.405634  nvidia: loading out-of-tree module taints kernel.
19:39:39.480627  NVRM: GPU 0000:02:00.0 is already bound to vfio-pci.
19:39:39.590657  NVRM: No NVIDIA devices probed.
```

The same refusal repeated when later host probes loaded the module. There is no journal line for:

- `nvidia 0000:02:00.0: enabling device`
- NVIDIA DRM initialization
- GSP firmware load
- `nouveau` bind

Current host nodes:

```text
/proc/driver/nvidia/version: No such file or directory
/dev/nvidia*: No such file or directory
```

No kernel message on this boot contains `GSP`.

### PCIe / AER

Kernel journal has no AER error, no PCIe Bus Error, and no uncorrectable/fatal link event for `0000:02:00.0`, `0000:02:00.1`, or root port `0000:00:06.0`.

Sysfs AER counters are all zero for both NVIDIA functions:

```text
GPU TOTAL_ERR_COR 0
GPU TOTAL_ERR_NONFATAL 0
GPU TOTAL_ERR_FATAL 0
audio TOTAL_ERR_COR 0
audio TOTAL_ERR_NONFATAL 0
audio TOTAL_ERR_FATAL 0
```

`lspci` AER status bits are clear. Header log is zero.

Later KVM split-lock traps appear after 20:37. Those are guest CPU traps, not GPU PCIe errors.

## 3. Did the GPU initialize successfully before guest assignment?

**On this VFIO boot: no host NVIDIA initialization occurred.**  
**On the immediately previous Linux GPU boot: yes, host initialization succeeded.**

### This boot, before `virsh start` at 20:31

The GPU was taken by `vfio-pci` in the initramfs. The host NVIDIA driver never owned it. Host GSP firmware was therefore not loaded on this boot. That is the expected VFIO-mode sequence, not a failed bind.

### Previous boot `@BOOT_ID@`

That boot was Linux GPU mode, 19:36 EST. The host driver initialized the same GPU:

```text
19:36:17.737  nvidia 0000:02:00.0: enabling device (0000 -> 0003)
19:36:18.961  NVRM: loading NVIDIA UNIX Open Kernel Module for x86_64  620.70.06
19:36:19.058  [drm] Initialized nvidia-drm 0.0.0 for 0000:02:00.0 on minor 0
```

The earlier Linux GPU verification recorded:

```text
Product Name         : NVIDIA GeForce RTX 5060 Laptop GPU
VBIOS Version        : 98.06.2A.40.BC
GSP Firmware Version : 620.70.06
```

The machine then rebooted into VFIO mode. Host GSP state from the Linux boot did not survive that reboot. After the VFIO reboot, guest assignment started from a VFIO-bound, host-uninitialized GPU. The guest NVIDIA driver is responsible for GSP bring-up after passthrough.

Host firmware files for this GPU family are present:

```text
/usr/lib/firmware/nvidia/gb206 -> gb202
/usr/lib/firmware/nvidia/gb202/gsp/gsp-570.144.bin.zst
/usr/lib/firmware/nvidia/620.70.06/
```

Those files matter to the Linux host driver. They are not loaded by `vfio-pci`.

## 4. GPU reset support and reset history

### Support

| Function | Reset capability | Sysfs `reset_method` |
| --- | --- | --- |
| GPU `0000:02:00.0` | PCIe `FLReset+`, `NoSoftRst+` | `flr bus` |
| Audio `0000:02:00.1` | `FLReset-`, `NoSoftRst+` | file absent |

The GPU supports function-level reset and bus reset. The audio function does not advertise FLR. Both functions are currently in **D0**.

### History on this boot

No reset occurred between VFIO bind at 19:39 and VM start.

At VM start:

```text
20:31:42.948086  vfio-pci 0000:02:00.0: resetting
20:31:43.065947  vfio-pci 0000:02:00.0: reset done
20:31:43.150630  vfio-pci 0000:02:00.0: resetting
20:31:43.150763  vfio-pci 0000:02:00.1: resetting
20:31:43.579503  vfio-pci 0000:02:00.0: reset done
20:31:43.579705  vfio-pci 0000:02:00.1: reset done
20:31:43.581661  vfio-pci 0000:02:00.0: resetting
20:31:43.777773  vfio-pci 0000:02:00.0: reset done
```

Later guest reboot / device re-enumeration windows produced the same paired reset pattern, each ending in `reset done`:

| Time | Trigger window |
| --- | --- |
| 20:31:42 | first VM start |
| 20:42:07 | guest reboot during Windows installation |
| 20:43:39 | guest reboot during Windows installation |
| 20:51:09 | guest reboot after OOBE update check |
| 21:14:29 | later guest reboot / device re-probe; also `pciehp: Slot(0): Link Down/Up ignored` |

No reset failed. No reset timeout appears. This investigation did not issue a reset.

## 5. Guest PCI configuration and VM XML

### Host XML / QEMU assignment

Live XML assigns both functions as managed VFIO hostdevs on guest bus `0x06`:

```xml
<hostdev mode='subsystem' type='pci' managed='yes'>
  <driver name='vfio'/>
  <source>
    <address domain='0x0000' bus='0x02' slot='0x00' function='0x0'/>
  </source>
  <rom bar='on'/>
  <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x0' multifunction='on'/>
</hostdev>
<hostdev mode='subsystem' type='pci' managed='yes'>
  <driver name='vfio'/>
  <source>
    <address domain='0x0000' bus='0x02' slot='0x00' function='0x1'/>
  </source>
  <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x1'/>
</hostdev>
```

Hypervisor hiding already present:

```xml
<kvm>
  <hidden state='on'/>
</kvm>
<vendor_id state='on' value='DynamicGPU'/>
```

QEMU properties for the GPU:

| Property | Value |
| --- | --- |
| `host` | `0000:02:00.0` |
| `rombar` | `1` |
| `romfile` | empty, so the device ROM is used |
| `x-vga` | `false` |
| `x-no-geforce-quirks` | `false` (NVIDIA quirks remain enabled) |
| guest vendor:device | `10de:2d59` (not spoofed) |
| guest subsystem | `17aa:8015` (not spoofed) |
| multifunction | true |

The XML does not attach a custom GPU ROM file. `rom bar='on'` exposes the device ROM BAR.

### Guest PCI map, current

```text
Bus  6, device 0, function 0:
  VGA controller: PCI device 10de:2d59
  PCI subsystem 17aa:8015
  BAR0: 32 bit memory (not mapped)
  BAR1: 64 bit prefetchable memory (not mapped)
  BAR3: 64 bit prefetchable memory (not mapped)
  BAR5: I/O at 0x6000 [0x607f]
  BAR6: 32 bit memory (not mapped)
Bus  6, device 0, function 1:
  Audio controller: PCI device 10de:22eb
  BAR0: 32 bit memory at 0x84000000 [0x84003fff]
```

QEMU `info mtree` matches that view: GPU BAR 5 and audio BAR 0 are mapped; GPU BAR 0/1/3 and ROM are not currently mapped.

Root port `pci.6` still reserves the GPU windows:

```text
memory range [0x80000000, 0x840fffff]
prefetchable memory range [0x38000000000, 0x38201ffffff]
```

### Host PCI configuration, current

GPU command/status from config space:

```text
00: de 10 59 2d 01 00 10 00
```

Command register `0x0001` means I/O enabled, memory disabled, bus master disabled.

`lspci -vvv`:

```text
Control: I/O+ Mem- BusMaster-
Region 0: Memory at 80000000 [disabled] [size=64M]
Region 1: Memory at 6000000000 [disabled] [size=8G]
Region 3: Memory at 6200000000 [disabled] [size=32M]
Region 5: I/O ports at 9000 [size=128]
Expansion ROM at 84000000 [disabled] [size=512K]
LnkSta: Speed 2.5GT/s (downgraded), Width x8 (downgraded)
MSI-X: Enable+ Count=9
```

Audio remains active:

```text
Control: I/O- Mem+ BusMaster+
Region 0: Memory at 84080000 [size=16K]
```

Power and DMA:

| Item | GPU `02:00.0` | Audio `02:00.1` | Intel iGPU `00:02.0` |
| --- | --- | --- | --- |
| `power_state` | D0 | D0 | n/a for this check |
| `enable` | 1 | 1 | n/a |
| `dma_mask_bits` | **32** | **32** | 46 |
| `consistent_dma_mask_bits` | **32** | **32** | n/a |
| `current_link_speed` | 2.5 GT/s | same link | n/a |
| `current_link_width` | 8 | 8 | n/a |

The 32-bit DMA masks are important because the failed QEMU map used IOVA `0x38000000000`, far above 4 GiB. A 32-bit DMA mask would make that map invalid. This investigation did not change the masks.

The link is currently trained at the lowest PCIe speed. That is consistent with an idle or stopped GPU. Maximum capability remains 32 GT/s, and the platform link is x8.

## Code 43 implications

Observed facts:

- Windows sees the device as `NVIDIA GeForce RTX 5060 Laptop GPU`, so enumeration and a display driver package are present.
- The user found no `nvlddmkm` events in the guest System log. That does not prove the driver never started. `nvlddmkm` can fail before writing a System event, or log on another channel.
- Host assignment, IOMMU group 12, and VFIO reset all succeeded.
- At inspection time the GPU memory BARs are disabled and unmapped. A stopped Windows display adapter commonly leaves the device in that state after Code 43.
- QEMU recorded one VFIO DMA map failure at first assignment, for an 8 GiB region matching BAR 1 / the guest 64-bit prefetch window.
- Both NVIDIA functions currently advertise 32-bit DMA masks.

Not observed:

- Host NVIDIA or GSP initialization on this VFIO boot
- Host AER or PCIe link errors
- Failed VFIO resets
- XML mistakes that omit the audio function or detach the GPU from `pci.6`
- PCI ID spoofing

Most likely class of failure: the guest NVIDIA driver started against a successfully assigned GPU, then stopped the device. The host log does not show a broken VFIO bind. The open host-side questions are the start-time 8 GiB DMA map failure and the current 32-bit DMA masks.

## What this investigation did not do

- Did not reset, rebind, or remove the GPU.
- Did not reboot the guest or the host.
- Did not change VM XML, ROM, hypervisor, or DMA settings.
- Did not install or reload a guest driver.
- Did not access Windows NVMe serial `@WINDOWS_NVME_SERIAL@`.

Stopped after collecting the read-only evidence above.
