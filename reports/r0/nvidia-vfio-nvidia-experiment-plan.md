# Experiment plan: NVIDIA → VFIO → NVIDIA (host PCI only)

> **Historical document (status updated 2026-12-20).** The switching it plans or gates has since been carried out and verified on this machine, including guest GPU use. See the [verification record](../../docs/VERIFICATION.md).

**Date:** 2026-12-18  
**Mode:** PLAN AND PREFLIGHT ONLY — **NOT EXECUTED**  
**Prerequisite experiment:** Host-only NVIDIA → unbound → NVIDIA (executed 2026-12-18; both cycles returned to host drivers)  
**Scope:** Runtime PCI ownership transfer of IOMMU group 12 between host drivers and `vfio-pci`, while R0 Intel Plasma stays up  
**Out of scope:** QEMU, libvirt, Windows VM, guest init, FLR/`reset` sysfs writes, NVIDIA module unload/reload, boot/initramfs/GRUB, SSDT, Windows NVMe (`0000:01:00.0`), SDDM/KWin/Xwayland/Plasma restart, R0 config changes, WirePlumber rule changes without approval

---

## Goal

Prove (or falsify) that both NVIDIA PCI functions can move:

`nvidia` / `snd_hda_intel` → `vfio-pci` → `nvidia` / `snd_hda_intel`

on a live HOST_OWNED boot **without** starting a VM and **without** restarting the Intel desktop stack.

Success is a full ownership cycle + mandatory Intel-desktop gates before and after every transition. This is **not** guest readiness.

---

## Preflight snapshot (read-only, 2026-12-18 ~10:32)

| Item | Verified value |
| --- | --- |
| Boot | HOST_OWNED; cmdline has **no** `dynamicgpu.mode=vm` |
| Session | `loginctl` Type=**wayland**, Desktop=KDE, Active=yes; `WAYLAND_DISPLAY=wayland-1` |
| KWin | PID **1002** (PPID wrapper); OpenGL **Intel** / Mesa Intel(R) Graphics (**ARL**) |
| Env (live supportInfo) | `KWIN_DRM_DEVICES=/dev/dri/intel-card`; `KWIN_RENDER_NODES=/dev/dri/intel-render` |
| DRM lease | single `wp_drm_lease_device_v1` → **`/dev/dri/card1`** (Intel) |
| Intel symlinks | `/dev/dri/intel-card` → `card1`; `intel-render` → `renderD128` (PCI `0000:00:02.0`) |
| Panel | `card1-eDP-1` **connected**; `card0-eDP-2` disconnected (NVIDIA path) |
| Xwayland | PID **1139**, child of KWin; fds on **`card1` / `renderD128` only** (no NVIDIA) |
| KWin `/proc` fds | Not readable as user (`non-dumpable`); root FD audit required at execute time |
| NVIDIA holders (`fuser`) | Empty on `/dev/nvidia0`, `/dev/nvidiactl`, `card0`, `renderD129` |
| Drivers | `00:02.0=i915`; `02:00.0=nvidia` override=`nvidia`; `02:00.1=snd_hda_intel` override=`snd_hda_intel`; `80:1f.3=snd_hda_intel` |
| PM | GPU/AUD `power/control=auto`, runtime **suspended** |
| IOMMU group 12 | **only** `0000:02:00.0`, `0000:02:00.1` |
| PCI IDs | GPU `10de:2d59`; AUD `10de:22eb` |
| `vfio-pci` | **Not loaded**; `/dev/vfio/vfio` exists (char 10:196) |
| Live modprobe paths | **No** `vfio-pci ids=` under `/etc/modprobe.d` or `/usr/lib/modprobe.d` |
| Staged VFIO ids file | `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` exists but is **not** read by kmod (initrd-only staging) |
| WP rule | Temp HDMI disable **still installed**; `controlC0` free; default sink ACE/PCH |
| VMs | None listed running; do not start |
| Reset | GPU `reset_method=flr bus` present — **must not write** `…/reset`; audio has no reset |

### R0 startup evidence (session/boot logs — not inferred from live renderer alone)

