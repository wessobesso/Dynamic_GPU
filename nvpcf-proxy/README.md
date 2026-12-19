# nvpcf-proxy (Phase C/D in-tree)

Simulated Lenovo-compatible NVPCF mailbox for DynamicGPU.

**This directory does not modify the running VM or host systemd.** Fixture mode only — no EC, no GPU MMIO, no host physical addresses. Phase D units/XML are drafts under `phase-d/`.

## Layout

| Path | Role |
| --- | --- |
| `protocol/mailbox_v1.py` | Frame encode/decode |
| `protocol/ownership.py` | `PERMITTED_OWNERS` gate (`WINDOWS_OWNED` only) |
| `protocol/socket_security.py` | Socket DAC helpers (`0660` + `libvirt-qemu`) |
| `protocol/startup.py` | Proxy-before-VM readiness (no probe connect) |
| `daemon/nvpcf_proxy.py` | Multi-accept unix-socket fixture daemon |
| `daemon/nvpcf_set_owner.py` | VFIO bind gate for systemd `ExecStartPre` |
| `protocol/vfio_gate.py` | PCI driver checks (`vfio-pci` pair → `WINDOWS_OWNED`) |
| `aml/SSDT_NPCF_MAILBOX.dsl` | Guest AML with UART SNAP/UPDT (not injected) |
| `phase-d/` | Libvirt XML drafts, systemd designs, ordering docs |
| `tests/test_fixture_protocol.py` | Host-side protocol / DAC / reconnect tests |

Design docs:

- `docs/NVPCF_REVERSE_ENGINEERING.md`
- `docs/NVPCF_PROXY_ARCHITECTURE.md`
- `docs/NVPCF_PROTOCOL.md`
- `docs/NVPCF_SAFETY_AND_OWNERSHIP.md`
- `docs/NVPCF_IMPLEMENTATION_PLAN.md`
- `phase-d/ORDERING.md`
- `phase-d/PRE_APPLICATION_AUDIT.md`

## Run fixture tests

```bash
python3 nvpcf-proxy/tests/test_fixture_protocol.py
```

Covers framing, strict ownership rejection (including `LINUX_OWNED`), socket permission assumptions, repeated connections, disconnect recovery, and startup-failure refusal. Does **not** prove QEMU UART or Windows guest communication.

## Manual daemon

```bash
python3 nvpcf-proxy/daemon/nvpcf_proxy.py /tmp/nvpcf.sock --listen --no-dac --owner WINDOWS_OWNED
```

Use `--owner-file /path/to/owner` to flip ownership without restart. Omit `--no-dac` only when the process can `chown` the socket group to `libvirt-qemu`.

## Later (Phase D apply, requires explicit approval)

1. Install AML + enable designed systemd unit/hook per `phase-d/ORDERING.md`.
2. `virsh define` proposed XML on a **stopped** domain only after review.
3. Keep `SSDT1.dat` battery table unchanged.
