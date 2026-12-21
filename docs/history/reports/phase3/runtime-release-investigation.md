# Phase 3B NVIDIA runtime GPU release investigation

> **Historical document (status updated 2026-12-20).** Its conclusions about live switching are outdated: switching without a reboot, guest GPU use and guest GPU performance have since been verified on this machine. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 18:59 EST  
**Mode:** read-only  
**PCI unbind/bind:** none  
**PCI resets:** none  
**Driver load/unload:** none  
**System configuration changes:** none  
**Desktop restarts:** none  
**Session mutation:** none  

This investigation asks whether the restored RTX 5060 and its HDMI audio function can move from the Linux host drivers back to VFIO without restarting KDE, KWin, or Xwayland, logging out, or rebooting.

The first VFIO-to-NVIDIA restoration already succeeded on this boot. The session is still alive. Source-code support is recorded separately from verified runtime behavior. No release step was executed.

## Verdict

**NO-GO for the first live release test.**

Intel still owns compositing and the internal panel. KWin 6.8.3 and Xwayland 24.1.15 both contain GPU-removal paths. Those paths have not been observed on this host. The current session still holds NVIDIA DRM resources, WirePlumber still holds NVIDIA HDMI `controlC1`, and both NVIDIA functions still have host `driver_override` names. NVIDIA 620.70.06 PCI removal and `snd_hda_intel` removal both wait for remaining users. A wait that never finishes leaves the unbind thread in uninterruptible sleep. That is not a safe first live test while those holders remain and the drop sequence is unverified.

A later gated experiment can be reconsidered only after a separately approved design that does not start with an unbind of a still-held GPU or audio function.

## Scope

Investigated:

1. KWin secondary GPU removal
2. Xwayland DRM fd and DRM-lease lifecycle
3. Whether KWin can release NVIDIA DRM handles dynamically
4. Whether Xwayland closes NVIDIA handles after KWin removes the lease device
5. Whether `driver_override` allows safe VFIO rebinding afterward
6. Whether NVIDIA audio can follow the GPU
7. Whether open DRM handles prevent PCI driver unbinding
8. Whether leftover SDDM Xorg is still a blocker
9. The two `EGL_NOT_INITIALIZED` errors during NVIDIA hot-add

Not performed:

- PCI unbind or bind
- sysfs PCI reset
- module unload
- fake udev `remove` injection
- logind device pause
- process stop or restart
- configuration edits
- VM start

Read-only probes that exited on their own were used: `nvidia-smi`, `wayland-info`, `qdbus6` KWin support information, `pactl`, and privileged `/proc/*/fd` inspection. Bindings did not change.

## Host snapshot after restoration

| Item | Observed value |
| --- | --- |
| Boot | 2026-12-16 18:45, kernel `7.3.4-arch1-2` |
| Session | Plasma Wayland, `kwin_wayland` PID 855, Xwayland PID 998 on `:1` |
| Leftover SDDM | rootful Xorg PID 730, VT2, Intel `card0` only |
| Intel | `0000:00:02.0` `i915`, DRM `card0` / `renderD128` |
| Internal panel | `card0-eDP-1` connected and enabled |
| GPU | `0000:02:00.0` `nvidia`, override `nvidia`, `D0` |
| Audio | `0000:02:00.1` `snd_hda_intel`, override `snd_hda_intel`, `D3hot` / runtime suspended |
| NVIDIA DRM | `card1` / `renderD129` |
| NVIDIA connectors | `card1-DP-3`, `card1-HDMI-A-1`, `card1-eDP-2`, all disconnected |
| GSP | firmware 620.70.06 |
| KWin | atomic modesetting on GPU 0 and GPU 1; renderer Mesa Intel ARL |
| Wayland lease globals | two `wp_drm_lease_device_v1` |
| `KWIN_DRM_DEVICES` / `KWIN_RENDER_NODES` / `KWIN_DISABLE_VULKAN` | unset in the running KWin environment |
| NVIDIA fbdev | absent; only Intel `/dev/fb0` exists |
| `nvidia_drm` | `modeset=Y`, `fbdev=Y` |
| VFIO nodes for group 12 | absent while both functions are host-owned |
| `vfio-pci` dynamic IDs | still present from this boot’s isolation load |

## Current holders

Verified with privileged fd inspection and DRM debugfs.

