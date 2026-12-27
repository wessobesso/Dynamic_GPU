# Architecture

**Agreed:** 2026-12-20
**Updated:** 2026-12-24
**Status:** steps 1 to 5 of the roadmap are implemented. NVIDIA switching has completed 16 round trips on one laptop, 14 of them for a VM, which ran in 13; the rest has passed simulated tests only. Each physical test needs separate approval.

This is the authoritative architecture and roadmap. Hardware findings and the compatibility matrix are in [COMPATIBILITY.md](COMPATIBILITY.md). What works today is in [VERIFICATION.md](VERIFICATION.md).

## Overview

DynamicGPU supports two-GPU computers on Arch Linux and Arch-based distributions. The host GPU always runs the Linux desktop. The primary GPU moves between Linux and a virtual machine without a reboot or logout.

Each GPU vendor has its own complete switching implementation. DynamicGPU detects the hardware, selects the implementation, and supervises it.

```text
DynamicGPU: detect → select → check → run → confirm
│
├─ platform/     intel, amd            Is the computer ready?
├─ host/         intel, amd, nvidia    Keep the desktop on this GPU
├─ switching/    nvidia, amd, intel    Move this GPU to the VM and back
├─ offload/      nvidia                Let programs use this GPU while Linux has it
└─ shared/       Operations that are truly identical
```

These are Rust modules in `dynamicgpu-core`. There is no plugin system. Intel platform, Intel host and NVIDIA switching have completed 16 round trips on the reference laptop. Everything else has only run in simulation.

## Parts

| Part | Responsible for | Not responsible for |
| --- | --- | --- |
| **Discovery** | CPU, both GPUs, drivers, PCI topology, IOMMU groups, related devices, displays | Changing anything |
| **Platform** | IOMMU and firmware readiness, with advice for fixing it | Switching |
| **Host GPU** | Keeping the desktop on the host GPU and confirming its health | The primary GPU |
| **Switching** | Release, handover, reset policy, return, health check and recovery | Choosing the device |
| **Offload** | The settings that send one program's rendering to the primary GPU, per vendor, and for all programs opened from the desktop ([OFFLOAD.md](OFFLOAD.md)) | Checks, lock and tracking, which are shared |
| **Shared** | Small operations called by the parts above | Deciding the order of steps |

The three implementation types are selected independently. There is never one implementation per full CPU and GPU combination.

## Discovery and selection

1. **Discover** the hardware from Linux. No address, model or card number is built in.
2. **Propose roles.** With one integrated and one discrete GPU, the integrated one is the host. With two discrete GPUs, the one driving the screen is the host. Otherwise the user chooses. The user always confirms.
3. **Save the roles** by model and slot position, not by bus or card number. Ask again if the hardware changes or the result is ambiguous.
4. **Select** one platform, one host and one switching implementation by vendor, driver and model.
5. **Check** the match against the tested hardware and known problems.

Example, for the reference machine:

```text
Platform:  intel
Host:      intel
Switching: nvidia
```