SDDM greeter (10:01:51):

```text
sddm-helper-start-wayland: KWIN environment variables:
  KWIN_DISABLE_VULKAN=1
  KWIN_DRM_DEVICES=/dev/dri/intel-card
  KWIN_RENDER_NODES=/dev/dri/intel-render
```

Plasma user session KWin PID 1002 (10:01:58):

```text
kwin_wayland[1002]: KWIN environment variables: QList(
  "KWIN_DISABLE_VULKAN=1",
  "KWIN_DRM_DEVICES=/dev/dri/intel-card",
  "KWIN_RENDER_NODES=/dev/dri/intel-render")
```

Config sources that produced that boot (do **not** modify for this experiment):

- `/etc/sddm.conf.d/10-dynamicgpu-wayland.conf` — greeter `GreeterEnvironment` Intel DRM/EGL/VK
- `~/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh` — session KWin/EGL/VK Intel policy
- `/etc/udev/rules.d/99-dynamicgpu-dri-intel.rules` — colon-free `intel-card` / `intel-render` symlinks

**Verdict:** This boot’s SDDM greeter and Plasma Wayland session **started** under the Intel-only R0 configuration. Live checks below remain mandatory gates around every PCI transition.

Preflight log: `/tmp/dg-vfio-preflight-20261218T103238.log`

---

## Lessons from host-only experiment (must apply here)

| Issue | What happened | Fix for this plan |
| --- | --- | --- |
| Accidental second cycle | First wrapper `EXIT:1` after successful PCI; missing root log → mistaken retry | **One-shot** wrapper; no auto-retry; required vs optional verify split; operator abort on any non-zero |
| `pipefail` + `rg` | Optional `qdbus\|rg` with no matches failed the script | Optional observations use `\|\| true`; required gates are explicit `test`/`[[ ]]` |
| Missing root transcript | Root `exec >>` user-owned log did not retain phase output | Root creates **root-owned** log under `/var/tmp/dynamicgpu/…` with line buffering; dual-write STATUS milestones |
| SBIOS `NV_ERR_INVALID_DATA` | Seen on both rebind cycles (temp / platform power mode) | **Expected observation**, not a stop gate unless accompanied by bind failure / Xid / WPR2 / dead `nvidia-smi` |
| WP HDMI rule | Still present; kept `controlC0` free | **Leave in place** — do not modify without approval |
| Positive `driver_override` | Still `nvidia` / `snd_hda_intel` | **Leave until experiment intentionally changes them**; after return, restore to positive `nvidia` / `snd_hda_intel` (do not clear to empty) |

Do **not** silently clean up WP rule or overrides as part of planning or preflight.

---

## Strict restrictions (hard)

- Do **not** access `0000:01:00.0` or the native Windows NVMe.
- Do **not** modify `SSDT1.dat`, initramfs, kernel parameters, boot/GRUB, or driver packages.
- Do **not** write `/sys/bus/pci/devices/0000:02:00.0/reset` (no FLR / bus reset).
- Do **not** unload or reload NVIDIA modules (`nvidia`, `nvidia_modeset`, `nvidia_drm`, `nvidia_uvm`).
- Do **not** stop/restart SDDM, KWin, Xwayland, or Plasma.
- Do **not** modify R0 files (SDDM conf, plasma env, udev intel symlinks).
- Do **not** modify the temporary WirePlumber rule without approval.
- Do **not** start either VM (`dynamicgpu-win11`, `dynamicgpu-gopdiag`) or launch QEMU/libvirt domains.
- Do **not** pass `ids=` to `modprobe vfio-pci`, do **not** write `new_id` / `remove_id`, do **not** copy `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` into live modprobe paths.
- Do **not** kill a live sysfs writer; on HUNG → reboot only.
- Do **not** improvise recovery; do **not** auto-retry after a failed gate.

---

## Mandatory Intel desktop ownership gate

**Name:** `intel_desktop_gate`  
**When:** before first PCI write; after bind-to-vfio; after return-to-host; on any abort that leaves the desktop up.

