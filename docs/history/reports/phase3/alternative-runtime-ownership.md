# Phase 3C alternative runtime ownership architecture

> **Historical document (status updated 2026-12-20).** Its conclusions about live switching are outdated: switching without a reboot, guest GPU use and guest GPU performance have since been verified on this machine. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:11 EST  
**Mode:** read-only  
**Configuration changes:** none  
**PCI unbind/bind:** none  
**PCI resets:** none  
**Module load/unload:** none  
**Process, service, GPU, or desktop mutation:** none  
**VT switch, lock, or logind pause:** none  
**VM passthrough:** none  

This investigation asks whether DynamicGPU can transfer the RTX 5060 Laptop GPU between Arch Linux and a Windows VM without rebooting or restarting KDE, KWin, or Xwayland.

Hard requirements used for the verdict:

- No reboot between transfers.
- No restart of KWin, Xwayland, SDDM, or the user session.
- NVIDIA PRIME Render Offload remains available while Linux owns the GPU.
- The Windows VM receives the physical GPU through VFIO.
- Windows never keeps permanent ownership.
- Intel continues to drive the internal panel.
- Absence of `lsof` or `fuser` users is not treated as proof that NVIDIA can be unbound.

Known starting facts remain true. VFIO-to-NVIDIA restoration already succeeded live. Reverse release is currently **NO-GO**. KWin has no supported live API to remove a secondary GPU while the PCI device remains present. Synthetic udev `remove` events are unsafe. NVIDIA unbind may wait indefinitely on internal usage references.

## Verdict

**NO-GO for implementing a live transfer architecture on this session.**

The most viable architecture is **A: Intel-only compositor, NVIDIA render-only**. It is a supported KWin startup policy. It is not a live conversion of the current session. Applying it requires restarting KWin, which the hard requirements forbid. Even after that one-time restart, reverse unbind would still be unproven, NVIDIA-connected displays would be unavailable to KWin, WirePlumber would still hold HDMI audio, and NVIDIA 620.70.06 still has no reliable userspace test for zero internal usage.

Architectures B, C, and D do not provide a supported live ownership transfer. Logind pause is session-wide and does not unbind PCI. This GPU has no official vGPU, SR-IOV, or MIG support. PCI ownership still moves only by unbind and bind.

The hard requirements cannot all be satisfied together on the current hardware, driver, and running session.

## Host snapshot

Snapshot taken 2026-12-16 19:09–19:11 EST. Final confirmation: KWin PID 855, Xwayland PID 998, WirePlumber PID 952, GPU on `nvidia`, audio on `snd_hda_intel`, Intel `card0-eDP-1` enabled.

| Item | Observed value |
| --- | --- |
| Kernel | `7.3.4-arch1-2` |
| KWin | 6.8.3, PID 855, Intel OpenGL renderer |
| Xwayland | 24.1.15, PID 998 |
| SDDM | PID 727; leftover Xorg PID 730 on VT2 |
| NVIDIA open | 620.70.06, GSP 620.70.06 |
| GPU | `0000:02:00.0` `10de:2d59`, `nvidia`, override `nvidia` |
| Audio | `0000:02:00.1` `10de:22eb`, `snd_hda_intel`, override `snd_hda_intel` |
| IOMMU group | 12, only these two functions |
| Intel | `0000:00:02.0` `i915`, `card0` / `renderD128`, `eDP-1` connected and enabled |
| NVIDIA DRM | `card1` / `renderD129` |
| NVIDIA connectors | DP-3, HDMI-A-1, eDP-2, all disconnected |
| `KWIN_DRM_DEVICES` / `KWIN_RENDER_NODES` / `KWIN_DISABLE_VULKAN` | unset |
| `nvidia-smi` | P8, 2 MiB, no processes, Persistence Off |
| Virtualization Mode | None |
| Host VGPU Mode | N/A |
| MIG Mode | N/A |
| `GpuInitOnProbe` | 2, AUTO |
| NVIDIA SR-IOV sysfs | absent |
| NVIDIA PCI SR-IOV capability `0x0010` | absent |
| NVIDIA ARI capability | present |
| `/sys/class/mdev_bus` | absent |
| `nvidia-persistenced` | inactive |

