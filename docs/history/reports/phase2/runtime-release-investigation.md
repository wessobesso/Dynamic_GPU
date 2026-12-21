# Phase 2 runtime NVIDIA resource-release investigation

> **Historical document (status updated 2026-12-20).** Its conclusions about live switching are outdated: switching without a reboot, guest GPU use and guest GPU performance have since been verified on this machine. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 15:26 EST  
**Mode:** read-only  
**System changes:** none  
**Hardware mutations:** none  

This investigation answers whether the current DynamicGPU host can release the NVIDIA GPU and transfer it to VFIO without restarting KWin, restarting Xwayland, logging out, or rebooting.

The absolute requirement is:

> NVIDIA must be released and transferred to VFIO without restarting KWin, Xwayland, logging out, or rebooting.

**Conclusion:** that requirement cannot currently be achieved on this stack.

Intel currently composites and scans out the internal panel. NVIDIA handles nevertheless remain open in KWin, Xwayland, and leftover SDDM Xorg. No supported runtime control exists that makes those three processes drop NVIDIA and keep running. Transfer to VFIO also ends host NVIDIA rendering, so PRIME Render Offload cannot continue after the GPU has been given to the guest.

---

## Scope and constraints

Investigated:

1. Whether the running KWin session can be configured to use only Intel DRM.
2. Whether Xwayland can release `/dev/dri/card0` while remaining running.
3. Whether PRIME Render Offload can still provide native NVIDIA rendering afterward.
4. Whether leftover SDDM Xorg can release NVIDIA independently of the active KDE session.
5. Whether any supported runtime mechanism can release these handles without terminating or restarting processes.

Not performed:

- process termination or restart
- module unload
- driver unbind
- PCI or DRM reset
- udev `remove` injection
- logind device pause
- SDDM, KWin, or Xwayland reconfiguration
- FLR

Diagnostic clients that exited on their own (`glxinfo`, `eglinfo`, `vulkaninfo`, `wayland-info`) were used only to observe the current stack. After those probes, `nvidia-smi` still listed only Xorg PID 780 and KWin PID 930.

---

## Host snapshot at investigation time

| Item | Observed value |
| --- | --- |
| Kernel | `7.3.4-arch1-2` |
| KWin | 6.8.3 |
| Xwayland | 24.1.15 |
| SDDM | 0.21.0, `DisplayServer=x11` |
| NVIDIA driver | 620.70.06, `nvidia_drm.modeset=Y` |
| NVIDIA GPU | `0000:02:00.0`, driver `nvidia`, DRM `card0` / `renderD129` |
| NVIDIA audio | `0000:02:00.1`, driver `snd_hda_intel`, `/dev/snd/controlC0` |
| Intel iGPU | `0000:00:02.0`, driver `i915`, DRM `card1` / `renderD128` |
| Internal panel | `card1-eDP-1` connected and enabled |
| NVIDIA connectors | `card0-eDP-2`, `card0-DP-3`, `card0-HDMI-A-1` all disconnected |
| Session | Wayland, tty1, active |
| KWin PID | 930, compositor renderer Intel / Mesa Intel(R) Graphics (ARL) |
| Xwayland PID | 1086, child of KWin, holds `/dev/dri/card0` |
| SDDM Xorg PID | 780, parent SDDM 777, tty2, `-noreset` |
| `nvidia-smi` clients | Xorg 780 type G 4 MiB; `kwin_wayland` 930 type C+G 7 MiB |
| KWin GPUs | atomic modesetting reported on GPU 0 and GPU 1 |
| Session env files | no `KWIN_DRM_DEVICES` or `KWIN_RENDER_NODES` in `/etc/environment`, `environment.d`, or `plasma-workspace/env` |

Unprivileged inspection cannot read `/proc/930/fd` or `/proc/780/fd`. KWin and Xorg NVIDIA use is therefore taken from `nvidia-smi`, KWin support information, Xorg logs, and process ancestry. Xwayland file descriptors were readable.

