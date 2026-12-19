# Proxy-only host integration procedure (corrected frame I/O)

**Status:** documentation only — do **not** run until explicitly approved.  
**Scope:** install/start `nvpcf-proxy` only. No AML install, no libvirt redefine, no VM start.

Paths:

```bash
REPO=@DYNAMICGPU_ROOT@
UNIT_SRC=$REPO/nvpcf-proxy/phase-d/systemd/nvpcf-proxy.service
SET_OWNER=$REPO/nvpcf-proxy/daemon/nvpcf_set_owner.py
```

Every client exchange below uses an **exact 16-byte receive loop** (handles partial reads and disconnects) and validates **checksum** (`sum(frame) % 256 == 0`), **header** (`0xA5`), **sequence**, **owner nibble**, and **VALID_POWER / AC_ONLINE** flags.

---

## Out of scope

- Copy `SSDT_NPCF_MAILBOX.aml`
- `virsh define` / edit domain XML
- Install libvirt hook or tmpfiles
- `virsh start dynamicgpu-win11`

---

## A. Preflight (read-only — no sudo)

```bash
virsh -c qemu:///system domstate dynamicgpu-win11
# expect: shut off

for d in 0000:02:00.0 0000:02:00.1; do
  printf '%s -> ' "$d"
  basename "$(readlink -f /sys/bus/pci/devices/$d/driver 2>/dev/null || echo unbound)"
done
# Successful start requires both → vfio-pci

ls -la /run/dynamicgpu 2>/dev/null || echo 'OK: /run/dynamicgpu absent'
systemctl is-active nvpcf-proxy.service 2>/dev/null || echo 'OK: inactive/absent'
systemctl cat nvpcf-proxy.service 2>/dev/null && echo 'STOP: review existing unit before overwrite'

id libvirt-qemu && getent group libvirt-qemu

python3 "$REPO/nvpcf-proxy/tests/test_fixture_protocol.py"
# expect: 33 test(s) passed

tmpdir=$(mktemp -d)
python3 "$SET_OWNER" --owner-file "$tmpdir/owner"
echo exit=$?
cat "$tmpdir/owner"
rm -rf "$tmpdir"
# both vfio-pci → exit=0 WINDOWS_OWNED; else exit=1 QUIESCED

systemd-analyze verify "$UNIT_SRC"
grep -nE 'nvpcf_set_owner|printf WINDOWS_OWNED' "$UNIT_SRC"
# expect: nvpcf_set_owner present; printf WINDOWS_OWNED absent
```

---

## B. Install unit — no start

```bash
virsh -c qemu:///system domstate dynamicgpu-win11   # shut off
test ! -e /run/dynamicgpu || { echo 'STOP: inspect /run/dynamicgpu first'; exit 1; }

# [sudo]
sudo install -m 0644 "$UNIT_SRC" /etc/systemd/system/nvpcf-proxy.service
sudo systemctl daemon-reload

systemctl is-active nvpcf-proxy.service || true
# expect: inactive
systemctl cat nvpcf-proxy.service | grep -A1 ExecStartPre
# expect: …/nvpcf_set_owner.py --owner-file /run/dynamicgpu/owner
```

---

## C. Start proxy

```bash
for d in 0000:02:00.0 0000:02:00.1; do
  echo "$d $(basename "$(readlink -f /sys/bus/pci/devices/$d/driver 2>/dev/null || echo unbound)")"
done

# [sudo] start once — do not enable-on-boot yet
sudo systemctl start nvpcf-proxy.service
systemctl --no-pager status nvpcf-proxy.service
journalctl -u nvpcf-proxy.service -n 50 --no-pager
```

**Success:** `active (running)`; journal `owner=WINDOWS_OWNED reason=both_vfio_pci`; `listening on … (multi-accept)`.  
**Fail-closed:** unit failed; `QUIESCED` + reason; no sock/`.ready`. Then `sudo systemctl reset-failed …` after fixing VFIO. Never `printf WINDOWS_OWNED` to bypass.

---

## D. Verify socket + owner (only if C succeeded)

```bash
systemctl is-active nvpcf-proxy.service   # active
stat -c '%a %U:%G %n' /run/dynamicgpu
# expect: 750 root:libvirt-qemu
stat -c '%a %U:%G %F %n' /run/dynamicgpu/nvpcf.sock
# expect: 660 root:libvirt-qemu socket
test -f /run/dynamicgpu/nvpcf.sock.ready && echo ready-ok
PYTHONPATH="$REPO/nvpcf-proxy" python3 - <<'PY'
from pathlib import Path
from protocol.startup import check_proxy_ready
r = check_proxy_ready(Path("/run/dynamicgpu/nvpcf.sock"))
assert r.ok, r.reason
print(r)
PY
cat /run/dynamicgpu/owner
# expect: WINDOWS_OWNED
```

---

## E. QEMU-identity connect (no VM)

