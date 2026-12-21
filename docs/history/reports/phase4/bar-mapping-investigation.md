# DynamicGPU BAR mapping investigation

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 21:45 EST  
**Mode:** read-only follow-up to the two unresolved Code 43 findings  
**Host changes:** none  
**PCI bind, unbind, reset, or remove:** no  
**VM reset or reboot:** no  
**Host reboot:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  

This report investigates the start-time VFIO DMA map failure and the current 32-bit NVIDIA DMA masks from `docs/history/reports/phase4/code43-investigation.md`. It uses QEMU 11.1.3 source, Linux 7.3 VFIO/PCI/IOMMU source, kernel configuration, the live QEMU log, and read-only host and QEMU inspection.

## Verdict

The 8 GiB `EINVAL` is a failed **peer-to-peer IOMMU map of GPU BAR1**, not a failed map of guest RAM.

QEMU tried to insert the mmaped 8 GiB BAR1 into the VFIO container at guest address `0x38000000000`. The kernel refused that map with `-EINVAL`. QEMU then treated the failure as non-fatal and warned that PCI peer-to-peer transactions on BARs are unsupported. The VM continued to boot, and Windows enumerated the GPU.

That warning is expected VFIO/QEMU behavior for a RAM-device BAR mapping. It is not, by itself, a GPU initialization blocker. Guest CPU access to BAR1 uses the QEMU/KVM BAR mmap path, which is separate from this IOMMU map.

The 32-bit DMA masks are the PCI core default. `vfio-pci` never raises them. They do not gate VFIO container DMA maps, and they do not explain the BAR1 warning.

BAR1 is a correctly exposed 8 GiB 64-bit prefetchable BAR. Firmware placed it in a legal Q35 64-bit MMIO window. That window sits inside both the 42-bit CPU physical address space and the 42-bit host IOMMU address width. No IOVA aperture conflict was found.

The current unmapped GPU BARs are the live post-Code 43 state. They are not evidence that BAR1 was missing at assignment.

## Investigation boundary

| Item | Observed |
| --- | --- |
| Domain | `dynamicgpu-win11`, running |
| QEMU PID | `27707` |
| Boot ID | `@BOOT_ID@` |
| Kernel | `7.3.4-arch1-2` |
| Command line | `dynamicgpu.mode=vm` |
| GPU `0000:02:00.0` | `vfio-pci` |
| Audio `0000:02:00.1` | `vfio-pci` |
| VFIO backend | legacy group container `/dev/vfio/12`; no `iommufd` object on the QEMU command line |
| QEMU / libvirt | 11.1.3 / 12.9.0 |
| CPU | Intel Core Ultra 9 275HX, `42 bits physical, 48 bits virtual` |
| Arch NVMe | serial `@LINUX_NVME_SERIAL@`, mounted |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, unmounted |

Live inspection used `lspci`, sysfs, the QEMU log, `/proc/27707/maps`, QEMU HMP `info pci` / `info mtree` / `qom-get`, and kernel journals. No device state was changed.

## 1. Why the 8 GiB VFIO DMA map fails with EINVAL

### Exact request

The QEMU log still contains one device warning from VM start:

```text
2026-12-17T01:31:44.502791Z qemu-system-x86_64: warning: vfio_container_dma_map(0x558ba2fff710, 0x38000000000, 0x200000000, 0x7f70c0000000) = -22 (Invalid argument)
0000:02:00.0: PCI peer-to-peer transactions on BARs are not supported.
```

| Field | Value | Meaning |
| --- | --- | --- |
| IOVA / guest GPA | `0x38000000000` | start of guest root-port `pci.6` prefetchable window |
| Size | `0x200000000` | exactly 8 GiB, the size of GPU BAR1 |
| Host vaddr | `0x7f70c0000000` | start of the live QEMU BAR1 mmap |
| Return | `-22` | `-EINVAL` |

Live QEMU process maps confirm the vaddr:

```text
7f70c0000000-7f72c0000000 rw-s 10000000000 00:13 1093  anon_inode:[vfio-device]
7f72d4000000-7f72d6000000 rw-s 30000000000 00:13 1093  anon_inode:[vfio-device]
7f72d8000000-7f72dc000000 rw-s 00000000    00:13 1093  anon_inode:[vfio-device]
```

VFIO PCI mmap offsets use a 40-bit region shift. Offset `0x10000000000` is BAR1, `0x30000000000` is BAR3, and offset `0` is BAR0. The 8 GiB mapping is therefore BAR1, not guest RAM and not the audio BAR.

