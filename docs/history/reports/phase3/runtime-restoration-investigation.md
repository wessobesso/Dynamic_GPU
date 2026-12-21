# Phase 3 NVIDIA runtime restoration investigation

> **Historical document (status updated 2026-12-20).** Its conclusions about live switching are outdated: switching without a reboot, guest GPU use and guest GPU performance have since been verified on this machine. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** investigation and test preparation only  
**PCI unbind/bind:** none  
**PCI resets:** none  
**Driver load/unload:** none requested; `nvidia-smi` and GL probes caused brief refused `nvidia` load attempts  
**System configuration changes:** none  
**Desktop restarts:** none  
**VM started:** none  

This investigation asks how Linux can take the RTX 5060 and its audio function back from early VFIO isolation without restarting KDE, KWin, Xwayland, logging out, or rebooting.

The prepared procedure is in `docs/history/NVIDIA_RUNTIME_RESTORATION.md`.

## Verdict

**GO for the first manual restoration test**, after separate explicit approval.

The current session is the intended starting point: Intel owns the desktop, both NVIDIA functions are idle on `vfio-pci`, and KWin/Xwayland hold no NVIDIA DRM handles. The restore sequence is known. Several required outcomes are still unproven at runtime: VFIO unbind without reclaim, first GSP init after isolation, KWin DRM hot-add, Xwayland lease-global add, PRIME after late bind, leftover SDDM Xorg behavior, and NVIDIA display activation.

The test must use `driver_override` before unbind, must not issue an extra PCI reset, and must leave the Intel desktop running if GSP or hot-add fails.

## Scope

Investigated:

1. Safe unbind of both PCI functions from VFIO
2. Bind of the GPU to `nvidia`
3. Restore of the NVIDIA audio function
4. NVIDIA DRM device creation
5. KWin 6.8.3 DRM hot-add
6. PRIME Render Offload availability
7. NVIDIA-connected external displays without restarting KDE
8. Blackwell GSP initialization and reset requirements
9. Whether the current KWin/Xwayland session can retain NVIDIA access after the GPU is returned

Not performed:

- unbind or bind of either PCI device
- sysfs PCI reset
- explicit `modprobe` / `modprobe -r` of GPU drivers
- SDDM, KWin, Xwayland, or session restart
- configuration edits
- VM start

Read-only probes that exited on their own were used: `nvidia-smi`, `eglinfo`, `glxinfo`, `vulkaninfo`, `wayland-info`, `kscreen-doctor`, and `qdbus6` KWin support information. `nvidia-smi` caused the already-isolated GPU to refuse NVIDIA probe again. The NVIDIA modules unloaded afterwards. Bindings did not change.

## Host snapshot

| Item | Observed value |
| --- | --- |
| Boot | 2026-12-16 18:45, kernel `7.3.4-arch1-2` |
| Command line | `root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` |
| Session | Wayland Plasma on tty1 |
| KWin | 6.8.3, PID 855, DRM backend, Intel renderer |
| Xwayland | 24.1.15, PID 998, `DISPLAY=:1` |
| SDDM leftover | Xorg PID 730, VT2, Intel modesetting only |
| Intel | `0000:00:02.0` `i915`, DRM `card0` / `renderD128` |
| Internal panel | `card0-eDP-1` connected and enabled, 2560x1600@240 |
| GPU | `0000:02:00.0` `10de:2d59` `vfio-pci`, idle `D3cold` |
| Audio | `0000:02:00.1` `10de:22eb` `vfio-pci`, idle `D3cold` |
| IOMMU group 12 | `0000:02:00.0` and `0000:02:00.1` only |
| GPU reset methods | `flr bus` |
| Audio reset | no `reset` / `reset_method` node |
| VFIO nodes | `/dev/vfio/12`, `/dev/vfio/devices/vfio0`, `vfio1`; unused |
| NVIDIA modules | not loaded, except `nvidia_wmi_ec_backlight` |
| NVIDIA DRM | absent |
| `/dev/nvidia*` | absent |
| Audio cards | only Intel PCH `card0` |
| Vulkan | Intel ARL only |
| `driver_override` | `(null)` on both NVIDIA functions |

Isolation log, verified:

```text
systemd-modules-load: Inserted module 'vfio_pci'
vfio_pci: add [10de:2d59[ffffffff:ffffffff]]
vfio-pci 0000:02:00.0: Enabling HDA controller
vfio_pci: add [10de:22eb[ffffffff:ffffffff]]
NVRM: GPU 0000:02:00.0 is already bound to vfio-pci.
NVRM: No NVIDIA devices probed.
```

`/sys/module/vfio_pci/parameters/ids` is empty after boot. That does not mean the dynamic IDs are gone. The IDs were applied at module init and remain in the live `vfio-pci` driver table.

