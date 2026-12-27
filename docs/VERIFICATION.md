# Verification record

**Updated:** 2026-12-24

This is the authoritative record of what works. Where an older plan or report disagrees, this file wins.

## Reference implementation

This is the first fully verified DynamicGPU configuration.

| Item | Value |
| --- | --- |
| Machine | Lenovo Legion 5 16IAX10, firmware `Q6CN79WW` |
| CPU | Intel Core Ultra 9 275HX |
| Host GPU | Intel integrated, `8086:7d67`, driver `i915` |
| Primary GPU | NVIDIA RTX 5060 Laptop, `10de:2d59`, audio function `10de:22eb` |
| Kernel | `7.3.9-arch1-1` |
| NVIDIA driver | open modules 620.85.02 |
| Desktop | KDE Plasma on Wayland, KWin 6.8.x, started on the Intel GPU only |
| Virtualization | QEMU 11.1.4, libvirt 12.10.0, Windows 11 guest `dynamicgpu-win11` |

Package versions were read on 2026-12-20.

## Verified functionality

| Capability | Evidence |
| --- | --- |
| Windows guest acquires and uses the GPU | Personally verified by the project owner |
| GPU performance inside the guest | Personally benchmarked by the project owner |
| Host to guest switching without a reboot | Owner verification; 6 logged runs, all `EXIT=0` |
| Guest to host switching without a reboot | Owner verification; 6 logged runs, all `EXIT=0` |
| NVIDIA → VFIO → NVIDIA without a VM | 1 logged run, `EXIT=0` |
| NVIDIA → unbound → NVIDIA | 2 cycles in the kernel log, 2026-12-18 |
| Desktop survives switching | The same KWin and Xwayland processes ran through every cycle |
| Host driver recovers | `nvidia-drm` initialized after all 9 returns, with no Xid, WPR2 or `RmInitAdapter` errors logged |

Benchmark scores are not recorded; performance regression testing is out of scope at this stage.

## Programs on the primary GPU

On 2026-12-21, `dynamicgpu run` (a debug build of the normal build) ran on the reference laptop: KDE Plasma on Wayland, NVIDIA driver 620.85.02, Mesa 26.3.2. The GPU was with Linux, and the desktop file from `host/r0/` was active. Each program ran once with `dynamicgpu run` and once started the ordinary way. While it rendered, `nvidia-smi` was sampled every second for 4 seconds, and `nvidia-smi pmon` and the program's open device files were read.

| Program | With `dynamicgpu run` | Started the ordinary way |
| --- | --- | --- |
| GravityMark 1.89, Vulkan, 1280×720 | Device `NVIDIA GeForce RTX 5060 Laptop GPU`; NVIDIA 97–98 %, about 50 W; `pmon` C+G, sm 97 | Device `Intel(R) Graphics (ARL)`; NVIDIA 0 %, 4.6 W |
| GravityMark 1.89, OpenGL, 1280×720 | `NVIDIA GeForce RTX 5060 Laptop GPU/PCIe/SSE2`; NVIDIA 100 %, about 50 W; `pmon` C+G, sm 98 | Not repeated |
| FurMark 2.11.0.4, `furmark-gl`, 1280×720, 18 s | Renderer `NVIDIA GeForce RTX 5060 Laptop GPU/PCIe/SSE2`; 167 FPS average; NVIDIA 100 %, about 50 W; `pmon` G, sm 98; render node `renderD129` | Renderer `Mesa Intel(R) Graphics (ARL)`; 44 FPS average; NVIDIA 0 %; render node `renderD128` |
| `eglgears_wayland` (EGL on Wayland) | Opened `renderD129` and `/dev/nvidia0`; listed by `pmon` as a G process | Opened only `renderD128` |
| `vulkaninfo --summary` | NVIDIA is GPU0, Intel GPU1, llvmpipe GPU2; `VK_LAYER_NV_optimus` active | Intel only |

Also confirmed on the same machine:

- The program receives the settings in [OFFLOAD.md](OFFLOAD.md). `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` are passed on unchanged, and the desktop's own environment is not changed.
- Arguments with spaces, empty arguments and leading dashes arrive unchanged. `sh -c 'exit 7'` returns 7. A missing program returns 127.
- `dynamicgpu status` listed a started `sh` and both of its children, but not an unrelated `sleep`. After the parent was killed with SIGKILL, the two children were still listed. Once they had gone, nothing was listed.
- While another process held DynamicGPU's lock exclusively, `run` refused with exit code 125. The program started by `run` could take the lock exclusively, so the lock is released when the program starts.

**Not verified on hardware:** that a real `switch-to-vm` is refused while a started program runs. That needs root. It has passed simulated tests only (`crates/dynamicgpu-core/tests/offload.rs`). AMD and Intel primary GPUs are refused by `run`.

### Automatically

Tried on the reference laptop on 2026-12-27, with the generated files in a temporary place and the link changed by hand. Programs were started through KDE's launcher unless noted.

