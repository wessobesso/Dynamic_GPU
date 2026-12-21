# DynamicGPU Windows driver startup analysis

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 22:16 EST  
**Mode:** read-only guest log inspection  
**Host changes:** none  
**PCI bind, unbind, reset, or remove:** no  
**VM reset or reboot:** no  
**VM configuration change:** no  
**Windows files or settings modified:** no  
**Windows NVMe serial `@WINDOWS_NVME_SERIAL@` touched:** no  

This report inspects the running Windows guest for the RTX 5060 startup sequence. It uses `C:\Windows\INF\setupapi.dev.log`, Kernel-PnP Configuration and Device Management events, System service events, and the current PnP and service state. It continues `docs/history/reports/phase4/code43-investigation.md`, `docs/history/reports/phase4/bar-mapping-investigation.md`, and `docs/history/reports/phase4/nvidia-virtualization-compatibility.md`.

## Verdict

The earliest confirmed GPU initialization failure is the inbox display driver start on the first Windows boot.

At `2026-12-16 11:42:16 PM` guest Event Log time, Kernel-PnP recorded:

```text
Device PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253c4bb5&0&0015 had a problem starting.
Driver Name: display.inf
Service: BasicDisplay
Problem: 0xA
Problem Status: 0xC01E0438
```

`0xA` is Code 10, `CM_PROB_FAILED_START`. `0xC01E0438` is `STATUS_GRAPHICS_NOT_POST_DEVICE_DRIVER`. The official text is: the driver trying to start is not the same as the driver for the POSTed display adapter.

That failure happened before `nvlddmkm` existed. The NVIDIA kernel service was first installed later, at Event Log time `2026-12-17 1:57:34 AM`.

The later Code 43 state is a subsequent problem on the same GPU instance. SetupAPI first records Code 43 at `02:12:19.577` as the device status already present when the NVIDIA installer began `{Install Device}`. `nvpcf` Code 31 at `02:13:24` is later still. Current boot Device Management event `1011` at `2:14:37 AM` records the GPU as surprise-removed because it was reported failing. The GPU currently remains Code 43 with driver `oem8.inf`.

## Investigation boundary

| Item | Observed |
| --- | --- |
| Domain | `dynamicgpu-win11`, still running |
| GPU `0000:02:00.0` | `vfio-pci`, `10de:2d59`, subsystem `17aa:8015`, rev `a1` |
| Audio `0000:02:00.1` | `vfio-pci`, `10de:22eb` |
| Arch NVMe | serial `@LINUX_NVME_SERIAL@` |
| Windows NVMe | serial `@WINDOWS_NVME_SERIAL@`, unmounted |
| Guest OS | Windows 11 Home `10.0.26300` |
| Guest timezone | Eastern Standard Time, UTC-05:00 |
| Guest agent | not configured |
| Collection method | SPICE console PowerShell display of existing logs and live PnP/service state |

No guest file was written. No driver was installed, updated, disabled, or started by this test. Device Manager update search at `02:15:00` is an earlier user action already present in SetupAPI; this test only read that record.

## Timestamp note

Guest Event Log timestamps and SetupAPI timestamps agree on the later boot. They differ by three hours on the first two boots. Both raw values are kept below.

| Pair | SetupAPI | Event Log | Difference |
| --- | --- | --- | --- |
| Second boot session | `2026/12/16 22:51:16.500` | Event Log service started `2026-12-17 1:51:18 AM` | about 3 hours |
| First NVIDIA `nvlddmkm` install | `22:57:34` | UserPnp / SCM `1:57:34 AM` | exactly 3 hours |
| First NVIDIA GPU start failure | SetupAPI start attempt `22:57:52` | Device Management `1011` at `1:57:52 AM` | exactly 3 hours |
| Third boot session | `2026/12/17 02:14:34.500` | Event Log service started `2:14:38 AM` | aligned |
| Later NVIDIA install | `02:12:19` through `02:13:21` | System events at `2:12:45 AM` and `2:13:02 AM` | aligned |

The first boot SetupAPI marker is `2026/12/16 20:43:46.500`. The first GPU Kernel-PnP failure is `11:42:16 PM`. Those two clocks are close to the same three-hour offset, with the SetupAPI boot marker about one minute later than the Event Log start window.