| Resource | Holders |
| --- | --- |
| `/dev/dri/card1` | `systemd` PID 1, `systemd-logind` PID 666, `kwin_wayland` PID 855 (two fds), Xwayland PID 998 (one fd) |
| NVIDIA DRM debugfs clients | logind client 62 master; KWin clients 63 and 65 |
| `/dev/dri/renderD129` | no userspace holder |
| `/dev/nvidia0`, `/dev/nvidiactl`, `/dev/nvidia-modeset`, `/dev/nvidia-uvm` | no current holder |
| `nvidia-smi` processes | none |
| `/dev/snd/controlC1` | WirePlumber PID 952 |
| leftover Xorg DRM | Intel `card0` only |

Xwayland holds `card1` but is not listed as an NVIDIA DRM debugfs client. That matches KWin opening a non-master lease fd and passing it to Xwayland: the DRM client remains attributed to the opener, while Xwayland keeps the received fd.

KWin currently maps NVIDIA EGL libraries and Intel Vulkan. It does not hold `renderD129` and is not an `nvidia-smi` client. Leftover Xorg maps NVIDIA EGL libraries and holds no NVIDIA DRM fd.

## Answers

### 1. KWin secondary GPU removal

**KWin 6.8.3 source can drop a secondary GPU without exiting. That path is unverified on this restored session. There is no supported runtime API that asks the current KWin process to drop NVIDIA while the DRM device is still present.**

Verified:

- Intel is the compositor GPU. NVIDIA is GPU 1. NVIDIA connectors are disconnected.
- KWin holds two `card1` fds. Debugfs shows KWin as authenticated NVIDIA DRM clients 63 and 65.
- `Compositor` switches primary GPU only when the removed render device is the current primary. NVIDIA is not primary.
- `DrmBackend` watches DRM primary-node udev events. On `remove` it calls `gpu->setRemoved()` and `updateOutputs()`. Removed GPUs are erased and `gpuRemoved` is emitted.
- `DrmBackend` also marks a GPU removed on logind `devicePaused`.
- `DrmGpu::setRemoved()` only sets a flag. The destructor then removes outputs, CRTCs, connectors, and planes, and closes the socket notifier.
- `DrmLeaseManagerV1::removeGpu()` withdraws connectors, denies leases, and calls `globalRemove()` on that lease device.
- Installed `libkwin.so.6.8.3` contains `Removing GPU`, `Removed render device %s: %s`, `Primary GPU %s was removed`, and `Switched primary GPU to %s`.
- KWin D-Bus exposes compositor status. It exposes no GPU-drop method.
- Since MR 9568, KWin does not auto-remove GPUs that have no outputs. NVIDIA therefore stays open until a removal signal.

Not verified:

- that a real NVIDIA DRM udev `remove` makes this KWin process close both `card1` fds and drop GPU 1
- that logind pause of `card1` happens early enough, and that KWin then releases the GPU
- that KWin’s NVIDIA EGL libraries are fully unused after the KMS GPU is dropped

KDE bug 521814 records that a KWin developer considers a DRM udev `remove` the intended release signal, and that a reporter’s `udevadm trigger --action=remove` did not fully release the GPU. Those reports were not retested here. Fake udev `remove` is unofficial and was not injected.

`KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` remain startup-time controls. They cannot reconfigure the already-running compositor.

### 2. Xwayland DRM fd and DRM-lease lifecycle

**Xwayland 24.1.15 receives a non-master DRM fd for each KWin lease device, stores it as `drm_read_only_fd`, and uses it for connector queries. The installed Xwayland currently holds `/dev/dri/card1` for that purpose.**

Verified:

- Xwayland PID 998 holds Intel `card0` / `renderD128` and NVIDIA `card1`.
- Xwayland glamor still uses Intel `renderD128`.
- KWin currently advertises two `wp_drm_lease_device_v1` globals.
- Xwayland 24.1.15 source binds each lease device, stores the compositor-sent fd, and queries connectors through that fd.
- Xwayland does not currently hold `renderD129` or any `/dev/nvidia*` node.
- NVIDIA connectors on this GPU are disconnected, so no active RandR lease is expected.

The NVIDIA `card1` fd appeared at 18:53, the same second as NVIDIA DRM hot-add. That matches lease-device bind after KWin added GPU 1.

### 3. Can KWin release NVIDIA DRM handles dynamically?

**Only in response to GPU-removal signaling. No supported control exists that makes the current KWin process drop NVIDIA and keep running while `card1` remains present.**

Source path, if a real DRM `remove` or logind pause arrives:

1. KWin marks the GPU removed.
2. KWin removes NVIDIA outputs.
3. KWin destroys `DrmGpu`, which closes KWin’s KMS fd and related objects.
4. `DrmLeaseManagerV1` removes the NVIDIA lease global.
5. Compositor continues on Intel, because NVIDIA is secondary.

This path was not executed. Until it is observed, KWin’s NVIDIA handles must be treated as live holders.