## Answers

### 1. How can both PCI functions be unbound from VFIO safely?

**They can be unbound only after reclaim is blocked. A bare unbind is not safe on this boot.**

Verified:

- Both functions are bound to `vfio-pci`.
- No process currently holds `/dev/vfio/12`, `vfio0`, or `vfio1`.
- `driver_override` is unset.
- Boot isolation added dynamic IDs `10de:2d59` and `10de:22eb`.
- Kernel sysfs ABI says `driver_override` overrides static and dynamic matching, and an empty override restores standard matching.

Source / ABI support:

- Unbind is `echo BDF > /sys/bus/pci/drivers/vfio-pci/unbind`.
- `remove_id` can drop a dynamic ID so autoprobe stops matching it.
- `driver_override=nvidia` or `snd_hda_intel` prevents `vfio-pci` from matching even if the dynamic IDs remain.

Not verified at runtime:

- that unbind succeeds
- that VFIO unbind emits or performs a function reset on this GPU
- that udev does not immediately reprobe

Safe prepared order:

1. Confirm no VFIO users.
2. Write `nvidia` to the GPU `driver_override`.
3. Write `snd_hda_intel` to the audio `driver_override`.
4. Unbind audio, then GPU.

Do not clear `driver_override` before the host bind. Do not use bare `drivers_probe` as the restore method.

Audio must leave VFIO first because its `D0` state depends on the GPU. That dependency is verified in this boot’s kernel log.

### 2. How can the NVIDIA GPU be bound to the NVIDIA driver?

**Load `nvidia`, then write the GPU BDF to `/sys/bus/pci/drivers/nvidia/bind` while `driver_override` is `nvidia`.**

Verified:

- `nvidia.ko`, `nvidia-modeset.ko`, `nvidia-drm.ko`, and `nvidia-uvm.ko` are installed.
- This boot, `nvidia` loaded, saw the GPU already on `vfio-pci`, and refused probe.
- After those refused probes, the NVIDIA modules were not left loaded.
- `modprobe nvidia` will honor `softdep nvidia pre: vfio-pci`. That is harmless because `vfio-pci` is already loaded and the override will block reclaim.

Source support:

- PCI `bind` sysfs asks the named driver to probe that BDF.
- `nvidia-utils` post-softdep loads `nvidia-uvm` and `nvidia-drm` after `nvidia`.
- `nvidia_drm.modeset` defaults to enabled.

Not verified:

- that `nvidia` bind succeeds after VFIO unbind
- that GSP boots
- that DRM nodes appear

The first test must wait for `/dev/dri/by-path/pci-0000:02:00.0-card` rather than assuming `card0`. Intel currently owns `card0`.

### 3. How can the NVIDIA audio function be restored?

**Bind `0000:02:00.1` to `snd_hda_intel` only after the GPU is on `nvidia`.**

Verified:

- Audio is on `vfio-pci`.
- `snd_hda_intel` is already loaded and bound to Intel HDA `0000:80:1f.3`.
- Current ALSA cards contain only Intel PCH audio.
- WirePlumber currently holds Intel `/dev/snd/controlC0`.
- Kernel: `D0 power state depends on 0000:02:00.0`.
- Audio has no reset sysfs node.

Expected, untested:

- after bind, a second ALSA card appears for NVIDIA HDMI/DP audio
- WirePlumber discovers it without a desktop restart

Do not kill WirePlumber. The first restore is adding a device, not removing one.

### 4. How is NVIDIA DRM device creation verified?

**By PCI by-path nodes, kernel `nvidia-drm` init, and `nvidia-modprobe` device nodes.**

Current verified absence:

```text
/dev/dri/by-path:
  pci-0000:00:02.0-card
  pci-0000:00:02.0-render
```

No NVIDIA DRM directory exists under `/sys/bus/pci/devices/0000:02:00.0/drm`.

Prepared verification after bind:

```text
ls -l /dev/dri/by-path/pci-0000:02:00.0-card
ls -l /dev/dri/by-path/pci-0000:02:00.0-render
ls -l /dev/nvidiactl /dev/nvidia0 /dev/nvidia-modeset
journalctl -b -k | grep -E 'nvidia-drm|Initialized nvidia-drm|NVRM'
```

`60-nvidia.rules` runs `nvidia-modprobe -c0 -u` when `nvidia_drm` is added. If `/dev/nvidia-uvm` is still missing, run `nvidia-modprobe` manually. That command is part of the later approved test, not this investigation.

`nvidia-smi` success is necessary but not sufficient. DRM nodes must exist for KWin hot-add and for NVIDIA Xwayland acceleration.

### 5. Does KWin 6.8.3 detect NVIDIA through DRM hot-add?

**Source and the installed library support hot-add. This isolated session has not exercised it.**