## Earliest failure

### First boot: inbox `display.inf` / `BasicDisplay` failed to start the RTX 5060

Kernel-PnP Configuration contains only three events for the GPU hardware ID, all at `2026-12-16 11:42:14 PM` through `11:42:16 PM`:

| Time | Id | Level | Content |
| --- | --- | --- | --- |
| `11:42:14 PM` | 430 | Information | GPU requires further installation |
| `11:42:16 PM` | 400 | Information | GPU configured with `display.inf` |
| `11:42:16 PM` | 411 | Error | GPU had a problem starting |

The configure event:

```text
Device PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253c4bb5&0&0015 was configured.
Driver Name: display.inf
Driver Package ID: display.inf_amd64_34a28de3c87d810f
Driver Version: 10.0.26100.1
Driver Provider: Microsoft
Driver Section: MSBDA
Driver Rank: 0xFB2006
Matching Device ID: PCI\CC_0300
Device Updated: false
Parent Device: PCI\VEN_1B36&DEV_000C&SUBSYS_00001B36&REV_00\3&11583659&0&15
```

The start-failure event:

```text
Device PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253c4bb5&0&0015 had a problem starting.
Driver Name: display.inf
Service: BasicDisplay
Problem: 0xA
Problem Status: 0xC01E0438
```

At the same second, the fallback display device started successfully:

```text
Device ROOT\BasicDisplay\0000 was configured / started.
Driver Name: basicdisplay.inf
Service: BasicDisplay
Driver Section: MSBDD_Fallback
Parent Device: HTREE\ROOT\0
```

Kernel-Boot event `238` is present at `11:42:14 PM`. Event Log service start event `6005` is present at `11:42:44 PM`. The GPU start failure is therefore in the first recorded boot window.

SetupAPI has no `2D59` section in the first boot session. The first SetupAPI `2D59` match is line 393, in the later Windows Update install section. The first-boot GPU bind and Code 10 start failure are recorded by Kernel-PnP, not by SetupAPI.

This is the original GPU initialization failure in the collected logs.

### Documented meaning of `0xC01E0438`

`STATUS_GRAPHICS_NOT_POST_DEVICE_DRIVER` belongs to facility `0x1E`, `FACILITY_GRAPHICS_KERNEL`. The status says the starting driver is not the POSTed display adapter driver.

The current guest console is the emulated VGA path over SPICE. That topology is consistent with a POST adapter other than the RTX 5060. No collected guest log names the POST device. The POST-adapter identity remains unconfirmed.

## Later sequence

### Second boot and first NVIDIA install

Event Log boot: `2026-12-17 1:51:18 AM`  
SetupAPI boot session: `2026/12/16 22:51:16.500`

Windows Update then installed NVIDIA display driver `nvlt.inf` `32.0.16.1656`. SetupAPI section start `22:52:56.999`. At `22:57:02.311`, SetupAPI selected `oem4.inf` / `nvlt.inf`, rank `00CF0001`, WHQL, outranking inbox `display.inf` section `MSBDA`.

At the start of that install, SetupAPI already recorded the earlier problem:

```text
{Install Device - PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015} 22:57:08.965
Device Status: 0x01806400 [0x0a - 0xc01e0438]
Parent Device: PCI\VEN_1B36&DEV_000C&SUBSYS_00001B36&REV_00\3&11583659&0&15
```

The NVIDIA package install itself succeeded:

- `22:57:34` created services `nvlddmkm` and `NVDisplay.ContainerLocalSystem`
- System `1:57:34 AM` UserPnp `20003` added `nvlddmkm` with status `0`
- System `1:57:34 AM` SCM `7045` installed `nvlddmkm.sys` from `nvlt.inf_amd64_68eb681da1bce1c3`, demand start
- `22:57:34` `NVDisplay.ContainerLocalSystem` start was requested
- `22:57:51.070` device status remained `0x01806400 [0x0a - 0xc01e0438]`
- `22:57:52.072` start was attempted and failed:

```text
Device 'PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015' not started (unknown reason): Device has no problem.
```

- Section end `22:57:52.271`, exit status `SUCCESS`
- Device Management `1:57:52 AM` Id `1011`: GPU surprise-removed because it was reported failing