```bash
# READ-ONLY verification (also used inside wrapper). NOT a mutation.
intel_desktop_gate() {
  local expect_kwin="${1:-}" expect_xwl="${2:-}"
  local sess kwin_pid xwl_pid

  sess=$(loginctl show-session "$(loginctl | awk -v user="$HOST_USER" '$0 ~ user && /seat0/{print $1; exit}')" -p Type --value)
  [[ "$sess" == "wayland" ]] || { echo "FAIL: session not wayland ($sess)"; return 1; }

  kwin_pid=$(pgrep -n kwin_wayland) || { echo "FAIL: no kwin_wayland"; return 1; }
  xwl_pid=$(pgrep -n Xwayland) || { echo "FAIL: no Xwayland"; return 1; }
  if [[ -n "$expect_kwin" ]]; then
    [[ "$kwin_pid" == "$expect_kwin" ]] || { echo "FAIL: KWin PID $kwin_pid != $expect_kwin"; return 1; }
  fi
  if [[ -n "$expect_xwl" ]]; then
    [[ "$xwl_pid" == "$expect_xwl" ]] || { echo "FAIL: XWL PID $xwl_pid != $expect_xwl"; return 1; }
  fi

  # KWin D-Bus supportInformation — required strings
  local info
  info=$(sudo -u "$HOST_USER" env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/${HOST_UID}/bus \
    qdbus6 org.kde.KWin /KWin org.kde.KWin.supportInformation 2>/dev/null) || true
  printf '%s\n' "$info" | grep -Fq 'KWIN_DRM_DEVICES=/dev/dri/intel-card' \
    || { echo "FAIL: KWIN_DRM_DEVICES"; return 1; }
  printf '%s\n' "$info" | grep -Fq 'KWIN_RENDER_NODES=/dev/dri/intel-render' \
    || { echo "FAIL: KWIN_RENDER_NODES"; return 1; }
  printf '%s\n' "$info" | grep -Fq 'OpenGL vendor string: Intel' \
    || { echo "FAIL: OpenGL vendor not Intel"; return 1; }
  printf '%s\n' "$info" | grep -Fq 'OpenGL renderer string: Mesa Intel(R) Graphics (ARL)' \
    || { echo "FAIL: OpenGL renderer not Intel ARL"; return 1; }

  # DRM lease must be Intel card (card1 on this HOST_OWNED R0 layout)
  sudo -u "$HOST_USER" env XDG_RUNTIME_DIR=/run/user/${HOST_UID} WAYLAND_DISPLAY=wayland-1 \
    wayland-info -i wp_drm_lease_device_v1 2>/dev/null | grep -Fq '/dev/dri/card1' \
    || { echo "FAIL: DRM lease not /dev/dri/card1"; return 1; }

  [[ "$(readlink -f /dev/dri/intel-card)" == "/dev/dri/card1" ]] || { echo "FAIL: intel-card symlink"; return 1; }
  [[ "$(cat /sys/class/drm/card1-eDP-1/status)" == "connected" ]] || { echo "FAIL: Intel eDP"; return 1; }
  [[ "$(basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)")" == "i915" ]] \
    || { echo "FAIL: Intel not on i915"; return 1; }

  # Xwayland must not hold NVIDIA DRM/char nodes (readable as root or same user)
  if [[ -r /proc/$xwl_pid/fd ]]; then
    for fd in /proc/$xwl_pid/fd/*; do
      t=$(readlink "$fd" 2>/dev/null) || continue
      case "$t" in
        *nvidia*|*dri/card0*|*dri/renderD129*|*/0000:02:00.0*)
          echo "FAIL: Xwayland NVIDIA-related fd $fd -> $t"; return 1 ;;
      esac
    done
  fi

  # Root-only KWin FD audit (kwin is non-dumpable for other UIDs)
  if [[ "$(id -u)" -eq 0 ]] && [[ -r /proc/$kwin_pid/fd ]]; then
    for fd in /proc/$kwin_pid/fd/*; do
      t=$(readlink "$fd" 2>/dev/null) || continue
      case "$t" in
        *nvidia*|*dri/card0*|*dri/renderD129*|*/0000:02:00.0*)
          echo "FAIL: KWin NVIDIA-related fd $fd -> $t"; return 1 ;;
      esac
    done
  fi

  echo "intel_desktop_gate OK (kwin=$kwin_pid xwl=$xwl_pid)"
  return 0
}
```

