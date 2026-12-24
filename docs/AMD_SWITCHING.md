# AMD switching

**Updated:** 2026-12-24
**Status: not supported yet.** The code is work in progress: it has only run in simulation. DynamicGPU runs it only in an explicit [trial](INSTALL.md#testing-cards-that-are-not-supported-yet). No AMD GPU has ever run this code.

This covers roadmap steps 3 and 4: AMD computers, AMD host GPUs and AMD primary GPUs. Without AMD hardware to learn from, the sequence is based on the Linux kernel source and public reports.

## Parts

Paths are relative to `crates/dynamicgpu-core/src/`.

| File | Role |
| --- | --- |
| `platform/amd.rs` | Confirms that AMD-Vi is isolating devices |
| `host/amd.rs` | What an AMD desktop looks like; the checks are in `host/plasma.rs`, shared with Intel and NVIDIA |
| `switching/amd.rs` | The complete AMD sequence, in both directions, with reset and rollback |
| `shared/checks.rs` | Checks that are identical for AMD and NVIDIA |

Starting rules, progress records, independent verification and protection against accidental use are the same as for [NVIDIA](NVIDIA_SWITCHING.md).

## Sequence

**To the VM side**

1. Check everything. Nothing has changed yet.
2. Load VFIO.
3. Keep every function of the card awake.
4. Reserve every function for `vfio-pci`.
5. Detach the other functions (audio, USB-C), last one first. Check desktop and sound.
6. Check again that no program uses the GPU.
7. Detach the GPU from `amdgpu`. Check that the driver did not crash.
8. Attach the GPU to VFIO and switch power saving off again. Do the same for each other function.
9. Check that every function still answers, then verify.

**Back to Linux**

1. Check that no VM uses the card and that the GPU still answers.
2. Reserve every function for its Linux driver.
3. Detach the other functions, then the GPU, from VFIO.
4. Attach the GPU to `amdgpu`.
5. Wait for its display device and five seconds for the driver's self-test. Check its memory and the kernel log.
6. Attach the other functions.
7. Restore power settings, check and verify.

## Why it differs from NVIDIA

| Topic | NVIDIA | AMD | Reason |
| --- | --- | --- | --- |
| A program has the GPU open | Detaching can hang | Detaching goes ahead and cuts the program off | [`amdgpu_pci_remove`](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/amdgpu/amdgpu_drv.c) unplugs the device without waiting |
| Shared device node | `/dev/nvidiactl` and others | `/dev/kfd`, used by compute programs | One node serves every AMD GPU |
| Order of leaving | Audio moves to VFIO first, then the GPU | Everything leaves Linux, then everything joins VFIO | The other functions depend on the GPU for power; undoing is simpler until the GPU leaves |
| Power saving on VFIO | As in the verified scripts | Switched off after each attach | [VFIO allows power saving when it attaches](https://github.com/torvalds/linux/blob/master/drivers/vfio/pci/vfio_pci_core.c); one [failure report](https://lkml.iu.edu/hypermail/linux/kernel/2602.0/07758.html) shows functions that could not wake up |
| Time limit for the GPU | 15 seconds to detach, 30 to attach | 60 seconds for both | Starting can include a reset, firmware loading and three retries |
| Reset on return | None | `amdgpu` resets the GPU itself when needed | It checks for leftover firmware at start |
| GPU no longer answers | Not checked separately | Never started; reset first if that is safe | Starting a dead card is reported to freeze the computer |
| Failed start | Reported | One safe reset and one retry | |
| Health check | `nvidia-smi` | Display device, video memory, self-test, kernel log | AMD has no equivalent standard tool |
| Driver crash | Not detected separately | Treated as a hang | A crash returns an ordinary error but can leave the kernel locked |

The NVIDIA sequence itself is unchanged.

### Reset

- DynamicGPU uses only `device_specific` or `flr`, only when Linux lists it first, and only on a detached GPU.
- It never uses `bus` or `pm`. An RX 9070 XT owner reports [instability after VFIO resets the card](https://forum.proxmox.com/threads/amd-radeon-gpu-passthrough-infamous-reset-bug.186112/), with `bus` as the only method offered.
- When a VM ends, VFIO resets the card itself. Cards without their own reset need a whole-card reset, which works only if every function is on VFIO. That is why none is left behind.

### Two AMD GPUs

- Only the primary GPU's own address is detached. `amdgpu` is never unloaded, and VFIO is never told to claim a model number.
- The renderer name is the same for both GPUs, so the desktop is checked by device number.
- An `amdgpu` error on either GPU counts as a failure.
- A compute program on the host GPU also blocks switching, because `/dev/kfd` does not show which GPU it uses.

## Configurations

Nothing here is physically verified. "Accepted" means a trial is possible if every check passes.

| Configuration | Status |
| --- | --- |
| AMD processor, AMD host GPU, AMD primary GPU | Accepted |
| Intel processor, Intel host GPU, AMD primary GPU | Accepted |
| AMD processor, AMD host GPU, NVIDIA primary GPU | Accepted; uses the NVIDIA sequence |
| Two AMD cards, including identical ones | Accepted, if the host card drives the screen |
| Cards with audio, USB-C and its controller, or none of these | Accepted |
| RX 6000 and RX 7000 | Accepted; results in public reports vary |
| RX 9000 | Accepted with a warning. Owners report that it does not always return after a VM; one uses [suspend and resume](https://forum.level1techs.com/t/9070xt-passthrough-on-latest-kernels-improvements/252915) to recover it |
| RX 400, RX 500, Vega and RX 5000 | Refused unless [vendor-reset](https://github.com/gnif/vendor-reset) is installed and `device_specific` is the first reset method |
| Kernels 6.6.122–129, 6.12.67–76, 6.18.7–16 and 6.19.0–6.19.9 | Refused: detaching can freeze the computer. Found by comparing the driver source of each release |
| Integrated GPU as the primary GPU | Refused |
| Older cards on the `radeon` driver | Refused |
| `pcie_acs_override` in use | Refused: isolation cannot be trusted |
| A USB device plugged into the card | Refused until unplugged |
| A card function without a Linux driver | Refused |
| Linked GPUs (XGMI) or virtual functions in use | Refused |
| Desktops other than KDE Plasma on Wayland | Refused |

Some older cards have no on-card bridge, so DynamicGPU cannot tell whether they are integrated. On first launch, `dynamicgpu` then asks which GPU moves to the VM.

## Simulation results

26 tests cover AMD switching:

- three full round trips with two AMD GPUs, compared step by step with the sequence above
- seven card and slot layouts, including identical cards, shared and separate IOMMU groups, and a host GPU on a higher or lower bus
- AMD host with an NVIDIA primary GPU
- a refused, ignored or falsely reported change at every device step, in both directions
- a hang and an interruption at every device step
- two failures in one switch, including during rollback
- driver crashes, dead GPUs, failed and stuck resets, and a late self-test failure
- card numbers that change when the GPU returns

The code was also broken on purpose in 27 ways. The tests catch all of them.

**What this does not show:** whether a real AMD GPU lets go, resets or starts again. The simulated driver behaves as the source code suggests. Real hardware may not.

## Testing on the AMD computer

Each stage that changes something needs the owner's approval. Save all work and have a second way to reach the computer, such as SSH.

**Prepare**

1. Copy the project to the AMD computer, then build and install the package there; see [INSTALL.md](INSTALL.md#install). Do not use a package built with `-C target-cpu=native` on another computer.
2. Run `dynamicgpu discover` and `dynamicgpu check`. Both only read.
3. Run `dynamicgpu capture -o amd.json`. This snapshot can replace guesses in the simulation.
4. Follow [INSTALL.md](INSTALL.md#first-launch) to confirm the roles, set up the desktop and run every check.

**Then verify, in this order**

| # | Verify | Why |
| --- | --- | --- |
| 1 | The check passes as root with no GPU users | KWin or another program may keep the second AMD GPU open |
| 2 | Switch to VFIO and back without a VM | Detaching, power handling and restarting `amdgpu` |
| 3 | The host desktop stays smooth throughout | Both GPUs share one driver |
| 4 | The kernel log after each step | Real messages may differ from the expected ones |
| 5 | A VM session, with Windows shut down normally | The whole-card reset is the weakest point |
| 6 | A VM that is forced off | The GPU is left in an unknown state |
| 7 | Ten full cycles, then suspend and resume | Faults may build up |
| 8 | Refusal while a game or compute program runs | Such programs would be cut off |

Record the GPU model, `reset_method`, video BIOS, system firmware, kernel and `linux-firmware-amdgpu` version. One GPU model says nothing about another.

If the GPU stops answering, Linux should keep running on the host GPU. Shut the computer down fully; a restart may not be enough.
