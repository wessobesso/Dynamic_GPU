# Phase 2B boot-time GPU architecture investigation

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** read-only  
**System changes:** none  
**Configuration files created:** none  
**Hardware mutations:** none  

This investigation asks whether a boot-time DynamicGPU architecture can preserve full Linux GPU functionality, then support later VFIO transfers without restarting KDE, KWin, Xwayland, logging out, or rebooting.

The design is in `docs/history/BOOT_TIME_GPU_ARCHITECTURE.md`.

## Verdict

**Boot-time isolation plus later NVIDIA hot-add is the only architecture that can preserve Linux GPU functionality without pinning KWin to Intel forever.**

It is **not fully proven**. KWin 6.8.3 source supports GPU hotplug and secondary-GPU removal. Those paths were not exercised on this host. Subsequent no-restart transfers therefore remain conditional.

The current running session cannot adopt this architecture. KWin, Xwayland, and leftover SDDM Xorg already hold NVIDIA. The allowed installation reboot is required.

## Absolute requirement verdicts

| Requirement | Verdict | Basis |
| --- | --- | --- |
| 1. Linux apps retain native NVIDIA rendering through PRIME whenever Linux owns the GPU | **Conditionally feasible** | PRIME works now while `nvidia` owns the GPU. After a VFIO handback it requires the NVIDIA driver, modeset, and render node to return. Untested after handback. |
| 2. NVIDIA-connected external displays remain usable by Linux when Linux owns the GPU | **Conditionally feasible** | KWin must open NVIDIA KMS. Source supports adding a GPU after start if `KWIN_DRM_DEVICES` is unset. Untested with a real NVIDIA hot-add. |
| 3. Intel must not become the permanent rendering GPU for all Linux applications | **Feasible** | Compositor-on-Intel does not prevent per-application PRIME, Vulkan, or CUDA. |
| 4. KDE, KWin, and Xwayland remain running during subsequent GPU transfers | **Not proven** | KWin 6.8.3 can drop a secondary GPU without quitting. Xwayland is stopped only if its main dmabuf device disappears. NVIDIA lease teardown and actual unbind order are untested. |
| 5. Lightweight systemd background daemon manages ownership | **Feasible as design** | No daemon exists yet. Isolation must occur before SDDM. |
| 6. Initial installation may require one reboot | **Required** | Current session already has NVIDIA clients. Boot and greeter policy cannot be applied in place. |
| 7. No permanent GPU assignment to Windows | **Feasible** | Early `vfio-pci` is host isolation. The daemon can rebind `nvidia` for Linux. |
| 8. Never silently kill processes, restart the desktop, or compromise display functionality | **Feasible only with refusal** | Transfer must stop if NVIDIA clients remain. The daemon must not kill them. The internal Intel panel must stay owned by the running session. |

## Investigation answers

### 1. Can KWin initialize with Intel as its primary DRM device while retaining the ability to use NVIDIA-connected displays when NVIDIA is available?

**Yes, if NVIDIA DRM is absent at KWin start and `KWIN_DRM_DEVICES` is left unset.**

Verified:

- Current KWin already composites on Intel while both GPUs are open. Support information reports `Mesa Intel(R) Graphics (ARL)`.
- The internal panel is `card1-eDP-1`. NVIDIA connectors are disconnected.
- KWin 6.8.3 `Compositor::selectRenderDevice()` prefers the GPU with internal outputs.
- Every output `SceneView` is created with the primary render device. Secondary outputs are composited on that primary device, then scanned out by their own GPU.
- If `KWIN_DRM_DEVICES` is unset, `DrmBackend::handleUdevEvent()` adds a later DRM GPU on the same seat and calls `updateOutputs()`.
- If `KWIN_DRM_DEVICES` is set, KWin ignores hotplug events for devices not in that list.

Implication:

- Intel-only `KWIN_DRM_DEVICES` or `KWIN_RENDER_NODES` would keep KWin off NVIDIA and also prevent later NVIDIA display use without a KWin restart.
- The correct boot policy is: start with Intel because NVIDIA DRM does not exist yet, then allow KWin to hot-add NVIDIA when Linux owns it.

Hypothesis:

- After a real NVIDIA hot-add, KWin will create NVIDIA outputs and scan them out while compositing on Intel. Source supports this. It was not tested.

