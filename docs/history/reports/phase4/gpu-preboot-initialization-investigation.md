# DynamicGPU GPU preboot initialization investigation

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 22:28 EST  
**Mode:** read-only investigation of the earliest GPU failure  
**Host changes:** none  
**PCI bind, unbind, reset, or remove:** no  
**VM reset or reboot:** no  
**VM configuration change:** no  
**GPU ROM enable or dump:** no  
**Windows files or settings modified:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  

This report investigates `STATUS_GRAPHICS_NOT_POST_DEVICE_DRIVER` (`0xC01E0438`) from the first Windows start of the passed-through RTX 5060. It continues `docs/history/reports/phase4/windows-driver-startup-analysis.md`, `docs/history/reports/phase4/nvidia-virtualization-compatibility.md`, `docs/history/reports/phase4/bar-mapping-investigation.md`, and `docs/history/reports/phase4/code43-investigation.md`.

The six requested questions are answered below. The live VM configuration is then compared with a correct UEFI GPU passthrough configuration.

## Verdict

The earliest GPU failure is explained by firmware POST identity.

OVMF used the emulated QEMU VGA adapter as the UEFI console and Graphics Output Protocol device. Live NVRAM records:

```text
ConOut : PciRoot()/PCI(dev=01:0)/GOP(adr=0x80010100)
```

Guest PCI `00:01.0` is that QEMU VGA adapter (`1234:1111`). Windows `\Device\Video0` is the Microsoft Basic Display Adapter, and the QEMU VGA `VideoID` matches that Video0 GUID. The RTX 5060 is a second VGA-class device at guest `06:00.0`. Its first Windows start used inbox `display.inf` / `BasicDisplay` and failed with Code 10 and `0xC01E0438`. The documented meaning of that status is that the starting driver is not the driver for the POSTed display adapter.

The current VM is a valid secondary-GPU UEFI passthrough layout with a SPICE console. It already includes OVMF, Q35, a PCIe root port, both NVIDIA functions, and `rombar=1`. The material difference from a GPU-primary UEFI passthrough layout is that emulated VGA is present and primary, while the NVIDIA device has `x-vga=false` and `display=off`.

That POST mismatch accounts for the first-boot BasicDisplay failure. It remains unproven as the later NVIDIA Code 43 cause. NVIDIA Windows drivers commonly start a secondary adapter that firmware did not POST. Successful NVIDIA option-ROM / GOP execution was not observed. This investigation did not change configuration, reset the GPU, or reboot.

## Investigation boundary

| Item | Observed |
| --- | --- |
| Domain | `dynamicgpu-win11`, running, UUID `@WIN11_VM_UUID@` |
| QEMU PID | `27707` |
| QEMU / libvirt | 11.1.3 / 12.9.0 |
| GPU `0000:02:00.0` | `vfio-pci`, `10de:2d59`, subsystem `17aa:8015`, rev `a1` |
| Audio `0000:02:00.1` | `vfio-pci`, `10de:22eb` |
| Intel iGPU `0000:00:02.0` | `i915`, host `boot_vga=1` |
| NVIDIA host `boot_vga` | `0` |
| Arch NVMe | serial `@LINUX_NVME_SERIAL@` |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, unmounted |
| Guest console | SPICE `127.0.0.1:5900`, 1280x800 |
| Guest agent | not configured |

Collection used live XML, the QEMU command line, QOM and HMP queries, host `lspci` and PCI config, OVMF module inspection, NVRAM, the QEMU log, and read-only guest PowerShell display. Host ROM sysfs was not enabled. The serial PTY `/dev/pts/2` was left unattached.

## Earliest failure

`docs/history/reports/phase4/windows-driver-startup-analysis.md` already placed the first GPU failure on the first Windows boot, before `nvlddmkm` existed:

```text
2026-12-16 11:42:16 PM
Device PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253c4bb5&0&0015 had a problem starting.
Driver Name: display.inf
Service: BasicDisplay
Problem: 0xA
Problem Status: 0xC01E0438
```

`0xC01E0438` is `STATUS_GRAPHICS_NOT_POST_DEVICE_DRIVER`, facility `0x1E` (`FACILITY_GRAPHICS_KERNEL`). Kernel-Boot event `238` is present on that first boot and on later boots, including the current boot at `2026-12-17 2:14:34 AM`. Those events record EFI firmware time, so Windows started from UEFI on the first boot as well as now.

