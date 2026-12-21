# Phase 3 runtime NVIDIA release investigation 2

> **Historical document (status updated 2026-12-20).** Its conclusions about live switching are outdated: switching without a reboot, guest GPU use and guest GPU performance have since been verified on this machine. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:05 EST  
**Mode:** read-only  
**PCI unbind/bind:** none  
**PCI resets:** none  
**Driver load/unload:** none  
**Udev events triggered:** none  
**File descriptors closed:** none  
**Services stopped or restarted:** none  
**Bindings changed:** none  
**Desktop modified:** none  

This investigation asks whether the restored NVIDIA GPU can be released from the live KDE Wayland session safely. It inspects KWin 6.8.3, Xwayland 24.1.15, WirePlumber 0.5.19, PipeWire 1.6.11, NVIDIA open 620.70.06, Linux 7.3 DRM/ALSA interfaces, and the current session. Source-code support is recorded separately from verified runtime behavior. No release step was executed.

The previous Phase 3B report, `docs/history/reports/phase3/runtime-release-investigation.md`, already concluded **NO-GO**. This follow-up answers the seven narrower questions about supported drop interfaces, simulated udev removal, lease withdrawal, Xwayland close, WirePlumber release, and the conditions required before unbind.

## Verdict

**NO-GO for a controlled release test.**

Intel still composites the internal panel. KWin 6.8.3 can drop a secondary GPU after a real DRM primary-node `remove` or a logind `PauseDevice`. That drop path is unverified on this host. KWin exposes no live method that removes NVIDIA while `card1` remains present. A simulated DRM udev `remove` would advertise removal while the kernel device, `/dev/dri/card1`, and logind master remain. WirePlumber already has the NVIDIA HDMI profile set to `off` and still holds `/dev/snd/controlC1`. Current `driver_override` values are the host driver names. NVIDIA 620.70.06 and `snd_hda_intel` both wait for remaining users during removal. A controlled release test must wait until the holders have a verified, supported drop path and every observable pre-unbind condition is true.

## Scope

Investigated:

1. Whether KWin 6.8.3 can safely remove a secondary GPU through an existing supported interface, without physically removing the PCI device or restarting KWin
2. Whether a DRM udev `remove` event can be safely simulated
3. The exact event that causes KWin to withdraw its DRM lease global
4. Whether Xwayland 24.1.15 then closes its NVIDIA lease fd and releases all NVIDIA DRM handles
5. How WirePlumber can be asked to release NVIDIA HDMI audio without restarting the audio service
6. Whether the NVIDIA and audio drivers can then be unbound and rebound to `vfio-pci` safely
7. Every remaining blocker and the exact observable conditions required before unbinding

Not performed:

- `udevadm trigger`
- sysfs `uevent` writes
- PCI `remove` or reset
- PCI unbind or bind
- `driver_override` writes
- fd close
- WirePlumber profile, reservation, or config changes
- service stop, reload, or restart
- compositor restart, logout, or reboot

Read-only probes that exited on their own were used: `wayland-info`, `qdbus6`, `wpctl`, `pw-cli`, `nvidia-smi`, `udevadm info`, and privileged `/proc/*/fd` inspection. Bindings and holders remained unchanged at the end of the investigation.

## Host snapshot

Snapshot taken 2026-12-16 19:01–19:05 EST. Final confirmation at 19:04:57 EST: KWin PID 855, Xwayland PID 998, WirePlumber PID 952, GPU on `nvidia`, audio on `snd_hda_intel`, `card1` still held, `controlC1` still held.