### 2. Can Xwayland initialize without holding NVIDIA’s primary DRM card while still supporting PRIME Render Offload?

**It can initialize without the NVIDIA card if KWin never advertised that lease device. PRIME after that start is expected and untested.**

Verified:

- Current Xwayland holds Intel `renderD128`, Intel `card1`, and NVIDIA `card0`.
- Glamor uses Intel. The NVIDIA `card0` fd matches KWin’s NVIDIA `wp_drm_lease_device_v1` advertisement.
- Current `DISPLAY=:1` default GLX uses Intel.
- Current `DISPLAY=:1` NVIDIA GLX offload uses the RTX 5060.
- NVIDIA Xwayland documentation requires DRM KMS, a recent Xwayland, libxcb, and egl-wayland. It does not say Xwayland must be the DRM master of the NVIDIA card.
- KWin 6.8.3 stops Xwayland only when the removed render device is Xwayland’s linux-dmabuf main device.

Hypothesis:

- If Xwayland starts while only Intel DRM exists, it will not open NVIDIA `card0`.
- Xwayland GLX/EGL offload will still work after NVIDIA returns, because the NVIDIA userspace driver opens `/dev/nvidia*` and the NVIDIA render node independently of compositor DRM master.
- When KWin later advertises the NVIDIA lease global, Xwayland can bind it without restarting.

### 3. Can Linux applications independently open NVIDIA render nodes without KWin/Xwayland retaining conflicting DRM ownership handles?

**Yes for rendering. No for VFIO transfer while those application handles remain open.**

Verified:

- `/dev/dri/renderD129` is `0666`.
- `/dev/nvidia0` and `/dev/nvidiactl` are `0666`.
- Applications can open render nodes without DRM master. KWin holding the NVIDIA KMS node does not by itself prevent application rendering.
- Current desktop clients such as Firefox and Cursor use Intel render nodes and are not `nvidia-smi` clients.

Implication:

- PRIME does not require KWin or Xwayland to keep NVIDIA DRM open.
- NVIDIA display scanout does require KWin to open NVIDIA KMS while Linux owns the GPU and a display is in use.
- VFIO bind requires every NVIDIA client to be gone. If an application still has a context, the daemon must refuse the transfer and name the client.

### 4. Can NVIDIA DRM devices be dynamically exposed to KWin/Xwayland after being returned from VFIO, without restarting either process?

**Source-supported. Not proven on this host.**

Verified source path:

1. Daemon unbinds `vfio-pci` and binds `nvidia`.
2. `nvidia_drm` creates card and render nodes.
3. udev tags the DRM device for the seat.
4. KWin `DrmBackend` handles primary-node `add` and calls `addGpu()`.
5. `GpuManager` handles render-node `add` and opens the render device.
6. `DrmLeaseManagerV1` listens for `gpuAdded` and advertises a new lease global.
7. Xwayland binds newly advertised `wp_drm_lease_device_v1` globals.

Verified host constraints:

- Card numbers can change after rebind. Current names are not stable identifiers.
- `nvidia-drm.modeset` is enabled. NVIDIA Xwayland acceleration requires KMS.
- Blackwell GSP firmware for GB206 is present. Re-init after VFIO is still unknown.

Not verified:

- Actual VFIO-to-NVIDIA rebind.
- KWin adding this GPU after session start.
- Xwayland surviving that lease-global add.
- PRIME and external displays after that add.

KWin master now reinitializes compositing when a render device is added. Installed KWin 6.8.3 does not have that `renderDeviceAdded` connection. On 6.8.3, new outputs still composite with the existing Intel primary device.

### 5. Can KWin 6.8.3 DRM hotplug and device-removal handling support this architecture?

**Yes in source, with conditions. Not proven by a live transfer.**

Verified in KWin 6.8.3:

- DRM primary-node `add` adds a GPU without restarting KWin.
- DRM primary-node `remove` marks the GPU removed, removes outputs, and emits `gpuRemoved`.
- Secondary GPU removal does not quit KWin.
- If the primary render device is removed, KWin stops compositing and starts again on another remaining device. The installed library contains `Primary GPU %s was removed` and `Switched primary GPU to %s`.
- `GpuManager` separately opens and closes render nodes on udev `add`/`remove`.
- Since Plasma 6.7, KWin keeps GPUs that have no connected outputs. NVIDIA will stay open until a real removal signal.
- `KWIN_RENDER_NODES` restricts render nodes KWin opens. The MR notes that Vulkan may still open other render nodes internally.