The later NVIDIA driver inherited that Code 10 / `0xC01E0438` state. Code 43 is the subsequent Device Manager problem. Current guest state:

| Device | Location | Driver | Status |
| --- | --- | --- | --- |
| Microsoft Basic Display Adapter | PCI bus 0, device 1, function 0 | `display.inf` / `BasicDisplay` | OK, 1280x800 |
| NVIDIA GeForce RTX 5060 Laptop GPU | PCI bus 6, device 0, function 0 | `oem8.inf` / `nvlddmkm` `32.0.16.2147` | Code 43, `CM_PROB_FAILED_POST_START` |
| NVIDIA HDMI audio | PCI bus 6, device 0, function 1 | `hdaudbus.inf` | Started |

Current NVIDIA problem status is `0`. The original `0xC01E0438` status belongs to the first-boot BasicDisplay start and the first NVIDIA start that inherited it.

## 1. GPU PCI option ROM exposure and execution under OVMF

### Exposure is configured

| Observation | Result |
| --- | --- |
| Live XML | `<rom bar='on'/>` on hostdev `0000:02:00.0` |
| QEMU device | `vfio-pci,host=0000:02:00.0,...,rombar=1` |
| QOM `rombar` | `1` |
| QOM `romfile` | empty |
| QOM `romsize` | `4294967295` (use device ROM) |
| Host ROM sysfs | present, 524288 bytes |
| Host Expansion ROM | `84000000 [disabled] [size=512K]` |
| QEMU log | no ROM load failure |

An empty `romfile` with `rombar=1` means QEMU exposes the physical GPU option ROM through the ROM BAR. QEMU 11.1.3 loads that VFIO ROM lazily on the first guest ROM read. A failed load would be logged. No such error is present.

Host ROM read without enable returned `EINVAL`. This investigation did not write `1` to the ROM sysfs node, so the ROM image, PCI data structure contents, and any EFI GOP payload remain unread.

### Firmware can consume a PCI option ROM

The running firmware is `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd`. Module dump of that image includes `PciBusDxe`, `QemuVideoDxe`, `GraphicsConsoleDxe`, `BootGraphicsResourceTableDxe`, `SecureBootConfigDxe`, and `SecurityStubDxe`.

`PciBusDxe` contains the PCI expansion-ROM signature check for `PCIR`. That is the EDK2 PCI bus path that locates and dispatches option-ROM images. Live NVRAM `db` includes `Microsoft Option ROM UEFI CA 2023`, so a Secure Boot firmware can accept an option-ROM image that chains to that CA.

### Execution of the NVIDIA ROM is unobserved

OVMF RELEASE firmware produced no option-ROM dispatch log. The QEMU log contains no NVIDIA ROM read, GOP start, or Secure Boot rejection. Current QEMU `info pci` shows NVIDIA `BAR6` unmapped, which is the post-driver-stop state.

Confirmed: the ROM BAR is exposed, the host ROM region exists, and OVMF includes the PCI option-ROM consumer. Unconfirmed: whether the guest firmware successfully read the RTX 5060 ROM and started an NVIDIA EFI image.

## 2. Whether the RTX 5060 requires a UEFI GOP initialization path

OVMF for this VM is UEFI-only. The firmware image contains no `Csm16` and no `LegacyBios`. A legacy VBIOS POST path is unavailable. Firmware console and framebuffer setup therefore use GOP.

Two GOP roles must be separated.

**Firmware console / POST adapter.** The adapter that owns ConOut must provide GOP. On this boot that adapter is QEMU VGA. OVMF includes `QemuVideoDxe`, whose strings include `QEMU Standard VGA` and `QEMU Video Driver`. ConOut is `PciRoot()/PCI(dev=01:0)/GOP(...)`. Windows then runs BasicDisplay on that same adapter at 1280x800.

**Passed discrete GPU.** An RTX 5060 used as a secondary adapter can be enumerated by firmware and started later by the OS driver. Firmware GOP on that GPU is required when the GPU itself must be the UEFI POST / boot-graphics device. This VM currently uses QEMU VGA for that role.

Prior Linux boot of the same GPU recorded VBIOS `98.06.2A.40.BC`. That establishes a VBIOS. It does not identify the EFI image inside the current option ROM, because the ROM was not dumped.