**Startup-log gate (once, before first mutation):** confirm this boot recorded R0 env at KWin start (journal). If missing, **abort** — do not infer from live renderer alone.

```bash
journalctl -b --user -u plasma-kwin_wayland.service --no-pager \
  | grep -F 'KWIN_DRM_DEVICES=/dev/dri/intel-card' || \
journalctl -b --no-pager \
  | grep -F 'kwin_wayland[1002]: KWIN environment variables' \
  | grep -F 'KWIN_DRM_DEVICES=/dev/dri/intel-card'
```

(Adjust PID only if KWin was restarted this boot — current preflight PID is 1002.)

---

## Constants

```bash
# NOT EXECUTED
GPU=0000:02:00.0
AUD=0000:02:00.1
PCH=0000:80:1f.3
GROUP=12
POLL_UNBIND_S=15
TIMEOUT_BIND_S=30
# Logging (root-owned)
RUN_ID="vfio-cycle-$(date +%Y%m%dT%H%M%S)"
LOG_DIR=/var/tmp/dynamicgpu
LOG=$LOG_DIR/$RUN_ID.log
STATUS=$LOG_DIR/$RUN_ID.status
```

---

## Hang model (unchanged)

Userspace must **never** kill a sysfs `unbind`/`bind` writer.

Use the same `bg_unbind_and_poll` pattern as the host-only plan:

1. Background `echo BDF > driver/unbind` (or bind).
2. Poll up to 15s: driver symlink + `/proc/$wpid` State.
3. `wait` only after exit/zombie.
4. Success = writer rc 0 **and** desired driver state.
5. HUNG (writer alive after 15s) → **reboot only**. Do not kill, do not second unbind, do not FLR.

For **bind** operations, use the same background+poll helper against the target driver’s `bind` file; success requires writer rc 0 and `basename(driver)==expected`.

---

## Exact preconditions (all must pass — stop otherwise)

1. HOST_OWNED boot (no `dynamicgpu.mode=vm` on cmdline).
2. R0 **startup** log evidence for this boot (see above).
3. `intel_desktop_gate` passes; record `KWIN_PID` / `XWL_PID`.
4. Native drivers: `02:00.0=nvidia`, `02:00.1=snd_hda_intel`, `00:02.0=i915`, `80:1f.3=snd_hda_intel`.
5. IOMMU group 12 contains **exactly** those two NVIDIA functions.
6. No qemu; VMs not running.
7. User `fuser` empty on `/dev/nvidia*`, NVIDIA DRM nodes.
8. Root FD audit: KWin + Xwayland have no NVIDIA DRM/char deps.
9. Default audio sink is PCH/ACE (not NVIDIA HDMI).
10. NVIDIA HDMI `controlC*` for `02:00.1` has **no holders** (current WP rule should keep this true — **do not edit the rule**; if held, **abort**; stopping WirePlumber only if previously approved same as host-only drain — prefer abort over improvising).
11. Snapshot exact `power/control` for GPU and AUD (do not assume `auto`).
12. Snapshot current `driver_override` values (expected `nvidia` / `snd_hda_intel`).
13. `vfio-pci` not required to be loaded yet; if already loaded, verify **no** dynamic IDs were added this boot (`dmesg` must not show `vfio_pci: add [10de:…]` unless understood — on clean HOST_OWNED expect absent).
14. Operator explicit authorization for **this** plan only.
15. Single-shot lock: refuse to start if `$STATUS` from a prior incomplete run exists without operator clearance (manual file remove only after human review).

---

## Exact PCI transition order (NOT EXECUTED)

### Phase 0 — Logging + snapshots

- Create `$LOG_DIR` mode 0755; `$LOG` and `$STATUS` root-owned.
- `stdbuf -oL -eL` or `echo` milestones with `tee -a`.
- Snapshot PM + overrides + PIDs + `intel_desktop_gate`.