The first NVIDIA driver therefore inherited Code 10 / `0xC01E0438`. Service creation success and container start are separate from GPU start success. The HDMI audio function was configured and started at `1:57:02 AM` with `oem5.inf` / `NVHDA`.

SetupAPI also recorded that `nvpcf.inf` found no matching devices during this first NVIDIA relation pass.

### Code 10 to Code 43 transition

SetupAPI contains exactly two `0x2b` lines:

```text
line 2221: Device Status: 0x01806400 [0x2b - 0x00000000]
line 2535: Device Status: 0x01806400 [0x2b - 0x00000000]
```

Both belong to the `02:12:19` install. The last SetupAPI Code 10 record is line 1594, during the first NVIDIA install. No Event Log boot occurs between `1:51:18 AM` and `2:14:38 AM`. The problem code therefore changed while that second boot remained up, after the `1:57:52 AM` failed NVIDIA start and before `02:12:19.577`.

No Kernel-PnP Configuration event records that transition. Configuration search for `oem8`, `Section1330`, `0x2B`, and `0x2b` returned no events. The exact moment Code 43 first appeared is not present in the collected logs. The first surviving Code 43 record is the pre-existing status at the start of the later install.

### 02:12:19 RTX 5060 installation section

The later NVIDIA installer section begins earlier than `02:12:19` and contains the device install around that timestamp.

```text
>>> [Device Install (DiInstallDevice) - PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015]
>>> Section start 2026/12/17 02:09:22.287
cmd: C:\WINDOWS\System32\RunDll32.EXE ... NVPrxy64.DLL,Proxy ...
{Setup Import Driver Package: c:\windows\temp\@DRIVER_PACKAGE_GUID@\display.driver\nvltsi.inf} 02:09:28.123
Provider: NVIDIA
Driver Version: 11/28/2026,32.0.16.2147
Catalog File: NV_DISP.CAT
```

Package import notes:

- `nvltsi.inf` was copied and later published as `oem8.inf` at `02:11:26.273`
- DriverStore import ended `02:11:57.675`, exit `0x00000000`
- `CopyINF` for `nvpcf.inf` and `nvppc.inf` reported that those files do not exist in that `display.driver` folder
- Hardware ID search included `pci\ven_10de&dev_2d59&subsys_801517aa&rev_a1`

Device install around `02:12:19`:

```text
{Core Device Install} 02:12:19.566
{Install Device - PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015} 02:12:19.577
Device Status: 0x01806400 [0x2b - 0x00000000]
Config Flags: 0x00000000
Parent Device: PCI\VEN_1B36&DEV_000C&SUBSYS_00001B36&REV_00\3&11583659&0&15
{DIF_ALLOW_INSTALL} 02:12:19.581
{DIF_INSTALLDEVICEFILES} 02:12:19.585
{DIF_INSTALLDEVICEFILES - exit(0x00000000)} 02:12:26.506
```

`0x2b` is Code 43, `CM_PROB_FAILED_POST_START`. Status flags `0x01806400` include `DN_HAS_PROBLEM` and do not include `DN_STARTED`. The NTSTATUS field is `0x00000000`.

File handling during this section succeeded. SetupAPI recorded many `pruned from copy` lines for package files already present in the driver store. That prune text is a successful copy-queue outcome, not a load failure. GSP firmware files were part of that successful package handling:

- first NVIDIA package copy: `gsp_ga10x.bin` and `gsp_tu10x.bin` into the `nvlt.inf_amd64_68eb681da1bce1c3` store, later pruned
- later NVIDIA package copy: the same firmware files copied into the user temp / DriverStore path for `nvltsi.inf`, later pruned from `nvltsi.inf_amd64_e4dbb90a7474cba3`

No SetupAPI line records a firmware load, GSP start, or firmware failure. `Select-String` for `!!!` found no SetupAPI error markers.

Driver configuration and start:

```text
{Install from INF Section - Section1330} 02:12:45.365
Strong Name=oem8.inf:0f066de3baf3646d:Section1330:32.0.16.2147:pci\ven_10de&dev_2d59&subsys_801517aa
Add Service: Modified existing service 'nvlddmkm'
{Install from INF Section - Section1330 - exit(0x00000000)} 02:12:45.430
Start Service: Starting service 'NVDisplay.ContainerLocalSystem'. 02:12:45.672
Start Service: Successfully restarted service 'NVDisplay.ContainerLocalSystem'. 02:13:02.087
{Configure Driver: NVIDIA GeForce RTX 5060 Laptop GPU}
Section Name = Section1330
{Configure Device: exit(0x00000000)}
Device Status: 0x01806400 [0x2b - 0x00000000]
{Restarting Devices} 02:13:19.806
Device 'PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015' not started (unknown reason): Device has no problem.
{Core Device Install - exit(0x00000000)} 02:13:21.238
<<< Section end 2026/12/17 02:13:21.254
<<< [Exit status: SUCCESS]
```

System log companions, aligned with SetupAPI time:

| Time | Id | Provider | Content |
| --- | --- | --- | --- |
| `2:12:45 AM` | 20003 | UserPnp | add Service `nvlddmkm` for the GPU instance, status `0` |
| `2:13:02 AM` | 20003 | UserPnp | add Service `NVDisplay.ContainerLocalSystem` for the GPU instance, status `0` |

Device Management `2:13:21 AM` Id `1011` records the GPU surprise-removed because it was reported failing. That timestamp matches the SetupAPI start failure.

The SetupAPI section exit `SUCCESS` means the installer completed the device-install transaction. The GPU remained Code 43 and did not start.

The next SetupAPI section is HDMI audio at `02:13:22.645`. Kernel-PnP then shows the audio device configured and started at `2:13:23 AM` with `oem9.inf` / `NVHDA`.

### `nvpcf` failure after the GPU install

At `02:13:24.204`, SetupAPI installed `ROOT\UNNAMED_DEVICE\0000` for `ACPI\NVDA0820`:

```text
Parent Device: HTREE\ROOT\0
Configuration: oem10.inf:acpi\nvda0820,nvpcf_Device
Add Service: Created new service 'nvpcf'
Image Path = \SystemRoot\System32\drivers\nvpcf.sys
Device 'ROOT\UNNAMED_DEVICE\0000' not started: Device has problem: 0x1f (CM_PROB_FAILED_ADD), problem status 0xc0000001.
```

Kernel-PnP Configuration:

```text
2026-12-17 2:13:24 AM Id 411
Device ROOT\UNNAMED_DEVICE\0000 had a problem starting.
Driver Name: oem10.inf
Service: nvpcf
Problem: 0x1F
Problem Status: 0xC0000001
```

System SCM `7045` at `2:13:24 AM` installed `NVPCF Service`, demand start, `\SystemRoot\System32\drivers\nvpcf.sys`.

This failure is confirmed. It is later than the first GPU Code 10 start failure and later than the first surviving GPU Code 43 record.

### Current boot

SetupAPI boot session: `2026/12/17 02:14:34.500`  
Event Log service started: `2:14:38 AM`

Device Management `2:14:37 AM` Id `1011`:

```text
Device PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253c4bb5&0&0015 has been surprise removed as it was reported to be failing.
Count of devices removed: 1
```

That is the current-boot GPU failure record. Kernel-PnP Configuration has no events after `2:13:24 AM`. System log search after `02:14:00` for `2D59`, `nvlddmkm`, `nvpcf`, or provider `nvlddmkm` returned no events.

Current live GPU properties:

| Field | Value |
| --- | --- |
| Instance | `PCI\VEN_10DE&DEV_2D59&SUBSYS_801517AA&REV_A1\4&253C4BB5&0&0015` |
| Description | NVIDIA GeForce RTX 5060 Laptop GPU |
| Status | Problem |
| Problem Code | 43 (`0x2B`) `CM_PROB_FAILED_POST_START` |
| Problem Status | `0` |
| Device Status | `25191424` (`0x01806400`) |
| Service | `nvlddmkm` |
| Driver | `oem8.inf`, section `Section1330`, version `32.0.16.2147` |

Current `nvpcf` device:

| Field | Value |
| --- | --- |
| Instance | `ROOT\UNNAMED_DEVICE\0000` |
| Description | NVIDIA Platform Controllers and Framework |
| Problem Code | 31 (`0x1F`) `CM_PROB_FAILED_ADD` |
| Problem Status | `0xC0000001` |
| Driver | `oem10.inf` |

Current services after this boot:

| Service | State | Start type | `sc query` |
| --- | --- | --- | --- |
| `nvlddmkm` | Stopped | Manual | `WIN32_EXIT_CODE 1077` |
| `nvpcf` | Stopped | Manual | `WIN32_EXIT_CODE 1077` |
| `NVDisplay.ContainerLocalSystem` | Running | Automatic | exit code `0` |

`1077` is `ERROR_SERVICE_NEVER_STARTED`. On this boot, neither kernel service reached the started state.

At `02:15:00.111`, SetupAPI recorded a Device Manager `DiShowUpdateDevice` for the GPU. Windows Update driver search was disabled by policy, and the section failed with `0x000004c7`. That event is later than the current-boot GPU failure and is unrelated to the original initialization failure.

## Kernel-PnP findings

Logs present:

| Log | Enabled | Records |
| --- | --- | --- |
| `Microsoft-Windows-Kernel-PnP/Configuration` | yes | 186 |
| `Microsoft-Windows-Kernel-PnP/Device Management` | yes | 5 |
| `Microsoft-Windows-Kernel-PnP/Driver Watchdog` | yes | 0 |

Configuration Id `411` exists only twice in the whole log:

1. `11:42:16 PM` GPU, `display.inf` / `BasicDisplay`, Code 10, `0xC01E0438`
2. `2:13:24 AM` `nvpcf`, Code 31, `0xC0000001`

Configuration has no message containing `nvlddmkm`. NVIDIA GPU configure/start events for `oem4.inf` or `oem8.inf` are absent from Configuration. The NVIDIA GPU start failures are recorded by SetupAPI and by Device Management `1011`.

Device Management records, newest first:

| Time | Id | Content |
| --- | --- | --- |
| `2:14:37 AM` | 1011 | GPU surprise-removed as reported failing |
| `2:13:21 AM` | 1011 | GPU surprise-removed as reported failing |
| `1:57:52 AM` | 1011 | GPU surprise-removed as reported failing |
| `1:51:03 AM` | 1010 | `SWD\MSRRAS\...` surprise-removed as missing on the bus |
| `1:51:03 AM` | 1010 | `SWD\MSRRAS\MS_SSTPMINIPORT` surprise-removed as missing on the bus |

The three GPU `1011` events match the first NVIDIA start failure, the later NVIDIA start failure, and the current boot. Device Management has no retained first-boot record. The RAS `1010` events are unrelated software-device cleanup at the second boot.

The `1011` text says surprise removed because the device was reported failing. The GPU instance is still enumerated now, so this is PnP failure handling rather than a lasting device disappearance.

## NVIDIA service startup events

Successful service installation or modification is recorded. Successful GPU driver start is not.

| Time | Event | Meaning |
| --- | --- | --- |
| SetupAPI `22:57:34` / System `1:57:34 AM` | `nvlddmkm` created; SCM install status recorded | service binary installed |
| System `1:57:34 AM` | UserPnp add `nvlddmkm`, status `0` | service add completed |
| SetupAPI `22:57:34` | `NVDisplay.ContainerLocalSystem` created and start requested | user-mode container |
| System `1:57:34 AM` | UserPnp add container service, status `0` | service add completed |
| SetupAPI `22:57:52` | GPU not started | first NVIDIA GPU start failure |
| SetupAPI `02:12:45` / System `2:12:45 AM` | `nvlddmkm` modified; UserPnp add status `0` | later package updated the existing service |
| SetupAPI `02:13:02` / System `2:13:02 AM` | container restarted successfully; UserPnp add status `0` | container start success |
| SetupAPI `02:13:19` | GPU still Code 43 and not started | later NVIDIA GPU start failure |
| System `2:13:24 AM` | SCM installed `nvpcf` | platform service installed after GPU failure |
| current `sc query` | `nvlddmkm` and `nvpcf` stopped, `1077` | neither kernel service started this boot |

