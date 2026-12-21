# DynamicGPU NVIDIA virtualization compatibility investigation

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 21:52 EST  
**Mode:** read-only Code 43 follow-up  
**Host changes:** none  
**PCI bind, unbind, reset, or remove:** no  
**VM reset or reboot:** no  
**VM configuration change:** no  
**GPU ROM enable or dump:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  

This report continues the Code 43 investigation from `docs/history/reports/phase4/code43-investigation.md` and `docs/history/reports/phase4/bar-mapping-investigation.md`. It answers six compatibility questions using the live VM, guest Device Manager, guest `setupapi.dev.log`, host PCI config, QEMU 11.1.3 VFIO source, and the installed driver identity.

## Verdict

Code 43 is confirmed on the passed-through RTX 5060 Laptop GPU. The installed NVIDIA driver supports this exact hardware ID, the driver package is WHQL-signed, and Windows accepted the signature. Secure Boot is on. Those facts leave signing failure and unsupported hardware ID unsupported as the Code 43 cause.

Windows does detect the virtualization environment. The guest reports `System Manufacturer: QEMU` and `A hypervisor has been detected`. That detection is confirmed. The NVIDIA driver acting on that detection and then failing is not confirmed. SetupAPI recorded the GPU start failure as Code 43 with NTSTATUS `0x00000000`, and later as `not started (unknown reason)`.

The guest sees the correct GPU and audio identities, subsystem IDs, revision, BAR sizes, and multifunction topology. The HDMI audio function is working. No collected evidence shows a missing PCIe capability or a wrong guest PCI identity.

The strongest remaining compatibility hypotheses are mobile-platform initialization and hypervisor visibility. Neither is a confirmed cause. The NVIDIA platform driver `nvpcf` did fail with Code 31, but that failure was recorded after the GPU had already entered Code 43.

## Investigation boundary

| Item | Observed |
| --- | --- |
| Domain | `dynamicgpu-win11`, still running |
| GPU `0000:02:00.0` | `vfio-pci`, `10de:2d59`, subsystem `17aa:8015`, rev `a1` |
| Audio `0000:02:00.1` | `vfio-pci`, `10de:22eb`, subsystem `10de:0000`, rev `a1` |
| Intel GPU `0000:00:02.0` | `i915` |
| Arch NVMe | serial `@LINUX_NVME_SERIAL@`, mounted at `/` and `/boot` |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, unmounted |
| Guest OS | Windows 11 Home `10.0.26300` |
| Guest agent | not configured; evidence came from the SPICE console, Device Manager, `msinfo32`, and `C:\Windows\INF\setupapi.dev.log` |

Guest UI inspection opened existing Device Manager properties, System Information, and the SetupAPI log. No driver was updated, disabled, or uninstalled. No VM XML, PCI binding, or firmware setting was changed.

## Confirmed findings and unconfirmed causes

| Question | Confirmed | Not established |
| --- | --- | --- |
| Does Windows / NVIDIA detect QEMU/KVM? | Windows detects a hypervisor. The VM still exposes Hyper-V CPUID with vendor `DynamicGPU` and hides the KVM signature. | That `nvlddmkm` checked this and then returned Code 43. |
| Does the RTX 5060 Laptop GPU require a specific PCIe capability set? | The physical GPU exposes a normal PCIe capability chain, including Express, FLR, MSI/MSI-X, ReBAR, and ARI. The guest enumerated the device. | A missing required capability, or a required guest link speed / ReBAR mode. |
| Does the guest see correct config space, ROM, and capabilities? | Guest hardware IDs, revision, subsystem, class, BAR sizes, and ROM size match the host device. | A complete guest-side capability dump, and a successful guest ROM read. |
| Are GPU and audio multifunction topology correct? | Yes. Both functions are `06:00.0` and `06:00.1` on the same slot behind PCIe root port `pci.6`. Audio is working. | That topology caused Code 43. |
| Are Secure Boot or driver signing involved? | Secure Boot is on. The display driver is WHQL-signed. The problem code is 43. | A signature or Secure Boot rejection. Code 52 was not observed. |
| Does the installed driver support this hardware ID? | Yes. Matching ID is `pci\ven_10de&dev_2d59&subsys_801517aa`, INF section `Section1330`, driver `32.0.16.2147`. | That a newer or OEM driver would clear Code 43. |