### Phase 1 — Load VFIO modules (runtime only)

```bash
# NOT EXECUTED — no ids=, no /etc changes
modprobe vfio
modprobe vfio_iommu_type1
modprobe vfio-pci
# Verify:
lsmod | awk '/^vfio/{print}'
# Confirm NO dynamic ID add for 10de in dmesg since this modprobe
# Confirm /sys/bus/pci/drivers/vfio-pci exists
```

**Stop if:** modprobe fails; or `dmesg` shows `vfio_pci: add [10de:…]` (means ids leaked in — abort before bind; do not continue).

### Phase 2 — Arm VFIO overrides (no unbind yet)

```bash
# NOT EXECUTED
echo vfio-pci > /sys/bus/pci/devices/$GPU/driver_override
echo vfio-pci > /sys/bus/pci/devices/$AUD/driver_override
cat …/driver_override   # must read vfio-pci
echo on > …/$GPU/power/control
echo on > …/$AUD/power/control
```

### Phase 3 — Audio → vfio-pci first

```bash
# NOT EXECUTED
bg_unbind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD"
# PCH continuity gate (80:1f.3 still snd_hda_intel; default sink ACE/PCH)
bg_bind_and_poll /sys/bus/pci/drivers/vfio-pci "$AUD"   # expect driver vfio-pci
```

**Stop if:** unbind HUNG/FAIL; PCH broken (do **not** touch GPU; attempt documented audio rebind to `snd_hda_intel` only if still recoverable and override rewritten to `snd_hda_intel` first); audio vfio bind fails.

### Phase 4 — GPU → vfio-pci

```bash
# NOT EXECUTED — only if Phase 3 passed
bg_unbind_and_poll /sys/bus/pci/drivers/nvidia "$GPU"
bg_bind_and_poll /sys/bus/pci/drivers/vfio-pci "$GPU"
```

### Phase 5 — VFIO + desktop verification (mid-cycle gate)

Required:

- `basename(driver)` for both BDFs == `vfio-pci`
- IOMMU group 12 still exactly those two devices
- `/dev/vfio/12` exists
- No process holds `/dev/vfio/12` (`fuser` empty) — VM must not be started
- NVIDIA DRM `by-path` for `02:00.0` **absent** (or removed)
- `intel_desktop_gate "$KWIN_PID" "$XWL_PID"`
- PCH audio still OK
- Journal: note whether VFIO enable logged any reset; **do not** write `…/reset`

Optional observations (must not fail the wrapper): `nvidia-smi` expected to fail/communicate error; SBIOS messages N/A here.

### Phase 6 — Return GPU to `nvidia` first

```bash
# NOT EXECUTED — positive host overrides BEFORE vfio unbind
echo nvidia > /sys/bus/pci/devices/$GPU/driver_override
echo snd_hda_intel > /sys/bus/pci/devices/$AUD/driver_override

# Unbind from vfio: audio first, then GPU (matches Phase 3 restoration docs)
bg_unbind_and_poll /sys/bus/pci/drivers/vfio-pci "$AUD"
bg_unbind_and_poll /sys/bus/pci/drivers/vfio-pci "$GPU"

# Bind host: GPU first
bg_bind_and_poll /sys/bus/pci/drivers/nvidia "$GPU"
# Wait for DRM by-path up to TIMEOUT_BIND_S
nvidia-modprobe -c0 -u 2>/dev/null || true   # node helpers only; not module reload policy violation if modules already loaded
nvidia-smi -L   # REQUIRED gate

# Then audio
bg_bind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD"
```

**Stop if:** GPU not on `nvidia` / `nvidia-smi -L` fails → **do not** leave audio half-bound improvisation beyond documented recoverable audio bind; if GPU failed, **reboot** (do not FLR).

### Phase 7 — Restore exact `power/control`

