# Two-GPU compatibility assessment

**Updated:** 2026-12-24
**Status:** hardware findings and compatibility targets. The agreed design and roadmap are in [ARCHITECTURE.md](ARCHITECTURE.md).

## 1. Scope

DynamicGPU supports computers with two GPUs.

| Role | Description |
| --- | --- |
| **Host GPU** | Usually integrated; may be discrete. Always stays with Linux and runs the desktop. |
| **Primary GPU** | The main discrete GPU. Moves between Linux and the virtual machine. |

**Platform:** Arch Linux, EndeavourOS, CachyOS and compatible Arch-based distributions.

**Out of scope:** single-GPU computers, computers without an independent host GPU, sharing a GPU between VMs, general PCI passthrough, and other distributions.

CPU vendor, host GPU vendor and primary GPU vendor are three independent facts. None may be inferred from another.

Verified history is in [VERIFICATION.md](VERIFICATION.md).

## 2. Main findings

1. **CPU vendor matters least.** Once the IOMMU is active, Linux exposes Intel and AMD platforms through the same interfaces.
2. **The primary GPU matters most.** Driver release, reset and re-initialization differ by vendor and by model.
3. **Two GPUs on one driver is a separate problem.** AMD+AMD and Intel+Intel cannot rely on unloading modules or on vendor-based desktop isolation, so DynamicGPU works per device. NVIDIA+NVIDIA is refused.
4. **The verified sequence never unloads the driver.** It unbinds one device at a time, so one GPU can be released while another stays on the same driver.
5. **The software is ready for physical tests.** AMD CPU + AMD iGPU + NVIDIA is the closest next target, because it uses the NVIDIA sequence.

## 3. CPU and platform

| Topic | Intel | AMD | Handling |
| --- | --- | --- | --- |
| IOMMU | VT-d | AMD-Vi | Common: check for populated IOMMU groups |
| Enabling it | May need `intel_iommu=on` | Expected to start when firmware enables it | Vendor-specific advice only |
| Integrated GPU address | `00:02.0` on the reference machine | Often on a higher bus, behind an internal bridge | Never identify a GPU by bus number |
| PCI domains | VMD can create domains above 16 bits | Normally `0000` | Common: accept 32-bit domains |
| IOMMU groups | Set by board and firmware | Set by board and firmware | Common: inspect each machine |

The tested Arch kernel has `CONFIG_INTEL_IOMMU_DEFAULT_ON` unset and `CONFIG_AMD_IOMMU=y`. The reference laptop works without `intel_iommu=on`, so its firmware appears to opt in. Other Intel systems may not. The AMD entries are expectations, not test results.

## 4. GPU vendors

### As host GPU

| Driver | Status | Work needed |
| --- | --- | --- |
| Intel `i915` | **Physically verified** with the scripts; Rust module passed 16 round trips | The rest of the physical test |
| Intel `xe` | Rust module simulated; the scripts accept only `i915` | Physical test |
| AMD `amdgpu` | Rust module simulated | Physical test |
| NVIDIA | Rust module simulated, for AMD and Intel primary GPUs only | Physical test |

A host GPU needs no switching implementation. It must drive the desktop, stay bound throughout, and be the only GPU the compositor opens.

### As primary GPU

| Topic | NVIDIA | AMD | Intel discrete |
| --- | --- | --- | --- |
| Host driver | `nvidia` (`nouveau` not planned) | `amdgpu` | `xe` or `i915`, by model |
| Switching implementation | Scripts, **physically verified** on one GPU; Rust module passed 16 round trips, 14 for a VM, which ran in 13 | Rust module simulated only; see [AMD_SWITCHING.md](AMD_SWITCHING.md) | Rust module simulated only; see [INTEL_SWITCHING.md](INTEL_SWITCHING.md) |
| Related functions | Audio; some cards add USB-C | Audio; some cards add USB and USB-C | Audio can be on a different bus |
| Release risk | Unbind can wait forever on an open handle | Unbind cuts programs off, and has regressed in some kernels | Unbind cuts programs off |
| Reset risk | Varies by model and GPU firmware | Varies by generation | Failures reported after VM shutdown; DG1 refused |
| Health check | `nvidia-smi`, kernel log | `amdgpu` sysfs, kernel log | `xe`/`i915` sysfs, kernel log |