No item in the confirmed column is a confirmed root cause of Code 43.

## 1. NVIDIA driver and QEMU/KVM virtualization detection

### Confirmed: the guest can see that it is virtualized

Live VM XML:

```xml
<loader readonly='yes' secure='yes' type='pflash'>/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd</loader>
<hyperv mode='custom'>
  ...
  <vendor_id state='on' value='DynamicGPU'/>
</hyperv>
<kvm>
  <hidden state='on'/>
</kvm>
```

Live QEMU CPU line:

```text
-cpu host,...,hv-vendor-id=DynamicGPU,...,kvm=off
```

`kvm=off` and `<kvm><hidden state='on'/></kvm>` hide the KVM CPUID signature. Hyper-V enlightenments remain enabled, so the guest still sees a hypervisor CPUID leaf. The advertised Hyper-V vendor is `DynamicGPU`.

Guest System Information confirmed the result:

| Field | Value |
| --- | --- |
| System Manufacturer | `QEMU` |
| System Model | `Standard PC (Q35 + ICH9, 2009)` |
| BIOS Mode | `UEFI` |
| Hypervisor line | `A hypervisor has been detected. Features required for Hyper-V will not be displayed.` |

Device Manager also shows `Microsoft Hyper-V Virtualization Infrastructure Driver` under System devices.

This establishes guest-visible virtualization. It does not establish that the NVIDIA driver used that information.

### Confirmed: the GPU driver started and then reported Code 43

Device Manager, live:

| Property | Value |
| --- | --- |
| Device | NVIDIA GeForce RTX 5060 Laptop GPU |
| Location | PCI bus 6, device 0, function 0 |
| Status | Windows has stopped this device because it has reported problems. (Code 43) |
| Problem code | `0000002B` |
| Service | `nvlddmkm` |
| Resources | This device isn't using any resources because it has a problem. |

`C:\Windows\INF\setupapi.dev.log` recorded the same problem during device install:

```text
{Install Device - PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015} 02:12:19.577
     Device Status: 0x01806400 [0x2b - 0x00000000]
Parent Device: PCI\VEN_1B36&DEV_000C&SUBSYS_00001B36&REV_00\...
```

A later configure of the same device, after `oem8.inf` / `Section1330` was applied, recorded the same status:

```text
{Configure Driver: NVIDIA GeForce RTX 5060 Laptop GPU}
     Section Name = Section1330
Device Status: 0x01806400 [0x2b - 0x00000000]
Start: PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015
Device 'PCI\VEN_10DE&DEV_2D59&...' not started (unknown reason): Device has no problem.
```

Device Manager Events for this GPU listed seven Kernel-PnP events. They cover inbox `display.inf` configuration, the earlier `BasicDisplay` start failure, and later `nvlddmkm` / `NVDisplay.ContainerLocalSystem` service additions. The custom view contained no `nvlddmkm` start-success event.

### Not established: NVIDIA rejected the GPU because it detected KVM or Hyper-V

Historical GeForce Code 43 on consumer cards was often tied to hypervisor detection. Current evidence does not show that path on this guest:

- SetupAPI recorded Code 43 with NTSTATUS `0x00000000`, then `unknown reason`.
- The guest System log previously had no `nvlddmkm` error events.
- No NVIDIA debug log was collected. The guest agent is absent, and this investigation did not install tools.

Hypervisor detection remains a plausible hypothesis. It is not a confirmed cause.

## 2. RTX 5060 Laptop GPU PCIe capabilities and configuration

### Confirmed physical capabilities

Host `lspci -nnvvv -s 02:00.0` and the first 256 bytes of config space show:

| Item | GPU `02:00.0` | Audio `02:00.1` |
| --- | --- | --- |
| ID | `10de:2d59` rev `a1` | `10de:22eb` rev `a1` |
| Subsystem | `17aa:8015` | `10de:0000` |
| Header type | `0x80` multifunction | `0x80` multifunction |
| Class | `030000` VGA | `040300` HD Audio |
| Capability pointer | `0x40` | `0x40` |
| Standard caps in first 256 bytes | PM `0x01`, MSI `0x05`, Express `0x10`, vendor `0x09`, MSI-X `0x11` | PM, MSI, Express, vendor |
| Express type | v2 Legacy Endpoint, FLReset+ | v2 Endpoint |
| MSI-X | Enable+, Count=9 | not present in the standard chain shown by `lspci` |
| ReBAR | BAR 1 current 8 GB | none |
| ARI | Next Function 1 | Next Function 0 |
| Serial | `ad-75-60-b4-0d-2d-b0-48` | none reported |

Current host command state, after Code 43:

| Function | Command | Meaning |
| --- | --- | --- |
| GPU | `0001` | I/O+, Memory-, BusMaster- |
| Audio | `0006` | Memory+, BusMaster+ |

`lspci` also reports the physical link at `2.5GT/s` and `x8`, below the device capability of `32GT/s x16`. That is the live VFIO-bound link state. No NVIDIA document collected in this investigation says this driver requires a specific guest link speed.

### What the driver is known to require

The installed INF matched this exact PCI ID and named the device `NVIDIA GeForce RTX 5060 Laptop GPU`. That match requires a readable PCI identity. It does not, by itself, prove a special ReBAR, FLR, or link-speed requirement.

No collected NVIDIA release note for driver `621.47` states a VM-specific PCIe capability requirement. The release notes list `GeForce RTX 5060 Laptop GPU` as a supported notebook GPU and say notebook support can be system-specific.

### Not established

A missing or altered guest PCIe capability caused Code 43. A guest-side capability listing was not dumped, because the guest agent is not configured and Device Manager does not display the capability chain. Host config and QEMU VFIO behavior are the available evidence.

## 3. Guest-visible PCI configuration space, ROM, and capabilities

### Confirmed guest identity

Device Manager hardware IDs for the GPU:

```text
PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1
PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA
PCI\VEN_10DE&DEV_2D59&CC_030000
PCI\VEN_10DE&DEV_2D59&CC_0300
```

SetupAPI searched the same IDs, including `pci\ven_10de&dev_2d59&subsys_801517aa&rev_a1`.

Live QEMU `query-pci`:

| Guest function | ID | Subsystem | Role |
| --- | --- | --- | --- |
| `06:00.0` | `10de:2d59` | `17aa:8015` | VGA, `hostdev0` |
| `06:00.1` | `10de:22eb` | `10de:0000` | HD Audio, `hostdev1` |

These match the host IDs. Subsystem IDs are not spoofed.

### Confirmed BAR and ROM sizes

QEMU `query-pci` guest regions for `06:00.0`:

| BAR | Size | Current guest address |
| --- | --- | --- |
| 0 | 64 MiB | unmapped |
| 1 | 8 GiB, 64-bit prefetchable | unmapped |
| 3 | 32 MiB, 64-bit prefetchable | unmapped |
| 5 | 128-byte I/O | `0x6000` |
| ROM / BAR 6 | 512 KiB | unmapped |

Host BAR sizes match: BAR0 64M, BAR1 8G, BAR3 32M, BAR5 128 bytes, ROM 512K.

The unmapped GPU memory BARs are the live post-Code 43 state. Device Manager also says the GPU is using no resources because it has a problem. That state does not show that the BARs were absent at assignment. `docs/history/reports/phase4/bar-mapping-investigation.md` already treated the start-time 8 GiB VFIO `EINVAL` as a non-fatal peer-to-peer BAR map warning.

Audio BAR0 is mapped at guest address `0x84000000`, size 16 KiB, and the audio function is working.

### ROM evidence

| Observation | Result |
| --- | --- |
| Host ROM sysfs node | present, 524288 bytes |
| Host ROM read without enable | `EINVAL`; this investigation did not write `1` to `rom` |
| VM XML | `<rom bar='on'/>` |
| QEMU device | `rombar=1` |
| QEMU log | no ROM load failure |
| Prior Linux GPU boot | VBIOS `98.06.2A.40.BC` |