Current holders:

| Resource | Holders |
| --- | --- |
| `/dev/dri/card1` | systemd, systemd-logind, KWin, Xwayland |
| NVIDIA DRM debugfs | logind master; KWin clients 63 and 65 |
| `/dev/dri/renderD129` | none |
| `/dev/nvidia0`, `nvidiactl`, `nvidia-modeset`, `nvidia-uvm` | none |
| `/dev/snd/controlC1` | WirePlumber |

KWin currently maps `libEGL_nvidia.so` and does not hold `renderD129` or `/dev/nvidia*`. That is a hot-add EGL failure from the earlier restoration, not a supported Intel-only policy. KWin still owns GPU 1 as a KMS device and still advertises the NVIDIA lease global.

`/proc/driver/nvidia/gpus/0000:02:00.0/information` exposes model, UUID, firmware, and exclusion state. It does not expose `usage_count`.

## Architecture A. Intel-only compositor, NVIDIA render-only

### Technical mechanism

KWin 6.8.3 reads GPU selection only at startup.

`DrmBackend::initialize()` loads `KWIN_DRM_DEVICES`. If that list is non-empty, KWin opens only those DRM primary nodes. Later udev events for unmatched nodes are ignored, including a later NVIDIA DRM `add`.

`GpuManager` is independent. Unless `KWIN_RENDER_NODES` is set, `scanForRenderDevices()` opens every DRM render node. `RenderDevice::open()` creates a GBM device, an EGL display, and, unless `KWIN_DISABLE_VULKAN` is set, a Vulkan instance that enumerates physical devices. KWin 6.8.3 `RenderDevice::createVulkanInstance()` honors `KWIN_DISABLE_VULKAN`. The KWin merge request for `KWIN_RENDER_NODES` states that the variable only restricts render nodes KWin opens directly, and that Vulkan may still open other render nodes internally.

If KWin never adds the NVIDIA GPU:

- KWin does not `TakeDevice` NVIDIA `card1`.
- KWin does not advertise a NVIDIA `wp_drm_lease_device_v1` global.
- Xwayland binds lease devices from the compositor registry. With no NVIDIA lease global, Xwayland has no NVIDIA lease fd to acquire.

PRIME Render Offload does not require KWin to own NVIDIA KMS. Applications open `/dev/nvidia*` and the NVIDIA render node themselves. This host already demonstrated PRIME GLX and Vulkan offload after live restoration, while Intel remained the compositor GPU.

### Supported on this exact hardware and software?

**As a startup policy, yes. As a live conversion of the current session, no.**

Verified:

- Intel drives `eDP-1`.
- KWin 6.8.3 contains `KWIN_DRM_DEVICES`, `KWIN_RENDER_NODES`, and `KWIN_DISABLE_VULKAN`.
- Those variables are unset in the running KWin environment.
- No matching override was found in `/etc/environment`, `environment.d`, or the Plasma KWin user unit.
- Current KWin already opened NVIDIA `card1` after hot-add.

`KWIN_DRM_DEVICES` cannot be applied to PID 855 without restarting KWin. A later NVIDIA DRM hot-add is also ignored if the running KWin was started with an Intel-only list. That is useful for keeping KWin off NVIDIA after a future login. It does not remove the GPU from the already-running compositor.

`KWIN_DRM_DEVICES` alone is insufficient. GpuManager still opens every render node unless `KWIN_RENDER_NODES` is also set. Vulkan enumeration remains a separate risk. Community reports against KWin 6.7 and 6.8 show that Intel-only `KWIN_DRM_DEVICES` can leave KWin as an NVIDIA client through render-node or Vulkan use. Those reports were not retested here.

### Can KWin and Xwayland remain alive?

**During later transfers, yes, if they never opened NVIDIA. During adoption of this architecture, no.**

The current KWin and Xwayland processes already hold NVIDIA `card1`. They can stay alive only by keeping those handles. Removing NVIDIA from their device model now requires either a real DRM unplug or a compositor restart. A compositor restart is forbidden.

After a future session starts Intel-only, KWin and Xwayland can remain alive across a later NVIDIA unbind only if they still hold no NVIDIA DRM handles and NVIDIA unbind actually completes.