```bash
# NOT EXECUTED — exact snapshotted strings
echo "$PREV_POWER_CONTROL_GPU" > /sys/bus/pci/devices/$GPU/power/control
echo "$PREV_POWER_CONTROL_AUD" > /sys/bus/pci/devices/$AUD/power/control
# Leave overrides at nvidia / snd_hda_intel (positive). Do not clear to empty.
# Leave vfio modules loaded (do not unload). Leave WP rule untouched.
```

### Phase 8 — Final verification

- Drivers: nvidia / snd_hda_intel / i915 / snd_hda_intel  
- Overrides: nvidia / snd_hda_intel  
- PM matches snapshot  
- `nvidia-smi` works  
- DRM by-path for GPU present  
- `intel_desktop_gate` with original PIDs  
- PCH/ACE default sink  
- No fatal NVRM Xid / WPR2 / RmInitAdapter in the experiment window  
- SBIOS `NV_ERR_INVALID_DATA` may appear — log only unless bind/`nvidia-smi` failed  

---

## VFIO group viability checks

```bash
# NOT EXECUTED — mid-cycle
ls /sys/kernel/iommu_groups/12/devices/
# expect only 0000:02:00.0 and 0000:02:00.1

basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"  # vfio-pci
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"  # vfio-pci

test -e /dev/vfio/12
fuser -v /dev/vfio/12   # must be empty for this experiment

# Optional read-only: ls -l /dev/vfio/12
# Do NOT open the group in a way that configures devices for a guest.
```

---

## Rollback / reboot-only map

| Stage | Class | Action |
| --- | --- | --- |
| Precondition / Intel gate fail | Abort | No PCI writes; stop |
| `modprobe` pulls in `10de` ids | Abort | Do not bind; leave system; human review (do not improvise remove_id) |
| Audio unbound from snd_hda; GPU still nvidia; PCH OK | Recoverable | Set override `snd_hda_intel`; bind audio back; restore PM; stop |
| Audio on vfio; GPU still nvidia; desktop OK | Recoverable | Set overrides host; unbind audio from vfio; bind snd_hda_intel; stop (no GPU vfio) |
| Either unbind/bind HUNG | **HUNG** | **`systemctl reboot`** — GRUB `Arch Linux`. Never kill writer |
| Both on vfio; desktop/Intel gate fail | Failed | Reboot (do not start VM; do not FLR) |
| Return: GPU bind to nvidia fails | Failed | Reboot only |
| GPU nvidia; audio bind fails | Recoverable | Retry **one** documented audio bind only; if fails → reboot |
| PID/panel/compositor failure | Failed | Reboot |

No automatic second cycle. No VFIO→VM consolation path.

---

## Risks and unresolved questions

| Risk / question | Notes |
| --- | --- |
| Implicit VFIO function reset | `vfio_pci_core_enable/disable` may reset despite no explicit `…/reset` write. Record journal; do not add FLR. |
| SBIOS `NV_ERR_INVALID_DATA` | Seen on host-only rebind; treat as non-fatal unless `nvidia-smi`/bind fails. |
| NVRM `usage_count` hang on nvidia unbind | Host-only cycle worked twice; still possible. HUNG → reboot only. |
| `vfio-pci` without `ids=` | Expected to work via `driver_override` + explicit bind on this HOST_OWNED boot (live modprobe paths clean). Unproven until execute. |
| NVIDIA modules remain loaded while devices on vfio | Required by restrictions; should match “unbind without rmmod” host-only success. Unproven for vfio specifically. |
| DRM card index shuffle | Host-only already swapped ALSA card indices; Intel must remain `card1` for this boot’s R0 symlinks — gate checks symlink targets + lease path. |
| KWin hot-remove/hot-add of NVIDIA DRM | Observe only; must not break Intel primary. |
| Logging reliability | Prior root transcript loss — mitigated by `/var/tmp/dynamicgpu` root-owned logs; still verify first milestone appears before PCI writes. |
| Accidental retry | Human/process risk; wrapper one-shot + STATUS lock. |

---

## Corrected execution wrapper (NOT EXECUTED — design only)

Principles:

1. **One shot** — no loops that re-enter PCI phases; exit on first failed **required** gate.
2. **Required vs optional** — optional journal/`rg`/`wayland-info` extras never use `set -e`/`pipefail` failure to abort after PCI success.
3. **Root-owned line-buffered log** under `/var/tmp/dynamicgpu/`.
4. **Bake constants** into the script (no `sudo -E` dependency).
5. **Milestone STATUS** file updated at each phase (`PHASE=…`, final `EXIT=n`).
6. **Refuse re-entry** if STATUS exists with `EXIT=` missing or prior run.

```bash
#!/bin/bash
# reports/r0/_run_nvidia_vfio_cycle_once.sh
# NOT EXECUTED — design artifact for approved run only.
# Usage (after approval): sudo bash this-script
# Do NOT wrap in an automatic retry launcher.

set -u
# NOTE: do NOT set pipefail globally. Required commands check ${PIPESTATUS}/explicit rc.

GPU=0000:02:00.0
AUD=0000:02:00.1
PCH=0000:80:1f.3
POLL_UNBIND_S=15
TIMEOUT_BIND_S=30

# Baked at generate-time by operator prep (example placeholders):
KWIN_PID=$(pgrep -n kwin_wayland)
XWL_PID=$(pgrep -n Xwayland)
PREV_POWER_CONTROL_GPU='auto'
PREV_POWER_CONTROL_AUD='auto'
PREV_OVERRIDE_GPU='nvidia'
PREV_OVERRIDE_AUD='snd_hda_intel'

RUN_ID="${RUN_ID:-vfio-cycle-manual}"
LOG_DIR=/var/tmp/dynamicgpu
LOG=$LOG_DIR/$RUN_ID.log
STATUS=$LOG_DIR/$RUN_ID.status

mkdir -p "$LOG_DIR"
if [[ -e "$STATUS" ]] && ! grep -q '^EXIT=' "$STATUS" 2>/dev/null; then
  echo "REFUSE: incomplete prior STATUS $STATUS — human review required" >&2
  exit 99
fi
if [[ -e "$STATUS" ]] && grep -q '^EXIT=' "$STATUS"; then
  echo "REFUSE: prior completed STATUS $STATUS — will not auto-rerun" >&2
  exit 99
fi

# Root-owned log from the start
: >"$LOG"
chmod 0644 "$LOG" "$STATUS" 2>/dev/null || true
exec > >(stdbuf -oL -eL tee -a "$LOG") 2>&1

milestone() { echo "MILESTONE $(date -Is) $*"; echo "$*" >>"$STATUS"; }

die() {
  local rc=$1; shift
  echo "FATAL($rc): $*"
  echo "EXIT=$rc" >>"$STATUS"
  exit "$rc"
}

# --- helpers: bg_unbind_and_poll / bg_bind_and_poll (same hang model) ---
# (copy from host-only plan; bind variant writes to drivers/\$drv/bind)

# --- intel_desktop_gate as defined above ---

milestone "PHASE=START uid=$(id -u)"
[[ "$(id -u)" -eq 0 ]] || die 10 "must be root"

# Phase A: gates
intel_desktop_gate "$KWIN_PID" "$XWL_PID" || die 10 "intel_desktop_gate pre"
# … native driver tests, group 12, no qemu, controlC free, snapshot confirm …

milestone "PHASE=PRE_PCI_OK"

# Phase B: modprobe vfio WITHOUT ids
modprobe vfio || die 11 "modprobe vfio"
modprobe vfio_iommu_type1 || die 11 "modprobe vfio_iommu_type1"
modprobe vfio-pci || die 11 "modprobe vfio-pci"
if dmesg -T 2>/dev/null | tail -n 50 | grep -E 'vfio_pci: add \[10de:'; then
  die 11 "vfio dynamic ID add detected — abort before bind"
fi
milestone "PHASE=VFIO_MODULES_OK"

# Phase C: overrides → vfio-pci; PM on
echo vfio-pci > /sys/bus/pci/devices/$GPU/driver_override || die 12 "gpu override"
echo vfio-pci > /sys/bus/pci/devices/$AUD/driver_override || die 12 "aud override"
echo on > /sys/bus/pci/devices/$GPU/power/control
echo on > /sys/bus/pci/devices/$AUD/power/control
milestone "PHASE=OVERRIDES_VFIO"

# Phase D: audio → vfio
bg_unbind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD" || {
  rc=$?; [[ $rc -eq 2 ]] && die 2 "HUNG audio unbind"; die 13 "audio unbind fail"
}
# PCH gate…
bg_bind_and_poll /sys/bus/pci/drivers/vfio-pci "$AUD" || die 13 "audio vfio bind"
milestone "PHASE=AUD_VFIO_OK"
intel_desktop_gate "$KWIN_PID" "$XWL_PID" || die 14 "intel gate after audio vfio"

# Phase E: gpu → vfio
bg_unbind_and_poll /sys/bus/pci/drivers/nvidia "$GPU" || {
  rc=$?; [[ $rc -eq 2 ]] && die 2 "HUNG gpu unbind"; die 15 "gpu unbind fail"
}
bg_bind_and_poll /sys/bus/pci/drivers/vfio-pci "$GPU" || die 15 "gpu vfio bind"
milestone "PHASE=GPU_VFIO_OK"

# Phase F: mid verify (required)
# … vfio drivers, /dev/vfio/12, empty fuser, intel_desktop_gate …
milestone "PHASE=MID_VFIO_VERIFY_OK"

# Phase G: return — host overrides first
echo nvidia > /sys/bus/pci/devices/$GPU/driver_override || die 16 "gpu host override"
echo snd_hda_intel > /sys/bus/pci/devices/$AUD/driver_override || die 16 "aud host override"
bg_unbind_and_poll /sys/bus/pci/drivers/vfio-pci "$AUD" || die 16 "aud vfio unbind"
bg_unbind_and_poll /sys/bus/pci/drivers/vfio-pci "$GPU" || die 16 "gpu vfio unbind"
bg_bind_and_poll /sys/bus/pci/drivers/nvidia "$GPU" || die 17 "gpu nvidia bind"
# REQUIRED: nvidia-smi -L
if ! nvidia-smi -L; then die 17 "nvidia-smi -L failed"; fi
bg_bind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD" || die 18 "aud snd bind"
milestone "PHASE=HOST_RETURN_OK"

# Phase H: restore PM
echo "$PREV_POWER_CONTROL_GPU" > /sys/bus/pci/devices/$GPU/power/control
echo "$PREV_POWER_CONTROL_AUD" > /sys/bus/pci/devices/$AUD/power/control

# Phase I: final required gates
intel_desktop_gate "$KWIN_PID" "$XWL_PID" || die 19 "intel gate final"
# driver/override/PM assertions…

# Optional observations — MUST NOT fail the script
{
  journalctl -b -k --since "5 minutes ago" --no-pager 2>/dev/null \
    | grep -Ei 'NVRM|WPR2|Xid|vfio|02:00|snd_hda' | tail -n 100 || true
} || true

milestone "PHASE=DONE"
echo "EXIT=0" >>"$STATUS"
exit 0
```

**Launcher rules for the operator (human):**

- Run **once** via Konsole + `sudo bash reports/r0/_run_nvidia_vfio_cycle_once.sh` after baking PIDs/PM.
- If `EXIT≠0` or HUNG → **do not** re-run; follow recovery map.
- `EXIT=0` with complete milestones → success; do not run a second cycle “to be sure.”

---

## Pass criteria (experiment success)

1. Both functions reached `vfio-pci` together with viable `/dev/vfio/12` and empty holders.  
2. Intel desktop gates passed before, mid-VFIO, and after return (same KWin/Xwayland PIDs).  
3. Both functions returned to `nvidia` / `snd_hda_intel` with working `nvidia-smi`.  
4. Snapshotted `power/control` restored; positive host overrides left set.  
5. No VM started; no FLR sysfs write; no NVIDIA `rmmod`; no R0/WP/boot edits.  
6. Single execution only (no second cycle).

**This document does not claim the experiment succeeded.** Execution requires a separate explicit authorization.