Guest RAM is elsewhere:

```text
ram-below-4g: 0x00000000-0x7fffffff
ram-above-4g: 0x100000000-0x27fffffff
```

Those RAM maps produced no QEMU VFIO error. The VM is running, so guest memory DMA maps succeeded.

### QEMU path

QEMU 11.1.3 `hw/vfio/listener.c` DMA-maps every RAM section that enters the VFIO address space, including RAM-device sections. VFIO BAR mmaps are RAM-device regions. The map exists so another assigned device could DMA to that BAR. CPU loads and stores do not need it.

Relevant behavior in that file:

1. A BAR section is accepted as a mappable RAM region.
2. QEMU calls `vfio_container_dma_map()` with the guest GPA as IOVA and the BAR mmap pointer as vaddr.
3. If the map fails and the region is a RAM device, QEMU does **not** abort device realize. It appends `PCI peer-to-peer transactions on BARs are not supported` and emits one warning.
4. Later identical failures are suppressed by `warn_report_err_once`.

The live log matches that path exactly, including the P2P hint and the continued boot.

This VM uses the legacy VFIO container. `hw/vfio/container-legacy.c` issues `VFIO_IOMMU_MAP_DMA` and returns `-errno`. The `-22` therefore came from the kernel ioctl, not from a QEMU userspace reject.

QEMU's IOMMUFD documentation describes a similar P2P BAR warning, usually with `-14` (`Bad address`). This host is on the legacy type1 backend, and the observed errno is `-22`. The warning class is the same; the errno is the legacy-kernel result for this request.

### Kernel EINVAL paths

Linux 7.3 `drivers/vfio/vfio_iommu_type1.c` returns `-EINVAL` from `VFIO_IOMMU_MAP_DMA` for several well-defined reasons:

| Check | Result if it failed | Live evidence |
| --- | --- | --- |
| Zero size, bad flags | `-EINVAL` | QEMU sets READ+WRITE; size is 8 GiB |
| IOVA, vaddr, or size not aligned to the minimum IOMMU page size | `-EINVAL` | `0x38000000000`, `0x7f70c0000000`, and `0x200000000` are 4 KiB, 2 MiB, and 1 GiB aligned |
| IOVA outside the container aperture, after reserved-region exclusion | `-EINVAL` | BAR1 IOVA range `0x38000000000-0x381ffffffff` is inside the 42-bit aperture `0x0-0x3ffffffffff`; group 12 reserved region is only MSI `0xfee00000-0xfeefffff` |
| Existing mapping conflict | `-EEXIST` | not the observed errno |
| PFNMAP lookup miss | `-EINVAL` | `follow_pfnmap_start()` returns `-EINVAL` when the BAR PTE is absent |

The pin path is the remaining strong match for this otherwise well-formed BAR request.

VFIO first tries `pin_user_pages_remote()`. A VFIO BAR mmap is `VM_IO | VM_PFNMAP`, so that pin fails and VFIO falls back to `follow_fault_pfn()`. On this kernel:

- `follow_pfnmap_start()` returns `-EINVAL` for a non-present PFNMAP entry.
- If the BAR fault itself fails with `VM_FAULT_SIGBUS`, `fixup_user_fault()` converts that to `-EFAULT`.
- A disabled BAR therefore tends to surface as `-EFAULT` (`-14`), while a PFNMAP entry that remains unfollowable surfaces as `-EINVAL` (`-22`).

`vfio_pci_vmf_insert_pfn()` returns `VM_FAULT_SIGBUS` when device memory decode is off or runtime PM is engaged. `__vfio_pci_memory_enabled()` requires D0 and the virtual `PCI_COMMAND_MEMORY` bit.

The observed errno is `-22`, not `-14`. That makes a simple “BAR memory was disabled, fault returned SIGBUS” explanation a poor fit for the logged return code. The logged code matches either:

1. VFIO could not follow the BAR1 PFNMAP after the fault attempt, or
2. the kernel rejected the IOVA before pin.

Cause 2 is inconsistent with the address-width evidence in section 5. Cause 1 is the better errno match. This investigation did not attach ftrace or replay the ioctl, so the kernel substep is ranked rather than claimed as a traced instruction.

`warn_report_err_once` also means later BAR0 or BAR3 P2P map failures would not appear as extra log lines. The logged size identifies the first failure as BAR1.

### Ranked hypotheses for the EINVAL