### Does Linux PRIME offload remain available?

**Yes, while the NVIDIA host driver owns the GPU.**

PRIME uses the NVIDIA userspace driver and render node. It does not require KWin to scan out on NVIDIA. Offload is unavailable while the GPU is bound to `vfio-pci`. That is expected.

### Does Windows VFIO passthrough remain possible?

**Only after a successful host unbind of both IOMMU group 12 functions.**

This architecture can make that unbind less obstructed by KWin and Xwayland. It does not itself unbind the driver, release WirePlumber, or prove `usage_count == 0`. VFIO still requires exclusive ownership of the physical GPU. Permanent VM ownership is avoidable only if the reverse VFIO-to-NVIDIA restore remains available, which already succeeded live.

### Limitations and unresolved risks

- NVIDIA-connected displays cannot be driven by KWin if NVIDIA is omitted from `KWIN_DRM_DEVICES`. This laptop currently has no connected NVIDIA output. A later HDMI or DP display attached to the RTX 5060 would be invisible to the compositor until KWin is restarted with NVIDIA again in the list.
- Card numbers are unstable. Any future policy must use PCI identity. `/dev/dri/by-path` names contain colons, and `KWIN_DRM_DEVICES` splits on `:`, so a colon-free udev symlink would be required.
- Leftover SDDM Xorg PID 730 still has default DRM udev hotplug. After restoration it logged `Adding drm device (/dev/dri/card1)`. It currently holds only Intel `card0`. An Intel-only KWin policy does not constrain leftover Xorg.
- WirePlumber still opens NVIDIA HDMI `controlC1` whenever `snd_hda_intel` owns `0000:02:00.1`.
- Even with no KWin NVIDIA fds, unbind safety still depends on NVIDIA internal references and NVKMS clients.
- Applying this architecture to the current desktop requires a KWin restart, which violates the hard requirements.

Architecture A is the most plausible later design. It is not implementable on the live session under the stated constraints.

## Architecture B. Logind pause/resume

### Technical mechanism

`systemd-logind` owns devices taken by the session controller through `TakeDevice()`. For DRM, pause drops DRM master and keeps the logind fd open. Resume calls `DRM_IOCTL_SET_MASTER` on that same fd.

`PauseDevice` types:

| Type | Meaning |
| --- | --- |
| `pause` | Controller is asked to pause and must call `PauseDeviceComplete()` |
| `force` | logind already paused the device |
| `gone` | Device was unplugged; no `ReleaseDevice()` is required |

KWin 6.8.3 does not treat pause as a temporary master drop. `LogindSession::handlePauseDevice()` emits `devicePaused` for every type. `DrmBackend` then calls `gpu->setRemoved()` and `updateOutputs()`. Resume re-adds the GPU only if KWin no longer has it.

### Exact triggering conditions

Legitimate pause-all triggers in systemd 258:

- `session_leave_vt()` calls `session_device_pause_all()` on a VT switch away from the session.
- Session deactivation on a seat without VT switching also pauses devices.
- `gone` is sent from `session_device_free()` when a taken device is released after unplug.

A screen lock does not change VT ownership and is not a documented DRM pause trigger. The current session is active on VT1. No lock or VT switch was performed.

Pause is not GPU-specific. `session_device_pause_all()` walks every device the session took. This KWin process took Intel `card0` and NVIDIA `card1`. A VT switch would pause both.

### Can real pause/resume release NVIDIA without removing the PCI device?

**No.**

Pause does not unbind `nvidia`, does not unregister `card1`, and does not move the device to `vfio-pci`. logind keeps its DRM fd open across a normal pause. After resume, KWin reopens or re-adds the GPU if the device is still present.

KWin 6.8.3 would also mark the GPU removed on pause. That is a compositor-side drop, not PCI release. Because pause-all includes Intel, a VT switch would also drop the internal-display GPU. That compromises Intel `eDP-1` for the duration of the inactive session.

There is no supported logind method that pauses only NVIDIA while the graphical session stays active on Intel.

### Can KWin and Xwayland remain alive?

**The processes can remain alive. The active Intel desktop cannot remain usable during a VT switch.**