Verified source, KWin 6.8.3 `drm_backend.cpp`:

- `initialize()` opens every seat DRM GPU unless `KWIN_DRM_DEVICES` is set.
- udev monitor listens for DRM events.
- `handleUdevEvent()` on `add` of a primary node calls `addGpu()` and `updateOutputs()`.
- If `KWIN_DRM_DEVICES` is set, unmatched devices are ignored.

Verified source, KWin 6.8.3 `gpumanager.cpp`:

- render-node `add` opens the new render device unless `KWIN_RENDER_NODES` is set.

Verified on this host:

- `libkwin.so.6.8.3` contains `adding GPU %s`, `handleUdevEvent`, `KWIN_DRM_DEVICES`, and `KWIN_RENDER_NODES`.
- No `KWIN_DRM_DEVICES` or `KWIN_RENDER_NODES` override files were found.
- Current KWin support information reports `Atomic Mode Setting on GPU 0: true` and Intel rendering.
- Current `wayland-info` shows one `wp_drm_lease_device_v1`.

Not verified:

- a live NVIDIA DRM `add` after VFIO restore
- KWin logging `adding GPU`
- a second atomic-modesetting GPU in support information
- a second lease global

Leave both KWin environment variables unset. Setting them to Intel-only would prevent the hot-add this phase needs to observe.

### 6. Is PRIME Render Offload available?

**Not now. It was available on earlier host-owned boots. Availability after this restore is expected and untested.**

Verified now:

- `nvidia-smi` cannot communicate with the driver
- EGL, GLX, and Vulkan all report Intel
- no NVIDIA render node exists

Verified previously:

- while `nvidia` owned the GPU, Xwayland NVIDIA GLX offload worked

NVIDIA README:

- PRIME Render Offload uses `__NV_PRIME_RENDER_OFFLOAD=1`
- Xwayland acceleration requires DRM KMS
- this host has `egl-wayland` 1.1.24 and Xwayland 24.1.15

`prime-run` is not installed. The later test should use:

```text
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B
__NV_PRIME_RENDER_OFFLOAD=1 __VK_LAYER_NV_optimus=NVIDIA_only vulkaninfo --summary
```

Default GL must remain Intel. Session-wide offload is not part of the restore.

### 7. Can NVIDIA-connected external displays be activated without restarting KDE?

**KWin source supports output creation after GPU add. Activation is untested, and no NVIDIA display is connected now.**

Verified now:

- only Intel connectors exist: `card0-eDP-1`, `card0-DP-1`, `card0-DP-2`
- `kscreen-doctor -o` shows only `eDP-1`
- no NVIDIA DRM means no NVIDIA connector sysfs nodes

Verified on earlier host-owned boots:

- NVIDIA connectors existed and were disconnected
- the internal panel remained on Intel

Source support:

- KWin `addGpu()` connects output add/remove and updates outputs
- a connected NVIDIA connector should become a KWin output without restarting KWin

Not verified:

- connector nodes appear after restore
- a newly plugged NVIDIA display is scanned out by the running session
- KDE display settings can enable that output without logout

If no external monitor is connected during the first test, the test can prove connector creation only. Actual activation needs a connected display and a separate observation. Do not restart KDE to force it.

MUX / Advanced Optimus routing remains unknown. If the internal panel goes dark, stop and recover. Do not continue.

### 8. What GSP initialization and reset requirements apply?

**The first restore is a first GSP boot after VFIO isolation. An extra operator reset is not justified yet. GSP success is unverified.**

Verified this boot:

- VFIO claimed the GPU before any successful NVIDIA probe
- GSP did not start
- no guest used the GPU
- firmware files for 620.70.06 are present
- GPU advertises `flr` and `bus`
- audio has no reset method
- DynamicGPU has never executed FLR or bus reset on this machine

Verified earlier:

- host-owned boots initialized the open driver and reported GPU firmware 620.70.06

Source / published constraints:

- VFIO core enable/disable may reset a device when reset works
- this boot’s kernel log did not show an obvious `resetting` / `reset done` pair, so local VFIO reset behavior is still unverified
- Blackwell reports describe `unexpected WPR2 already up` after incomplete GSP shutdown
- some of those reports say FLR did not recover the device
- those reports are not measurements of this GB206M laptop GPU

First-test reset policy:

- do not write the GPU `reset` node
- do not request bus reset
- record whether VFIO unbind itself logs a reset
- if GSP fails, keep Intel running and collect NVRM logs
- do not loop resets
- a later recovery may consider one documented FLR only after idle preflight and separate approval
- if WPR2 stays latched, a power cycle may be required

Because this boot never started GSP, the first restore is the cleanest available GSP test. It is still not guaranteed.

### 9. Can the current KWin/Xwayland session retain NVIDIA access after the GPU is returned?