| Match | Result |
| --- | --- |
| Physically verified setup | Selected automatically |
| The switching code has moved a real GPU (NVIDIA), but this model or combination is unverified | Allowed if every safety check passes. The user is told first, and types `yes` |
| The switching code has only been simulated (AMD, Intel) | Not supported yet. Only an explicit [trial](INSTALL.md#testing-cards-that-are-not-supported-yet) runs it |
| No implementation, or a known problem | Refused, with the reason |

DynamicGPU never substitutes another vendor's implementation. Tested parts do not make a tested combination.

**Software updates.** A change to the kernel, GPU driver, system firmware, video BIOS or GPU firmware package means that a verified setup counts as unverified until it is tested again. Switching stays possible, with a notice. A value that cannot be read counts as changed.

**Simulated data** can never count as verified, whatever else matches.

**One package.** Until 2026-12-24, switching was a build option (`physical-switching`) and a separate package. Now every build contains it, and what may run is decided by the table above. The registry in `selection.rs` says which parts have run on real hardware; it must match [VERIFICATION.md](VERIFICATION.md), and a test fails if it claims more.

## Switching implementations

Each vendor module is independently maintained and controls its own sequence. It provides:

- a readiness check
- a switch to the VM
- a switch back to the host
- a health check and recovery
- its tested models and known problems

NVIDIA, AMD and Intel may use different steps, order, reset policy and related-device handling.

The NVIDIA module is ported from `reports/r0/`, which remains the reference for verified behavior:

1. Check the desktop, the GPU's users and the current drivers.
2. Record the original state.
3. Detach the audio function, then the GPU, and attach each to VFIO.
4. Confirm both devices and the desktop.
5. On return, attach the GPU to its host driver first, then the audio function.
6. Restore the recorded state and confirm health.

It detaches individual devices and never unloads NVIDIA modules. Details and differences from the scripts are in [NVIDIA_SWITCHING.md](NVIDIA_SWITCHING.md).

The AMD and Intel modules have their own sequences, described in [AMD_SWITCHING.md](AMD_SWITCHING.md) and [INTEL_SWITCHING.md](INTEL_SWITCHING.md).

## Shared code

Shared code is limited to operations that are genuinely identical:

- reading PCI, IOMMU, driver and display information
- finding processes that use a device
- finding programs started with `dynamicgpu run`, by the mark they inherit
- attaching and detaching one device, with stuck-driver protection
- saving and restoring original state
- resetting one detached device, once the vendor module has approved the method
- recognising a dead device or a crashed driver
- locking and logging

Move code into `shared/` only when a second vendor needs exactly the same operation. Code that needs vendor exceptions belongs in the vendor module.

## Safety rules

These apply to every implementation and cannot be overridden by one:

- Only the confirmed primary GPU and its approved related devices can be changed.
- Refuse if the device group contains unrelated hardware.
- Refuse if the GPU is in use, or if that cannot be determined.
- Refuse to move the GPU to the VM while programs started with `dynamicgpu run` are running.
- Run one switch at a time.
- Block sleep before the first change, and until the GPU's return to Linux is verified. The block must outlive a crash.
- Confirm the result independently of the implementation.
- A VM may start only when every part of its GPU is on VFIO. libvirt asks DynamicGPU first.
- Before the first change, ask only known driver services and the sound server to let go, and undo that when the GPU is back. Then nothing at all may have it open.
- Never kill processes or force a stuck driver. Stop and report that a reboot is needed.
- Failures before release change nothing. Later failures attempt a return to the host.

## Related devices

Discovery starts with the GPU and its slot functions. It adds linked devices, IOMMU group members, and devices behind the same on-card PCIe switch.

All functions of the GPU move with it, and so does the separate audio device of an Intel card. Anything else makes the GPU unsuitable, because it is unclear whether it belongs to the card. Which moved devices the VM receives is decided in the VM's own configuration.

## Host desktop

The desktop must start on the host GPU only, so first-time setup needs one logout. Only KDE Plasma on Wayland is supported. Monitors wired to the primary GPU are unavailable to that desktop.

Two GPUs may share one driver. KWin is tied to the host GPU by its PCI address, and checks compare device numbers, not names. Two NVIDIA GPUs are the exception and are refused: their driver shares one control device, so a desktop on one GPU looks like a user of the other.

## Adding hardware

| New hardware | Work |
| --- | --- |
| Another model from a supported vendor | Physical test; a model-specific exception only if needed |
| New CPU platform | Platform module and physical test |
| New host GPU vendor | Host module and physical test |
| New primary GPU vendor | Switching module and physical test |
| New mix of existing parts | Usually no new code; physical test still required |

## Roadmap

| Step | Work | Complete when |
| --- | --- | --- |
| **1. Discovery and selection** (implemented) | Any-vendor discovery, role confirmation, implementation selection, readable refusals; redacted reference-machine fixture | All matrix rows are identified correctly in simulation, and the reference machine is identified correctly. Read-only. |
| **2. NVIDIA switching in Rust** (simulated; physical test partly done) | Port the verified scripts, with the Intel platform and Intel host modules they depend on; replace the faulty preflight and log fallback; check installer placeholders | The Rust implementation passes the full physical test on the reference machine |
| **3. AMD platform and host GPU** (simulated; physical test pending) | AMD platform and `amdgpu` host modules, reusing NVIDIA switching | AMD CPU + AMD host + NVIDIA passes on real hardware |
| **4. AMD primary GPU** (simulated; physical test pending) | AMD switching module; per-device isolation for AMD + AMD | Each claimed model and combination passes on real hardware |
| **5. Intel discrete primary GPU** (simulated; physical test pending) | Intel switching module, including separate audio devices | Each claimed model and combination passes on real hardware |
| **6. Broader testing** (NVIDIA host module simulated) | More models, discrete host GPUs, `xe` hosts, EndeavourOS and CachyOS | Results are recorded for each tested setup |

What remains is physical testing. Steps 3 to 6 need matching hardware.

The `reports/r0/` scripts stay unchanged until step 2 is physically verified. After that, retiring them is a separate decision. Their paths, logs and exit codes need not be reproduced by the Rust version.

## Current code

| Crate | Role today |
| --- | --- |
| `dynamicgpu-core` | Discovery, roles, implementation selection, switching, setup, status and reset diagnostics |
| `dynamicgpu-cli` | The `dynamicgpu` command; see [USAGE.md](USAGE.md) |

| Module | Role |
| --- | --- |
| `hardware/` | Finds the CPU, GPUs, related devices and GPU users |
| `roles.rs` | Suggests, checks and stores GPU roles |
| `role_setup.rs` | Asks the user to confirm the roles and saves them: the first-launch screen and `roles confirm`. Never touches a device |
| `selection.rs` | Matches implementations, lists obstacles and holds the switching gate |
| `status.rs` | Shows who has each GPU and what to do next |
| `menu.rs` | The numbered terminal menu. Shows the state and calls `assistant` and `switching`; changes nothing itself |
| `setup.rs` | Checks the system and whether the settings are active; writes, updates and removes DynamicGPU's own files |
| `assistant.rs` | The guided setup behind the first launch, choice 3 and `setup install`: explains, asks, writes, restarts libvirt if needed, and checks again |
| `welcome.rs` | The overview, steps and compatibility result of the first launch |
| `readiness.rs` | Joins `setup` and `selection` into one verdict: ready, ready but not verified, not supported yet, or blocked |
| `requirements.rs` | The one list of what DynamicGPU needs at run time: required, optional, and tools only one operation or diagnostic uses. The first-launch setup screen. Installs only through pacman, after a typed "yes"; never updates the system |
| `shared/release.rs` | Pauses driver services and reserves the GPU's audio card before a switch, and undoes both; used by `switching/mod.rs`, not by the vendor modules |
| `sleep.rs` | Blocks sleep while the GPU is away; used by `switching/mod.rs`, not by the vendor modules |
| `switching/automation.rs` | The interface for programs: reads `--authorize`, runs the same switch, and builds the one JSON response; see [INTEGRATION.md](INTEGRATION.md) |
| `vm_guard.rs` | Tells libvirt whether a VM may start |
| `capture.rs` | Writes a redacted hardware snapshot for tests |

Confirmed roles are stored in `/var/lib/dynamicgpu/roles.json`. The switching modules are listed in [NVIDIA_SWITCHING.md](NVIDIA_SWITCHING.md#parts) and [AMD_SWITCHING.md](AMD_SWITCHING.md#parts); Intel switching is `switching/intel.rs`.

The older reset commands are hidden, refuse to run on any computer but the reference laptop, and cannot reset anything unless built with the `reset-diagnostics` feature, which no package has. Their preflight also cannot pass while `nvidia_drm` is loaded. The reset code contains fixed PCI addresses and NVIDIA-only checks, listed in the [inventory](COMPATIBILITY.md#6-older-code).

Read-only commands need no special privileges. Anything that changes a device needs root and explicit confirmation: a typed `yes` from a person, or `--authorize <command>:<primary GPU address>` from a program, which is compared with the confirmed primary GPU under the switch lock.

## Optional components

Boot-time isolation (`host/boot-isolation/`) and laptop guest fixes (`nvpcf-proxy/`, guest ACPI tables) are not part of the core design. Runtime switching must not depend on boot isolation.

## Earlier designs

Earlier phase documents and reports are kept as historical records in [history](https://github.com/wessobesso/Dynamic_GPU/blob/v1.0/docs/history/README.md). Where they disagree with this file, this file wins.