Xwayland has no logind DRM master of its own. Its NVIDIA handle is the lease fd received from KWin. If KWin dropped GPU 1 on pause, it would withdraw the NVIDIA lease global, and Xwayland source would then close that fd. That sequence is unverified, and it would reverse on resume because the PCI device is still present.

### PRIME and VFIO

Pause does not disable PRIME and does not create a VFIO device. Unbind during a paused inactive session would still face NVIDIA usage references, WirePlumber, and the requirement that Intel display operation not be compromised. After resume, KWin would try to take NVIDIA again if the host driver still owns it.

### Limitations and unresolved risks

- No GPU-specific pause exists.
- VT switch pauses Intel as well as NVIDIA.
- Lock is not a pause mechanism for this purpose.
- KWin 6.8.3 pause handling removes the GPU from the compositor model, then restores it on resume.
- Synthetic `PauseDevice` injection is not a legitimate operation and was not used.
- This path cannot transfer PCI ownership.

Architecture B is unsupported as a live VFIO handoff.

## Architecture C. GPU virtualization alternatives

### Technical mechanism

The supported sharing models for NVIDIA are:

- vendor vGPU / mediated devices, with a host vGPU manager and guest vGPU driver
- SR-IOV virtual functions, where the hardware exposes an SR-IOV capability and VF devices
- MIG partitioning, on supported datacenter GPUs

Full VFIO passthrough assigns the physical function. It does not share the GPU with the host compositor at the same time.

### Supported on this exact hardware and software?

**No.**

Verified on this RTX 5060 Laptop / GB206M:

- `nvidia-smi -q` reports `Virtualization Mode: None`, `Host VGPU Mode: N/A`, `MIG Mode: N/A`
- `0000:02:00.0` has no `sriov_totalvfs` and no SR-IOV sysfs files
- PCI extended capability walk found no SR-IOV capability ID `0x0010`
- ARI is present; ARI alone does not create virtual functions
- no mediated-device bus exists
- the installed driver is the ordinary open driver 620.70.06, not NVIDIA vGPU host software

NVIDIA’s official vGPU supported-GPU list, updated 2026-10-29, includes Blackwell parts such as RTX PRO 4500 Blackwell Server Edition, RTX PRO 5000 Blackwell Workstation Edition, and RTX PRO 6000 Blackwell Server Edition. It does not list GeForce RTX 5060 Laptop GPU or GB206M `10de:2d59`.

Unofficial projects that rewrite consumer GPU identity or reveal hidden capabilities are not supported NVIDIA, kernel, or VFIO interfaces. They are out of scope and were not installed or run.

Intel `0000:00:02.0` does expose `sriov_totalvfs=7`. That is the iGPU, not the passthrough target, and enabling Intel VFs would put the internal-display GPU at risk.

### Can KWin and Xwayland remain alive?

vGPU or SR-IOV would be relevant only if the hardware and vendor stack supported concurrent host and guest use. This GPU does not. KWin and Xwayland remaining alive does not create that support.

### PRIME and VFIO

Official concurrent host PRIME plus guest vGPU is unavailable. Windows VFIO passthrough of the physical GPU remains the only supported virtualization path, and it requires exclusive host release first.

### Limitations and unresolved risks

- Consumer RTX hardware must not be assumed to support vGPU or SR-IOV. This sample does not.
- No mediated device can be created from the current sysfs layout.
- A Windows VM cannot receive a virtual function that the hardware does not expose.

Architecture C is unsupported on this host.

## Architecture D. Alternative ownership mechanisms

### Supported mechanisms

The supported ownership path remains PCI driver unbind and bind:

1. Host driver owns the device.
2. `driver_override` selects the next driver.
3. Unbind from the current driver.
4. Bind to `nvidia` or `vfio-pci`.

VFIO then exposes the IOMMU group to a VM. This is exclusive ownership. Looking Glass or similar display sharing still requires the guest to own the physical GPU.

`driver_override` is a bind selector. It does not transfer ownership by itself.

DRM leases transfer modeset access for selected connectors. They do not transfer PCI ownership and cannot give a VM the GPU while the host driver remains bound.

VFIO live migration and vendor vGPU interfaces are not available for this device.

### Theoretical or unsupported approaches

These are not supported live-transfer mechanisms:

- synthetic udev `remove`
- sysfs PCI `remove` as a fake unplug
- closing another process’s fds
- debugger or `/proc/*/fd` manipulation
- unofficial vGPU unlock or SR-IOV reveal
- asking KWin to drop NVIDIA while `card1` remains registered
- treating logind pause as VFIO handoff

### Can KWin and Xwayland remain alive?

They can remain alive across VFIO only if they no longer depend on the NVIDIA device and the NVIDIA driver actually unbinds. The current processes depend on NVIDIA `card1`. No supported interface transfers PCI ownership while leaving that device in their model.

### PRIME and VFIO

PRIME requires host NVIDIA ownership. VFIO requires host NVIDIA release. Those states alternate. They do not coexist on this GPU.

### Limitations and unresolved risks

There is no additional supported kernel, NVIDIA, DRM, or VFIO interface that moves this GPU to a VM while KWin and Xwayland keep NVIDIA in their device model.

## Critical NVIDIA 620.70.06 driver safety

Source inspected: `kernel-open/nvidia/nv-pci.c`, `kernel-open/nvidia/nv.c`, `kernel-open/nvidia-drm/nvidia-drm-drv.c`, `kernel-open/nvidia-modeset/nvidia-modeset-linux.c`, tag 620.70.06.

### `nv_pci_remove_helper`

`nv_pci_remove()` calls `nv_pci_remove_helper(pci_dev, true)`.

Order of operations:

1. Stop the open workqueue.
2. Call `nvidia_modeset_remove()`. That path reaches `nvkms_remove()`, which still contains: “Until that is implemented, all NVKMS clients must be closed before a device is removed.” `nvidia-drm` registers `nv_drm_remove()` as the modeset remove callback. `nv_drm_remove()` calls `drm_dev_unplug()`.
3. Take the device-list and per-GPU locks.
4. Because `block_if_gpu_in_use` is true for ordinary PCI remove, removal continues even if `usage_count != 0`.
5. Call `nv_linux_remove_device_locked()`, which unlinks the GPU from `nv_linux_devices`.
6. If `usage_count != 0` and the GPU is not an eGPU, log `NVRM: Attempting to remove device ... with non-zero usage count!` and wait in 500 ms loops until the count reaches zero.
7. Only after that wait, remove procfs, call `nv_stop_device()`, and continue teardown.

The wait happens after DRM unplug and after the GPU has been unlinked from the active list.

### `usage_count`

`nvl->usage_count` is an internal atomic. It is not exported in sysfs, `/proc/driver/nvidia`, or debugfs on this host.

It is incremented by `nv_open_device()`, which is reached from:

- userspace `nvidia_open()` on `/dev/nvidiaN`
- kernel `nvidia_dev_get()`
- kernel `nvidia_dev_get_uuid()`

`nvidia_ctl_open()` increments a separate control-device count.

It is decremented by `nv_close_device()`. If the count reaches zero and `init_on_probe` is false, `nv_stop_device()` runs. This host has `GpuInitOnProbe=2` (AUTO). For an ordinary PCI GPU, AUTO enables probe-time initialization. Last close therefore does not by itself prove the later unbind path is idle.

`nv_drm_open()` does not increment `usage_count`. It only assigns a DRM file id. Open NVIDIA DRM handles can still matter because KWin is an NVKMS client, and `nvkms_remove()` still requires those clients to be closed before device removal.

### `nv_start_device` / `nv_stop_device`

`nv_start_device()` initializes the GPU, takes dynamic power references, and sets up the adapter. With init-on-probe, this happens at PCI probe, before any userspace client.

`nv_stop_device()` tears the adapter down on last close when init-on-probe is false, and during PCI removal after the usage wait. If `nv->removed` is already set, it skips adapter shutdown because PCI remove already shut the adapter down.

These functions manage GPU lifetime. They do not provide a userspace ownership-transfer API.

### DRM/KMS references

Current NVIDIA KMS users are logind as DRM master and KWin as authenticated clients 63 and 65. Xwayland holds a non-master lease fd. `nvidia-smi` reports no processes. `/dev/nvidia*` has no holders. `renderD129` has no holders.

That combination is exactly why fd inspection is insufficient:

- DRM opens do not increment `usage_count`.
- NVKMS removal still requires clients to be closed first.
- kernel `nvidia_dev_get()` references would not appear as a userspace `/dev/nvidia*` fd in every case.
- `nvidia-smi` itself opens the driver and is not a passive idle test.

### Conditions that can make unbind wait indefinitely

Unbind can wait forever when:

1. `usage_count` is already non-zero when `nv_pci_remove_helper()` starts.
2. A client tries to drop its reference after `nv_linux_remove_device_locked()` has unlinked the GPU.
3. `nvidia_dev_put()` or `nvidia_dev_put_uuid()` then calls `find_gpu_id()` or `find_uuid()`, both of which search only `nv_linux_devices`.
4. The lookup fails, the function returns without calling `nv_close_device()`, and the wait loop never sees zero.

The same class of failure is reported against later open modules, including cases where `lsof` and `fuser` showed no remaining users. 620.70.06 still unlinks first and waits second. Upstream PR 1292, which keeps removing GPUs on a private list so release paths can still find them, is not present in this installed driver.

A wait that never finishes leaves the unbind writer blocked. That is not a recoverable live-desktop operation.

### Is there a reliable pre-unbind test for zero internal usage references?

**No.**

There is no supported userspace interface that reads `nvl->usage_count`. The following are incomplete proxies, not proofs:

- `lsof` / `fuser` on `/dev/nvidia*` and DRM nodes
- `nvidia-smi` process lists
- absence of KWin `renderD129` fds
- DRM debugfs client lists
- module refcounts

A conservative pre-unbind checklist can still be required, because known holders must be gone. Passing that checklist does not prove `usage_count == 0`, and it does not prove that a late close after unlink can still decrement the count.

The only observation that unbind completed is a prompt return from the unbind write, with no `NVRM: Attempting to remove device ... with non-zero usage count!` wait. That observation is available only after unbind has already started. It cannot be used as a safe preflight on this driver.

## Comparison

| Architecture | Supported here | Live KWin/Xwayland stay up | PRIME while host-owned | Windows VFIO possible | Satisfies all hard requirements |
| --- | --- | --- | --- | --- | --- |
| A. Intel-only compositor, NVIDIA render-only | Startup policy only | After a forbidden KWin restart, possibly | Yes | Only after proven unbind | No |
| B. Logind pause/resume | Pause exists; GPU-specific release does not | Processes yes; active Intel desktop no | Unchanged by pause | No | No |
| C. vGPU / SR-IOV / MIG | No | Irrelevant | Official sharing unsupported | Physical VFIO only | No |
| D. Other ownership transfer | Only PCI unbind/bind | Only if NVIDIA already absent from their model | Only while host-owned | Only after unbind | No |

## Most viable architecture

**Architecture A** is the most viable of the four.

It matches the hardware: Intel owns `eDP-1`, NVIDIA is a render-offload device, and VFIO needs exclusive physical ownership. It uses supported KWin startup controls. It can keep PRIME available while Linux owns the GPU. It can leave NVIDIA-connected displays unused, which is acceptable only while no such display is required.

It is still not a complete live-transfer architecture. It does not solve WirePlumber HDMI release, leftover Xorg hotplug, NVIDIA `usage_count` opacity, or the 620.70.06 unlink-before-wait hazard.

## GO/NO-GO for implementing it

**NO-GO.**

Architecture A cannot be implemented on the current session without restarting KWin. The hard requirements forbid that restart. Reverse unbind remains unproven even as a later design. No other investigated architecture is supported on this GPU and driver.

## Prerequisites and proposed test plan

These steps are a later design plan. They are not authorized by this investigation.

Prerequisites before any implementation:

1. Accept a separately approved one-time KWin or session restart to apply Intel-only compositor policy. That restart is outside the current hard requirements.
2. Keep Intel as the only KWin KMS device, using PCI identity rather than `cardN`.
3. Also restrict KWin render nodes, and verify that KWin holds no NVIDIA DRM, render, or `/dev/nvidia*` handles after login.
4. Verify Xwayland has no NVIDIA lease fd.
5. Keep leftover SDDM Xorg from becoming an NVIDIA DRM holder, or document it as a remaining blocker.
6. Define a supported HDMI-audio release that does not restart the user session.
7. Treat NVIDIA unbind as unsafe until a driver with a correct removal refcount is installed, or until a vendor-supported idle test exists.
8. Keep IOMMU group 12 as GPU plus audio, and keep Windows ownership temporary.

