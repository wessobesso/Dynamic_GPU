# Intel switching

**Updated:** 2026-12-24
**Status: not supported yet.** The code is work in progress: it has only run in simulation. DynamicGPU runs it only in an explicit [trial](INSTALL.md#testing-cards-that-are-not-supported-yet). No Intel graphics card has ever run this code.

This is roadmap step 5: Intel Arc cards as the primary GPU, on the `xe` or `i915` driver. The sequence is based on the Linux kernel source and public reports. None of the reports found shows an Arc card returning to Linux after a VM, so that is the biggest unknown.

The sequence is in `crates/dynamicgpu-core/src/switching/intel.rs`. Starting rules, progress records and protection against accidental use are the same as for [NVIDIA](NVIDIA_SWITCHING.md).

## Sequence

**To the VM side**

1. Check everything. Nothing has changed yet.
2. Load VFIO.
3. Keep the GPU and its audio device awake, and reserve both for `vfio-pci`.
4. Detach audio. Check desktop and sound.
5. Check again that no program uses the GPU.
6. Detach the GPU. Check that the driver did not crash and that the GPU still answers.
7. Attach the GPU to VFIO and switch power saving off again. Do the same for audio.
8. Verify.

**Back to Linux**

1. Check that no VM uses either device and that the GPU still answers.
2. Reserve both for their Linux drivers, then detach audio and the GPU from VFIO.
3. Attach the GPU to the driver it came from.
4. Check that it is not in firmware recovery mode. Wait for its display device, then five seconds more, and check the kernel log.
5. Attach audio, with one retry.
6. Restore power settings, check and verify.

## What is specific to Intel

| Topic | Behaviour | Source |
| --- | --- | --- |
| Audio | A separate PCI device on another bus, usually in its own IOMMU group. DynamicGPU moves both | [Owner report](https://forum.proxmox.com/threads/troubleshooting-intel-a310-gpu-audio-passthrough-to-vm-works-gpu-crashes-after-vm-shutdown-reboot-needed.178306/) |
| Audio order | Audio leaves first and returns last, because its driver refuses to start until the GPU driver is ready | [`sound/hda/core/i915.c`](https://github.com/torvalds/linux/blob/master/sound/hda/core/i915.c) |
| Two drivers | `xe` or `i915`. The GPU returns to the one it came from | |
| Programs using the GPU | Cut off, not waited for, as with AMD | [`xe_device_remove`](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/xe/xe_device.c) |
| Reset by the driver | `xe` may reset the GPU as it lets go. DynamicGPU checks that the GPU survived before VFIO gets it | Same file |
| Reset on return | Unlike `amdgpu`, the driver does not reset a GPU left running by a VM | Same file |
| Damaged firmware | `xe` attaches and reports success, but only offers firmware repair. DynamicGPU reports this and does not retry | [Survivability mode](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/xe/xe_survivability_mode.c) |
| Shared device node | None | |
| libvirt | The VM must use `managed='no'`; otherwise libvirt changes the driver itself | [INSTALL.md](INSTALL.md#virtual-machine-configuration) |
| Bridges | On-card bridges carry Intel's ID, like those of docks and mainboards. Anything behind them other than Intel audio is refused as unclear | |

### Reset

DynamicGPU uses only `flr`, only when Linux lists it first, and only on a detached GPU. It never uses `bus`: one Arc Pro B60 owner reports an [immediate host crash](https://github.com/intel/compute-runtime/issues/880) with it.

### Two Intel GPUs

Both may use the same driver. Only the primary GPU's own address is detached, and no module is unloaded. The desktop is checked by device number, because names and drivers can be identical. A serious driver error on either GPU counts as a failure.

## Configurations

Nothing here is physically verified. "Accepted" means a trial is possible if every check passes.

| Configuration | Status |
| --- | --- |
| Arc A-series (Alchemist) on `i915` or `xe` | Accepted |
| Arc B-series (Battlemage) on `xe` | Accepted with a warning: one owner reports [errors on the Linux side](https://forum.level1techs.com/t/arc-b580-pci-e-reset-bug/246070) after forcing a VM off |
| Intel, AMD or NVIDIA host GPU, on an Intel or AMD computer | Accepted |
| Two Arc cards, including identical ones | Accepted |
| First generation (DG1) | Refused: Linux marks it as [unable to recover from a reset](https://github.com/torvalds/linux/blob/master/drivers/pci/quirks.c) |
| Card split into virtual functions (SR-IOV) | Refused |
| Integrated Intel GPU as the primary GPU | Refused |

## Simulation results

23 tests cover Intel switching: three full round trips compared step by step, six card and host layouts, both drivers, every device step refused, ignored, falsely reported, hung or interrupted, double failures, driver crashes, dead GPUs, damaged firmware and late failures.

The simulated driver behaves as the source code suggests. Real hardware may not.

## What must be verified on an Arc computer

Follow the [general physical test](COMPATIBILITY.md#8-testing), and also check:

1. Which reset methods the card offers (`dynamicgpu discover`).
2. Switching without a VM, several times, before any VM session.
3. A VM session with the GPU only, then with GPU and audio. The A310 owner lost the GPU after VM shutdown only when both were passed through. Audio can stay on VFIO without being given to the VM.
4. The GPU's memory after it returns. A kernel message about a "Small BAR" means that Linux can reach only part of it.
5. `i915` and `xe` separately. One says nothing about the other.