```bash
stat -c '%a %U:%G' /run/dynamicgpu/nvpcf.sock
systemctl is-active nvpcf-proxy.service

# E1 [sudo]
sudo -u libvirt-qemu python3 - <<'PY'
import socket
REQ, HEADER, FRAME_LEN, SEQ = 0xA6, 0xA5, 16, 0x7E

def recv_exact(sock, n=FRAME_LEN):
    buf = b""
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise SystemExit(f"disconnect after {len(buf)}/{n} bytes")
        buf += chunk
    return buf

s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(2.0)
s.connect("/run/dynamicgpu/nvpcf.sock")
s.sendall(bytes((REQ, SEQ)))
frame = recv_exact(s)
s.close()
assert len(frame) == FRAME_LEN
assert sum(frame) % 256 == 0, "checksum"
assert frame[0] == HEADER, "header"
assert frame[1] == SEQ, "sequence"
flags = frame[2]
owner = (flags >> 4) & 7
assert owner == 0, "owner must be WINDOWS_OWNED"
assert flags & 0x01, "VALID_POWER"
assert flags & 0x04, "AC_ONLINE"
print("E1 OK", frame.hex(), "checksum=0 flags=0x%02x" % flags)
PY
# expect: E1 OK <32 hex chars> checksum=0 flags=0x… (power+AC set, owner 0)

# E2 [sudo] multi-accept
sudo -u libvirt-qemu python3 - <<'PY'
import socket
REQ, HEADER, FRAME_LEN, SEQ = 0xA6, 0xA5, 16, 0x01

def recv_exact(sock, n=FRAME_LEN):
    buf = b""
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise SystemExit(f"disconnect after {len(buf)}/{n} bytes")
        buf += chunk
    return buf

s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(2.0)
s.connect("/run/dynamicgpu/nvpcf.sock")
s.sendall(bytes((REQ, SEQ)))
frame = recv_exact(s)
s.close()
assert len(frame) == FRAME_LEN
assert sum(frame) % 256 == 0, "checksum"
assert frame[0] == HEADER and frame[1] == SEQ
flags = frame[2]
assert ((flags >> 4) & 7) == 0
assert (flags & 0x01) and (flags & 0x04)
print("E2 OK", frame.hex())
PY
journalctl -u nvpcf-proxy.service -n 20 --no-pager
# expect: E2 OK <32 hex>; two connect/snapshot/awaiting-reconnect cycles
```

---

## F. Ownership refusal smoke

```bash
systemctl is-active nvpcf-proxy.service

# F1 [sudo]
sudo sh -c 'printf LINUX_OWNED > /run/dynamicgpu/owner'
sudo -u libvirt-qemu python3 - <<'PY'
import socket
REQ, HEADER, FRAME_LEN, SEQ = 0xA6, 0xA5, 16, 0x42

def recv_exact(sock, n=FRAME_LEN):
    buf = b""
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise SystemExit(f"disconnect after {len(buf)}/{n} bytes")
        buf += chunk
    return buf

s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(2.0)
s.connect("/run/dynamicgpu/nvpcf.sock")
s.sendall(bytes((REQ, SEQ)))
frame = recv_exact(s)
s.close()
assert len(frame) == FRAME_LEN
assert sum(frame) % 256 == 0, "checksum"
assert frame[0] == HEADER, "header"
assert frame[1] == SEQ, "sequence"
flags = frame[2]
owner = (flags >> 4) & 7
assert owner == 1, "owner must be LINUX_OWNED"
assert (flags & 0x01) == 0, "VALID_POWER must be clear"
assert (flags & 0x04) == 0, "AC_ONLINE must be clear"
print("F1 OK LINUX_OWNED reject", frame.hex(), "flags=0x%02x" % flags)
PY
# expect: F1 OK LINUX_OWNED reject <32 hex> flags with owner=1 and power/AC clear

# F2 [sudo] restore via VFIO gate
sudo python3 "$SET_OWNER" --owner-file /run/dynamicgpu/owner
echo exit=$?
cat /run/dynamicgpu/owner
# both vfio-pci → exit=0 WINDOWS_OWNED; else exit=1 QUIESCED → stop unit
```

---

## Rollback

```bash
virsh -c qemu:///system domstate dynamicgpu-win11
# expect: shut off

# [sudo]
sudo systemctl stop nvpcf-proxy.service 2>/dev/null || true
sudo systemctl reset-failed nvpcf-proxy.service 2>/dev/null || true
systemctl is-active nvpcf-proxy.service || echo stopped

test ! -e /run/dynamicgpu/nvpcf.sock && echo sock-gone
ls -la /run/dynamicgpu 2>/dev/null || echo 'run dir gone (expected after stop)'
# If residue: sudo rm -rf /run/dynamicgpu

# [sudo]
sudo systemctl disable nvpcf-proxy.service 2>/dev/null || true
sudo rm -f /etc/systemd/system/nvpcf-proxy.service
sudo systemctl daemon-reload
systemctl cat nvpcf-proxy.service 2>&1 | head -n 2

ls /etc/libvirt/hooks/qemu.d/*nvpcf* 2>/dev/null || echo 'OK: no nvpcf hook'
ls /etc/tmpfiles.d/*dynamicgpu* 2>/dev/null || echo 'OK: no tmpfiles drop-in'
```