| Item | Observed value |
| --- | --- |
| Kernel | `7.3.4-arch1-2` |
| Session | Plasma Wayland, logind session 2, seat0, active |
| KWin | 6.8.3, PID 855, DRM backend, Intel renderer |
| Xwayland | 24.1.15, PID 998 on `:1` |
| Leftover SDDM Xorg | PID 730, VT2, Intel `card0` only |
| WirePlumber / PipeWire | 0.5.19 PID 952 / 1.6.11 PID 951 |
| Intel | `0000:00:02.0` `i915`, `card0` / `renderD128`, `card0-eDP-1` connected and enabled |
| GPU | `0000:02:00.0` `nvidia`, override `nvidia`, `D0` |
| Audio | `0000:02:00.1` `snd_hda_intel`, override `snd_hda_intel`, `D3hot` / runtime suspended |
| NVIDIA DRM | `card1` / `renderD129` |
| NVIDIA connectors | `card1-DP-3`, `card1-HDMI-A-1`, `card1-eDP-2`, all disconnected |
| IOMMU group | 12, both NVIDIA functions |
| GSP / driver | 620.70.06 |
| `nvidia-smi` | RTX 5060 Laptop, P8, no compute processes |
| KWin atomic modesetting | GPU 0 and GPU 1 both true |
| Wayland lease globals | `card0` name 65 and `card1` name 73 |
| `KWIN_DRM_DEVICES` / `KWIN_RENDER_NODES` | unset |
| NVIDIA fbdev | absent; only Intel `/dev/fb0` |
| `nvidia_drm` | `modeset=Y`, `fbdev=Y`, refcnt 3 |
| VFIO dynamic IDs | still present from this boot’s isolation load |
| VFIO nodes for group 12 | absent while both functions are host-owned |

## Current holders

Verified with privileged fd inspection, `fuser`, and DRM debugfs.

| Resource | Holders |
| --- | --- |
| `/dev/dri/card1` | systemd PID 1, systemd-logind PID 666, `kwin_wayland` PID 855 fds 228 and 261, Xwayland PID 998 fd 20 |
| NVIDIA DRM debugfs clients | logind client 62 master; KWin clients 63 and 65 |
| `/dev/dri/renderD129` | no userspace holder |
| `/dev/nvidia0`, `/dev/nvidiactl`, `/dev/nvidia-modeset`, `/dev/nvidia-uvm` | no current holder |
| `/dev/snd/controlC1` | WirePlumber PID 952 fd 56 only |
| leftover Xorg DRM | Intel `card0` only |

KWin maps NVIDIA EGL libraries and Intel Vulkan (`libvulkan_intel.so`). It does not map the NVIDIA Vulkan ICD. Xwayland holds `card1` and is not listed as an NVIDIA DRM debugfs client. That matches KWin opening a separate non-master fd and passing it to Xwayland on lease-device bind.

PipeWire NVIDIA device id 76, serial 101, name `alsa_card.pci-0000_02_00.1`, currently has Active Profile `off`. HDMI profiles are unavailable because no NVIDIA connector is connected. WirePlumber owns `org.freedesktop.ReserveDevice1.Audio1`.

## Answers

### 1. Can KWin 6.8.3 safely remove a secondary GPU through an existing supported interface, without physically removing the PCI device or restarting KWin?

**No.**

KWin 6.8.3 source contains a live secondary-GPU drop path. That path is the compositor’s reaction to device-removal signaling. It is not an operator-facing interface that removes NVIDIA while the DRM device remains present.

Verified live:

- KWin support information still reports atomic modesetting on GPU 0 and GPU 1.
- KWin still holds two `card1` fds.
- `qdbus6 org.kde.KWin` lists compositor, output, and session objects. None of those objects exposes a GPU-drop method.
- `/KWin` methods include output and window queries. They do not include GPU removal.
- `/Compositor` exposes `reinitialize()`. That restarts compositing. It is not a secondary-GPU drop.
- logind session 2 exposes `TakeDevice`, `ReleaseDevice`, and `PauseDeviceComplete`. `PauseDevice` is a signal that logind sends to the session controller. An administrator cannot call `PauseDevice` to ask KWin to drop `card1`.
- `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` are unset and are startup-time controls. They cannot reconfigure the already-running compositor.

Supported drop inputs in KWin 6.8.3 source:

1. DRM primary-node udev `remove`. `DrmBackend::handleUdevEvent()` ignores non-primary nodes, removes the logind auth handle, finds the GPU by `dev_t`, calls `setRemoved()`, and calls `updateOutputs()`.
2. logind `PauseDevice` for a taken DRM device. `LogindSession::handlePauseDevice()` emits `devicePaused` for `pause`, `force`, and `gone`. `DrmBackend` then calls `setRemoved()` and `updateOutputs()`.

`DrmGpu::setRemoved()` only sets a flag. `updateOutputs()` then removes that GPU’s outputs, erases the GPU, and emits `gpuRemoved`. `DrmGpu` destruction removes outputs, CRTCs, connectors, and planes. `DrmDevice` owns a `FileDescriptor`; destroying it closes KWin’s KMS fd. The current two `card1` fds match KWin’s design: logind `TakeDevice` auth fd, plus a separately opened `DrmDevice` fd from `DrmDevice::openWithAuthentication()`.

`GpuManager` treats a primary-node `remove` as a compatibility-map update only. Render-device removal happens on a render-node udev `remove`. On this session KWin currently has no NVIDIA `RenderDevice`, so the KMS `card1` handles are the live KWin holders.

`Compositor` switches primary GPU only when the removed render device is the current primary. NVIDIA is secondary. Intel remains the compositor GPU after a successful NVIDIA drop.

There is no supported KWin, Plasma, or logind method that drops GPU 1 while `0000:02:00.0` stays bound and `card1` stays registered. Restarting KWin would drop the GPU and is outside the required live-session constraint.

### 2. Can a DRM udev `remove` event be safely simulated, or would that misrepresent actual device removal?

**A simulated DRM udev `remove` would misrepresent actual device removal. It is not a safe release method.**

Kernel ABI for `/sys/.../uevent` states that writing `remove` generates a synthetic uevent. `udevadm trigger --action=remove` requests that synthetic event from the kernel. systemd 258 `udevadm-trigger.c` writes the action to the device `uevent` file. The kernel device object is not unregistered. `/dev/dri/card1`, `/sys/class/drm/card1`, and the NVIDIA DRM driver remain.

A real NVIDIA DRM removal is different. `nv_pci_remove()` calls `nvidia_modeset_remove()`, which reaches `nvkms_remove()` and `nv_drm_remove()`. `nv_drm_remove()` calls `drm_dev_unplug()`, which unregisters the DRM minors. That real unregister is what removes the device nodes and emits the kernel `remove` uevent. Existing fds stay open until userspace closes them; further DRM ioctls fail after unplug.

A simulated `remove` therefore tells listeners that `card1` is gone while all of the following remain true:

- `/dev/dri/card1` still exists
- KWin’s already-open fds still refer to a live device
- systemd-logind still holds DRM master as client 62
- logind has no reason to send `PauseDevice("gone")`, because `gone` is sent from `session_device_free()` when a taken device is released after unplug
- leftover Xorg, udev rules, and any other DRM listener receive a false removal
- a later real unbind would emit a second `remove` for a device that userspace was already told had disappeared

KWin 6.8.3 would see a primary-node udev `remove` and could mark GPU 1 removed even though `card1` still exists. That is a userspace lie, not a supported drop. After such a drop, KWin would re-add the GPU only on a later udev `add`. A synthetic `remove` does not produce that `add`.

KDE bug 521814 records the same class of experiment. A KWin developer suggested sending a DRM `remove` udev event. The reporter’s `udevadm trigger --action=remove` on the KMS node, then on both the KMS node and the render node, did not produce a clean release. The developer later said a render-node event was also required and that the trigger worked on the developer’s machine. Those mixed reports were not retested here, by constraint. They also used `nvidia_drm.modeset=0` or other host layouts that differ from this restored session, where `nvidia_drm.modeset=Y` and KWin currently owns GPU 1 as a KMS device.

Simulated udev `remove` is therefore unsafe for three independent reasons: it lies about kernel device state, it does not produce the logind `gone` path that real unplug produces, and it has not been shown to release this KWin process.

### 3. What exact event causes KWin to withdraw its DRM lease global?

**KWin withdraws a DRM lease global when `DrmBackend` emits `gpuRemoved` for that GPU.**