1. **Exact, high confidence:** QEMU attempted a P2P IOMMU map of mmaped GPU BAR1 at guest GPA `0x38000000000`. The kernel refused it. QEMU logged the refusal and continued.
2. **Best errno match:** legacy VFIO type1 returned `-EINVAL` from the BAR1 PFNMAP follow path. On kernel 7.3 that helper uses `-EINVAL` for a missing PFNMAP PTE.
3. **Lower:** the live VFIO IOVA aperture excluded `0x38000000000`. Advertised CPU and DMAR widths, reserved regions, and Q35 placement all include that address. The live IOVA-range capability was not read, because that would require opening or attaching to the in-use VFIO container.
4. **Ruled out by the request fields:** unaligned IOVA/vaddr/size, zero size, and bad map flags.
5. **Poor fit for the observed errno:** BAR fault `SIGBUS` from disabled memory decode, which returns `-EFAULT`.

## 2. Why both NVIDIA functions report 32-bit DMA masks

Current sysfs values:

| Device | Driver | `dma_mask_bits` | `consistent_dma_mask_bits` |
| --- | --- | --- | --- |
| `0000:02:00.0` RTX 5060 | `vfio-pci` | 32 | 32 |
| `0000:02:00.1` HDMI audio | `vfio-pci` | 32 | 32 |
| `0000:00:02.0` Intel iGPU | `i915` | 46 | n/a |
| `0000:01:00.0` NVMe | `nvme` | 64 | n/a |

Linux PCI probe sets the default explicitly:

```text
dev->dma_mask = 0xffffffff;
dev->dev.coherent_dma_mask = 0xffffffffull;
```

A DMA-capable driver later calls `dma_set_mask()` or `dma_set_mask_and_coherent()` to raise that mask. The Intel iGPU did so. The NVIDIA functions did not, because this VFIO boot never bound the host NVIDIA driver:

```text
NVRM: GPU 0000:02:00.0 is already bound to vfio-pci.
NVRM: No NVIDIA devices probed.
```

`drivers/vfio/pci/vfio_pci_core.c` and `vfio_pci.c` contain no `dma_set_mask` call. `vfio-pci` sets `driver_managed_dma = true` and leaves the PCI default in place. Several other host functions that are not DMA masters also still show 32.

These sysfs masks describe the host kernel DMA API view of the PCI device. They do not program the GPU's hardware address width, and they do not limit `VFIO_IOMMU_MAP_DMA`. Evidence:

- Guest RAM above 4 GiB is mapped and the VM is running while both NVIDIA masks remain 32.
- The audio function still has a mapped BAR and `Mem+ BusMaster+` with the same 32-bit mask.
- The failed map used a BAR mmap vaddr, not a host DMA-API allocation constrained by `dma_mask_bits`.

The earlier Code 43 note that a 32-bit mask would make IOVA `0x38000000000` invalid is therefore incorrect for this VFIO path.

## 3. GPU 64-bit BAR1 exposure and guest mapping

### Host BAR1

Host `lspci -vvv` for `0000:02:00.0`:

```text
Region 0: Memory at 80000000 (32-bit, non-prefetchable) [disabled] [size=64M]
Region 1: Memory at 6000000000 (64-bit, prefetchable) [disabled] [size=8G]
Region 3: Memory at 6200000000 (64-bit, prefetchable) [disabled] [size=32M]
Region 5: I/O ports at 9000 [size=128]
Expansion ROM at 84000000 [disabled] [size=512K]
```

Sysfs resource decoding:

| BAR | Host range | Size |
| --- | --- | --- |
| 0 | `0x80000000-0x83ffffff` | 64 MiB |
| 1 | `0x6000000000-0x61ffffffff` | 8 GiB |
| 3 | `0x6200000000-0x6201ffffff` | 32 MiB |
| ROM | `0x84000000-0x8407ffff` | 512 KiB |

BAR1 is 64-bit and prefetchable. Resizable-BAR capability reports current size 8 GB. `resource1_resize` is `0x3fc0`, the supported-size mask; this investigation did not resize it.

Host root port `0000:00:06.0` covers those BARs:

```text
Memory behind bridge: 80000000-840fffff
Prefetchable memory behind bridge: 6000000000-6201ffffff [size=8224M]
```

8224 MiB is 8 GiB + 32 MiB, matching BAR1 plus BAR3.

### Guest exposure at assignment

The DMA map warning occurred at `01:31:44Z`, about four seconds after QEMU start. That is firmware BAR-assignment time. The 8 GiB IOVA equals the later-observed `pci.6` prefetch window. QEMU therefore had BAR1 in the guest address space long enough to attempt the P2P map.