---

## Answers

### 1. Can KWin be configured to use only Intel DRM without restarting the current session?

**No.**

Verified:

- KWin 6.8.3 reads `KWIN_DRM_DEVICES` in `DrmBackend::initialize()`. If unset, it opens every seat DRM GPU. Hotplug of later GPUs is filtered by the same list.
- Since Plasma 6.7, `GpuManager` opens every render node unless `KWIN_RENDER_NODES` is set. `KWIN_DRM_DEVICES` alone no longer keeps KWin off a secondary GPU.
- The installed `libkwin.so.6.8.3` contains both `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES`.
- The current session has neither variable set in the inspected environment files.
- KWin D-Bus exposes compositor status and `org.kde.kwin.Compositing.reinitialize`. It exposes no GPU-drop or DRM-device selection method.
- Environment variables cannot be injected into the already-running compositor.

Setting either variable now would affect a later KWin start. That is a session restart, which the requirement forbids.

Even for a future login, Intel-only startup would also stop KWin from driving NVIDIA-connected displays unless those GPUs were later added back. That conflicts with using NVIDIA outputs while Linux still owns the GPU.

KWin 6.8.3 can drop an already-open GPU at runtime if it receives a DRM udev `remove` or a logind device pause. That path is GPU-removal signaling, not a configuration API, and it was not tested. See question 5.

### 2. Can Xwayland release its NVIDIA DRM device while remaining running?

**Not by any supported Xwayland control that was found. A protocol path exists if KWin first withdraws the NVIDIA lease device. That path is unverified on this host.**

Verified:

- Xwayland PID 1086 currently holds:
  - `/dev/dri/renderD128` Intel, multiple fds, used by glamor
  - `/dev/dri/card1` Intel
  - `/dev/dri/card0` NVIDIA
- Xwayland does not currently list `/dev/dri/renderD129` or `/dev/nvidia*` in its readable fd table.
- Xwayland maps NVIDIA EGL libraries. Mapping alone is not treated as GPU ownership. `nvidia-smi` does not list Xwayland.
- Default `DISPLAY=:1` GLX uses Intel/Mesa.
- KWin currently advertises two `wp_drm_lease_device_v1` globals:
  - `/dev/dri/card1`
  - `/dev/dri/card0`
- Upstream Xwayland glamor GBM uses the compositor main device. On this host that is Intel `renderD128`. The NVIDIA `card0` fd is therefore not explained by glamor.

Source-based explanation:

- KWin 6.8.3 `DrmLeaseManagerV1` creates one lease device per opened DRM GPU.
- Binding `wp_drm_lease_device_v1` makes KWin send a non-master DRM fd for that GPU.
- Xwayland stores that fd as `drm_read_only_fd` and uses it to query connectors.
- When KWin removes a GPU, `DrmLeaseManagerV1::removeGpu()` calls `globalRemove()` on that lease device.
- Upstream Xwayland `global_remove` then sends `wp_drm_lease_device_v1.release`. After `released`, Xwayland closes the stored fd.

Hypothesis, not tested:

- If KWin dropped NVIDIA and withdrew the `card0` lease global, the current Xwayland process could close `/dev/dri/card0` and keep running.
- If NVIDIA DRM disappeared while Xwayland still held `card0`, Xwayland could fail. Community VFIO reports commonly treat Xwayland GPU removal as unsafe. Those reports were not reproduced here.

There is no Xwayland D-Bus or command-line control that asks a running Xwayland to drop `card0` while KWin still advertises the NVIDIA lease device.

### 3. Can PRIME Render Offload still provide native NVIDIA rendering to Linux applications afterward?

**Yes while NVIDIA remains bound to the host driver. No after the GPU is transferred to VFIO.**

Verified on the current host, before any release:

- NVIDIA README chapter 34 documents PRIME Render Offload as an X-server feature. The leftover SDDM Xorg log contains `NVIDIA(G0)` and `The X server supports PRIME Render Offload`.
- `DISPLAY=:1 __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B` rendered on `NVIDIA GeForce RTX 5060 Laptop GPU`.
- Default Wayland EGL uses Mesa/Intel. Default GBM EGL on this host selected NVIDIA.
- `vulkaninfo --summary` lists both Intel and NVIDIA devices.
- NVIDIA `egl-wayland` uses `__NV_PRIME_RENDER_OFFLOAD=1` to render on NVIDIA when the compositor is not running on NVIDIA, then copies into a compositor-readable buffer.

Two different “afterward” states must be separated.

**After compositor and Xwayland handles are released, while `nvidia` still owns the GPU:**

- Native NVIDIA rendering can still work for applications.
- Wayland EGL offload talks to the NVIDIA userspace driver. It does not require KWin to composite on NVIDIA.
- Vulkan and CUDA likewise talk to the NVIDIA driver directly.
- Classic X11/Xwayland GLX offload currently works on this host. Whether it still works after leftover SDDM Xorg exits, or after Xwayland drops `card0`, was not tested.

**After the GPU is bound to VFIO:**

- Host native NVIDIA rendering cannot continue.
- The host NVIDIA driver no longer owns the device.
- Applications cannot use PRIME Render Offload, CUDA, or NVIDIA Vulkan on that GPU until it is returned to the host driver.

PRIME Render Offload is therefore compatible with an Intel-composited desktop. It is incompatible with VFIO ownership of the same GPU.

### 4. Can leftover SDDM Xorg release NVIDIA independently of the active KDE session?

**The process is independent of the Plasma Wayland session. No supported runtime method was found that makes it drop NVIDIA while remaining running.**

Verified:

- SDDM 0.21 default is `DisplayServer=x11`.
- After the Wayland login, SDDM left `/usr/lib/Xorg ... vt2 ... -noreset` running as PID 780, parent PID 777.
- `/tmp/.X11-unix/X0` still exists and is owned by root. The Plasma session uses Xwayland on `:1`.
- `/var/log/Xorg.0.log` shows the greeter primary screen on Intel `card1` / eDP-1, and a separate NVIDIA GPU screen `NVIDIA(G0)` on PCI `2:0:0`.
- `nvidia-smi` still lists that Xorg as a graphics client after the greeter stopped.
- Arch Wiki and SDDM 0.21 behavior match this leftover Xorg. SDDM PR 1968, which would stop rootful Xorg after a Wayland session, remains an open draft.

Independence:

- This Xorg is not the Plasma compositor and is not an ancestor of KWin.
- Releasing it would not require restarting KWin or Xwayland, and would not by itself log the user out.
- Stopping it would terminate that Xorg process.

Release while Xorg remains running:

- X.Org developers have stated that once Xorg has initialized a GPU driver, that driver is not unloaded until the X server shuts down.
- NVIDIA later described an Xorg hot-unplug path triggered by device removal. That is removal signaling, not a supported “drop this GPU and keep the server” API, and it was not tested.
- `AutoAddGPU false` can keep a future Xorg from attaching a GPU. It does not release a GPU that the current leftover Xorg already initialized.

Safety of stopping leftover Xorg was not tested. Possible side effects include a VT switch and SDDM losing the greeter display server it currently expects to keep. Those effects are hypotheses.

Switching SDDM to a Wayland greeter would prevent this leftover Xorg on later boots. That is a system change and does not release the current process.

### 5. Is there any supported runtime mechanism that releases these handles without terminating or restarting processes?

**No complete supported mechanism was found.**

What exists, and why it is insufficient:

| Mechanism | What it can do | Why it does not meet the requirement |
| --- | --- | --- |
| `KWIN_DRM_DEVICES` / `KWIN_RENDER_NODES` | Restrict GPUs at KWin start | Startup-only. Current session already opened both GPUs. |
| KWin D-Bus | Query compositor and outputs | No GPU-release method. `reinitialize` restarts compositing, not GPU ownership. Not invoked. |
| KWin udev `remove` / logind pause | KWin 6.8.3 marks the GPU removed, drops outputs, emits `gpuRemoved`, and can switch primary GPU without quitting | This is device-removal signaling. It is not a documented “release handles now” admin API. Fake udev `remove` is unofficial. Not tested. Mixed upstream reports exist when NVIDIA Vulkan keeps fds. |
| Xwayland DRM-lease teardown | Close the NVIDIA lease fd if KWin withdraws the lease global | Depends on KWin first dropping NVIDIA. No independent Xwayland control. Not tested. |
| Stop leftover SDDM Xorg | Would release that Xorg’s NVIDIA GPU screen | Terminates a process. Safety for the running Plasma session is unverified. |
| `AutoAddGPU false` / SDDM Wayland greeter | Prevent future Xorg attachment | Does not release the current leftover Xorg. Requires configuration change and a later start. |
| PRIME Render Offload | Lets applications use NVIDIA while the desktop stays on Intel | Requires the NVIDIA host driver. It does not release DRM handles and cannot survive VFIO bind. |

KWin 6.8.3 source details relevant to a hypothetical secondary-GPU drop:

- `DrmBackend::handleUdevEvent()` on DRM primary-node `remove` calls `gpu->setRemoved()` and `updateOutputs()`.
- Removed GPUs are erased and `gpuRemoved` is emitted. KWin does not quit merely because a secondary GPU disappeared.
- If the removed render device is the primary compositor device, KWin 6.8.3 stops compositing and starts again on another remaining device. The installed library contains `Primary GPU %s was removed` and `Switched primary GPU to %s`.
- On this host the primary renderer is Intel, and the internal panel is on Intel, so NVIDIA is a secondary compositor GPU.
- Since MR 9568, KWin no longer auto-removes GPUs that have no outputs. NVIDIA therefore stays open until an explicit removal signal.

Upstream KDE bug 521814 records both a KWin developer statement that a render-node udev `remove` makes KWin release the GPU, and a reporter statement that `udevadm trigger --action=remove` did not fully release it. Those reports were not retested here, because this investigation does not inject udev events.

Even if KWin dropped NVIDIA, leftover SDDM Xorg would remain an NVIDIA client unless that Xorg exited or otherwise released the GPU. VFIO transfer also requires NVIDIA audio and any remaining DRM opens to be gone. WirePlumber still holds `/dev/snd/controlC0`.

---

## Absolute requirement

**The no-restart VFIO handoff cannot currently be achieved.**

Verified blockers in the running session:

1. `kwin_wayland` is an NVIDIA C+G client and has opened both DRM GPUs.
2. Xwayland holds NVIDIA `/dev/dri/card0`.
3. Leftover SDDM Xorg is an NVIDIA graphics client with an initialized `NVIDIA(G0)` screen.
4. No supported runtime API reconfigures the current KWin process to Intel-only DRM.
5. No supported runtime API makes Xwayland or leftover Xorg drop NVIDIA while those processes stay alive.
6. After VFIO bind, host PRIME Render Offload cannot continue.

A later design can still pursue a reduced-restart path, such as keeping KWin alive across a GPU hot-remove, restarting only Xwayland, and stopping leftover Xorg. That path was not tested, and it would still violate the current absolute requirement because Xwayland restart and Xorg termination are forbidden.

---

## Verified facts