Exact sequence in KWin 6.8.3:

1. `WaylandServer` constructs `DrmLeaseManagerV1` for the DRM backend.
2. `DrmLeaseManagerV1` connects `DrmBackend::gpuRemoved` to `DrmLeaseManagerV1::removeGpu()`.
3. `removeGpu()` takes the matching `DrmLeaseDeviceV1Interface` and calls `device->remove()`.
4. `DrmLeaseDeviceV1Interface::remove()` denies outstanding leases, withdraws connectors, invalidates lease requests, sends `done`, and calls `globalRemove()`.

`gpuRemoved` is emitted only from `DrmBackend::updateOutputs()`, after a GPU has `isRemoved() == true` and has been erased from `m_gpus`.

The two events that set that removed flag are:

- DRM primary-node udev action `remove` for that GPU’s `dev_t`
- logind `devicePaused` for that GPU’s `dev_t`, which `LogindSession` emits for every `PauseDevice` type, including `gone`

Lease-client actions do not withdraw the global. Xwayland calling `wp_drm_lease_device_v1.release` only releases that client’s resource. Connector disconnect does not withdraw the device global. `Compositor.reinitialize()` is unrelated.

Current live confirmation: `wayland-info` still shows two `wp_drm_lease_device_v1` globals, one for `/dev/dri/card0` and one for `/dev/dri/card1`. The NVIDIA lease global remains because GPU 1 has not been marked removed.

On a real NVIDIA unbind, `drm_dev_unplug()` unregisters both `card1` and `renderD129`. KWin’s lease withdrawal depends on the primary-node `remove` or the matching logind pause. The render-node `remove` is what `GpuManager` uses to drop a `RenderDevice`. Both events are expected from a real unplug. Only the primary-node path withdraws the lease global.

### 4. Does Xwayland 24.1.15 then close its NVIDIA lease FD and release all NVIDIA DRM handles?

**Source says Xwayland closes the NVIDIA lease fd after KWin removes that lease global. Runtime behavior is unverified. Xwayland currently still holds `/dev/dri/card1`.**

Xwayland 24.1.15 source, matching the installed binary:

1. `global_remove()` matches the removed lease-device registry name and calls `wp_drm_lease_device_v1_release()`.
2. KWin’s `wp_drm_lease_device_v1_release()` handler sends `released`.
3. `drm_lease_device_handle_released()` calls `xwl_screen_destroy_drm_lease_device()`.
4. That function destroys the Wayland object and, if `drm_read_only_fd >= 0`, calls `close(drm_read_only_fd)`.

Xwayland has no independent “drop `card1`” control. The close depends on KWin first emitting `gpuRemoved` and withdrawing the NVIDIA lease global.

Current NVIDIA DRM handles in Xwayland PID 998:

- fd 20 `/dev/dri/card1`, opened at 18:53, the same second as NVIDIA DRM hot-add
- no `renderD129`
- no `/dev/nvidia*`

Xwayland glamor uses Intel `renderD128`. NVIDIA connectors are disconnected, so no active RandR lease fd is expected. If the source path runs, closing fd 20 releases every NVIDIA DRM handle Xwayland currently holds.

That close was not observed. Until it is observed, Xwayland’s `card1` fd remains a live holder. If NVIDIA DRM were unplugged while Xwayland still held fd 20, Xwayland would be left with an unplugged fd. The required order is: KWin withdraws the lease global, Xwayland closes fd 20, then no Xwayland NVIDIA DRM handle remains.

### 5. How can WirePlumber be asked to release the NVIDIA HDMI audio device without restarting the audio service?

**No current supported live request makes WirePlumber close `/dev/snd/controlC1` while the NVIDIA sound card remains present and the audio service keeps running.**

Verified now:

- NVIDIA HDMI Active Profile is already `0 Off`.
- HDMI profiles 1–12 are `unavailable`.
- WirePlumber still holds `controlC1`.
- PipeWire device 76 still exists as `alsa_card.pci-0000_02_00.1`.
- `wpctl` commands are `status`, `inspect`, volume, mute, `get-profile`, `set-profile`, route, default, settings, log level, and `reset`. There is no disable-device or release-card command.
- `wpctl reset` removes WirePlumber state and config files. That is not a targeted HDMI release, and it was not run.

