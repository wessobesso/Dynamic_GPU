# Proxy-before-VM startup ordering (design)

**Status:** design only — units/hooks are **not** installed on the host.

## Problem

Proposed QEMU chardev:

```text
-chardev socket,id=nvpcf,path=/run/dynamicgpu/nvpcf.sock,server=off
```

`server=off` means QEMU is the **client**. If `/run/dynamicgpu/nvpcf.sock` is
missing or nobody is accepting, domain start fails at chardev open.

## Required order

```text
1. RuntimeDirectory / tmpfiles → /run/dynamicgpu (0750 root:libvirt-qemu)
2. ExecStartPre nvpcf_set_owner.py → live VFIO check of 02:00.0 + 02:00.1
   - both vfio-pci → write WINDOWS_OWNED, continue
   - otherwise → write QUIESCED, exit 1 (unit fails; no listen socket)
   - never reads a prior owner file to decide
3. Start nvpcf-proxy --listen --owner-file → bind, chmod/chown 0660 :libvirt-qemu, .ready
4. Readiness gate (hook or wait helper) → `.ready` + socket inode present
   (must **not** connect(); a probe would steal accept from QEMU)
5. virsh start / libvirt QEMU exec → chardev connect
```

On QEMU disconnect (guest reboot, destroy, crash): the daemon **keeps** the
listen socket and loops `accept()` again. Do **not** require a proxy restart
for reconnect. Only unit stop removes the socket and `.ready` marker.

## Failure handling (fail-closed)

| Failure | Behavior |
| --- | --- |
| Proxy unit not started | Hook `assert_proxy_before_vm` raises → libvirt prepare fails; VM not started |
| `.ready` missing | Same refusal |
| Socket exists but accept dead | Marker+inode gate may still pass; QEMU connect then fails at VM start |
| Ownership file missing / invalid | Daemon exits at startup (exit 2); no `.ready` — never invents WINDOWS_OWNED |
| VFIO gate fails (partial/non-VFIO) | ExecStartPre writes QUIESCED and exits 1; unit failed; no socket |
| Ownership becomes `LINUX_OWNED` / `QUIESCED` / `ERROR` while VM runs | Snapshots clear usable power bits; AML UPDT rejects (owner ≠ 0) |
| Proxy crashes mid-run | systemd `Restart=on-failure`; until back, new VM starts refuse; running QEMU may lose UART |

## Systemd RuntimeDirectory DAC model

| Path | Mode | Owner | Who can use |
| --- | --- | --- | --- |
| `/run/dynamicgpu` | `0750` | `root:libvirt-qemu` | root + libvirt-qemu group traverse |
| `/run/dynamicgpu/nvpcf.sock` | `0660` | `root:libvirt-qemu` (or proxy user:libvirt-qemu) | proxy + QEMU connect |
| `/run/dynamicgpu/nvpcf.sock.ready` | `0640` | service user | readiness gate readers |
| `/run/dynamicgpu/owner` | `0640` | service user | daemon re-reads per snapshot |

World must have **no** access to the socket (`---`). Tests encode this as
`plan_is_safe_for_libvirt_qemu` + `qemu_can_connect` simulations.

## Artifacts in-tree (not applied)

| File | Role |
| --- | --- |
| `systemd/nvpcf-proxy.service` | Service + RuntimeDirectory + VFIO ExecStartPre |
| `daemon/nvpcf_set_owner.py` | VFIO gate → owner file (fail-closed) |
| `protocol/vfio_gate.py` | PCI driver bind checks |
| `systemd/nvpcf-proxy.tmpfiles.conf` | Optional persistent tmpfiles alternative |
| `systemd/libvirt-qemu-hook-nvpcf.sh` | prepare/start readiness gate |
| `protocol/startup.py` | `check_proxy_ready` / `assert_proxy_before_vm` |