**It can retain access only if KWin hot-adds the GPU and Xwayland remains alive. That is supported by source and current Intel-only handle state, and it is not yet proven.**

Verified now:

- KWin started with Intel only
- Xwayland PID 998 holds Intel `card0` and `renderD128` only
- Xwayland does not hold any NVIDIA node, because none exists
- one DRM lease global is advertised, matching the Intel-only desktop
- KWin 6.8.3 stops Xwayland only if Xwayland’s linux-dmabuf main device is removed
- NVIDIA add is not that remove path

Expected, untested:

- KWin opens the new NVIDIA DRM card
- KWin advertises a second `wp_drm_lease_device_v1`
- Xwayland binds that global and keeps PID 998
- applications open `/dev/nvidia*` and the NVIDIA render node for PRIME
- default compositor rendering stays Intel

Separate verified risk:

- leftover SDDM Xorg PID 730 is still running
- this boot it added only Intel DRM
- Xorg log says it automatically adds and binds GPU devices
- if NVIDIA DRM appears, that leftover Xorg may become a new NVIDIA client

That leftover Xorg does not by itself prevent KWin/Xwayland from gaining NVIDIA access. It can recreate a later release blocker. The first test must record it and must not restart SDDM.

KWin and Xwayland environ are not readable as the current user. The absence of override files, plus KWin opening the only available DRM GPU, is the evidence that the session is not pinned away from a later NVIDIA add.

## Source-code support versus verified runtime behavior

| Question | Source / ABI / docs | Verified on this isolated boot |
| --- | --- | --- |
| VFIO unbind | sysfs unbind exists | not executed |
| VFIO reclaim after unbind | dynamic IDs remain; override blocks match | IDs were added at boot; reclaim not tested |
| NVIDIA bind | sysfs bind + `nvidia` probe | not executed; earlier refused probe while VFIO-bound is verified |
| Audio restore | `snd_hda_intel` bind; D0 depends on GPU | dependency verified; bind not executed |
| DRM creation | `nvidia-drm` modeset default on | nodes currently absent |
| KWin hot-add | 6.8.3 `handleUdevEvent()` adds GPU | session started Intel-only; hot-add not seen |
| Xwayland lease add | compositor can advertise new lease globals | one Intel lease global now; add not seen |
| PRIME after restore | NVIDIA offload env vars | PRIME impossible now; previously worked when host-owned |
| External displays | KWin updates outputs after GPU add | no NVIDIA connectors now |
| GSP first init after VFIO | firmware present; Blackwell WPR2 reports exist | GSP never started this boot |
| Extra PCI reset required | not established | no reset executed |
| Session retains NVIDIA | hot-add + PRIME do not require restart in source | untested |

## Prepared first-test commands

The exact restore and verification commands are in `docs/history/NVIDIA_RUNTIME_RESTORATION.md`. Summary:

```text
# override, then unbind audio, then GPU
# modprobe nvidia nvidia_modeset nvidia_drm nvidia_uvm snd_hda_intel
# bind GPU to nvidia, wait for DRM, nvidia-modprobe
# bind audio to snd_hda_intel
# verify drivers, DRM, nvidia-smi, GSP, KWin GPU count, lease globals,
# Xwayland fds, PRIME, connectors, leftover Xorg, Intel panel
```

Do not run those commands in this investigation phase.

## Risks and recovery

Main risks:

- VFIO reclaim if override is skipped
- audio bind before GPU bind
- GSP / WPR2 init failure
- implicit VFIO unbind reset
- KWin or Xwayland failing to absorb the new GPU
- leftover SDDM Xorg claiming NVIDIA
- internal panel disturbance

Recovery while the Intel desktop lives:

1. If host bind failed and devices are unbound, set `driver_override=vfio-pci` and bind both functions back to `vfio-pci`.
2. If NVIDIA bound but GSP failed, collect logs and stop. Do not reset in a loop.
3. If the session or internal panel is lost, reboot. Use `Arch Linux pre-VFIO fallback` only if the default boot is unusable.
4. If WPR2 remains latched, a power cycle may be required. That is untested here.

## GO / NO-GO

**GO for the first manual restoration test.**

Conditions:

1. Explicit approval for that test, including the bind/unbind operations this phase did not perform.
2. Preflight confirms Intel desktop, VFIO isolation, unused VFIO nodes, and no NVIDIA DRM.
3. `driver_override` is set before unbind.
4. No extra sysfs PCI reset.
5. GPU bind before audio bind.
6. Verification records both driver restore and the still-unproven KWin/Xwayland/PRIME/display results.
7. Failure leaves the Intel session running and uses the recovery paths above.

**NO-GO** to treat runtime restoration as already proven. Hot-add, PRIME, leftover Xorg behavior, and GSP init after VFIO isolation have not been observed on this host.