Conclusion: this OVMF guest requires a UEFI GOP path for firmware display. The RTX 5060 requires that GOP path if it is to be the POSTed adapter. The current configuration posts QEMU VGA instead. Whether this RTX 5060 ROM contains a loadable GOP image remains unverified.

## 3. GPU PCI BAR assignment and memory decoding during guest boot

### Assignment-time evidence

About four seconds after QEMU start, firmware / QEMU mapped GPU BAR1 at guest address `0x38000000000`:

```text
2026-12-17T01:31:44.502791Z qemu-system-x86_64: warning: vfio_container_dma_map(... 0x38000000000, 0x200000000 ...) = -22
0000:02:00.0: PCI peer-to-peer transactions on BARs are not supported.
```

`docs/history/reports/phase4/bar-mapping-investigation.md` classified that warning as a non-fatal peer-to-peer IOMMU map of the 8 GiB BAR. The same boot still has the firmware windows reserved:

```text
pci.6 memory range              [0x80000000, 0x840fffff]
pci.6 prefetchable memory range [0x38000000000, 0x38201ffffff]
```

Those windows cover BAR0 64 MiB at `0x80000000`, the 512 KiB ROM / audio region around `0x84000000`, BAR1 8 GiB at `0x38000000000`, and BAR3 32 MiB at `0x38200000000`. Host BAR sizes match: BAR0 64M, BAR1 8G, BAR3 32M, BAR5 128 bytes, ROM 512K.

### Current decoding state

Current host GPU command is `0x0001`: I/O enabled, memory decode disabled, bus master disabled. Host `lspci` still shows the BAR addresses programmed and marked disabled. Audio remains `Mem+ BusMaster+`.

Current QEMU guest mapping:

| Device | BAR | Current guest state |
| --- | --- | --- |
| QEMU VGA `00:01.0` | BAR0 | mapped `0x85000000-0x85ffffff` |
| QEMU VGA | BAR2 | mapped `0x86e89000-0x86e89fff` |
| RTX 5060 `06:00.0` | BAR0 / BAR1 / BAR3 / ROM | unmapped |
| RTX 5060 | BAR5 | I/O `0x6000-0x607f` |
| HDMI audio `06:00.1` | BAR0 | mapped `0x84000000-0x84003fff` |

Windows `pnputil /resources` still lists NVIDIA memory ranges `0x80000000-0x83ffffff` and `0x38200000000-0x38201fffff`, plus I/O `0x6000-0x607f`. Those ranges match BAR0, BAR3, and BAR5. The 8 GiB BAR1 range is absent from that current Windows resource list. QEMU VGA resources remain `0x85000000-0x85ffffff` and `0x86e89000-0x86e89fff`. HDMI audio remains `0x84000000-0x84003fff`.

The current unmapped GPU memory BARs and host `Mem-` state follow the failed driver start. They are the live post-Code 43 decode state. Assignment-time evidence still shows firmware placing the GPU BARs in the guest address space before Windows started. The current Windows omission of BAR1 is recorded as a live resource-list fact. It does not by itself prove that BAR1 was missing when OVMF assigned resources, because QEMU already attempted the BAR1 map at `0x38000000000` during this boot.

No QEMU or host log records a firmware resource-allocation abort.

## 4. Whether QEMU exposes the GPU as a proper PCIe endpoint

Yes. The passed GPU is a PCIe endpoint on a QEMU PCIe root port.

Physical GPU:

```text
Capabilities: [60] Express (v2) Legacy Endpoint
LnkCap: Speed 32GT/s, Width x16
Header type multifunction
IOMMU group 12, with audio function 02:00.1
```

`Legacy Endpoint` is the GPU's own PCIe capability type. The audio function reports `Express (v2) Endpoint`. QEMU copies physical config space through `vfio-pci`, so the guest sees those device identities and capabilities.

Guest placement:

| Item | Value |
| --- | --- |
| Machine | `pc-q35-11.1` |
| Parent | `pcie-root-port` `pci.6`, chassis 6, port 21, root-bus `00:02.5` |
| GPU | `06:00.0`, multifunction |
| Audio | `06:00.1` |
| Windows GPU parent | `PCI\VEN_1B36&DEV_000C&SUBSYS_00001B36&REV_00\3&11583659&0&15` |
| Windows GPU location path | `PCIROOT(0)#PCI(0205)#PCI(0000)` |
| Windows GPU location | PCI bus 6, device 0, function 0 |