`wpctl set-profile 76 0` is already the live state. Profile `off` stops HDMI nodes. ACP still keeps the card object and its mixer handles so jack and ELD state can be watched. `acp_card_new()` opens mixer state for the card. `acp_card_destroy()` frees `impl->ucm.mixers`, and `pa_alsa_mixer_free()` calls `snd_mixer_close()`. Profile selection therefore does not destroy the card and does not close `controlC1`.

`device.disabled` in `/usr/share/wireplumber/scripts/monitors/alsa.lua` skips device creation when the ALSA monitor prepares a device. It is a config rule applied at monitor time. No user or system WirePlumber config currently sets it for this card. Applying it would require a config change and a monitor reload. That modifies the desktop and was not done.

The live release path in PipeWire 1.6.11 is sound-card disappearance:

1. `snd_card_disconnect()` calls `device_del()` on the ALSA card device.
2. The kernel emits sound udev `remove` for `/sys/.../sound/card1`, which currently has `SOUND_INITIALIZED=1`.
3. PipeWire `alsa-udev.c` accepts only devices whose `DEVPATH` ends in `/cardN`. A `controlC1` event is ignored. The card device event is the one that matters.
4. On udev action `remove`, `process_card()` emits `spa_device_emit_object_info(..., NULL)`.
5. WirePlumber `alsa.lua` `object-removed` destroys the managed device and the `Audio1` reservation.
6. SPA handle clear calls `acp_card_destroy()`, which frees mixers and closes the control handle.

That path is driven by real ALSA card removal. A simulated sound udev `remove` would have the same misrepresentation problem as a simulated DRM `remove`: PipeWire would destroy the device while `snd_hda_intel` and `controlC1` still exist.

The ReserveDevice1 protocol can ask WirePlumber to drop an ALSA card if a higher-priority client acquires `Audio1`. WirePlumber currently owns that reservation. A steal would change session audio ownership, is not a documented VFIO release interface, and was not tested. It is not a ready method for this investigation.

Stopping or restarting WirePlumber or PipeWire would close `controlC1` and is outside the required constraint.

Until the NVIDIA sound card is actually disconnected, or a separately approved live release method is shown to close `controlC1`, WirePlumber remains the sole `controlC1` holder.

### 6. Can the NVIDIA and audio drivers then be unbound and rebound to `vfio-pci` safely?

**Not from the current session state.**

The later bind path exists:

- both functions are in IOMMU group 12
- this boot logged `vfio_pci: add [10de:2d59]` and `vfio_pci: add [10de:22eb]`
- `vfio-pci` is loaded
- writing `driver_override=vfio-pci` before unbind is the prepared way to make `vfio-pci` the only driver allowed to bind
- current overrides are `nvidia` and `snd_hda_intel`, so VFIO bind would fail if those overrides were left in place
- writing `driver_override` does not unbind the current driver

Safe unbind is still blocked by holders and by driver wait behavior.

Audio, `0000:02:00.1`:

- `azx_remove()` calls `snd_card_free()`
- `snd_card_free()` disconnects the card, then waits on the card release completion until every open ALSA file is closed
- WirePlumber’s open `controlC1` keeps that wait alive
- audio should leave first, because HDMI audio power depends on the GPU remaining on the host driver

GPU, `0000:02:00.0`:

- `nv_pci_remove()` first calls `nvidia_modeset_remove()`, which unplugs DRM
- 620.70.06 then unlinks the GPU from `nv_linux_devices`
- if `usage_count != 0`, the driver logs `NVRM: Attempting to remove device ... with non-zero usage count!` and waits in 500 ms loops
- `nvkms_remove()` still requires NVKMS clients to be closed before device removal
- DRM opens do not themselves increment `usage_count`, but KWin is an NVKMS/DRM client until it drops GPU 1
- no process currently holds `/dev/nvidia*`, which is favorable and insufficient while `card1` remains open