Conditions:

- Intel must remain the primary render device during NVIDIA removal. On this laptop that is true while the internal panel stays on Intel.
- Both the KMS node and the render node must disappear, or KWin must close both.
- NVIDIA Vulkan/EGL inside KWin may keep extra fds. That risk is recorded in KDE bug 521814 and was not retested.
- Fake udev `remove` is unofficial. The architecture should rely on real device removal after clients have closed, or on a proven supported drop path. Neither was tested.

Xwayland condition:

- If NVIDIA removal does not remove Xwayland’s Intel main device, KWin 6.8.3 will not stop Xwayland.
- Xwayland must still close the NVIDIA lease fd when KWin withdraws that global. Upstream Xwayland does this. Current 24.1.15 was not tested through a live GPU remove.

### 6. Can SDDM be configured so its greeter does not initialize NVIDIA unnecessarily?

**Yes. The current X11 greeter does initialize NVIDIA and then leaves Xorg running.**

Verified:

- SDDM 0.21 default is `DisplayServer=x11`.
- After Wayland login, `/usr/lib/Xorg ... vt2 ... -noreset` remains PID 780.
- `/var/log/Xorg.0.log` shows Intel as the primary screen and `NVIDIA(G0)` as a GPU screen.
- `nvidia-smi` still lists that Xorg as a graphics client.
- Weston is not installed. `layer-shell-qt` 6.8.3 is installed.
- SDDM documents Wayland greeter support as experimental.

Required greeter change:

- Use a Wayland greeter with KWin.
- Ensure NVIDIA is already on `vfio-pci` before the greeter starts, or the greeter KWin will open NVIDIA too.

`AutoAddGPU false` can stop an X11 greeter from adding NVIDIA. It does not stop leftover Xorg after login. That is insufficient.

### 7. What exact boot-time configuration is needed, and what are the limitations?

Needed, and not applied:

1. One reboot after installation.
2. Early `vfio-pci` claim of `10de:2d59` and `10de:22eb`.
3. `softdep` so `vfio-pci` loads before `nvidia`, `nvidia_drm`, `nvidia_modeset`, and `snd_hda_intel`.
4. VFIO modules in initramfs.
5. Keep `nvidia-drm.modeset=1`.
6. Do not blacklist `nvidia`.
7. Leave `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset.
8. Switch SDDM to a KWin Wayland greeter.
9. Start `dynamicgpu-isolate.service` before the display manager.
10. Keep `dynamicgpu.service` running to grant the GPU to Linux after login and to refuse unsafe transfers.

Limitations:

- After the reboot, Linux does not own NVIDIA until the daemon rebinds it.
- First Linux grant depends on untested hot-add.
- Later VFIO grant depends on untested hot-remove while KWin and Xwayland stay alive.
- NVIDIA applications must exit voluntarily before transfer.
- NVIDIA HDMI audio and WirePlumber remain a separate blocker.
- External-display hot-add, MUX routing, and GSP re-init remain unverified.
- SDDM Wayland greeter is experimental.

## Proposed startup configuration

See `docs/history/BOOT_TIME_GPU_ARCHITECTURE.md` for the proposed unit list and file contents. No host configuration was written.

Default policy after login:

1. Boot with NVIDIA isolated on `vfio-pci`.
2. Start SDDM and Plasma on Intel.
3. Daemon rebinds NVIDIA to the host driver.
4. KWin hot-adds NVIDIA.
5. Linux owns the GPU until the user requests a VM transfer.

That default keeps Linux ownership available without assigning the GPU permanently to Windows.

## Required systemd services

| Service | Needed | Present now |
| --- | --- | --- |
| `dynamicgpu-isolate.service` | Yes, before SDDM | No |
| `dynamicgpu.service` | Yes, boot-long daemon | No |
| `sddm.service` | Yes, already enabled | Yes |
| `plasmalogin.service` | Optional alternative greeter | Installed, disabled |

The daemon is a system service because bind, unbind, and isolation require privileges. It must not restart `sddm`, KWin, or the user session.

## KWin and Xwayland configuration

| Setting | Proposed value | Reason |
| --- | --- | --- |
| `KWIN_DRM_DEVICES` | unset | Allows NVIDIA hot-add after handback |
| `KWIN_RENDER_NODES` | unset | Allows KWin to open the NVIDIA render node when the GPU returns |
| Session-wide PRIME offload | unset | Keeps ordinary apps on Intel; PRIME remains per application |
| Xwayland | leave enabled, started by KWin | Required for X11 apps; must survive NVIDIA add/remove |
| KWin restart wrappers | none | Forbidden by the no-restart requirement |

## PRIME compatibility analysis

| State | Host NVIDIA driver | PRIME possible |
| --- | --- | --- |
| Current session | bound | Yes, verified for Xwayland GLX |
| After boot isolation, before daemon handback | unbound | No |
| After daemon handback and DRM hot-add | bound | Expected yes, untested |
| After VFIO transfer | unbound | No |

Intel compositing and PRIME are compatible. Permanent Intel rendering for every application is not required and is not proposed.

## External display implications

| Situation | Linux display result |
| --- | --- |
| Linux owns GPU, NVIDIA output connected, KWin hot-added GPU | Should become usable. Untested. |
| Linux owns GPU, KWin pinned Intel-only | NVIDIA outputs cannot be driven without restarting KWin. |
| GPU transferred to VFIO while NVIDIA output connected | That output leaves the Linux desktop. Internal panel must stay on Intel. |
| GPU on VFIO at greeter start | Greeter and login use Intel only. NVIDIA outputs appear only after handback. |

Compositing NVIDIA outputs on Intel is functionally acceptable and copies through system memory. If a future MUX mode attaches the internal panel to NVIDIA, this architecture must be revisited.

## Verified facts

- Host IOMMU groups exist. Cmdline has no VFIO parameters.
- `0000:02:00.0` is on `nvidia`. `0000:02:00.1` is on `snd_hda_intel`.
- `vfio-pci` module exists and is not loaded.
- Initramfs contains `i915` and NVIDIA firmware, and does not contain `nvidia.ko` or `vfio-pci`.
- Current KWin is Intel-composited and still an NVIDIA C+G client.
- Current Xwayland holds NVIDIA `card0`.
- Current SDDM leftover Xorg is an NVIDIA G client.
- `nvidia-drm.modeset` default is enabled and currently `Y`.
- Render nodes and NVIDIA character devices are world-readable/writable.
- KWin 6.8.3 source implements GPU add, GPU remove, render-node add/remove, lease global add/remove, and Xwayland stop only for loss of Xwayland’s main device.
- No configuration was changed during this investigation. Drivers remained `nvidia` and `snd_hda_intel`.

## Hypotheses

- Early `vfio-pci` binding will keep SDDM, KWin, and Xwayland from opening NVIDIA at session start.
- After the daemon binds `nvidia`, KWin 6.8.3 will hot-add the GPU and its outputs without restarting.
- Xwayland will bind the new lease global and keep running.
- PRIME will work after handback without Xwayland holding NVIDIA `card0` at startup.
- NVIDIA removal while Intel remains primary will not stop Xwayland.
- Xwayland will close the NVIDIA lease fd on `global_remove`.
- Real driver unbind will emit the DRM remove events KWin needs, after clients have closed.
- A Wayland SDDM greeter will exit at login and leave no leftover NVIDIA client.

## What was not done

- No reboot
- No modprobe, initramfs, GRUB, SDDM, or KWin configuration writes
- No `vfio-pci` bind
- No driver unbind
- No udev remove injection
- No KWin or Xwayland restart
- No external display plug test
- No FLR or VFIO transfer

## Implementation gate

This architecture can preserve Linux GPU functionality **in design**. It is not yet proven on the live host.

Do not begin ownership automation until an approved test, after the installation reboot, demonstrates:

1. Greeter and Plasma start with Intel only.
2. Daemon handback makes KWin add NVIDIA while KWin and Xwayland stay running.
3. PRIME Render Offload works after that handback.
4. A connected NVIDIA output becomes usable.
5. A later VFIO transfer drops compositor NVIDIA handles without restarting KWin or Xwayland.
6. The internal panel remains usable throughout.