QEMU 11.1.3 `hw/vfio/pci.c` loads the VFIO ROM lazily on the first guest ROM read:

```c
/* Load the ROM lazily when the guest tries to read it */
if (unlikely(!vdev->rom && !vdev->rom_read_failed)) {
    vdev->rom_read_failed = !vfio_pci_load_rom(vdev, &local_err);
    if (vdev->rom_read_failed) {
        error_report_err(local_err);
    }
}
```

The absence of a QEMU ROM error means QEMU did not record a failed ROM load. It does not prove that Windows or `nvlddmkm` successfully read the option ROM.

### Config-space virtualization

QEMU `vfio_pci_config_setup()` copies the physical config space, then emulates BAR and ROM address bits:

```c
/* Get a copy of config space */
ret = vfio_pci_config_space_read(vdev, 0, config_space_size, pdev->config);
...
memset(vdev->emulated_config_bits + PCI_ROM_ADDRESS, 0xff, 4);
memset(vdev->emulated_config_bits + PCI_BASE_ADDRESS_0, 0xff, 6 * 4);
```

The live XML does not override vendor, device, or subsystem IDs. The guest IDs matching the host is consistent with that copy path.

### Not established

A full guest dump of capability registers, and a successful guest ROM read. Those remain uncollected.

## 4. Multifunction and PCIe topology

### Confirmed topology

QEMU places both NVIDIA functions on `pci.6`:

```text
vfio-pci,host=0000:02:00.0,bus=pci.6,multifunction=on,addr=0x0,rombar=1
vfio-pci,host=0000:02:00.1,bus=pci.6,addr=0x0.0x1
```

`pci.6` is a `pcie-root-port` whose secondary bus is 6. `query-pci` shows both functions on bus 6, slot 0.

Guest Device Manager:

| Device | Location | Status |
| --- | --- | --- |
| NVIDIA GeForce RTX 5060 Laptop GPU | PCI bus 6, device 0, function 0 | Code 43 |
| High Definition Audio Controller | PCI bus 6, device 0, function 1 | working properly |

Audio controller hardware IDs:

```text
PCI\VEN_10DE&DEV_22EB&SUBSYS_000010DE&REV_A1
PCI\VEN_10DE&DEV_22EB&SUBSYS_000010DE
PCI\VEN_10DE&DEV_22EB&CC_040300
PCI\VEN_10DE&DEV_22EB&CC_0403
```

`SUBSYS_000010DE` is subsystem device `0000` and vendor `10DE`, matching host `10de:0000`.

The codec child is also working:

```text
NVIDIA High Definition Audio
HDAUDIO\FUNC_01&VEN_10DE&DEV_00AD&SUBSYS_10DE0000
Location 0 (Internal High Definition Audio Bus)
This device is working properly.
```

Host headers have the multifunction bit set on both functions. GPU ARI Next Function is 1. Audio ARI Next Function is 0.

Windows enumerated the PCIe root complex, PCI Express root ports, and PCI-to-PCI bridges. The GPU parent recorded by SetupAPI is the QEMU root port `PCI\VEN_1B36&DEV_000C`.

### Other Code 28 devices are unrelated to this topology

The three Other devices entries are VirtIO devices, not the NVIDIA audio function:

| Guest location | Hardware ID | Device |
| --- | --- | --- |
| bus 5, device 0, function 0 | `VEN_1AF4&DEV_1045` | VirtIO balloon |
| bus 7, device 0, function 0 | `VEN_1AF4&DEV_1044` | VirtIO RNG |
| bus 3, device 0, function 0 | `VEN_1AF4&DEV_1043` | VirtIO console |

### Conclusion for this question

GPU and audio multifunction topology is correct. The audio function started successfully on the same slot. A topology or multifunction error is not supported by the current evidence.

## 5. OVMF Secure Boot and Windows driver signing

### Confirmed Secure Boot state

| Item | Value |
| --- | --- |
| Firmware | `OVMF_CODE.secboot.4m.fd` |
| XML loader | `secure='yes'` |
| QEMU | `cfi.pflash01.secure=on` |
| Guest BIOS Mode | `UEFI` |
| Guest Secure Boot State | `On` |
| Virtualization-based security | `Not enabled` |