QEMU `info pci` shows bus 6 behind `1b36:000c`, with `10de:2d59` function 0 and `10de:22eb` function 1. The HDMI audio function is started. Guest topology matches a correct multifunction PCIe passthrough placement.

QEMU VGA is a separate conventional PCI VGA device on the root complex at `00:01.0`. That emulated adapter is the SPICE console device. It sits beside the passed PCIe GPU.

## 5. Whether OVMF logs indicate GPU initialization or resource allocation failures

No OVMF GPU initialization log is available, and the collected logs show no firmware resource-allocation failure.

| Source | Result |
| --- | --- |
| Dedicated OVMF debug log | none configured |
| QEMU log | start banner, one BAR1 P2P `EINVAL` warning, later `custom-monitor` taint |
| ROM load error | absent |
| VFIO assignment abort | absent |
| Serial console | redirected to `/dev/pts/2`; this investigation did not attach |
| NVRAM | ConOut, BootOrder, Secure Boot variables present; no GPU error variable |

The QEMU log still ends at the same start-time warning recorded by earlier reports. It contains no later GPU, ROM, or MMIO allocation error.

Absence of an OVMF error log is expected for this RELEASE firmware. It leaves NVIDIA GOP dispatch and any silent option-ROM skip unlogged. It does not indicate a recorded BAR or resource failure.

## 6. Whether the guest firmware initializes the passed-through GPU before Windows starts

Guest firmware initializes the QEMU VGA adapter before Windows starts. The collected evidence shows PCI enumeration and BAR reservation for the RTX 5060. It does not show the RTX 5060 becoming the firmware display device.

Confirmed firmware actions before Windows:

1. OVMF ran as the guest firmware. Kernel-Boot `238` records EFI firmware time on the first boot and on the current boot.
2. OVMF installed GOP on QEMU VGA and stored that device as ConOut.
3. OVMF assigned PCI resources, including the `pci.6` windows used by the NVIDIA functions.
4. Windows Boot Manager started from the guest EFI system partition. Secure Boot is on in NVRAM and in the guest registry (`UEFISecureBootEnabled=1`).

Confirmed Windows display identity after boot:

| Item | Value |
| --- | --- |
| Firmware ConOut | QEMU VGA GOP at `PCI(dev=01:0)` |
| `\Device\Video0` | `\Control\Video\{@QEMU_VGA_VIDEO_ID@}\0000` |
| QEMU VGA `VideoID` | `{@QEMU_VGA_VIDEO_ID@}` |
| Video0 driver description | Microsoft Basic Display Adapter, `PCI\CC_0300` |
| NVIDIA `VideoID` | `{@NVIDIA_VIDEO_ID@}` |
| Working resolution | 1280x800 on Basic Display Adapter |

The previous report left POST-adapter identity unconfirmed. ConOut, Video0, and the QEMU VGA VideoID now identify that adapter as QEMU VGA.

Unconfirmed: NVIDIA option-ROM execution, NVIDIA GOP handle creation, and any NVIDIA framebuffer setup before `ExitBootServices`. ConOut records the console output device. A secondary GOP handle could exist without becoming ConOut; no guest or firmware log enumerates EFI GOP handles after Windows boot.

## Configuration comparison

### Current live configuration

```text
loader: OVMF_CODE.secboot.4m.fd, secure=yes, SMM on
machine: pc-q35-11.1
video: VGA primary=yes at 00:01.0, vgabios-stdvga.bin
graphics: SPICE
hostdev GPU: 0000:02:00.0 -> guest 06:00.0, rom bar=on, rombar=1
  x-vga=false, display=off, bootindex=-1, romfile empty
hostdev audio: 0000:02:00.1 -> guest 06:00.1
```

QEMU VGA QOM reports `xres=1280`, `yres=800`. That matches the working guest display.

### Correct UEFI GPU passthrough layouts

Two layouts are correct, depending on which adapter owns firmware display.

