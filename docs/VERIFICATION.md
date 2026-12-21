# Verification record

**Updated:** 2026-12-20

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

**Not verified on hardware:** that a real `switch-to-vm` is refused while a started program runs. That needs a hardware test build and root. It has passed simulated tests only (`crates/dynamicgpu-core/tests/offload.rs`). AMD and Intel primary GPUs are refused by `run`.

## Read-only discovery

On 2026-12-20, `dynamicgpu discover`, `roles` and `check` ran on the reference machine. They identified both GPUs, the audio function, IOMMU group 12, the active screen and the correct implementations. A system-call trace showed no writes to the system and no GPU device opened.

This verifies discovery on one machine. It does not verify any Rust switching code.

## Logged VM sessions

All times are local. Logs are in `/var/tmp/dynamicgpu`.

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
- The Rust switching code. It has passed simulated tests only; see [NVIDIA_SWITCHING.md](NVIDIA_SWITCHING.md). The verified path is the scripts in `reports/r0/`.
- `dynamicgpu setup install` and `setup remove`. They have only run in simulation.
- Sleep protection. The rules come from the source of systemd 262, the version on this laptop, but the real system has never been asked to sleep while blocked.
- The check that libvirt runs before starting a VM. It gave the right answer for both VM definitions on this laptop, but libvirt has never called it.
- The manual FLR command. Normal builds cannot run it, and its preflight cannot pass while `nvidia_drm` is loaded.

**On other hardware**

Nothing has been tested on any other machine. AMD and Intel card support has passed simulated tests only; see [AMD_SWITCHING.md](AMD_SWITCHING.md) and [INTEL_SWITCHING.md](INTEL_SWITCHING.md). See [COMPATIBILITY.md](COMPATIBILITY.md).

## Status terms

| Term | Meaning |
| --- | --- |
| **Implemented** | The code exists |
| **Simulated** | It passed tests against recorded or synthetic hardware data |
| **Physically verified** | It passed on a real machine |

These are separate claims. Simulated results never count as physical verification. Each verification applies to the tested hardware combination and records the kernel, driver and firmware used.

In this file, "verified" means physically verified. The current verification covers the scripts, not the Rust modules, which must earn their own.