KWin also failed to create an NVIDIA `RenderDevice` during hot-add. That reduces current NVIDIA userspace render-node use. It does not release the KMS `card1` handles that KWin still holds.

### 4. Does Xwayland close NVIDIA handles after KWin removes the lease device?

**Source says yes. Runtime behavior is unverified.**

Xwayland 24.1.15 `global_remove()` matches a removed lease-device global and calls `wp_drm_lease_device_v1_release()`. After `released`, `xwl_screen_destroy_drm_lease_device()` closes `drm_read_only_fd` if it is valid.

That sequence depends on KWin first emitting `gpuRemoved` and withdrawing the NVIDIA lease global. Xwayland has no independent “drop `card1`” control.

If KWin withdrew the lease global and Xwayland closed `card1`, Xwayland could keep running on Intel. If NVIDIA DRM disappeared while Xwayland still held `card1`, Xwayland would be left with an unplugged fd. Community VFIO reports treat that state as unsafe. Those reports were not reproduced here.

There is no Xwayland D-Bus or command-line control that asks the running process to drop `card1` while KWin still advertises the NVIDIA lease device.

### 5. Does `driver_override` allow safe VFIO rebinding afterward?

**Yes, but only after the override is changed to `vfio-pci` before unbind. The current host overrides would block VFIO bind.**

Verified now:

- GPU `driver_override=nvidia`
- Audio `driver_override=snd_hda_intel`
- This boot logged `vfio_pci: add [10de:2d59]` and `vfio_pci: add [10de:22eb]`
- `/sys/module/vfio_pci/parameters/ids` is absent after boot; the dynamic IDs remain in the live driver table

Kernel PCI ABI:

- `driver_override` overrides static and dynamic ID matching.
- Only a driver whose name matches the override may bind.
- Writing `driver_override` does not unbind the current driver.
- An empty override restores standard matching.

Consequences for release:

- Leaving override `nvidia` after NVIDIA unbind prevents `vfio-pci` from binding the GPU.
- Leaving override `snd_hda_intel` after audio unbind prevents `vfio-pci` from binding the audio function.
- Clearing the override is unsafe on this boot, because `vfio-pci` still matches the dynamic IDs and can reclaim a device that was meant to stay unbound only briefly, but a bare clear also re-enables host driver matching.
- The safe prepared override for VFIO return is `vfio-pci` on both functions, written before unbind and left set.

`driver_override` makes VFIO rebinding possible. It does not make the current holders safe to unbind.

### 6. Can NVIDIA audio follow the GPU safely?

**Audio can follow the GPU only if `0000:02:00.1` is released first and WirePlumber drops `controlC1`. That drop is unverified. Audio currently depends on the GPU remaining powered.**

Verified:

- Audio is on `snd_hda_intel`, runtime suspended, `D3hot`.
- GPU is `D0`.
- Kernel log from restore: audio bind happened only after the GPU was on `nvidia`.
- WirePlumber holds `/dev/snd/controlC1`.
- PipeWire created `alsa_card.pci-0000_02_00.1`. No NVIDIA HDMI sink is currently active.
- Linux 7.3 `azx_remove()` calls `snd_card_free()`.
- `snd_card_free()` disconnects the card, then waits until every open ALSA file is closed.

If WirePlumber closes `controlC1` after the card disconnect udev event, audio unbind can finish. If WirePlumber keeps the fd, audio unbind waits. That wait is the same class of hang previously seen in VFIO setups that left PipeWire holding HDMI audio.

Stopping WirePlumber or PipeWire was not done and is outside this read-only investigation. No supported runtime control was found that makes WirePlumber drop only `controlC1` while leaving the rest of the session audio stack untouched.

Audio should leave before the GPU, because audio power depends on the GPU. Audio should return to VFIO after the GPU is on `vfio-pci`, for the same reason. That order is prepared, not tested.

### 7. Do open DRM handles prevent PCI driver unbinding?

**Open NVIDIA DRM handles do not increment NVIDIA `usage_count` by themselves. They still matter, because KWin is an NVKMS/DRM client and NVIDIA 620.70.06 removal waits if any usage remains. Open ALSA handles do prevent `snd_hda_intel` unbind from finishing.**

NVIDIA GPU, verified from 620.70.06 source:

- `nv_drm_open()` does not increment `nvl->usage_count`.
- `usage_count` is incremented by `/dev/nvidia*` open and by kernel `nvidia_dev_get()`.
- `nv_pci_remove()` calls `nvidia_modeset_remove()` first. That path reaches `nv_drm_remove()`, which calls `drm_dev_unplug()`.
- After modeset removal, PCI remove unlinks the GPU from `nv_linux_devices`.
- If `usage_count != 0`, the driver logs `NVRM: Attempting to remove device ... with non-zero usage count!` and waits in 500 ms loops until the count reaches zero.
- `nvidia_dev_put()` looks up the GPU with `find_gpu_id()`, which searches only the active `nv_linux_devices` list.
- `nvkms_remove()` still contains: “Until that is implemented, all NVKMS clients must be closed before a device is removed.”

Current favorable facts:

- No process holds `/dev/nvidia0`, `/dev/nvidiactl`, `/dev/nvidia-modeset`, or `/dev/nvidia-uvm`.
- `nvidia-smi` lists no processes.
- `renderD129` has no userspace holder.
- NVIDIA fbdev is not attached.

Current unsafe facts:

- KWin still holds NVIDIA DRM/NVKMS handles.
- Xwayland still holds the NVIDIA lease fd.
- logind still holds NVIDIA `card1` as DRM master.
- If unbind starts while usage remains, and a later close cannot find the unlinked GPU, the wait can continue indefinitely. That 620.70.06 lookup behavior is the same class of failure reported against earlier open modules.

Open DRM handles therefore do not automatically make `echo 0000:02:00.0 > /sys/bus/pci/drivers/nvidia/unbind` return `EBUSY`. They can still leave the unbind blocked, or leave KWin/Xwayland with unplugged fds, if those processes do not drop the GPU during removal.

Audio:

- WirePlumber’s open `controlC1` keeps the ALSA card referenced.
- `snd_card_free()` waits for that reference to disappear.
- Open HDMI audio handles therefore prevent audio unbind from completing until they are closed.

### 8. Does leftover SDDM Xorg still create a remaining blocker?

**Not as a current NVIDIA DRM holder. It remains a latent AutoAddGPU client.**

Verified:

- Leftover Xorg PID 730 still runs on VT2 with `-noreset`.
- After restoration it logged:
  - `config/udev: Adding drm device (/dev/dri/card1)`
  - `xfree86: Adding drm device (/dev/dri/card1)`
- It did not log an `NVIDIA(G0)` screen.
- It does not map `nvidia_drv.so`.
- It currently holds only Intel `card0` fds.
- It maps NVIDIA EGL libraries. Mapping alone is not treated as GPU ownership.
- Default `AutoAddGPU` remains enabled; no override was found.

On this restored session, leftover Xorg is no longer the Phase 2A blocker that kept an initialized NVIDIA GPU screen open. It did notice `card1`. A later DRM remove should produce the matching Xorg remove log. If Xorg later binds the NVIDIA driver or opens `card1`, it becomes a holder again.

Stopping leftover Xorg was not tested and is not required to explain the current holder set.

## EGL_NOT_INITIALIZED during hot-add

At 18:53:31, the same second NVIDIA DRM initialized, KWin logged:

```text
eglInitialize failed
Error during eglInitialize  "EGL_NOT_INITIALIZED"
eglInitialize failed
Error during eglInitialize  "EGL_NOT_INITIALIZED"
```

Those two pairs match KWin 6.8.3 `EglDisplay::create()`:

```text
if (eglInitialize(display, &major, &minor) == EGL_FALSE) {
    qCWarning(...) << "eglInitialize failed";
    ...
    qCWarning(...) << "Error during eglInitialize " << getEglErrorString(error);
}
```

`RenderDevice::open()` creates that EGL display from `EGL_PLATFORM_GBM_KHR`. Hot-add can call `RenderDevice::open()` twice for the new NVIDIA device:

1. `DrmGpu` construction calls `GpuManager::scanForRenderDevices()`, which opens `renderD129`.
2. `GpuManager`’s own udev monitor sees the `renderD129` add and calls `RenderDevice::open()` again.

Both attempts failed. Evidence after hot-add:

- KWin does not hold `renderD129`.
- KWin is not an `nvidia-smi` client.
- Compositor renderer remained Mesa Intel ARL.
- KWin still added GPU 1 as a KMS device, created NVIDIA connectors, and advertised a second lease global.

The most likely cause is a race with NVIDIA userspace node creation. At 18:53:31, `/dev/nvidiactl` and `/dev/nvidia0` were not yet present. Those nodes appeared only after the later `nvidia-modprobe -c0 -u`. NVIDIA GBM EGL initialization needs those device nodes. KWin does not retry `RenderDevice::open()` after the nodes appear, because `GpuManager` only reacts to later udev add/remove events.