If unbind started now, audio unbind would wait on `controlC1`, and GPU unbind would start while KWin, Xwayland, and logind still hold `card1`. A wait that never finishes leaves the unbind thread blocked. That is not a safe first live test.

After a verified holder drop, the prepared order remains:

1. write `driver_override=vfio-pci` on both functions
2. unbind audio only after `controlC1` has no holder
3. unbind GPU only after `card1` has no compositor or Xwayland holder
4. bind GPU to `vfio-pci`
5. bind audio to `vfio-pci`
6. confirm both functions are on `vfio-pci`, KWin and Xwayland PIDs are unchanged, and Intel `card0-eDP-1` is still connected

None of those steps was executed.

### 7. Remaining blockers and exact observable conditions required before unbinding

Remaining blockers:

1. KWin still holds NVIDIA `card1` and has no supported live drop API that works while the DRM device remains present.
2. Simulated DRM udev `remove` misrepresents device removal and is not a safe pre-unbind drop.
3. The real KWin drop on DRM primary-node `remove` or logind `PauseDevice("gone")` has not been observed on this restored session.
4. KWin still advertises the NVIDIA `wp_drm_lease_device_v1` global.
5. Xwayland still holds NVIDIA `card1` fd 20. Close-after-lease-remove is source-only.
6. WirePlumber still holds NVIDIA `controlC1`. Profile `off` does not release it.
7. No supported live WirePlumber request currently closes only `controlC1` without restarting audio or waiting for real sound-card removal.
8. `snd_hda_intel` unbind waits until every ALSA file for card 1 is closed.
9. NVIDIA 620.70.06 unbind unplugs DRM first, then waits if `usage_count` stays non-zero, and still requires NVKMS clients to be closed before removal.
10. Current `driver_override` values are host driver names.
11. Leftover Xorg PID 730 remains a latent AutoAddGPU client. It currently holds no NVIDIA DRM fd. After restoration it logged `Adding drm device (/dev/dri/card1)`.
12. Runtime drop of KWin, Xwayland, logind master, and WirePlumber during a real NVIDIA/HDA unbind has not been observed on this host.

Observable conditions required before any unbind:

**Session identity**

- `kwin_wayland` PID remains 855
- `Xwayland` PID remains 998
- WirePlumber PID remains 952
- leftover Xorg PID 730, if still running, holds no `/dev/dri/card1` and no `/dev/nvidia*`
- `card0-eDP-1` remains `connected` and `enabled`
- KWin support information still reports Intel as the OpenGL renderer

**GPU holders, all required**

- no process holds `/dev/dri/card1` except, at most, kernel/logind bookkeeping that disappears with `ReleaseDevice`
- `/sys/kernel/debug/dri/1/clients` lists no KWin client
- Xwayland has no fd pointing at `/dev/dri/card1`
- no process holds `/dev/dri/renderD129`
- no process holds `/dev/nvidia0`, `/dev/nvidiactl`, `/dev/nvidia-modeset`, or `/dev/nvidia-uvm`
- `nvidia-smi` lists no processes
- `wayland-info` shows only the Intel `wp_drm_lease_device_v1` for `/dev/dri/card0`
- KWin journal contains `Removing GPU` for the NVIDIA device, or an equivalent observed drop of GPU 1
- KWin no longer reports `Atomic Mode Setting on GPU 1`

**Audio holders, all required**

- no process holds `/dev/snd/controlC1`
- no process holds any `/dev/snd/pcmC1*`
- PipeWire device `alsa_card.pci-0000_02_00.1` is gone, or WirePlumber has otherwise been shown to have destroyed that card and closed `controlC1`
- `fuser /dev/snd/controlC1` reports no users

**Binding preparation, all required**