Provider `nvlddmkm` exists and is linked to the System log. `Get-WinEvent` for ProviderName `nvlddmkm` returned no events. There is no `NVIDIA` provider and no `nvpcf` provider. Application log search for NVIDIA, `nvlddmkm`, `nvpcf`, or `2D59` returned no events. System search for Display, `dxgkrnl`, or `BasicDisplay` providers returned no events.

The empty `nvlddmkm` System filter is consistent with the service never reaching a running driver that would emit those events. It is not evidence that the GPU start succeeded.

## Firmware and initialization-failure references

| Search | Result |
| --- | --- |
| SetupAPI `gsp_` / `firmware` | copy and prune of `gsp_ga10x.bin` and `gsp_tu10x.bin` only |
| SetupAPI `!!!` | no matches |
| System `firmware` | Kernel-Boot `238` and TPM-WMI `1808` only |
| System / Application `nvlddmkm` provider or message errors | none |
| Kernel-PnP Configuration `nvlddmkm` | none |
| First GPU failure text | Kernel-PnP 411, `0xC01E0438` |
| Later GPU failure text | SetupAPI Code 43 / `0x00000000`, Device Management `1011` |
| `nvpcf` failure text | SetupAPI and Kernel-PnP 411, Code 31, `0xC0000001` |

Firmware files were staged with the NVIDIA packages. No collected log shows `nvlddmkm` loading those files, and no collected log shows a firmware-load error. Runtime firmware load remains unobserved because the kernel driver never reached a started state in the surviving service evidence.

## Original failure and secondary errors

| Order | Event | Classification |
| --- | --- | --- |
| 1 | First boot, `11:42:16 PM`, GPU start failed on `display.inf` / `BasicDisplay`, Code 10, `0xC01E0438` | original GPU initialization failure |
| 2 | First boot, `ROOT\BasicDisplay\0000` started with `basicdisplay.inf` | successful fallback display path |
| 3 | Second boot, first NVIDIA install, GPU already Code 10 / `0xC01E0438`, then NVIDIA start failed with the same status | continuation of the original start failure under the NVIDIA driver |
| 4 | Device Management `1:57:52 AM` GPU `1011` | secondary PnP handling of that failed start |
| 5 | Problem code later changed to Code 43 / `0x00000000` before `02:12:19` | later GPU problem state; first surviving record is already Code 43 |
| 6 | `02:12:19` NVIDIA installer found the GPU already Code 43 | later install observed the existing problem |
| 7 | `02:12:45` to `02:13:02` service modify / container restart success | successful secondary service operations |
| 8 | `02:13:19` to `02:13:21` GPU start failed again, still Code 43; Device Management `1011` | later recurrence of GPU start failure |
| 9 | `02:13:23` HDMI audio configured and started | successful sibling function |
| 10 | `02:13:24` `nvpcf` Code 31 / `0xC0000001` | secondary NVIDIA platform-device failure |
| 11 | Current boot `2:14:37 AM` GPU `1011`; `nvlddmkm` still stopped `1077`; GPU still Code 43 | current recurrence |
| 12 | `02:15:00` Device Manager driver search failed `0x000004c7` | later unrelated policy failure |
| 13 | `nvpcf.inf` / `nvppc.inf` missing from the later `display.driver` copy folder | package-layout note; `nvpcf` was installed later from another package path |
| 14 | GSP file copy/prune | successful package file handling |

The missing `nvlddmkm` System errors, the SetupAPI `SUCCESS` exit, and the running container service are incomplete views of the same sequence. The original failure is the first-boot Code 10 start with `STATUS_GRAPHICS_NOT_POST_DEVICE_DRIVER`. Code 43 is the later problem code now shown by Device Manager. `nvpcf` Code 31 is a later, separate device failure.

## What this test does not establish

- The identity of the POSTed display adapter is not named in the collected logs.
- The exact timestamp of the Code 10 to Code 43 transition is not recorded.
- No log proves that `nvlddmkm` loaded GSP firmware, read the GPU ROM, or rejected the device because of hypervisor detection.
- `nvpcf` Code 31 remains a confirmed later failure. It is not the earliest GPU initialization failure.

## Host state after collection

The VM remained running. GPU and audio remained bound to `vfio-pci`. No reboot, reset, rebind, XML change, or guest setting change was performed.
