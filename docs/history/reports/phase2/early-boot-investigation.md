# Phase 2C early-boot ownership investigation

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** read-only  
**System changes:** none  
**Configuration files created:** none  
**Hardware mutations:** none  
**Resets executed:** none  

This investigation asks whether DynamicGPU can manage the NVIDIA GPU from early Linux boot, keep SDDM, KWin, and Xwayland on Intel, then restore full Linux NVIDIA functionality without restarting the desktop.

The design is in `docs/history/EARLY_BOOT_ARCHITECTURE.md`.

## GO / NO-GO

**NO-GO for implementing the early-boot ownership controller.**

The sequence is coherent with this host’s boot path and with KWin 6.8.3 source. It is not proven. NVIDIA hot-add, Xwayland behavior after a late NVIDIA bind, NVIDIA display hotplug, no-restart VFIO drop, and Blackwell GSP restore were not exercised.

**GO only for planning the first isolation-only boot experiment**, and only after the user explicitly approves host boot changes.

The current running session cannot adopt this architecture. NVIDIA DRM currently appears before SDDM, and KWin, Xwayland, leftover SDDM Xorg, and WirePlumber already hold NVIDIA resources.

## Safety requirement verdicts

| Requirement | Verdict | Basis |
| --- | --- | --- |
| No permanent VFIO assignment | **Feasible as design** | Boot `vfio-pci` is temporary host isolation. Default after desktop start is a Linux grant. Later Windows ownership lasts only for an explicit VM request. |
| No permanently Intel-only application rendering | **Feasible** | Compositor-on-Intel does not prevent per-application PRIME, Vulkan, or CUDA while the NVIDIA host driver is bound. |
| No desktop restarts during subsequent transfers | **Not proven** | KWin 6.8.3 source can add and remove a secondary GPU without quitting. Live transfer on this host was not tested. |
| No killing processes to force GPU release | **Feasible only with refusal** | Busy NVIDIA or audio clients must block the transfer. The daemon reports the clients and waits. |
| No blind reset retries | **Feasible as policy** | Existing recovery code already refuses a second reset. Phase 2C keeps that rule. No reset was run. |
| No automatic GPU handoff when resources are busy | **Feasible as policy** | Transfers require an explicit request and an idle GPU. |
| Preserve a recovery path if the daemon crashes or initialization fails | **Feasible as design, incomplete on this host today** | Intel is `boot_vga` and owns the internal panel. Rescue and emergency shells exist. The host currently has no fallback initramfs, so implementation must add one before changing the default image. |

## Investigation answers

### 1. Does this sequence work with Arch Linux systemd and initramfs?

**It can work if isolation is placed in the initramfs and verified by an early systemd service. An after-root service alone is too late. This was not boot-tested.**

Verified:

- Host uses mkinitcpio with the `systemd` hook.
- `HOOKS` includes `modconf` and `kms`.
- Current initramfs contains `i915`, `xe`, and `nouveau`. It does not contain `nvidia.ko` or `vfio-pci`.
- `vfio`, `vfio_pci`, and `vfio_iommu_type1` exist as modules and are not loaded.
- `CONFIG_VFIO_PCI=m`. VFIO is not built in.
- IOMMU is active through DMAR platform opt-in. The command line has no VFIO parameters.
- This boot timeline:
  - 15:04:05–15:04:06: `i915` initializes and takes `fb0`
  - 15:04:06: switch-root
  - 15:04:07: `nvidia` and `snd_hda_intel` bind `0000:02:00.0` and `0000:02:00.1`
  - 15:04:09.044: `nvidia-drm` initializes
  - 15:04:09.502: SDDM starts
- `nouveau` is blacklisted by `nvidia-utils` and did not load this boot.
- Arch VFIO documentation states that `vfio-pci` is a module, that initramfs loading is the stronger isolation guarantee, and that `vfio-pci.ids` on the kernel command line is read too late for NVIDIA modesetting.

Implication:

- Put `vfio_pci vfio_iommu_type1 vfio` in initramfs `MODULES`.
- Put `ids=10de:2d59,10de:22eb` in modprobe configuration so `modconf` embeds it.
- Keep `kms` for Intel early KMS, Plymouth, and the internal panel.
- Keep NVIDIA late-loaded. Do not add NVIDIA modules to initramfs for this design.
- Use `dynamicgpu-early.service` after root and before `display-manager.service` to verify and recover. Do not use that service as the first isolation mechanism.