Proposed later test plan, only after those prerequisites and a new approval:

1. Read-only baseline: Intel panel, KWin/Xwayland PIDs, NVIDIA holders, `usage_count` unavailability, PCI bindings.
2. Confirm PRIME GLX and Vulkan offload while KWin remains Intel-only.
3. Confirm KWin and Xwayland still hold no NVIDIA handles after PRIME clients exit.
4. Release HDMI audio by a supported method and confirm `controlC1` has no holder.
5. Write `driver_override=vfio-pci` on both NVIDIA functions.
6. Unbind audio, then GPU, with an immediate abort if either write blocks or the kernel logs a non-zero usage-count wait.
7. Bind both functions to `vfio-pci`. Do not start a VM until host unbind is proven.
8. Restore NVIDIA live, as already done once on this boot, and re-verify PRIME.
9. Confirm KWin and Xwayland PIDs never changed and Intel `eDP-1` stayed enabled.

No step of that plan was executed.

## Requirements that cannot be satisfied

On this exact host, with the current hard requirements, the following cannot all be true at once:

1. **Live reverse release from the current session.** KWin and Xwayland already hold NVIDIA `card1`. No supported live API removes that GPU while the PCI device remains present.
2. **No restart of KWin while adopting Architecture A.** `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` take effect only when KWin starts.
3. **NVIDIA-connected display use after an Intel-only KWin policy.** Displays wired to the RTX 5060 would not be KWin outputs.
4. **Supported GPU sharing.** GB206M / RTX 5060 Laptop has Virtualization Mode None, no SR-IOV capability, no MIG, and no official vGPU support.
5. **Ownership transfer without PCI unbind.** No supported DRM, logind, NVIDIA, or VFIO interface moves this GPU to a VM while the host driver remains bound.
6. **A reliable pre-unbind proof of zero NVIDIA internal usage.** `usage_count` is not exported, and fd or `nvidia-smi` inspection is not sufficient.
7. **A safe first unbind on driver 620.70.06 while any NVIDIA reference might remain.** Removal unlinks the GPU before waiting, and a late release can fail to decrement the count.

Until those constraints change, DynamicGPU cannot transfer this GPU between Arch Linux and a Windows VM while also keeping the current KWin/Xwayland session untouched and satisfying every hard requirement.

## Sources

Local:

- live PCI, DRM, logind, KWin, Xwayland, and NVIDIA state
- `/proc/driver/nvidia/params` and GPU information
- privileged PCI config walk of `0000:02:00.0`
- `docs/history/reports/phase3/runtime-release-investigation.md`
- `docs/history/reports/phase3/runtime-release-investigation-2.md`
- `docs/history/BOOT_TIME_GPU_ARCHITECTURE.md`

Upstream:

- KWin 6.8.3 `src/backends/drm/drm_backend.cpp`
- KWin 6.8.3 `src/core/gpumanager.cpp`
- KWin 6.8.3 `src/core/renderdevice.cpp`
- KWin 6.8.3 `src/core/session_logind.cpp`
- NVIDIA open 620.70.06 `kernel-open/nvidia/nv-pci.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia/nv.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia-drm/nvidia-drm-drv.c`
- NVIDIA open 620.70.06 `kernel-open/nvidia-modeset/nvidia-modeset-linux.c`
- systemd 258 `src/login/logind-session.c`
- systemd 258 `src/login/logind-session-device.c`
- `org.freedesktop.login1` session-device documentation
- NVIDIA vGPU supported GPUs list
- KWin merge request 9597 / `KWIN_RENDER_NODES`
- KDE bugs 521814, 521914, and 529377
- NVIDIA open-gpu-kernel-modules issues 1119 and 1374

## Final verdict

**NO-GO.**

Architecture A is the most viable later design, and it is not implementable under the current hard requirements. The current live session cannot release the RTX 5060 to VFIO without an unproven NVIDIA unbind, and it cannot adopt an Intel-only compositor policy without restarting KWin.