- `/sys/bus/pci/devices/0000:02:00.0/driver_override` is `vfio-pci`
- `/sys/bus/pci/devices/0000:02:00.1/driver_override` is `vfio-pci`
- audio unbind is attempted only after the audio-holder conditions are true
- GPU unbind is attempted only after the GPU-holder conditions are true
- both unbind writes return promptly
- neither unbind thread enters uninterruptible sleep
- after unbind, both functions bind to `vfio-pci`
- IOMMU group 12 then contains both functions on `vfio-pci`
- Intel `i915` binding is unchanged

Current session fails the GPU-holder, audio-holder, lease-global, and `driver_override` conditions. Unbind must not start from this state.

## What this investigation did not prove

- that a real NVIDIA DRM unplug makes this KWin process close both `card1` fds
- that logind sends `PauseDevice("gone")` for `card1` during that unplug, and in which order relative to the udev event
- that Xwayland closes fd 20 after the NVIDIA lease global disappears
- that WirePlumber closes `controlC1` after `snd_card_disconnect()`
- that NVIDIA 620.70.06 unbind completes while those userspace drops are in flight
- that leftover Xorg logs a matching `card1` removal and still opens no NVIDIA fd

Those observations require a later approved experiment. They were not collected here.

## Sources

Local:

- live `/proc/855/fd`, `/proc/998/fd`, `/proc/730/fd`, `/proc/952/fd`, `/proc/951/fd`
- `/sys/kernel/debug/dri/1/clients`
- `/sys/bus/pci/devices/0000:02:00.{0,1}` driver and `driver_override`
- `/usr/bin/Xwayland` 24.1.15
- `/usr/lib/libkwin.so.6.8.3`
- `/usr/share/wireplumber/scripts/monitors/alsa.lua`
- `/var/log/Xorg.0.log`
- `docs/history/reports/phase3/runtime-release-investigation.md`
- `docs/history/reports/phase3/runtime-restoration-investigation.md`

Upstream:

- KWin 6.8.3 `src/backends/drm/drm_backend.cpp`
- KWin 6.8.3 `src/backends/drm/drm_gpu.cpp`
- KWin 6.8.3 `src/core/drmdevice.cpp`
- KWin 6.8.3 `src/core/gpumanager.cpp`
- KWin 6.8.3 `src/core/session_logind.cpp`
- KWin 6.8.3 `src/wayland/drmlease_v1.cpp`
- KWin 6.8.3 `src/wayland_server.cpp`
- KWin 6.8.3 `src/compositor.cpp`
- Xwayland 24.1.15 `hw/xwayland/xwayland-drm-lease.c`
- Xwayland 24.1.15 `hw/xwayland/xwayland-screen.c`
- PipeWire 1.6.11 `spa/plugins/alsa/alsa-udev.c`
- PipeWire 1.6.11 `spa/plugins/alsa/acp/acp.c`
- PipeWire 1.6.11 `spa/plugins/alsa/acp/alsa-util.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia/nv-pci.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia-drm/nvidia-drm.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia-drm/nvidia-drm-drv.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia-modeset/nvidia-modeset-linux.c`
- Linux 7.3 `drivers/gpu/drm/drm_drv.c`
- Linux 7.3 `sound/hda/controllers/intel.c`
- Linux 7.3 `sound/core/init.c`
- kernel ABI `Documentation/ABI/testing/sysfs-uevent`
- systemd 258 `src/udev/udevadm-trigger.c`
- systemd 258 `src/login/logind-session-device.c`
- `org.freedesktop.login1` `PauseDevice` documentation
- KDE bug 521814

## Verdict for a controlled release test

**NO-GO.**

A controlled release test is not authorized from this session. KWin has no supported live interface that removes the secondary GPU while `card1` remains present. A simulated DRM udev `remove` would misrepresent actual device removal. Xwayland still holds the NVIDIA lease fd. WirePlumber still holds `controlC1` even with profile `off`. Host `driver_override` values would block VFIO bind. Both NVIDIA and HDA removal can wait for holders that have not been shown to drop.

No controlled-release step list is issued, because the verdict is **NO-GO**. A later test can be reconsidered only after a separately approved design that first produces the observable pre-unbind conditions in section 7, without restarting KWin or Xwayland, and without using simulated udev removal as a substitute for real device removal.