| Program | Result |
| --- | --- |
| `glxinfo`, `eglinfo`, `vulkaninfo`; from the menu and in a new Konsole window | NVIDIA for all three |
| FurMark, vkcube, Firefox (WebGL) | NVIDIA, with 99 %, 15 % and 44 % `sm` in `pmon` |
| Brave (WebGL) | Intel on Wayland; NVIDIA at 34 % with `--ozone-platform=x11` |
| Veyron, a unit named `@autostart`, a program kept on the host GPU | Intel. Veyron had no NVIDIA device open |
| The same tools with the link on `host.env` and the NVIDIA devices hidden | Intel for all three, no errors |
| KWin, Xwayland, plasmashell | Intel throughout |
| The udev rule, with `udevadm test` | Matches only the NVIDIA render device, for both add and remove |

The rules were also tried in a separate virtual machine without a GPU, with systemd 262 and its own user session, by looking at the environment that units receive: with the GPU on either side, Brave kept on the host GPU and the [opt-in for it](OFFLOAD.md#brave-on-the-primary-gpu), an exception of one's own, [switching it off](OFFLOAD.md#switching-it-off), and removed files. Units named `plasma-*` never received anything.

On 2026-12-27 `setup install` of 0.2.0 wrote the files on the reference laptop, over the settings of 0.1.0. Without a logout, the udev rule made the link and the running systemd loaded the new file for program units. No program opened with them has been checked.

**Not verified on hardware:** which GPU programs opened with the installed files use, a real switch with them, and 32-bit programs and games started by Steam.

## After the change to CachyOS

On 2026-12-23 the reference laptop ran CachyOS, kernel `7.4.0-2-cachyos`, KWin 6.8.4, WirePlumber 0.5.21 and PipeWire 1.6.12. DynamicGPU's desktop files were not installed there.

| Checked on the laptop | Result |
| --- | --- |
| Why the GPU could not leave Linux | KWin had no fixed GPU and opened both. `nvidia-powerd` and WirePlumber also had it open |
| Reservation of the GPU's audio, with the code of the hardware test build, as the desktop user | WirePlumber closed the device within 0.4 s, stayed away while reserved, and took it back afterwards. The default sound output did not change |
| The settings of the desktop file, in a separate KWin without a screen | KWin 6.8.4 accepts and reports them |

The desktop files, pausing `nvidia-powerd`, the reservation as root and a real switch followed on 2026-12-24.

## Switches with this program

From 2026-12-24 to 2026-12-26 DynamicGPU moved the GPU of the reference laptop to VFIO and back **16 times**: twice without a VM, then 14 times for a Windows 11 VM, which ran in 13 of them. All 32 switches completed, within one boot and one desktop session.

### First round trip: hardware test build

The hardware test build moved the GPU of the reference laptop to VFIO and back once, **without a VM**. CachyOS, kernel `7.4.0-2-cachyos`, NVIDIA driver 620.85.02, KWin 6.8.4.

| Step | Time | Result |
| --- | --- | --- |
| `switch-to-vm --check` | | Every check passed |
| `switch-to-vm --trial` | 00:09:14 to 00:09:22 | Completed. Both functions on `vfio-pci` |
| `switch-to-host --trial` | 00:10:47 to 00:10:54 | Completed. `nvidia` and `snd_hda_intel` again |

| Checked | Result |
| --- | --- |
| Desktop | The same KWin, Xwayland and Plasma processes throughout. No logout or restart |
| `nvidia-powerd` | Stopped for the switch, active again afterwards |
| Sound | The GPU's audio card came back. The default output is unchanged |
| Sleep | Refused by systemd-logind while the GPU was away, allowed afterwards |
| `nvidia-smi` | Works after the return |
| Kernel log | No Xid, crash or hang. On return, two NVRM assertions (`PlatformRequestHandler`: the firmware gave no target temperature or power mode) and two "Unable to read EDID" warnings |
| Desktop files from `setup install` | Used by the running session: `dynamicgpu setup` confirms that the desktop uses the host GPU, and Xwayland has only the Intel GPU open |

WirePlumber logged three errors when the audio card disappeared, and recovered. libvirt, which was running when the files were installed, had to be restarted by hand to notice its check. The setup now detects this and offers the restart.

### Second round trip: normal package

The installed package `dynamicgpu 0.1.0-3` moved the same GPU from its menu, with the same kernel, driver and desktop. No trial was needed.

| Step | Time | Result |
| --- | --- | --- |
| To the VM side | 01:06:03 to 01:06:11 | Completed. Both functions on `vfio-pci` |
| Back to Linux | 01:06:27 to 01:06:33 | Completed. `nvidia` and `snd_hda_intel` again |

The logs of DynamicGPU, the system journal and the state afterwards show the same as the first time: the same KWin, Xwayland and Plasma processes, `nvidia-powerd` stopped and started again, the GPU's audio card back, `nvidia-smi` working, and sleep allowed again. The kernel log has the same two assertions and two EDID warnings, and no Xid, crash or hang. WirePlumber logged the same three errors. Whether logind refused sleep while the GPU was away was not looked at separately this time.

DynamicGPU keeps its own logs in `/var/lib/dynamicgpu/logs`; `dynamicgpu logs --list` shows them.

### Fourteen round trips for a Windows 11 VM

Made in normal use with DynamicGPU 0.1.0 from the package `veyron 0.1.2-1`, not as a planned test. The first pair was started with the commands, 25 of the other 26 switches from Veyron. The table comes from DynamicGPU's logs and the system journal, read on 2026-12-27.

| Checked | Result |
| --- | --- |
| Switches | 14 to the VM side, 14 back, each logged as `Completed`, in 4 to 7 seconds by the times in the log |
| VM | A Windows 11 VM was started after each of the 14 switches. It **ran in 13**, for 1 minute to 15 hours. After the switch on 2026-12-24 at 23:01 it stopped within a second. The kernel log shows its GPU being opened in all 14 |
| GPU in the VM's definition | Assigned with its audio device, as read on 2026-12-27. Earlier definitions were not kept |
| Desktop | The same KWin and Plasma processes from before the first switch to after the last |
| `nvidia-powerd` | Stopped for the first three switches, and started again after two of these returns. After the third, on 2026-12-24 at 22:57, systemd refused because it had been started too often; DynamicGPU said so and named the command. Nobody ran it: the service was still failed on 2026-12-27. In the other 11 round trips it was not running, so there was nothing to stop or start |
| Kernel log | No Xid, crash or hang. The assertions seen in the first round trip appear at each return |
| Rendering after the last return | FurMark, started with `dynamicgpu run`, ran on the NVIDIA GPU at 111 FPS |

What the guest did with the GPU was not recorded, only that it ran with it.

### What this does not cover

A switch with version 0.2.0, a failed switch and its rollback, a refusal because a program uses the GPU, suspend while the GPU is away and after its return, external screens. By the [definition of a full test](COMPATIBILITY.md#8-testing) this hardware is therefore still "not verified". The first round trip needed a separate hardware test build and `--trial`. Now there is one package, and NVIDIA cards need no trial.

## Read-only discovery

On 2026-12-20, `dynamicgpu discover`, `roles` and `check` ran on the reference machine. They identified both GPUs, the audio function, IOMMU group 12, the active screen and the correct implementations. A system-call trace showed no writes to the system and no GPU device opened.

This verifies discovery on one machine. It does not verify any Rust switching code.

## Logged VM sessions

These sessions used the scripts in `reports/r0/`, not this program. All times are local. The scripts wrote their logs to `/var/tmp/dynamicgpu`. That folder no longer exists on the laptop (checked on 2026-12-24), so this table is what remains of them.

| To VFIO | Back to host |
| --- | --- |
| 2026-12-18 11:04 | 2026-12-18 18:39 |
| 2026-12-18 18:47 | 2026-12-19 09:11 |
| 2026-12-20 05:31 | 2026-12-20 05:34 |
| 2026-12-20 05:47 | 2026-12-20 05:49 |
| 2026-12-20 06:10 | 2026-12-20 06:12 |
| 2026-12-20 10:06 | 2026-12-20 10:07 |

One earlier attempt, on 2026-12-18 at 10:38, stopped at its precheck with `EXIT=10`.

## Not yet verified

**On the reference machine**

- An external monitor wired to the NVIDIA GPU.
- Suspend and resume after the GPU has returned.
- A switch requested while a host application is using the NVIDIA GPU, either one started with `dynamicgpu run` or one that only opened the GPU's device files.
- Recovery from a failed switch, and what else the [round trips](#what-this-does-not-cover) do not cover.
- `setup remove` with the settings for programs of 0.2.0, on a real desktop. With 0.1.0 it ran on the reference laptop on 2026-12-24, when the package was replaced by Veyron's: it deleted all three files and kept the GPU roles. The settings were written again a minute later, so a login without them was not tried.
- Sleep protection under a real request. systemd-logind answered that sleep was not possible, but nobody asked it to sleep.
- The check that libvirt runs before starting a VM. It gave the right answer for both VM definitions on this laptop, but whether libvirt called it, and a real refusal, have not been checked.
- The manual FLR command. The package cannot run it, and its preflight cannot pass while `nvidia_drm` is loaded.

**On other hardware**

Nothing has been tested on any other machine. AMD and Intel card support has passed simulated tests only; see [AMD_SWITCHING.md](AMD_SWITCHING.md) and [INTEL_SWITCHING.md](INTEL_SWITCHING.md). See [COMPATIBILITY.md](COMPATIBILITY.md).

## Status terms

| Term | Meaning |
| --- | --- |
| **Implemented** | The code exists |
| **Simulated** | It passed tests against recorded or synthetic hardware data |
| **Physically verified** | It passed on a real machine |

These are separate claims. Simulated results never count as physical verification. Each verification applies to the tested hardware combination and records the kernel, driver and firmware used.

In this file, "verified" means physically verified. The full verification covers the scripts, not the Rust modules, which must earn their own.