**NVIDIA.** The verified result covers one laptop GPU. A kernel mailing-list report describes [some RTX 5090-class devices failing FLR at VM shutdown](https://lkml.iu.edu/2604.2/01004.html). A reviewer attributed it to [a known firmware defect](https://lkml.iu.edu/2604.2/01326.html). Verification must therefore record the GPU firmware version.

**AMD.**

- In February 2026, [rebinding a secondary Radeon froze the host](https://lkml.iu.edu/hypermail/linux/kernel/2602.0/07758.html). Comparing the driver source of each release shows the fault in 6.6.122–129, 6.12.67–76, 6.18.7–16 and 6.19.0–6.19.9. Later releases contain the fix, and DynamicGPU refuses the affected ones.
- One RX 9070 XT user reports [hangs unless `amdgpu` initializes the card before VFIO resets it](https://forum.proxmox.com/threads/amd-radeon-gpu-passthrough-infamous-reset-bug.186112/). That card offered only bus reset. This is a single forum report.
- If that holds more widely, starting on `amdgpu` and switching at runtime may suit AMD better than binding to VFIO at boot.

**Intel discrete.**

- On this kernel, the Arc A-series IDs checked are claimed by both `i915` and `xe`. The B-series IDs checked are claimed only by `xe`.
- One Arc A310 user reports the [GPU at `03:00.0` and its audio at `04:00.0`, in separate IOMMU groups](https://forum.proxmox.com/threads/troubleshooting-intel-a310-gpu-audio-passthrough-to-vm-works-gpu-crashes-after-vm-shutdown-reboot-needed.178306/). The GPU was lost after VM shutdown when both were passed through, but not when only the GPU was.
- Slot and IOMMU group alone can therefore miss related functions, and passing every function is not always the right policy.
- `xe_vfio_pci` also matches several Arc IDs. Binding must request `vfio-pci` by name.

## 5. Compatibility matrix

Each column is a separate claim. Passing one never implies another.

- **Implemented:** the required code exists.
- **Simulated:** it passed tests against recorded or synthetic hardware data.
- **Physically verified:** it passed on a real machine with that combination.

| # | CPU | Host GPU | Primary GPU | Implementations selected | Implemented | Simulated | Physically verified |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Intel | Intel iGPU | NVIDIA | intel + intel + nvidia | Scripts and Rust | Rust switching | **Scripts only**, on the reference machine; Rust: [part of the test](VERIFICATION.md#what-this-does-not-cover) |
| 2 | AMD | AMD iGPU | NVIDIA | amd + amd + nvidia | Rust | Rust switching | No |
| 3 | Intel | Intel iGPU | AMD | intel + intel + amd | Rust | Rust switching | No |
| 4 | AMD | AMD iGPU | AMD | amd + amd + amd | Rust | Rust switching | No |
| 5 | Intel | Intel iGPU | Intel discrete | intel + intel + intel | Rust | Rust switching | No |
| 6 | AMD | AMD iGPU | Intel discrete | amd + amd + intel | Rust | Rust switching | No |
| 7 | Intel | Discrete, AMD or Intel | NVIDIA | intel + host vendor + nvidia | Rust | Rust switching | No |
| 8 | AMD | Discrete, any vendor | AMD | amd + host vendor + amd | Rust | Rust switching | No |

Switching was simulated in both directions for every mix of CPU, host GPU and primary GPU vendor, with integrated and discrete host GPUs. Two NVIDIA GPUs are always refused.

Implementations are listed as platform + host + switching. Rows 2 to 8 are targets, not supported configurations. Rows with an NVIDIA primary GPU can be switched, with a notice that they are unverified. Rows with an AMD or Intel primary GPU are not supported yet and need a [trial](INSTALL.md#testing-cards-that-are-not-supported-yet).

| # | Planned in step | Main obstacles |
| --- | --- | --- |
| 1 | 2 | The rest of the physical test of the Rust modules |
| 2 | 3 | Physical test |
| 3 | 4 | Physical test of AMD release and reset |
| 4 | 4 | Physical test of AMD release and reset; one driver on both GPUs |
| 5 | 5 | Physical test of Intel release and reset; separate audio; possible shared driver |
| 6 | 5 | Physical test of Intel release and reset; separate audio |
| 7 | 6 | Physical test; NVIDIA + NVIDIA is refused |
| 8 | 6 | Physical test; shared driver if the host is AMD |

### Conditions every combination must meet

- The host GPU drives the display the user needs while the VM runs.
- The IOMMU group contains nothing unrelated to the primary GPU.
- The compositor was started without opening the primary GPU.
- The primary GPU survives release, reset and rebind.

Monitors wired to the primary GPU are unavailable to an isolated host desktop. Laptops with a MUX must route the panel to the host GPU.

## 6. Older code

### Can be shared

| Code | Notes |
| --- | --- |
| `discovery/drm.rs`, `discovery/iommu.rs`, `discovery/sysfs.rs` | Generic kernel interfaces |
| Most of `discovery/pci.rs` | Except companion functions and module guessing |
| Bind and unbind helpers in `reports/r0/` | Hang detection, `driver_override`, power-state restore, rollback |

### Older code with fixed assumptions

Core paths are relative to `crates/dynamicgpu-core/src/`. The current modules avoid these assumptions. The older code below still has them, and is used only by the hidden reset and diagnostic commands.

| Location | Assumption | Replacement |
| --- | --- | --- |
| `reset/mod.rs:35-37` | GPU and audio at `02:00.0` and `02:00.1` | Selected primary GPU |
| `reset/verification.rs:72, 319-320` | The same addresses in matching and log filters | Selected primary GPU |
| `types.rs:8-16` | NVIDIA, nouveau or VFIO owners | Any driver (the 16-bit PCI domain limit is fixed) |
| `report.rs:308` | Only NVIDIA GPUs are targets | Any display-class GPU |
| `discovery/pci.rs`, companion lookup | NVIDIA audio only | Related-device rules in [ARCHITECTURE.md](ARCHITECTURE.md#related-devices) |
| `reset/resources.rs` | Fixed session facts; release is always "no" | Live holder scan |
| `reset/preflight.rs:84-155` | NVIDIA, `nvidia-smi` and FLR required | Shared checks, plus the NVIDIA module |
| `reset/preflight.rs:186-193` | `nvidia_modeset` must have no references | Per-device holder check |
| `reset/executor.rs:162-167, 365` | NVIDIA defaults and vendor check | Recorded original drivers |
| `reset/executor.rs:373-411` | Unloads NVIDIA modules system-wide | Not carried over; the verified sequence detaches devices only |
| `reset/verification.rs:104-111, 145-228` | NVIDIA health rules; first GPU only | NVIDIA module, by PCI address |
| `reports/r0/_run_*.sh` | Addresses, group 12, card numbers, `i915`, Arrow Lake renderer, audio names | Kept unchanged as the reference; the Rust modules use discovered values |
| `host/boot-isolation/initrd/dynamicgpu-vfio-verify` | `i915` host and exactly two devices | Recorded machine profile |
| `host/boot-isolation/initrd/dynamicgpu-vfio-ids` | Selects by device ID | Select by PCI address, so identical GPUs stay separate |
| `host/r0/` | Intel Vulkan and EGL, Plasma, SDDM | `dynamicgpu setup` writes settings for the detected GPU |

### Correctly vendor-specific

| Component | Specific to |
| --- | --- |
| `discovery/nvidia.rs` | NVIDIA |
| `nvpcf-proxy/` and the guest ACPI tables | NVIDIA laptops; Lenovo in the current form |

## 7. Arch-based differences to check

- Initramfs tool: mkinitcpio or dracut. Runtime switching should need neither.
- Kernel variants, including CachyOS kernels with different patches or built-in modules.
- NVIDIA packaging: prebuilt or DKMS modules.
- Bootloader, only if a kernel parameter is needed.

## 8. Testing

### Simulated tests

Current tests cover discovery, role choice, implementation selection and refusals for all eight rows, including identical GPUs, shared IOMMU groups and split audio. Most use synthetic layouts based on public reports and expected hardware design; one replays a redacted snapshot of the reference machine. They also cover switching, failures and rollback for [NVIDIA](NVIDIA_SWITCHING.md#what-the-simulation-covers), [AMD](AMD_SWITCHING.md#simulation-results) and [Intel](INTEL_SWITCHING.md#simulation-results). They cannot show that a GPU resets or re-initializes.

### Physical test, required for every combination

1. Discovery identifies both roles, all related devices and the right implementations.
2. Release and rebind without VFIO.
3. Bind to VFIO and return, without a VM.
4. Complete a VM session in which the guest uses the GPU, then return to the host.
5. Repeat for ten cycles, covering shutdown from inside the guest and from the host.
6. Confirm that the desktop processes survive, host rendering works on the returned GPU, and the kernel log is clean.
7. Request a switch while the GPU is in use and confirm that it is refused.
8. While the GPU is on VFIO, confirm that `systemctl suspend`, the desktop's menu and closing the lid do not suspend the computer.
9. Suspend and resume after returning.

Record the GPU model and firmware, system firmware, kernel, driver and desktop.

### Additional requirements by combination

| # | Also test |
| --- | --- |
| 1 | Regression against the reference; then an `xe` host and another NVIDIA model |
| 2 | Host rendering stays on the AMD iGPU; IOMMU active with no Intel parameter |
| 3 | Each AMD generation separately; abrupt guest shutdown |
| 4 | Host iGPU unaffected while the other `amdgpu` device unbinds; no host handles on the primary GPU |
| 5 | `i915` and `xe` host pairings; audio passed and not passed |
| 6 | Audio passed and not passed; repeated VM shutdown |
| 7 | AMD and Intel host cards |
| 8 | Different-vendor host first; then AMD+AMD, including identical models |

## 9. Limits software cannot remove

- Reset defects in GPU hardware or firmware.
- IOMMU grouping chosen by the board.
- Monitor ports and laptop panels wired to the primary GPU.
- Driver regressions between kernel releases.
- A stuck driver unbind, which may require a reboot.

When one of these applies, DynamicGPU must name it and refuse before touching the device.