| Item | GPU-primary UEFI passthrough | Secondary-GPU UEFI passthrough with emulated console | Current VM |
| --- | --- | --- | --- |
| Firmware | OVMF / UEFI | OVMF / UEFI | OVMF Secure Boot, matches both |
| Machine | Q35 | Q35 | `pc-q35-11.1`, matches both |
| GPU bus | PCIe root port, multifunction with audio | same | `pci.6` `06:00.0` + `06:00.1`, matches both |
| GPU ROM BAR | enabled | enabled | `rombar=1`, matches both |
| GPU `x-vga` / display | often enabled when the GPU is the primary VGA | disabled | `x-vga=false`, `display=off` |
| Emulated VGA | typically absent, or non-primary | present and primary | present, `primary=yes` |
| Firmware ConOut | NVIDIA GOP | emulated VGA GOP | QEMU VGA GOP |
| Guest console | physical GPU outputs, or a later guest agent path | SPICE / VNC on emulated VGA | SPICE on QEMU VGA |
| Secure Boot option-ROM CA | enrolled when Secure Boot is on | enrolled when Secure Boot is on | Microsoft Option ROM UEFI CA 2023 present |
| Hidden KVM / vendor spoof | commonly used for NVIDIA guests | commonly used for NVIDIA guests | `kvm=off`, `hv-vendor-id=DynamicGPU` |

The current VM matches the secondary-GPU layout used when the host or SPICE session needs an emulated console. It differs from a GPU-primary layout in the display owner: emulated VGA is primary, NVIDIA `x-vga` is false, and ConOut is QEMU VGA.

Those differences make the RTX 5060 a secondary VGA device beside the POSTed QEMU VGA adapter. They explain `STATUS_GRAPHICS_NOT_POST_DEVICE_DRIVER` on the first inbox BasicDisplay start. Whether a correctly signed NVIDIA driver can start that secondary adapter remains a separate question.

### Items already aligned with correct passthrough

- OVMF UEFI with Secure Boot and enrolled Microsoft keys
- Q35 PCIe topology and root-port placement
- Both NVIDIA functions assigned together
- ROM BAR enabled
- Guest GPU and audio IDs matching the physical devices
- Firmware 64-bit MMIO window large enough for BAR1 + BAR3
- HDMI audio started in the guest

## Confirmed findings and remaining unknowns

| Question | Result |
| --- | --- |
| 1. Option ROM exposure | Confirmed exposed through `rombar=1`. Successful NVIDIA ROM execution unobserved. |
| 2. RTX 5060 GOP requirement | UEFI GOP is required for the firmware POST adapter. Current POST adapter is QEMU VGA. NVIDIA GOP payload unverified. |
| 3. BAR assignment and decoding | Firmware reserved and assigned GPU windows at boot. Current memory decode is off after the failed start. |
| 4. PCIe endpoint exposure | Confirmed. GPU is a PCIe endpoint behind `pci.6` with working audio function. |
| 5. OVMF / resource logs | No GPU init or resource-allocation failure is logged. RELEASE OVMF produced no GPU dispatch log. |
| 6. Firmware GPU init before Windows | Firmware initialized QEMU VGA GOP and enumerated the NVIDIA PCI functions. NVIDIA GOP / POST init is unobserved. |

### What `0xC01E0438` now means on this VM

The starting BasicDisplay driver on the RTX 5060 was not the POSTed display adapter driver. The POSTed adapter is QEMU VGA. That identity is confirmed by NVRAM ConOut, Windows Video0, and the working Basic Display Adapter.

### What remains unconfirmed

- Whether OVMF read and dispatched the RTX 5060 option ROM
- Whether that ROM contains a Secure Boot-acceptable GOP image
- Whether a secondary NVIDIA GOP handle existed beside the QEMU VGA console
- Whether the later NVIDIA Code 43 is caused by the same POST mismatch, by mobile-platform initialization, or by another driver start failure
- Why the current Windows NVIDIA resource list omits BAR1 while assignment-time QEMU evidence mapped BAR1

The next read-only diagnostic that would close the ROM / GOP gap is a firmware GOP handle dump or an OVMF debug log from a later authorized boot. That step was not taken here. ROM dump, VM reconfiguration, GPU reset, rebind, and reboot remain out of scope.

## Live state after collection

| Check | Result |
| --- | --- |
| Domain | still running |
| GPU / audio binding | still `vfio-pci` |
| Arch NVMe | serial `@LINUX_NVME_SERIAL@` |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, untouched |
| VM XML, PCI bindings, GPU reset, reboot | unchanged |