QEMU still holds the full 8 GiB BAR1 mmap. That mmap is created when the VFIO BAR is registered and does not by itself prove the guest currently decodes the BAR.

### Current guest mapping

Live QEMU `info pci`:

```text
Bus  6, device 0, function 0:
  BAR0: 32 bit memory (not mapped)
  BAR1: 64 bit prefetchable memory (not mapped)
  BAR3: 64 bit prefetchable memory (not mapped)
  BAR5: I/O at 0x6000 [0x607f]
Bus  6, device 0, function 1:
  BAR0: 32 bit memory at 0x84000000 [0x84003fff]
```

Root port `pci.6` still reserves the original windows:

```text
memory range [0x80000000, 0x840fffff]
prefetchable memory range [0x38000000000, 0x38201ffffff]
```

`0x38201ffffff - 0x38000000000 + 1 = 0x202000000`, again BAR1 8 GiB plus BAR3 32 MiB.

Current host command state is `I/O+ Mem- BusMaster-`. Audio remains `Mem+ BusMaster+`. The GPU memory BARs are disabled now because the guest driver stopped the device after Code 43. That is a later state, not the assignment-time BAR layout.

CPU access to BAR1, when the guest enables memory decode, is the KVM/QEMU mmap of `anon_inode:[vfio-device]`. The failed IOMMU map does not remove that mmap. Current BAR1 `Rss` is 0 because the BAR is not presently faulted in.

## 4. Q35 PCIe topology and 64-bit MMIO windows

The live machine is `pc-q35-11.1` with eight `pcie-root-port` devices. The GPU and audio function sit on `pci.6`, which is the correct multifunction placement from the VM XML.

64-bit prefetchable windows currently in use:

| Root port | Prefetchable window | Device |
| --- | --- | --- |
| `pci.6` | `0x38000000000-0x38201ffffff` | RTX 5060 + HDMI audio |
| `pci.1` | `0x38280000000-0x382ffffffff` | virtio-net |
| `pci.2` | `0x38300000000-0x3837fffffff` | xHCI |
| `pci.3` | `0x38380000000-0x383ffffffff` | virtio-serial |
| `pci.4` | `0x38400000000-0x3847fffffff` | virtio-blk |
| `pci.5` | `0x38480000000-0x384ffffffff` | balloon |
| `pci.7` | `0x38500000000-0x3857fffffff` | virtio-rng |
| `pci.8` | `0x38580000000-0x385ffffffff` | unused endpoint window |

Q35 64-bit hole, from QOM:

```text
pci-hole64-start = 0x38000000000
pci-hole64-end   = 0x38800000000
pci-hole64-size  = 32 GiB
```

The allocated windows sit inside that hole. Guest RAM ends at `0x27fffffff`. There is no overlap between RAM and the GPU BAR window.

The CPU physical address width is 42 bits, so the guest can address `0x0-0x3ffffffffff`. `0x38000000000` is the top of that space minus 512 GiB, a normal firmware placement for a 42-bit machine. Every assigned 64-bit window, including the highest address `0x385ffffffff`, is inside the 42-bit range.

Q35 topology and the 64-bit MMIO windows are configured correctly for this GPU.

## 5. QEMU IOVA aperture versus the GPU BAR address

Host IOMMU facts:

```text
DMAR: Host address width 42
iommu: Default domain type: Translated
```

DMAR capability decode for `cap ...e690462`:

- MGAW field 41, so guest-visible IOMMU address width is 42 bits.
- Maximum legal IOVA is `0x3ffffffffff`.

Address checks:

| Address | Bits needed | Inside 42-bit aperture |
| --- | --- | --- |
| BAR1 start `0x38000000000` | 42 | yes |
| BAR1 end `0x381ffffffff` | 42 | yes |
| `pci.6` window end `0x38201ffffff` | 42 | yes |
| highest prefetch window `0x385ffffffff` | 42 | yes |
| host BAR1 physical `0x6000000000` | 39 | yes |

VFIO builds the container IOVA list from the IOMMU domain aperture and then excludes group reserved regions. Group 12 reserved regions:

```text
0x00000000fee00000 0x00000000feefffff msi
```

The MSI reserved range does not intersect the GPU BAR IOVA. No RMRR was reported on this boot.

QEMU 11.1.3 still skips only IOVAs with bit 63 set. That skip is irrelevant here: `0x38000000000` does not have bit 63 set, and the address is inside the real 42-bit limit.

