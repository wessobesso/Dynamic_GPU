# Switching from another application

This page is for programs, such as a virtual machine manager, that switch the GPU through DynamicGPU. People use the terminal commands in [USAGE.md](USAGE.md).

**Status.** This interface has been tested on simulated computers only. The switch behind it has completed two round trips on real hardware, both started by a person: one with the commands, one from the menu. See [VERIFICATION.md](VERIFICATION.md).

## Terminal and application use

| | Terminal (people) | Application (programs) |
| --- | --- | --- |
| Command | `switch-to-vm`, `switch-to-host` | The same, with `--json --authorize …` |
| Confirmation | Types `yes` after reading the roles | `--authorize <command>:<primary GPU address>` |
| Output | Progress lines, then `Done.` or an error | Exactly one JSON object on standard output |
| Standard input | Read for the answer | Never read |
| Exit code | 0 or 1 | One per result; see [Exit codes](#exit-codes) |

Both run the same switch: the same checks, trial rule, lock, sleep block, verification, rollback, record, and log. The JSON mode only replaces the question and the text.

## Commands

```bash
# Look: every check of a real switch, without changing anything. No authorization needed.
dynamicgpu switch-to-vm --check --json
dynamicgpu switch-to-host --check --json

# Switch: as root. --trial only for AMD and Intel GPUs.
dynamicgpu switch-to-vm --json --authorize switch-to-vm:0000:02:00.0 [--trial]
dynamicgpu switch-to-host --json --authorize switch-to-host:0000:02:00.0
```

| Option | Meaning |
| --- | --- |
| `--json` | Never ask; print one JSON object for every outcome, including errors |
| `--authorize <command>:<address>` | Allows this switch of this GPU. Needs `--json` |
| `--trial` | Agree to test a GPU vendor that is not supported yet (AMD, Intel). Not needed for NVIDIA |
| `--check` | Run the checks only. Changes nothing |
| `--state-dir` | Only with `--check`, as for people |

A real switch also needs what it needs for people: root and the default state directory. Without root, the answer is `result: "refused"` and `error.code: "needs_root"`, after checking the authorization.

## Authorization

The value is the command and the address of the primary GPU that the program expects to move, separated by a colon:

```text
switch-to-vm:0000:02:00.0
```

- The address is the `primary` field of `dynamicgpu check --json`, or the GPU whose `role` is `primary` in `dynamicgpu status --json`.
- It is read before anything else. A missing value, or one that is not of this form, or that names the other command, is refused with exit code 3. Nothing is looked at.
- The address is compared with the confirmed primary GPU after the switch lock is taken, so the roles cannot change in between. Another GPU is refused with exit code 3 and `authorization.state: "mismatch"`. Nothing is changed.
- With `--check`, an authorization is optional. If given, it is checked the same way, so a program can test it in advance.

The authorization is a deliberate confirmation that cannot be given by accident, like the typed `yes`. It is not a security boundary: only root can switch, and root could switch anyway. The program that runs DynamicGPU is responsible for asking its user before it authorizes a switch, for example with `pkexec`.

None of the checks can be skipped through this interface. GPU roles must be confirmed (`dynamicgpu` asks on first launch), hardware that DynamicGPU rules out is refused, GPUs that are not supported yet need `--trial`, and an unfinished earlier switch blocks both directions.

## Response

Standard output holds exactly one JSON object, pretty-printed, for every outcome. Standard error stays empty unless the program itself cannot start. Every response has every field below; fields that do not apply are `null`, `false`, or empty.

| Field | Type | Meaning |
| --- | --- | --- |
| `schema` | string | `"dynamicgpu.switch.v1"`. Changes only with an incompatible format |
| `operation` | string | `"switch-to-vm"` or `"switch-to-host"` |
| `check_only` | bool | `--check` was given |
| `trial` | bool | `--trial` was given |
| `authorization.state` | string | `accepted`, `not_required` (a check without one), `missing`, `invalid`, `mismatch`, or `not_checked` (the switch stopped before the GPU could be compared, for example because the roles are not confirmed) |
| `authorization.accepted` | bool | `true` only for `accepted` |
| `authorization.gpu` | string or null | The address the authorization names |
| `authorization.message` | string or null | Why it was not accepted |
| `result` | string | See [Results](#results) |
| `started` | bool | DynamicGPU passed the last check and saved its record; changes to the GPU may have followed |
| `succeeded` | bool | `completed` and the saved record agrees, or `ready` for a check |
| `exit_code` | number | The process exit code |
| `error` | object or null | `code`, `message` (the first reason) and `details` (every reason). `null` on success |
| `verification.performed` | bool | The result was checked by a fresh look at the hardware |
| `verification.passed` | bool or null | Its result. `null` if not performed |
| `verification.problems` | strings | Every difference it found |
| `rollback.attempted` | bool | A failed switch to the VM side was undone |
| `rollback.succeeded` | bool or null | The GPU is back on Linux, verified. `null` if not attempted |
| `rollback.problems` | strings | What the rollback's verification found |
| `hardware_status` | string or null | The status of `check --json` that decided whether a switch may start: `verified`, `unverified`, `revalidation_required`, `experimental` (not supported yet), `unsupported`, … |
| `assignment.gpu` | string or null | The confirmed primary GPU |
| `assignment.owner` | string or null | Who has it now: `linux`, `vfio`, `vm`, `mixed`, `nobody` |
| `assignment.drivers` | array | `[address, kind, driver]` for every moved device |
| `record.position` | string or null | DynamicGPU's saved record after the command: `host`, `moving`, `vm`, `needs_attention`, `reboot_required`, or `null` if nothing was recorded this boot |
| `record.milestone` | string or null | The last step recorded |
| `record.switching_now` | bool | Another DynamicGPU command holds the lock |
| `status` | object or null | The full `dynamicgpu status --json`, read after the command |
| `status_error` | string or null | Why `status` could not be read |
| `log_file` | string or null | The log of this switch |
| `advice` | strings | What a person should do next, from `status` |

`assignment`, `record` and `status` are read afresh after the lock is released, so they show the same as a following `dynamicgpu status --json`. They are `null` only if DynamicGPU stopped before looking at anything (exit codes 2 and 3).

### Results

| `result` | Meaning | GPU changed? |
| --- | --- | --- |
| `ready` | `--check`: every check passed | No |
| `completed` | Switched, verified, and recorded | Yes |
| `refused` | A check failed, or the request was not allowed | No |
| `unauthorized` | The authorization is missing, invalid, or for another GPU | No |
| `usage` | The command line could not be understood | No |
| `rolled_back` | The switch failed, and the GPU is back on Linux, verified | Back where it was |
| `needs_attention` | The switch or its rollback failed. A person must look | Unknown |
| `reboot_required` | A driver is stuck. Restart the computer | Unknown |
| `interrupted` | DynamicGPU stopped part-way with an internal error | Unknown; see `record` |

A `completed` result whose record does not show the requested side (`vm` or `host`) is not a success: `succeeded` is `false`, `error.code` is `record_mismatch`, and the exit code is 5.

### Error codes

| `error.code` | Meaning |
| --- | --- |
| `authorization` | Missing, invalid, or for another GPU |
| `usage` | Unknown option or missing value, or `--state-dir` without `--check` |
| `busy` | Another DynamicGPU command is running |
| `roles_unconfirmed` | The GPU roles are not confirmed, or no longer match the hardware |
| `not_allowed` | DynamicGPU does not allow this hardware now; see `hardware_status` and `error.details` |
| `needs_root` | Not started as root |
| `not_available` | No implementation exists |
| `wrong_position` | The GPU is already there, or DynamicGPU did not move it |
| `unfinished` | An earlier switch was interrupted or did not finish cleanly |
| `preflight` | A check before the first change failed, for example a program using the GPU, a program started with `dynamicgpu run`, or a running VM |
| `system` | DynamicGPU could not read or save what it needs, or could not keep the computer awake |
| `switch_failed` | The switch failed after it had started; see `rollback` |
| `driver_stuck` | A kernel write did not return |
| `interrupted` | An internal error stopped DynamicGPU |
| `record_mismatch` | The result was verified but not recorded |

The messages are for people and may change. Programs decide by `result`, `error.code` and the exit code.

## Exit codes

| Code | `result` |
| --- | --- |
| 0 | `completed` with `succeeded: true`, or `ready` |
| 1 | `refused` |
| 2 | `usage` |
| 3 | `unauthorized` |
| 4 | `rolled_back` |
| 5 | `needs_attention`, or `completed` with `record_mismatch` |
| 6 | `reboot_required` |
| 7 | `interrupted` |

Without `--json` the exit codes stay as before: 0 for success, 1 for any failure, 2 for a wrong command line.

## Examples

A switch to the VM side (`status` shortened):

```console
$ sudo dynamicgpu switch-to-vm --json --authorize switch-to-vm:0000:02:00.0
{
  "schema": "dynamicgpu.switch.v1",
  "operation": "switch-to-vm",
  "check_only": false,
  "trial": false,
  "authorization": { "state": "accepted", "accepted": true, "gpu": "0000:02:00.0", "message": null },
  "result": "completed",
  "started": true,
  "succeeded": true,
  "exit_code": 0,
  "error": null,
  "verification": { "performed": true, "passed": true, "problems": [] },
  "rollback": { "attempted": false, "succeeded": null, "problems": [] },
  "hardware_status": "unverified",
  "assignment": {
    "gpu": "0000:02:00.0",
    "owner": "vfio",
    "drivers": [["0000:02:00.0", "GPU", "vfio-pci"], ["0000:02:00.1", "audio", "vfio-pci"]]
  },
  "record": { "position": "vm", "milestone": "GPU on VFIO", "switching_now": false },
  "status": { "gpus": [ … ], "recorded": "vm", … },
  "status_error": null,
  "log_file": "/var/lib/dynamicgpu/logs/2026-12-20T20:30:27-05:00.log",
  "advice": ["The GPU is ready for a VM, or to return: switch-to-host"]
}
$ echo $?
0
```

A switch without an authorization. Nothing was looked at:

```console
$ sudo dynamicgpu switch-to-host --json
{
  "schema": "dynamicgpu.switch.v1",
  "operation": "switch-to-host",
  …
  "authorization": {
    "state": "missing",
    "accepted": false,
    "gpu": null,
    "message": "A switch without a terminal needs --authorize switch-to-host:<primary GPU address>."
  },
  "result": "unauthorized",
  "started": false,
  "succeeded": false,
  "exit_code": 3,
  "error": { "code": "authorization", "message": "A switch without a terminal needs --authorize switch-to-host:<primary GPU address>.", "details": [ … ] },
  "assignment": null,
  "record": null,
  "status": null,
  …
}
```

A failed switch that was undone:

```json
{
  "result": "rolled_back",
  "started": true,
  "succeeded": false,
  "exit_code": 4,
  "error": {
    "code": "switch_failed",
    "message": "0000:02:00.0 should be on vfio-pci but has no driver.",
    "details": ["0000:02:00.0 should be on vfio-pci but has no driver."]
  },
  "rollback": { "attempted": true, "succeeded": true, "problems": [] },
  "assignment": { "gpu": "0000:02:00.0", "owner": "linux", "drivers": [["0000:02:00.0", "GPU", "nvidia"], ["0000:02:00.1", "audio", "snd_hda_intel"]] },
  "record": { "position": "host", "milestone": "original settings restored", "switching_now": false }
}
```

These responses were produced on the simulated reference computer.

## How an application should use it

1. **Look.** Run `dynamicgpu check --json` and `dynamicgpu status --json` as the user. Show the roles, the selected implementations, `status`, and its `reasons`. Optionally run `switch-to-vm --check --json` as root for every check of a real switch.
2. **Ask.** Show the user what will move and, if `status` is `unverified` or `revalidation_required`, that this exact hardware is not verified. If it is `experimental`, say that it is not supported yet and may freeze the computer, and use `--trial` only if the user insists. Only then build the authorization from the `primary` address you showed.
3. **Run** `switch-to-vm --json --authorize switch-to-vm:<address>` as root, for example through `pkexec`. Read standard output to its end and parse it as one JSON object.
4. **Decide** by `result` and the exit code. Treat only `succeeded: true` as success, and check `assignment.owner` (`vfio`) before starting the VM. DynamicGPU's own VM guard also refuses a VM whose GPU is not fully on VFIO.
5. **Return** the GPU with `switch-to-host --json --authorize switch-to-host:<address>` after the VM has stopped. Always return it with the same tool that moved it; the record of the older scripts is separate.

Rules:

- **Never kill a running switch**, also after a long wait. An interrupted driver change can block the kernel. Show that it is still running instead.
- **Do not retry automatically** after `needs_attention`, `reboot_required` or `interrupted`. Show `error.details` and `advice`, and let a person decide. DynamicGPU refuses both directions until the problem is resolved.
- `busy` means another DynamicGPU command is running. Wait for it; do not start a second one.
- If the process ends without a JSON object, for example because it was killed, run `dynamicgpu status --json`. A `recorded` value of `moving` means the switch was interrupted.
- Standard input is never read, so it may be used for anything, such as an inherited lock of your own.
- Do not parse the human messages; they may change between versions.

## What is unchanged

- `switch-to-vm` and `switch-to-host` without `--json` ask for `yes` and print text, as before.
- `--check` and `--trial` behave the same with and without `--json`.
- The menu, `status --json`, `check --json`, and `discover --json` are unchanged.
- `status --json` has one added field, `started`: `programs` (each with `pid` and `name`) lists the programs started on the primary GPU with `dynamicgpu run`, and `complete` says whether every process could be inspected. See [OFFLOAD.md](OFFLOAD.md).
- Each entry of `users` in `status --json` has two added fields: `holder` (`desktop`, `service`, `sound` or `program`) and `unit` (its systemd service, or `null`). Only `desktop` and `program` block a switch.
- Hardware detection, role selection, and the NVIDIA, AMD and Intel switching modules are unchanged. The switching engine now also records, for both modes, whether the switch started, what the verification and rollback found, and a cause for each refusal.