- Intel owns compositing and internal-panel scanout. NVIDIA connectors are disconnected.
- KWin still uses NVIDIA as a secondary GPU.
- Xwayland glamor uses Intel `renderD128` and still holds NVIDIA `card0`.
- KWin advertises DRM lease devices for both `card0` and `card1`.
- `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` are present in the installed KWin library and are startup-time controls.
- Current session environment files do not set those variables.
- KWin 6.8.3 source implements runtime GPU removal and primary-GPU switch without process exit.
- Xwayland 24.1.15 implements `wp_drm_lease_device_v1`. Upstream source closes the lease fd after the compositor removes that global.
- Leftover SDDM Xorg is a separate process on tty2 and initialized `NVIDIA(G0)`.
- Current Xwayland GLX offload to NVIDIA works while the NVIDIA host driver is bound.
- After diagnostic probes, `nvidia-smi` clients remained Xorg 780 and KWin 930. Drivers remained `nvidia` and `snd_hda_intel`.
- WirePlumber still holds NVIDIA HDMI controlC0. PCM nodes remain closed.
- Module refcnts (`nvidia` 173, `nvidia_drm` 8, `nvidia_modeset` 5) are not process counts.

## Hypotheses

- Xwayland holds `card0` because KWin advertised the NVIDIA DRM lease device and sent a non-master fd. The fd table and Wayland globals support this; the exact fd identity was not traced with a debugger.
- If KWin withdrew that lease global, Xwayland 24.1.15 would close `card0` and continue running.
- A real DRM udev `remove` for NVIDIA would make KWin 6.8.3 drop the secondary GPU without restarting KWin. Fake `remove` events may or may not be equivalent.
- NVIDIA Vulkan inside KWin may keep GPU fds after KWin’s own DRM objects close. `KWIN_DISABLE_VULKAN=1` is a startup workaround reported upstream; it cannot be applied to the current process.
- Stopping leftover SDDM Xorg would not stop the Plasma Wayland session. Unverified.
- Xwayland NVIDIA GLX offload may continue after leftover SDDM Xorg exits, because the current offload test ran against Xwayland `:1`. Unverified after Xorg exit.
- WirePlumber can drop controlC0 without ending the desktop session. Unverified.

## Inspection gaps

- `/proc/930/fd`, `/proc/930/maps`, `/proc/930/environ`, and `/proc/780/fd` were unreadable without elevated privileges.
- `sudo -n` requires a password and was not used.
- `lsof` is not installed.
- `xrandr` is not installed. Provider listing used `glxinfo` instead.
- Xwayland 24.1.15 source was inferred from local protocol strings plus current upstream Xwayland source. The exact 24.1.15 tree was not available as a matching tag fetch.
- No udev `remove`, unbind, or process-stop experiment was run, by constraint.

## Sources

Local:

- `/usr/lib/libkwin.so.6.8.3`
- `/usr/bin/Xwayland` 24.1.15
- `/var/log/Xorg.0.log`
- `/usr/lib/sddm/sddm.conf.d/default.conf`
- `reports/phase2/resource-usage.txt`
- `reports/phase2/dependency-analysis.json`
- live `nvidia-smi`, `/proc/1086/fd`, `wayland-info`, KWin D-Bus support information

Upstream:

- KWin 6.8.3 `src/backends/drm/drm_backend.cpp`
- KWin 6.8.3 `src/backends/drm/drm_gpu.cpp`
- KWin 6.8.3 `src/core/gpumanager.cpp`
- KWin 6.8.3 `src/compositor.cpp`
- KWin 6.8.3 `src/wayland/drmlease_v1.cpp`
- KWin MR 9568, “backends/drm: don't remove GPUs without outputs”
- KWin MR 9597 / 9551, `KWIN_RENDER_NODES`
- KDE bug 521814
- Xwayland `hw/xwayland/xwayland-glamor-gbm.c`
- Xwayland `hw/xwayland/xwayland-drm-lease.c`
- Xwayland `hw/xwayland/xwayland-screen.c`
- Wayland `drm-lease-v1` protocol
- NVIDIA 620.70.06 README, “PRIME Render Offload”
- NVIDIA `egl-wayland` `src/wayland-egldisplay.c`
- Arch Wiki SDDM
- SDDM PR 1968
