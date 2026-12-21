# NVPCF proxy — phased implementation plan

**Date:** 2026-12-17  
**Primary objective:** Real `nvpcf.sys` working through a faithful, safely virtualized Lenovo-compatible `NPCF` interface.

## Phase overview

| Phase | Goal | Status |
| --- | --- | --- |
| A | Investigation + reverse engineering | **Done** (this pass) |
| B | Protocol + architecture + safety docs | **Done** (docs in `docs/NVPCF_*.md`) |
| C | Simulated mailbox prototype (no physical EC/GPU) | **In tree** (`nvpcf-proxy/`) — host-side fixture tests only |
| D | DynamicGPU / libvirt integration + ownership gates | In-tree design (XML/units/daemon); **not applied** on host |
| E | Guest validation against Code 31 / Code 43 / switching | Guest GPU use, benchmarking and runtime switching verified by the project owner; NVPCF-specific checks (E1–E3, E7) not recorded |

## Phase A — Investigation

### Done

- Mapped DynamicGPU crates vs libvirt-managed VM ACPI.
- Located the local OEM SSDT21 dump, approximate `SSDT_NPCF`, battery `SSDT1`. The host dump is excluded from the public repository.
- RE’d `nvpcf.sys` 32.0.16.2067: DSM UUID, IOCTL path, revisions, functions.
- Documented dual-device reality: healthy `ACPI\NVDA0820\NPCF` vs stale `ROOT\...` Code 31.

### Dependencies satisfied

- Host ACPI dump available.
- Driver package 621.47 downloadable.
- Live VM XML readable via libvirt.

### Exit criteria — met

- [x] Evidence-backed DSM protocol notes with offsets/confidence
- [x] Safe vs unsafe operation table
- [x] Explicit list of missing evidence

## Phase B — Protocol design

### Deliverables

- `docs/NVPCF_PROXY_ARCHITECTURE.md`
- `docs/NVPCF_PROTOCOL.md`
- `docs/NVPCF_SAFETY_AND_OWNERSHIP.md`

### Exit criteria — met

- [x] Mailbox framing defined
- [x] Transport choice justified (UART/chardev first)
- [x] Threat model documented

## Phase C — Simulated mailbox prototype

### Scope

- Host daemon in **fixture mode** only.
- AML source that performs UART SNAP/UPDT (not deployed to the live VM in this phase).
- Host unit test: unix socket client emulates guest frames.

### Out of scope

- libvirt XML changes
- `acpi_call` / EC
- GPU register access
- Claiming Code 31 fixed

### Dependencies

- Python 3
- Optional: `iasl` to compile AML when attaching later

### Test criteria

| Test | Pass condition | Result (2026-12-17) |
| --- | --- | --- |
| C1 Fixture snapshot | Daemon returns checksum-valid 16-byte frame | PASS |
| C2 Sequence echo | `SEQ` echoed | PASS |
| C3 Flags | `FIXTURE|VALID_POWER|VALID_TEMPERATURES|AC_ONLINE` set as designed | PASS |
| C4 Quiesce | `OWNER=QUIESCED` → AML mirror rejects UPDT(2) | PASS |
| C5 Malformed | Bad checksum/header/seq rejected | PASS |
| C6 Disconnect/shutdown | Client close ends serve; socket/ready removed | PASS |
| C7 AML mirror ↔ daemon | `guest_snap.py` accepts fixture frames | PASS |

`python3 nvpcf-proxy/tests/test_fixture_protocol.py` → host-side suite (ownership, DAC plan, multi-accept, startup gate). Guest/QEMU UART path is **not** covered.

## Phase D — Integration

### Work items

1. ~~Add `nvpcf-proxy` systemd unit + `/run/dynamicgpu/` socket dir.~~ **Designed in-tree** (`phase-d/systemd/`, `ORDERING.md`) — not installed.
2. Wire libvirt `qemu:commandline` (draft XML only):
   - keep `SSDT1.dat`
   - swap in mailbox AML
   - add chardev + ISA serial for ports `0x5E0`
3. ~~Ownership hooks~~ **In-tree:** `--owner-file`, `PERMITTED_OWNERS={WINDOWS_OWNED}`, AML UPDT rejects non-zero owner.
4. Multi-accept daemon + disconnect recovery (in-tree).
5. Optional allowlisted `acpi_call` reads behind an explicit `--live` flag (future).
6. Diagnostics: `dynamicgpu nvpcf status` (future CLI) showing last seq/flags/owner.

### Dependencies

- Phase C/D host-side tests green (`test_fixture_protocol.py`)
- Explicit approval before editing live domain XML / enabling units
- `acpi_call` only after allowlist verified on **this** BIOS

### Test criteria

| Test | Pass condition |
| --- | --- |
| D1 XML dry-run | `virt-xml-validate` passes; battery path unchanged |
| D2 Socket DAC plan | `0660` + `libvirt-qemu` group; QEMU connect simulation passes |
| D3 Ownership refuse | `LINUX_OWNED`/`QUIESCED`/`ERROR` → no usable fixture; AML mirror rejects |
| D4 Reconnect | Daemon accepts repeated clients after disconnect |
| D5 Startup gate | Missing `.ready` → `assert_proxy_before_vm` refuses |
| D6 Rollback | Restore previous XML; VM boots (apply-time) |

## Phase E — Validation

### Guest checks (read-only first, then functional)

| Test | Pass condition |
| --- | --- |
| E1 | `ACPI\NVDA0820\NPCF` ProblemCode 0, service `nvpcf` running |
| E2 | Daemon log shows SNAP during DSM activity |
| E3 | Returned budgets match fixture/live allowlist |
| E4 | RTX 5060 not Code 43 — **met**: the owner verified and benchmarked the GPU in the guest |
| E5 | Reboot to Linux GPU mode works; proxy quiesces |
| E6 | Reboot to VM mode works; VFIO exclusive |
| E7 | Proxy cannot open NVIDIA device nodes while VFIO-bound |

### Explicit non-claims until E-pass

- “Code 31 fully gone” (ROOT instance may remain)
- “Dynamic Boost verified under load”
- “Func 9/6 hardware parity”

## Blockers and missing information

| Blocker | Evidence | Needed |
| --- | --- | --- |
| No live ACPI method trace from guest AddDevice | RE shows possible funcs; not observed order | Optional: Windows ACPI trace / DbgView once authorized |
| Func 11 undocumented on this OEM table | Driver call site `0x140029764`; absent from SSDT21 | Ignore via bitmap unless new SSDT appears |
| Guest `nvpcf.sys` not byte-compared | QGA absent; NVMe off-limits | Compare hashes when agent exists |
| `MmMapIoSpace(0x1C238000)` purpose | Single call site gated | Keep blocked under VFIO until identified |

## Recommended next action

Run Phase C host tests:

```bash
python3 nvpcf-proxy/tests/test_fixture_protocol.py
```

Only after that, propose a **stopped-VM** libvirt diff for dual review before attaching mailbox AML.