This is a failed NVIDIA render-device init. It is not a GSP failure. GSP firmware 620.70.06 remained loaded, `nvidia-smi` succeeded, and PRIME offload later used the RTX 5060. The compositor stayed on Intel.

The failed render-device init is helpful for current holder counts and harmful for later NVIDIA multi-GPU copy inside KWin. It does not by itself release `card1`.

## What a safe release would require

A later live test would need all of the following to become true without restarting KWin or Xwayland:

1. No `/dev/nvidia*` holders.
2. Leftover Xorg still not holding NVIDIA DRM.
3. WirePlumber drops `controlC1` when audio is disconnected, or audio unbind is otherwise shown to complete.
4. `driver_override=vfio-pci` written on both NVIDIA functions before unbind.
5. Audio unbind completes.
6. GPU unbind completes, KWin drops GPU 1, and Xwayland closes `card1`.
7. Both functions bind to `vfio-pci`.
8. Intel `card0-eDP-1` stays connected, and KWin/Xwayland PIDs stay unchanged.
9. Any unbind that enters D-state is treated as a failed test, not as a reason to reset, reboot, or restart the desktop from this investigation.

None of steps 3 through 7 has been executed.

## Remaining blockers

1. KWin still holds NVIDIA `card1` and has no supported pre-unbind drop API.
2. Xwayland still holds NVIDIA `card1`; close-after-lease-remove is source-only.
3. WirePlumber still holds NVIDIA `controlC1`; `snd_hda_intel` unbind waits for that fd to close.
4. Current `driver_override` values are host driver names, so VFIO bind would fail unless they are changed first.
5. NVIDIA 620.70.06 unbind waits forever if `usage_count` stays non-zero, and 620.70.06 still unlinks the GPU before that wait.
6. `nvkms_remove()` still requires NVKMS clients to be closed before device removal.
7. Runtime KWin/Xwayland drop on a real NVIDIA DRM remove has not been observed on this host.

## Inspection gaps

- No unbind, fake udev remove, or logind pause was run, by constraint.
- NVIDIA `usage_count` is not exported in sysfs; holder state was inferred from `/dev/nvidia*` fds, debugfs DRM clients, and `nvidia-smi`.
- Whether WirePlumber closes `controlC1` during `snd_card_disconnect()` was not observed.
- Whether KWin processes DRM `remove` quickly enough for NVIDIA’s wait loop was not observed.
- Xwayland 24.1.15 lease teardown was taken from the matching 24.1.15 source tag. The installed binary was confirmed as 24.1.15.

## Sources

Local:

- live `/proc/855/fd`, `/proc/998/fd`, `/proc/730/fd`, `/proc/952/fd`
- `/sys/kernel/debug/dri/1/clients`
- `/sys/bus/pci/devices/0000:02:00.{0,1}/driver_override`
- `/var/log/Xorg.0.log`
- KWin journal around 18:53:31
- `/usr/lib/libkwin.so.6.8.3`
- `/usr/bin/Xwayland` 24.1.15
- `docs/history/reports/phase3/runtime-restoration-investigation.md`
- `docs/history/reports/phase2/runtime-release-investigation.md`

Upstream:

- KWin 6.8.3 `src/backends/drm/drm_backend.cpp`
- KWin 6.8.3 `src/backends/drm/drm_gpu.cpp`
- KWin 6.8.3 `src/core/gpumanager.cpp`
- KWin 6.8.3 `src/core/renderdevice.cpp`
- KWin 6.8.3 `src/opengl/egldisplay.cpp`
- KWin 6.8.3 `src/compositor.cpp`
- KWin 6.8.3 `src/wayland/drmlease_v1.cpp`
- Xwayland 24.1.15 `hw/xwayland/xwayland-drm-lease.c`
- Xwayland 24.1.15 `hw/xwayland/xwayland-screen.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia/nv-pci.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia/nv.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia-drm/nvidia-drm-drv.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia-modeset/nvidia-modeset-linux.c`
- Linux 7.3 `sound/hda/controllers/intel.c`
- Linux 7.3 `sound/core/init.c`
- kernel ABI `sysfs-bus-pci` `driver_override`
- KDE bug 521814

## Verdict for the first live release test

**NO-GO.**

The restored session is healthier than the Phase 2A boot-time NVIDIA session: leftover Xorg is not a current NVIDIA DRM holder, no process currently holds `/dev/nvidia*`, and Intel still owns the internal panel. That is not enough for a first live release. KWin and Xwayland still hold NVIDIA DRM, WirePlumber still holds HDMI audio, host `driver_override` values would block VFIO bind, and both NVIDIA and HDA removal can wait indefinitely for holders that have not been shown to drop. The first live release test should not start from this state.