Hypothesis:

- With VFIO modules and IDs present in the initramfs, both NVIDIA functions will be on `vfio-pci` before SDDM starts. Untested.

### 2. Can NVIDIA remain VFIO-bound during desktop startup without interfering with Intel?

**Expected yes on this hybrid laptop. Untested.**

Verified:

- Intel `0000:00:02.0` is `boot_vga=1` and sits alone in IOMMU group 0.
- NVIDIA sits in IOMMU group 12 with only its audio function.
- The internal panel is `card1-eDP-1`, connected and enabled.
- Current KWin composites on Intel / Mesa Intel(R) Graphics (ARL).
- Plymouth ran this boot. Framebuffer name is `i915drmfb`.
- NVIDIA connectors are disconnected.

Implication:

- Isolating NVIDIA should leave Intel KMS, Plymouth, SDDM, and the internal panel available.
- NVIDIA external outputs stay dark until the later Linux grant.
- MUX / Advanced Optimus remains unknown. If the internal panel is later routed to NVIDIA, this assumption fails.

### 3. Can KWin 6.8.3 dynamically add NVIDIA after initially starting without it?

**Source-supported. Not proven on this host.**

Verified in KWin 6.8.3 source and the installed library:

- `DrmBackend::initialize()` opens every seat DRM GPU unless `KWIN_DRM_DEVICES` is set.
- `handleUdevEvent()` on primary-node `add` calls `addGpu()` and `updateOutputs()`.
- Hotplug is ignored for devices outside `KWIN_DRM_DEVICES` when that variable is set.
- `GpuManager` opens later render nodes unless `KWIN_RENDER_NODES` is set.
- `DrmLeaseManagerV1` advertises a lease global when a GPU is added.
- Installed `libkwin.so.6.8.3` contains `adding GPU %s`, `KWIN_DRM_DEVICES`, and `KWIN_RENDER_NODES`.
- Current session has neither environment variable set.

Implication:

- Start KWin while NVIDIA DRM is absent.
- Leave `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset.
- Bind NVIDIA only after session KWin is running.

Hypothesis:

- After a real VFIO-to-NVIDIA bind, KWin 6.8.3 will add the GPU and its outputs without restarting. Untested.

### 4. Does Xwayland support PRIME Render Offload after NVIDIA is rebound?

**PRIME works now. PRIME after a late NVIDIA bind is expected and untested.**

Verified:

- NVIDIA 620.70.06 README requires DRM KMS for accelerated Xwayland rendering.
- Current `nvidia-drm.modeset=Y`.
- Current Xwayland holds Intel `renderD128`, Intel `card1`, and NVIDIA `card0`.
- Default `DISPLAY=:1` GLX uses Intel.
- NVIDIA GLX offload currently uses the RTX 5060.
- NVIDIA documentation does not require Xwayland to be DRM master of the NVIDIA card.
- PRIME requires the NVIDIA host driver. After VFIO bind, host PRIME cannot continue.

Hypothesis:

- If Xwayland starts while only Intel DRM exists, it will not open an NVIDIA card.
- After the daemon binds NVIDIA, Xwayland GLX/EGL offload will work because the NVIDIA userspace driver opens `/dev/nvidia*` and the NVIDIA render node independently of compositor DRM master.
- When KWin later advertises the NVIDIA lease global, Xwayland can bind it without restarting.

### 5. Can NVIDIA-connected displays become available dynamically?

**Source-supported. Not proven. No external display was connected during this investigation.**

Verified:

- NVIDIA connectors `eDP-2`, `DP-3`, and `HDMI-A-1` exist and are disconnected.
- KWin 6.8.3 `addGpu()` / `updateOutputs()` creates outputs for a newly added GPU.
- KWin composites outputs with the primary render device, currently Intel.
- KWin 6.8.3 `selectRenderDevice()` prefers the GPU with internal outputs.

Hypothesis:

- After NVIDIA hot-add, a connected NVIDIA output will appear in the running session and scan out through the NVIDIA GPU. Untested.
- Compositing that output on Intel is functionally acceptable and copies through system memory.

### 6. Must NVIDIA’s audio function follow the same ownership transitions?

**Yes.**

Verified:

- IOMMU group 12 contains only `0000:02:00.0` and `0000:02:00.1`.
- Kernel log: `pci 0000:02:00.1: D0 power state depends on 0000:02:00.0`.
- Audio has no sysfs reset node.
- Current audio driver is `snd_hda_intel`.
- `snd_hda_intel` is a module and is not in the current initramfs module list.
- WirePlumber holds `/dev/snd/controlC0`.

Implication:

- Boot isolation must claim audio with the GPU. Otherwise `snd_hda_intel` can bind after switch-root.
- Linux grant must restore `snd_hda_intel`.
- VFIO transfer must move both functions.
- A busy WirePlumber handle blocks transfer. The daemon refuses. It does not kill WirePlumber.

### 7. Do GSP firmware and Blackwell reset behavior create additional constraints?

**Yes. They constrain later restore more than first-boot isolation.**

Verified:

- Open driver 620.70.06 is in use.
- `nvidia-smi -q` reports GSP Firmware Version 620.70.06.
- Per-GPU proc information reports GPU Firmware 620.70.06.
- Versioned firmware `/usr/lib/firmware/nvidia/620.70.06/gsp_ga10x.bin` is present.
- `/usr/lib/firmware/nvidia/gb206` symlinks to `gb202`.
- GPU reset methods advertised: `flr`, `bus`.
- No FLR has been executed by DynamicGPU.
- Bus reset remains non-executable.

Constraints:

- First-boot isolation before any NVIDIA probe avoids an unnecessary GSP cycle.
- Restore after VFIO or a guest is a different path. Published Blackwell reports describe WPR2 remaining up after incomplete GSP shutdown, including cases where FLR did not recover the device. Those reports are not proof of this Legion GB206M GPU.
- DynamicGPU may attempt at most one documented reset during restore, and only after idle preflight.
- If GSP does not come back, keep the Intel desktop running, leave the GPU unavailable, and report that a power cycle may be required.
- `NVreg_EnableGpuFirmware=18` remains unexplained. Do not base reset logic on that value.

### 8. Should the early-boot component live in initramfs or as an early systemd service?

**Both.**

| Component | Location | Role |
| --- | --- | --- |
| Passive isolation | Initramfs modules + embedded modprobe IDs | Claim GPU and audio before NVIDIA or `snd_hda_intel` can bind |
| `dynamicgpu-early.service` | Root filesystem, before SDDM | Verify isolation, recover only if no desktop client exists, record state |
| `dynamicgpu.service` | Root filesystem, after login | Initial Linux grant and later explicit transfers |

An initramfs-only design cannot wait for KWin or apply transfer policy. An early systemd-only design races the current 0.46 s window between `nvidia-drm` and SDDM, and it cannot prevent the NVIDIA driver from initializing first.

### 9. How can the system recover if DynamicGPU fails before SDDM starts?

**The Intel desktop can still start. NVIDIA functionality may be unavailable until recovery. This host needs an added fallback initramfs before implementation.**

Verified recovery assets:

- Intel owns `boot_vga` and the internal panel.
- `i915` loads in the initramfs and currently owns `fb0`.
- `rescue.target` and `emergency.target` exist.
- GRUB can edit the current entry.
- Only `/boot/initramfs-linux.img` exists. There is no fallback image.

Recovery policy:

1. Never hang graphical boot solely because NVIDIA isolation failed.
2. If Intel DRM is present, start SDDM on Intel.
3. If NVIDIA was claimed after switch-root and no client exists, attempt one isolate bind. Do not reset.
4. If the daemon later crashes, leave PCI state unchanged, restart the daemon, and rediscover drivers from sysfs.
5. Operator recovery uses GRUB, a future fallback initramfs, unit masking, and reversal of the isolation files.

Until isolation files are removed, masking the daemon leaves NVIDIA isolated. That preserves the Intel display and withholds Linux NVIDIA rendering until an explicit Linux grant or configuration rollback.

## Exact boot sequence

See `docs/history/EARLY_BOOT_ARCHITECTURE.md`. Summary:

1. Firmware starts on Intel.
2. Initramfs loads `i915` and VFIO, then `vfio-pci` claims `10de:2d59` and `10de:22eb`.
3. Switch-root occurs with both NVIDIA functions already isolated.
4. `dynamicgpu-early.service` verifies isolation and Intel DRM.
5. SDDM Wayland greeter starts on Intel.
6. Plasma KWin and Xwayland start on Intel.
7. `dynamicgpu.service` binds NVIDIA to the host driver.
8. KWin hot-adds NVIDIA.
9. The daemon waits for explicit later requests.

## Service dependencies

| Unit | Order | Present now |
| --- | --- | --- |
| initramfs VFIO claim | before switch-root device use by NVIDIA | No |
| `dynamicgpu-early.service` | `Before=display-manager.service sddm.service` | No |
| `sddm.service` | current `After=` list plus DynamicGPU early unit | Yes, enabled |
| `dynamicgpu.service` | after early unit; initial grant after session start | No |
| `plasmalogin.service` | optional greeter alternative | Installed, disabled |

`sddm.service` currently starts after `systemd-user-sessions.service`, `getty@tty1.service`, `plymouth-quit.service`, and `systemd-logind.service`. `display-manager.service` is an alias of SDDM.

Do not order DynamicGPU against `systemd-udev-settle.service`.

## Proposed systemd units

The proposed unit text is in `docs/history/EARLY_BOOT_ARCHITECTURE.md`. No unit files were written to the host.

## Recovery design

The recovery design is in `docs/history/EARLY_BOOT_ARCHITECTURE.md`. The controlling rules are:

- Intel display first
- no reset during boot recovery
- no process kills
- no automatic Windows handoff
- no reboot by DynamicGPU
- fallback initramfs required before changing the default image

## Verification procedures

The verification procedures are in `docs/history/EARLY_BOOT_ARCHITECTURE.md`. They are written for a later approved test. None of them were executed.

## Proposed startup configuration

Proposed, not applied:

1. One reboot after installation.
2. VFIO modules in initramfs.
3. `options vfio-pci ids=10de:2d59,10de:22eb` plus NVIDIA/`snd_hda_intel` softdeps.
4. Keep `kms`, `modconf`, and late NVIDIA loading.
5. Keep `nvidia-drm.modeset=1`.
6. Do not blacklist `nvidia`.
7. Switch SDDM to a KWin Wayland greeter.
8. Leave `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` unset.
9. Enable `dynamicgpu-early.service` before SDDM.
10. Enable `dynamicgpu.service` for the post-login Linux grant and later requests.
11. Create a fallback initramfs before regenerating the default image.

Runtime bind policy after boot uses per-device `driver_override` and explicit bind. Boot-time `vfio-pci.ids` alone is not a safe runtime restore method, because a later reprobe can reclaim those IDs.

## KWin and Xwayland configuration

| Setting | Proposed value | Reason |
| --- | --- | --- |
| `KWIN_DRM_DEVICES` | unset | Allows NVIDIA hot-add after the Linux grant |
| `KWIN_RENDER_NODES` | unset | Allows KWin to open the NVIDIA render node when the GPU returns |
| Session-wide PRIME offload | unset | Keeps ordinary apps on Intel; PRIME remains per application |
| Xwayland | leave enabled, started by KWin | Required for X11 apps; must survive NVIDIA add/remove |
| KWin restart wrappers | none | Forbidden by the no-restart requirement |

KWin 6.8.3 tagged `main_wayland.cpp` stops Xwayland only when the removed render device is Xwayland’s linux-dmabuf main device. On this laptop that device should remain Intel.

## PRIME compatibility analysis

| State | Host NVIDIA driver | PRIME possible |
| --- | --- | --- |
| Current session | bound | Yes, verified for Xwayland GLX |
| After boot isolation, before Linux grant | unbound | No |
| After Linux grant and DRM hot-add | bound | Expected yes, untested |
| After VFIO transfer | unbound | No |
| After later restore | bound | Expected yes, untested; depends on GSP re-init |

Intel compositing and PRIME are compatible. Permanent Intel rendering for every application is not required and is not proposed.

## External display implications

| Situation | Linux display result |
| --- | --- |
| Isolation boot, before Linux grant | Internal panel on Intel. NVIDIA outputs unavailable. |
| Linux owns GPU, NVIDIA output connected, KWin hot-added GPU | Should become usable. Untested. |
| Linux owns GPU, KWin pinned Intel-only | NVIDIA outputs cannot be driven without restarting KWin. |
| GPU transferred to VFIO while NVIDIA output connected | That output leaves the Linux desktop. Internal panel must stay on Intel. |

## Verified facts

- Kernel `7.3.4-arch1-2`, KWin 6.8.3, Xwayland 24.1.15, SDDM 0.21.0, NVIDIA open 620.70.06.
- Command line has no VFIO or IOMMU flags. IOMMU is active.
- GPU `0000:02:00.0` is on `nvidia`. Audio `0000:02:00.1` is on `snd_hda_intel`. Intel `0000:00:02.0` is on `i915`.
- IOMMU group 12 contains only the NVIDIA GPU and audio functions.
- Current DRM mapping is `card0`/`renderD129` NVIDIA and `card1`/`renderD128` Intel.
- Internal panel is Intel `eDP-1`. NVIDIA connectors are disconnected.
- Initramfs contains `i915` and `nouveau`, and does not contain `nvidia.ko` or VFIO modules.
- NVIDIA currently binds after switch-root and creates DRM about 0.46 s before SDDM starts.
- `vfio-pci` driver is not loaded. `/dev/vfio/vfio` exists.
- Current KWin is Intel-composited and still an NVIDIA C+G client.
- Current Xwayland holds NVIDIA `card0`.
- Current leftover SDDM Xorg is an NVIDIA G client.
- KWin advertises lease devices for both `card0` and `card1`.
- PRIME GLX offload works in the current session.
- GSP firmware version 620.70.06 is active.
- `nvidia-drm.modeset` is `Y`.
- Plymouth is installed and ran this boot.
- `layer-shell-qt` 6.8.3 is installed. Weston is not installed.
- No DynamicGPU units, modprobe drop-ins, or SDDM drop-ins exist.
- After this investigation, drivers remained `nvidia`, `snd_hda_intel`, and `i915`. PIDs 780, 930, and 1086 remained running.

## Hypotheses

- Initramfs VFIO isolation will keep SDDM, KWin, and Xwayland from opening NVIDIA.
- VFIO-bound NVIDIA during desktop start will not disturb Intel KMS or the internal panel.
- After the daemon binds `nvidia`, KWin 6.8.3 will hot-add the GPU without restarting.
- Xwayland will bind the new lease global and keep running.
- PRIME will work after that late bind without Xwayland holding NVIDIA `card0` at startup.
- A connected NVIDIA output will appear after KWin hot-add.
- NVIDIA removal while Intel remains primary will not stop Xwayland.
- Xwayland will close the NVIDIA lease fd on `global_remove`.
- Real driver unbind will emit the DRM remove events KWin needs, after clients have closed.
- A Wayland SDDM greeter will exit at login and leave no leftover NVIDIA client.
- First Linux grant after a never-probed boot will not need a reset.
- Later restore after VFIO may need one reset, and FLR may or may not recover this laptop GPU.

## What was not done

- No reboot
- No modprobe, initramfs, GRUB, SDDM, or KWin configuration writes
- No `vfio-pci` bind
- No driver unbind
- No udev remove injection
- No KWin or Xwayland restart
- No external display plug test
- No FLR, bus reset, or VFIO transfer

## First safe experiment

The first safe experiment is an **isolation-only boot**, and only after explicit user approval to change boot configuration.

Scope of that experiment:

1. Create a fallback initramfs or equivalent recovery boot entry.
2. Apply only the isolation pieces: VFIO initramfs modules, `vfio-pci` IDs, NVIDIA/`snd_hda_intel` softdeps, and the Wayland SDDM greeter if needed to keep the greeter off NVIDIA.
3. Reboot.
4. Verify Intel panel, Intel `i915`, both NVIDIA functions on `vfio-pci`, no NVIDIA DRM nodes, and an Intel-only greeter/session.
5. Stop. Do not bind `nvidia`. Do not hot-add. Do not transfer to VFIO from a live NVIDIA desktop. Do not reset.

If the isolated boot fails to present the internal panel, recover from GRUB or the fallback image and reverse the isolation files.

The later experiment that binds NVIDIA after the desktop starts is not the first experiment. That step depends on a proven isolated Intel desktop.

## Implementation gate

This architecture can preserve Linux GPU functionality **in design**. It is not yet proven on the live host.

**NO-GO** for ownership automation.

Do not begin bind/unbind automation until the isolation-only boot succeeds and a later approved test demonstrates:

1. Greeter and Plasma start with Intel only.
2. Daemon Linux grant makes KWin add NVIDIA while KWin and Xwayland stay running.
3. PRIME Render Offload works after that grant.
4. A connected NVIDIA output becomes usable.
5. A later VFIO transfer drops compositor NVIDIA handles without restarting KWin or Xwayland.
6. Restore after VFIO brings GSP and PRIME back, or fails closed without reset retries.
7. The internal panel remains usable throughout.
8. Isolation or daemon failure still reaches an Intel greeter.
