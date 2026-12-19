# Phase D pre-application audit (read-only)

**Date:** 2026-12-17 (updated same day — four blockers addressed **in-project only**)  
**Scope:** evidence + in-repo design/code — **no** install, no `/run/dynamicgpu` creation, no libvirt/systemd changes, no VM redefine/start.

## Verdict

**NO-GO to apply** on the host until AML is installed under the libvirt acpi dir and the designed systemd/hook units are reviewed for apply. The four previous code/design blockers are **resolved in-tree**; host application remains gated.

| Prior blocker | In-project status |
| --- | --- |
| Socket DAC for `libvirt-qemu` | **Designed + coded** (`socket_security.py`, systemd `RuntimeDirectory` / `Group=libvirt-qemu`, daemon chown) — **not applied** |
| Single-connection then exit | **Fixed** — multi-accept listen loop |
| `LINUX_OWNED` fixture accept | **Fixed** — `PERMITTED_OWNERS={WINDOWS_OWNED}` only; AML UPDT rejects `Local1 != 0` |
| Proxy-before-VM ordering | **Designed** (`ORDERING.md`, unit, hook, `startup.py`) — **not installed** |
| Unconditional `WINDOWS_OWNED` in unit | **Fixed** — `nvpcf_set_owner.py` requires both BDFs on `vfio-pci`; else `QUIESCED` + exit 1 |

---

## 1. SSDT_NPCF_MAILBOX.aml vs DSL

| Check | Result |
| --- | --- |
| Source DSL | `nvpcf-proxy/aml/SSDT_NPCF_MAILBOX.dsl` |
| Ownership gate | UPDT rejects any owner other than `WINDOWS_OWNED` (`Local1 != Zero`) |
| Phase-d copies | Synced with `aml/` after recompile |
| `iasl -tc` | **0 errors, 0 warnings, 3 remarks** |

Proposed XML target path (not present on host yet):

`/var/lib/libvirt/images/dynamicgpu-win11/acpi/SSDT_NPCF_MAILBOX.aml`

---

## 2. ACPI installation path and permissions

Unchanged from earlier audit: `@HOST_USER@` cannot write `…/acpi/`; root install still required at apply time. Not performed.

---

## 3. Socket DAC design (in-project)

Target model (see `ORDERING.md` + `systemd/nvpcf-proxy.service`):

| Path | Mode | Owner |
| --- | --- | --- |
| `/run/dynamicgpu` | `0750` | `root:libvirt-qemu` via `RuntimeDirectory=` |
| `/run/dynamicgpu/nvpcf.sock` | `0660` | service user:`libvirt-qemu` via `apply_socket_permissions` |

Helpers: `protocol/socket_security.py` (`plan_is_safe_for_libvirt_qemu`, `qemu_can_connect`).  
Daemon: `--listen` applies DAC unless `--no-dac` (tests).

**Not exercised on host** (directory/socket not created).

---

## 4. Daemon ordering, ownership refusal, cleanup

### Startup ordering (design)

Documented in `phase-d/ORDERING.md`. Fail-closed gate: `protocol/startup.py::assert_proxy_before_vm` (marker + socket inode; **no** probe connect). Libvirt hook fragment: `systemd/libvirt-qemu-hook-nvpcf.sh`.

### VFIO ownership bootstrap — **updated**

`ExecStartPre` runs `daemon/nvpcf_set_owner.py` (not `printf WINDOWS_OWNED`):

| Live drivers (`02:00.0` / `02:00.1`) | Owner file written | ExecStartPre exit |
| --- | --- | --- |
| both `vfio-pci` | `WINDOWS_OWNED` | 0 (daemon starts) |
| partial / non-VFIO / unbound | `QUIESCED` | 1 (unit fails; no socket) |

A pre-existing owner file is **never** read to decide the result — always overwritten from live `/sys` links. Missing `--owner-file` at daemon start exits 2 (no invented `WINDOWS_OWNED`).

### Ownership refusal (fixture) — **updated**

| `--owner` / owner-file | Fixture `usable_power` | AML UPDT(2) mirror |
| --- | --- | --- |
| `WINDOWS_OWNED` | yes | accept |
| `LINUX_OWNED` | **no** | **reject** (`owner_not_windows`) |
| `QUIESCED` | no | reject |
| `ERROR` | no | reject |

### Socket cleanup / reconnect — **updated**

| Event | Behavior |
| --- | --- |
| Client disconnect | Return to `accept()`; socket + `.ready` kept |
| Unit stop / SIGTERM | unlink `.ready` + socket, exit 130 |
| Multi-accept | Guest reboot / QEMU reconnect does **not** require proxy restart |
| Owner-file flip | Re-read on every snapshot |

---

## 5. Remaining risks (apply still blocked)

| Item | Severity | Notes |
| --- | --- | --- |
| Install AML into libvirt acpi dir | **Blocker** | Requires elevated write; file absent on host |
| Enable systemd unit / tmpfiles / hook | **Blocker** | Design-only under `phase-d/systemd/` |
| Create `/run/dynamicgpu` at runtime | Apply-time | Provided by `RuntimeDirectory=` when unit starts |
| Guest UART / SNAP unproven | Risk | Phase D apply still does not prove Windows path |
| Readiness without connect probe | Residual | `.ready` forged by a hostile process could pass the gate; unit isolation + root-owned RuntimeDirectory mitigate |
| `chown` as non-root | Residual | Unit runs as `User=root` `Group=libvirt-qemu` in the draft; dedicated user needs group membership |
| VFIO gate vs mode coordinator | Residual | Gate checks PCI drivers only; does not read `dynamicgpu.mode` |
| Dual SSDT name collision | Mitigated in draft | Proposed XML **replaces** `SSDT_NPCF.aml`, keeps `SSDT1.dat` |

---

## Apply gate (when authorized)

1. Root-install `SSDT_NPCF_MAILBOX.aml` → `…/acpi/` mode `644`.
2. Install/enable `nvpcf-proxy.service` (+ optional tmpfiles / libvirt hook) per `ORDERING.md`.
3. Confirm `/run/dynamicgpu/nvpcf.sock` is `0660` `*:libvirt-qemu` and `.ready` exists **before** VM start.
4. Keep `SSDT1.dat` and a copy of `SSDT_NPCF.aml` for rollback.

Until then: **do not apply** the Phase D XML.