There is no demonstrated conflict between the QEMU/VFIO IOVA aperture and the GPU BAR guest address. The BAR address is high, and it is legal on this CPU and IOMMU.

## 6. Expected VFIO behavior or initialization blocker

The DMA mapping failure is **expected VFIO/QEMU behavior**, and it is **not a genuine GPU initialization blocker**.

Evidence:

- QEMU source classifies RAM-device DMA map failure as non-fatal and continues.
- The QEMU log contains no assignment abort after the warning.
- Windows enumerated `NVIDIA GeForce RTX 5060 Laptop GPU`.
- The guest is a single passed GPU plus its audio function. Peer-to-peer DMA into BAR1 is unused in that topology.
- Guest CPU access to VRAM uses BAR mmap / KVM, which remained established as an 8 GiB QEMU mapping.
- The same class of warning is widely treated as a red herring on working GPU passthrough hosts.

What this failure does prevent is IOMMU translation of another device's DMA into the GPU BAR. That matters for multi-device P2P. It does not prevent the guest NVIDIA driver from mapping BAR1 and initializing the GPU.

The current Code 43 state still needs a guest-driver explanation. The host BAR/DMA findings do not supply that explanation.

## Safest proposed fix

**Do not change the running host, the GPU, BAR size, PCI bindings, DMA masks, Q35 topology, or the VM definition to chase this warning.**

The safest action is to leave the current assignment intact and treat the 8 GiB `EINVAL` as a non-fatal P2P BAR map warning. The next useful evidence, on a later authorized boot only, is whether guest `info pci` shows BAR1 mapped while the NVIDIA driver is starting, before Code 43 disables the device.

Changes that look related and should stay unused for this finding:

| Action | Why it is not the safe fix | Risk |
| --- | --- | --- |
| Raise the NVIDIA `dma_mask` | `vfio-pci` does not use that mask for container maps | Requires a driver or kernel change; no effect on the logged map |
| Limit CPU `phys-bits` | CPU and IOMMU are already both 42-bit, and the BAR GPA is inside that range | VM restart; can shrink the guest address space without helping Code 43 |
| Resize BAR1 | BAR1 size is valid and the 8 GiB window was reserved correctly | Requires VFIO unbind/rebind and changes PCI state |
| Move the 64-bit MMIO window | Current placement is legal and non-overlapping | VM stop and firmware/XML change |
| Switch the VM to IOMMUFD | Would change the backend and likely the errno; P2P BAR mapping would still be unsupported | VM definition change and restart; not a Code 43 fix |
| Reset or rebind the GPU | Current bindings are correct | Violates the read-only boundary and can drop the live guest |

If a later authorized experiment is approved, the lowest-risk diagnostic is another read-only capture at driver start. Any VM restart, PCI ownership change, or BAR resize needs separate confirmation.

## Answers to the investigation questions

1. **Why EINVAL:** QEMU asked legacy VFIO to IOMMU-map the 8 GiB BAR1 mmap at IOVA `0x38000000000`. The kernel returned `-EINVAL`. The request is identified exactly. The best matching kernel path is a BAR PFNMAP follow failure; an aperture reject is not supported by the address-width evidence.
2. **Why 32-bit masks:** PCI core default `0xffffffff`. `vfio-pci` never raises the mask. Host NVIDIA never probed on this boot.
3. **BAR1 exposure:** Host BAR1 is 8 GiB, 64-bit, prefetchable, and fully mmapped by QEMU. Firmware reserved and assigned a matching guest window. The BAR is unmapped now because the guest disabled memory decode after Code 43.
4. **Q35 / 64-bit MMIO:** Correct. GPU on `pci.6`, 32 GiB hole at `0x38000000000-0x38800000000`, no RAM overlap, all windows inside 42-bit physical space.
5. **IOVA aperture conflict:** None found. BAR IOVA, CPU width, DMAR width, and reserved regions are consistent.
6. **Expected or blocker:** Expected non-fatal VFIO P2P behavior. Not a genuine initialization blocker for this single-GPU guest.

## What this investigation did not do

- Did not reset, rebind, resize, or remove the GPU.
- Did not reboot the guest or the host.
- Did not change VM XML, CPU properties, ROM, or VFIO backend.
- Did not open or ioctl the live VFIO container.
- Did not write the Windows NVMe serial `@WINDOWS_NVME_SERIAL@`.

Stopped after the read-only inspection and this report.
