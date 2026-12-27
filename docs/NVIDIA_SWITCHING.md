# NVIDIA switching in Rust

**Updated:** 2026-12-27
**Status:** implemented and simulated. By 2026-12-26 it completed 16 round trips on the reference laptop, 14 of them for a Windows 11 VM, which ran in 13; see [VERIFICATION.md](VERIFICATION.md#switches-with-this-program). **Not verified yet:** that needs the rest of the [full test](COMPATIBILITY.md#8-testing).

This is roadmap step 2. The scripts in `reports/r0/`, which it is based on, are unchanged.

## Parts

Paths are relative to `crates/dynamicgpu-core/src/`.

| File | Role |
| --- | --- |
| `switching/mod.rs` | Decides whether a switch may start, keeps the record, judges the result |
| `switching/nvidia.rs` | The complete NVIDIA sequence, in both directions, and its rollback |
| `switching/verify.rs` | Discovers the hardware again and compares it with what was approved |
| `platform/intel.rs` | Confirms that VT-d is isolating devices |
| `host/intel.rs` | Confirms that the Plasma desktop and sound stay off the primary GPU |
| `shared/` | Attach, detach, settings, hang detection, lock and record |
| `live.rs` | The only code that can reach the real system |

## Sequence

The order of every change is the same as in the scripts. The tests compare it line by line.

**To the VM side:** check everything → load VFIO → block sleep → pause driver services and reserve the GPU's audio card → confirm that nothing uses the GPU → reserve the devices for VFIO → keep them awake → move the audio function → check the desktop → move the GPU → check and verify.

**Back to Linux:** check that no VM uses the GPU → reserve the devices for their Linux drivers → keep them awake → detach audio, then the GPU → attach the GPU → wait for its display device → `nvidia-smi` → attach audio → restore power settings → check and verify → start the paused services.

Other functions of the same GPU, such as USB-C, move together with audio. A GPU without them works too.

DynamicGPU does not start or stop the VM. It never unloads NVIDIA modules or resets the GPU.

## When something fails

| Situation | Result |
| --- | --- |
| A check fails before any change | Refused; the GPU is untouched |
| A step fails on the way to the VM side | Everything returns to Linux and is verified |
| That return fails, or a normal return fails | Reported as "needs attention"; no more switching until a restart |
| A driver hangs | Everything stops at once; only a restart clears it |
| DynamicGPU is interrupted | The next run notices and refuses until a restart |

Progress is saved in `/var/lib/dynamicgpu/switch.json`, with a log for each switch in `logs/`.

## Differences from the scripts

| Scripts | Rust | Reason |
| --- | --- | --- |
| Fixed addresses, group, card numbers and process IDs | Discovered for each run | Not tied to one computer |
| After the GPU has been detached, a failure stops and advises a reboot | Tries the normal return sequence, unless a driver hangs | Required by the safety rules. **This path has never run on real hardware.** |
| The restore script retries the audio driver even after a hang | Retries only after an ordinary error | Writing again after a hang is unsafe; the cycle script also stops |
| After a driver crash, continues or rolls back | Stops at once, as after a hang | A crashed driver leaves locks behind, so another write can hang |
| Checks for a running VM once on the way back | Checks again just before taking the GPU from VFIO | A VM may have started meanwhile, and detaching its GPU would hang |
| Does not block sleep | [Blocks it](USAGE.md#sleep-protection) until the GPU is verified back on Linux | Sleeping with the GPU away could crash the computer |
| Need `nvidia-powerd` off and a hand-made WirePlumber rule | Pauses driver services, and reserves the audio card through `ReserveDevice1` | Both keep the GPU open on a usual installation |
| Looks for GPU users once | Looks again just before detaching the GPU | A program may have opened it meanwhile, which can hang the driver |
| Finds users by device path | Finds them by device number, including all shared NVIDIA nodes, and refuses if any process cannot be inspected | Stricter |
| Renderer must be "Mesa Intel(R) Graphics (ARL)" | Any Intel renderer, on `i915` or `xe` | Not tied to one CPU |
| Follows the newest KWin process | Follows the oldest one of the desktop user | Nested KWin windows start later |
| Sound must come from the built-in audio chip | Sound must not come from the primary GPU | USB and Bluetooth outputs are fine |
| The forced driver must match a recorded value | It may also be unset | True on a computer that never switched |
| Does not look at the card's USB-C port | Refuses while something is plugged into it | It would be cut off from Linux |
| Final checks differ between scripts | Always uses the stricter set from the cycle script | Catches a GPU that returned in a bad state |

Not carried over: the three-second wait while detached, the optional `nvidia-smi` call while on VFIO, and the scripts' log format and exit codes.

## Protection against accidental use

- Only `LiveSystem::physical` can write to a device. It is created after a typed `yes`, or a valid authorization from a program, and only as root. Checks use `LiveSystem::read_only`, which cannot write.
- Unverified hardware is named before the question.
- Every other condition in [ARCHITECTURE.md](ARCHITECTURE.md#discovery-and-selection) still applies.

## What the simulation covers

- Three full cycles on the reference computer, checked against the script order.
- Refusal of hardware with a known fault, also when only checking.
- A refused, ignored or falsely reported change at each device step, in both directions.
- A hang at each device step. The simulation fails the test if anything is changed afterwards.
- Two failures in one switch, including during rollback.
- Each question to the system failing in turn.
- An interruption at each device step on the way to the VM side.
- `nvidia-powerd` and WirePlumber letting go, refusing to, and coming back after a switch or a rollback.
- A program opening the GPU, KWin restarting, and sound disappearing in mid-switch.
- NVIDIA GPUs without audio, at other addresses and with USB-C functions, and an `xe` host GPU.

Every simulated write is also checked to touch only the primary GPU's own functions.

## What it cannot show

The simulated kernel behaves as the scripts' logs say it should. Only real hardware can show:

- that the NVIDIA driver lets go and starts again when driven by this code
- that rollback works after the GPU has been detached
- real hang behavior, including whether the stuck write is left alone correctly
- real timing, power states and kernel messages
- that a VM can use the GPU after a Rust switch
- that commands run as the desktop user work when DynamicGPU runs as root
- that Ctrl+C or a closed terminal does not interrupt a switch

The 16 round trips on the reference laptop have shown that the driver lets go and starts again, that a VM runs with the GPU after a switch, and that the commands run as the desktop user work. The other points are still open.

## Before and during a physical test

Each stage needs the owner's approval.

1. Confirm the roles: `dynamicgpu` asks on first launch.
2. Run `sudo dynamicgpu switch-to-vm --check`. It changes nothing and covers the root-only checks.
3. Save all work and have a second way to reach the computer.
4. Switch to VFIO and back without a VM.
5. Repeat with a VM session, then follow the [physical test](COMPATIBILITY.md#8-testing).
6. Test refusal while a program uses the GPU.

The scripts and the Rust version do not know about each other. Return the GPU with the same tool that moved it.