### Confirmed driver signature

Device Manager Driver tab for the GPU:

| Field | Value |
| --- | --- |
| Provider | NVIDIA |
| Date | 2026-11-28 |
| Version | `32.0.16.2147` |
| Digital Signer | Microsoft Windows Hardware Compatibility Publisher |

SetupAPI recorded a valid catalog signature when the earlier Windows Update package `nvlt.inf` version `32.0.16.1656` was imported:

```text
Driver package catalog is valid.
Signer Score = 0x0D000005 (WHQL)
Signer Name  = Microsoft Windows Hardware Compatibility Publisher
```

The currently bound display driver is the later package `oem8.inf`, strong name `oem8.inf:...:Section1330:32.0.16.2147`. Device Manager reports that package as signed by the same WHQL publisher.

### Signing is not the observed failure mode

Code 43 means the driver started and then reported a problem. Code 52 is the usual Windows code for a driver that cannot be verified. The live problem code is `0000002B` / 43. SetupAPI recorded driver configuration success (`exit(0x00000000)`) and then Code 43.

Secure Boot is enabled, and the installed display driver is WHQL-signed. Current evidence does not support Secure Boot or driver signing as the Code 43 cause.

## 6. Installed NVIDIA driver support for this hardware ID

### Confirmed installed driver

| Field | Value |
| --- | --- |
| Device name | NVIDIA GeForce RTX 5060 Laptop GPU |
| Matching device ID | `pci\ven_10de&dev_2d59&subsys_801517aa` |
| INF name | `oem8.inf` |
| INF section | `Section1330` |
| Driver version | `32.0.16.2147` |
| Service | `nvlddmkm` |

SetupAPI:

```text
Strong Name=oem8.inf:0f066de3baf3646d:Section1330:32.0.16.2147:pci\ven_10de&dev_2d59&subsys_801517aa
{Install from INF Section - Section1330} exit(0x00000000)
Config Driver: NVIDIA GeForce RTX 5060 Laptop GPU
```

`32.0.16.2147` is NVIDIA Game Ready / notebook driver `621.47` WHQL. NVIDIA's `621.47` notebook listing includes `NVIDIA GeForce RTX 5060 Laptop GPU`:

- https://www.nvidia.com/en-us/drivers/details/288951/
- Release notes: https://us.download.nvidia.com/Windows/621.47/621.47-geforce-win11-x64-release-notes.pdf

Public hardware-ID catalogs also list `PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA`.

The driver therefore supports this exact hardware ID. An unsupported-ID or missing-INF explanation does not fit the live matching ID, INF section, or device name.

NVIDIA's notebook notes also say the OEM supplies the certified notebook driver. That is a support recommendation. It is not evidence that `621.47` failed to recognize `2D59` / `801517AA`.

## Additional confirmed mobile-platform findings

These findings are relevant to the laptop GPU, and they are not confirmed Code 43 causes.

### No guest battery device was observed

The VM XML has `<acpi/>` and no battery device. There is no `<qemu:commandline>` and no `-acpitable`.

Guest Device Manager showed no Batteries category. A System Information search for `battery` found driver names such as `cmbatt` and `hidbatt`. `cmbatt` was present and not started. That search did not show a battery device instance.

Host firmware does contain a battery. Host DSDT strings include `BAT0` and `ACPI0003`. Those host tables are not passed into this VM.

Laptop passthrough notes commonly associate missing battery ACPI with mobile NVIDIA Code 43. This VM currently has no battery device. That correlation is a hypothesis until a guest log shows the NVIDIA driver failing on a battery or AC method.

### `nvpcf` failed with Code 31 after the GPU was already Code 43

Device Manager:

| Field | Value |
| --- | --- |
| Device | NVIDIA Platform Controllers and Framework |
| Hardware ID | `ACPI\NVDA0820` |
| Service | `nvpcf` |
| Driver version | `32.0.16.2067` |
| Status | Code 31, Windows cannot load the drivers required for this device |

SetupAPI shows this is a root-enumerated software device, parent `HTREE\ROOT\0`:

```text
Searching for hardware ID(s):
     acpi\nvda0820
Device Install for ROOT\UNNAMED_DEVICE\0000
Parent Device: HTREE\ROOT\0
Source Filter = acpi\nvda0820
Configuration: oem10.inf:acpi\nvda0820,nvpcf_Device
Start: ROOT\UNNAMED_DEVICE\0000
Device 'ROOT\UNNAMED_DEVICE\0000' not started: Device has problem: 0x1f
(CM_PROB_FAILED_ADD), problem status: 0xc0000001.
```

`0x1f` is Code 31. `0xc0000001` is `STATUS_UNSUCCESSFUL`. `CM_PROB_FAILED_ADD` means `nvpcf` failed in `AddDevice`.

Host `SSDT21` contains `NVDA0820` and NPCF methods. The guest device is not that firmware node. It is a root-enumerated stand-in created during NVIDIA installation.

Timing:

| Guest log time | Event |
| --- | --- |
| 02:12:19 | GPU already `Device Status ... [0x2b - 0x00000000]` |
| 02:13:19 | GPU configured with `Section1330` / `32.0.16.2147`, still Code 43 |
| 02:13:24 | `nvpcf` / `NVDA0820` start failed with Code 31 |

The platform-driver failure happened after the GPU Code 43 record. It is a confirmed secondary NVIDIA failure. It is not established as the cause of the earlier GPU Code 43.

## Ranked hypotheses

These remain hypotheses. None is a confirmed root cause.

1. **Mobile NVIDIA initialization dependency.** The GPU is a laptop/Max-Q part. The guest has no battery device, and host `NVDA0820` / NPCF firmware is not the device Windows started. `nvpcf` failed, but only after GPU Code 43 was already recorded. This remains the strongest platform hypothesis, and it is still unproven.
2. **Hypervisor visibility.** Windows detects a hypervisor, and Hyper-V CPUID remains visible even with KVM hidden. No guest log shows `nvlddmkm` rejecting the GPU for that reason.
3. **Guest ROM or firmware path not yet observed.** ROM BAR is exposed and sized correctly. A successful guest ROM read was not observed, and no QEMU ROM error was logged.
4. **PCIe capability or topology defect.** Current identity, multifunction, and audio-start evidence argue against this. A guest capability dump is still missing.
5. **Unsupported driver or signature failure.** Contradicted by the exact matching ID, INF section `Section1330`, WHQL signer, and Code 43 rather than Code 52.

The earlier BAR1 P2P `EINVAL` remains a non-fatal mapping warning, as concluded in `docs/history/reports/phase4/bar-mapping-investigation.md`.

## Safest next diagnostic test

Leave the VM running. Do not reset the GPU, rebind PCI devices, reboot, enable the ROM, add a battery ACPI table, or change hypervisor hiding.

The safest next test is another read-only guest log collection:

1. In the already running guest, open `C:\Windows\INF\setupapi.dev.log` and read the full section around `02:12:19`, where Code 43 first appears in the inspected log.
2. In Event Viewer, open `Microsoft-Windows-Kernel-PnP/Configuration` and the System log for the same GPU instance, and record the start result and any status code.
3. If present without installing anything, read existing NVIDIA logs under `C:\ProgramData\NVIDIA Corporation` or `C:\Windows\System32\DriverStore` only if they already exist.

That test can distinguish a silent `nvlddmkm` start failure from a later platform-driver failure. It does not change device ownership or VM configuration.

A later authorized experiment, still after this read-only pass, would be the first point at which a battery ACPI table or additional hypervisor hiding could be tested. Those are configuration changes and were not made here.

## Actions not taken

- Did not reset, rebind, or remove the GPU or audio function.
- Did not reboot the guest or host.
- Did not change VM XML, CPU hiding, Secure Boot, ROM, or ACPI tables.
- Did not enable or dump the GPU ROM.
- Did not mount or alter Windows NVMe `@WINDOWS_NVME_SERIAL@`.
- Did not install guest tools or update drivers.

The VM remains running. Both NVIDIA functions remain on `vfio-pci`.
