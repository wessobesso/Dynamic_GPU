# Experiment plan: NVIDIA → unbound → NVIDIA (host only)

> **Historical document (status updated 2026-12-20).** The switching it plans or gates has since been carried out and verified on this machine, including guest GPU use. See the [verification record](../../docs/VERIFICATION.md).

**Date:** 2026-12-18  
**Updated:** 2026-12-18 — CONDITIONAL PASS + final safety corrections (WP AND-match, bounded unbind helper)  
**Mode:** design only — **NOT EXECUTED**  
**Review status:** Final safety corrections applied; await explicit operator approval before any execution  
**WirePlumber on this host:** `0.5.21-1` (libwireplumber 0.5.21)  
**Scope:** PCI ownership cycle on `0000:02:00.0` + `0000:02:00.1` while R0 Intel compositor stays up  
**Out of scope:** VFIO, QEMU, Windows VM, FLR, NVIDIA module unloading, boot/initramfs/GRUB, NVPCF, SSDT, Windows NVMe (`0000:01:00.0`), SDDM/KWin/Xwayland restart

---

## Goal

Prove (or falsify) that both NVIDIA PCI functions can leave the host drivers, sit unbound, and return to `nvidia` / `snd_hda_intel` **without** restarting KWin/Xwayland/SDDM and **without** involving VFIO.

Success is a full ownership cycle + verification, not a single sysfs write.

---

## Baseline (verified read-only 2026-12-18)

| Item | Value |
| --- | --- |
| Boot | HOST_OWNED; no `dynamicgpu.mode=vm` |
| `0000:02:00.0` | `nvidia`, override `(null)`, `D3cold` / runtime suspended, `power/control=auto` |
| `0000:02:00.1` | `snd_hda_intel`, same PM |
| PCH audio `0000:80:1f.3` | `snd_hda_intel` (same module, separate PCI binding); desktop default sink |
| IOMMU group 12 | only `02:00.0` and `02:00.1` |
| R0 | **Active** — KWin Intel-only; lease = Intel only; no NVIDIA DRM fds via user `fuser` |
| NVIDIA HDMI | PipeWire card `alsa_card.pci-0000_02_00.1`, profile **off**, but WirePlumber may hold `/dev/snd/controlC0` |
| `vfio-pci` | **Not loaded** this boot |
| GPU reset | `flr bus` present — **not used** in this experiment |
| Audio reset | **No** `reset` node |
| VMs | shut off |

---

## Hang model (critical)

Userspace `timeout` **must not** kill a sysfs `unbind` write. Kernel PCI remove can continue in uninterruptible sleep after the writer is killed; Phase 3 documented non-zero NVRM `usage_count` waits that never finish. A timeout **cannot** cancel a kernel sysfs store.

**Required unbind pattern:**

1. Start `echo BDF > …/unbind` in the **background**.
2. For up to **15 seconds**, independently observe:
   - PCI `driver` symlink presence
   - writer process liveness via `/proc/<pid>` / `State:` (including zombie `Z`)
3. Call `wait` on the writer **only** after it has exited or become a zombie (bounded / immediate).
4. **Success** requires **both** writer exit status `0` **and** unbound driver state.
5. If the writer is still alive after 15s → **HUNG** (even if the symlink already disappeared — Phase 3: NVIDIA may unlink before finishing its usage wait).
6. On HUNG: **do not** kill the writer, **do not** issue another unbind, **do not** FLR, **do not** force recovery. Recovery is **reboot only**.
7. Nonzero writer exit → report explicitly; treat as failure (not success), even if unbound.

**Host shell note:** Bash here is `5.3.20` but `wait -t` is **not** available (`wait: -t: invalid option`). The helper therefore uses `/proc` state polling instead of timed `wait`.

Empty `fuser` does **not** prove NVRM `usage_count == 0`.

---

## Recoverable vs HUNG

| State | Class | Action |
| --- | --- | --- |
| Preconditions fail / `controlC0` still held | Abort (pre-mutation) | Restore WP config; no PCI writes |
| Audio unbound; GPU still `nvidia`; PCH OK | **Recoverable** | Rebind audio; stop; do not unbind GPU if PCH checks failed |
| Audio unbound; PCH/`80:1f.3` broken | **Abort** | Do **not** unbind GPU; reboot if audio unusable |
| GPU or audio unbind: writer still alive after 15s (bound or not) | **HUNG** | Reboot only — do not kill writer |
| Writer finished nonzero, or finished 0 but still bound | **FAIL** | Do not continue; recoverable only if state clearly rebindable; else reboot |
| Both unbound; GPU rebind fails (WPR2/Xid/bind error) | Failed rebind | Do not bind audio; do not FLR; **reboot** |
| GPU on `nvidia`; audio bind fails | **Recoverable** | Retry audio bind only; desktop OK |
| KWin/Xwayland PID change or panel dark | Failed continuity | **Reboot** |

---

## Reuse from existing DynamicGPU work

| Idea | Apply here? |
| --- | --- |
| Treat GPU+audio as one unit; audio D0 depends on GPU | **Yes** |
| Unbind **audio first**, GPU second | **Yes** |
| Bind **GPU first**, audio second | **Yes** |
| Set positive `driver_override` before unbind | **Yes** |
| Snapshot / restore **exact** `power/control` | **Yes** |
| No FLR on first test | **Yes** |
| No module unload on first test | **Yes** |
| Empty `fuser` ≠ safe unbind | **Yes** |

Clipboard unbind script: **do not execute**.

---

## WirePlumber drain (hard precondition)

Drain is **mandatory** before any PCI unbind.

### Temporary rule (AND within one match object)

**Verified on WirePlumber 0.5.21 (this host):**

- In a `matches = [ ... ]` array, **separate match objects are OR-ed** (documented in `/usr/share/doc/wireplumber/examples/wireplumber.conf.d/filter-graph.conf`: “the matches entries are OR-ed”).
- **Multiple properties inside one match object are AND-ed** — same pattern as shipped examples in `/usr/share/doc/wireplumber/examples/wireplumber.conf.d/access.conf` (e.g. `pipewire.access` **and** `media.category` in a single `{ }` object).
- Two separate match objects (previous draft) would disable the device if **either** property matched alone — too loose. One object requiring **both** keys is correct.

`device.name` is assigned in `prepareDevice()` **before** rules run (`alsa.lua`); `device.bus-path` comes from udev and is present on this device. Both are available at match time.

```conf
# ~/.config/wireplumber/wireplumber.conf.d/50-dynamicgpu-disable-nvidia-hdmi.conf
# TEMPORARY — remove after experiment (or on abort before PCI mutation)
monitor.alsa.rules = [
  {
    matches = [
      {
        device.bus-path = "pci-0000:02:00.1"
        device.name = "alsa_card.pci-0000_02_00.1"
      }
    ]
    actions = {
      update-props = {
        device.disabled = true
      }
    }
  }
]
```

On WirePlumber restart, `device.disabled` skips `createDevice()` in `alsa.lua` (no ACP open for that card) **if** the rule matches.

### Drain procedure

```text
NOT EXECUTED
1. Write the rule above.
2. systemctl --user restart wireplumber
3. fuser -v /dev/snd/controlC0
4. If still held: systemctl --user stop wireplumber; recheck fuser
5. If still held: ABORT experiment (no PCI writes). Restore rule removal / start wireplumber as needed for normal audio.
6. Only if controlC0 has no holders: proceed.
```

If WirePlumber was **stopped** for the unbind window, restart it only after both PCI functions are rebound (or on abort/reboot). Do not disable PCH card `alsa_card.pci-0000_80_1f.3`.

---

## FLR

**Do not** write `/sys/bus/pci/devices/0000:02:00.0/reset`. Audio has no reset node; FLR is out of scope.

---

## Preconditions (all must pass)

```text
NOT EXECUTED — checklist

1. R0 active: KWIN_DRM_DEVICES=/dev/dri/intel-card; AMS GPU 0 only; lease Intel-only
2. Record KWIN_PID and XWL_PID
3. Intel panel connected (e.g. card1-eDP-1)
4. Drivers: 02:00.0=nvidia, 02:00.1=snd_hda_intel, 00:02.0=i915, 80:1f.3=snd_hda_intel
5. VMs shut off; no qemu
6. No nvidia-smi compute apps; user fuser empty on /dev/nvidia* and NVIDIA DRM
7. Root fd audit: no NVIDIA DRM/char fds in kwin/Xwayland/logind (best effort)
8. Default sink is PCH/ACE (not NVIDIA HDMI)
9. WirePlumber drain complete: controlC0 has no holders (hard gate)
10. Snapshot exact power/control for 02:00.0 and 02:00.1 (do not assume "auto")
11. Operator approval; never touch 0000:01:00.0
```

---

## Exact transition sequence

Constants:

```bash
# NOT EXECUTED
GPU=0000:02:00.0
AUD=0000:02:00.1
PCH=0000:80:1f.3
POLL_UNBIND_S=15
TIMEOUT_REBIND_S=30
```

### Helper: background unbind + independent monitoring (NOT EXECUTED)

```bash
# NOT EXECUTED — do not timeout-kill or wait unboundedly on the writer
# Requires: bash with /proc; POLL_UNBIND_S (default 15)
# Note: this host's bash 5.3.20 does not support `wait -t`; use /proc State instead.
bg_unbind_and_poll() {
  local driver_path="$1"   # e.g. /sys/bus/pci/drivers/nvidia
  local bdf="$2"
  local deadline="${3:-$POLL_UNBIND_S}"
  local dev="/sys/bus/pci/devices/$bdf"

  ( echo "$bdf" > "$driver_path/unbind" ) &
  local wpid=$!

  local unbound=0 writer_done=0 writer_rc=999 i=0 state

  while (( i < deadline )); do
    sleep 1
    i=$((i + 1))

    if [[ ! -e "$dev/driver" ]]; then
      unbound=1
    fi

    # Reap only when the writer has exited or is a zombie — never unbounded wait
    # on a live (incl. D-state) task. kill -0 is insufficient (zombies still "exist").
    if [[ ! -d "/proc/$wpid" ]]; then
      set +e
      wait "$wpid"
      writer_rc=$?
      set -e
      writer_done=1
      break
    fi
    state=$(awk '/^State:/{print $2}' "/proc/$wpid/status" 2>/dev/null || true)
    if [[ "$state" == "Z" ]]; then
      set +e
      wait "$wpid"
      writer_rc=$?
      set -e
      writer_done=1
      break
    fi
  done

  if [[ "$writer_done" -eq 0 ]]; then
    if [[ -d "/proc/$wpid" ]]; then
      state=$(awk '/^State:/{print $2}' "/proc/$wpid/status" 2>/dev/null || echo '?')
      if [[ ! -e "$dev/driver" ]]; then unbound=1; else unbound=0; fi
      echo "HUNG: bdf=$bdf wpid=$wpid state=$state unbound=$unbound after ${deadline}s"
      echo "Recovery: reboot only. Do not kill writer, unbind again, FLR, or force sysfs."
      return 2
    fi
    set +e
    wait "$wpid"
    writer_rc=$?
    set -e
    writer_done=1
  fi

  if [[ ! -e "$dev/driver" ]]; then unbound=1; else unbound=0; fi

  if [[ "$unbound" -ne 1 ]]; then
    echo "FAIL: still bound after writer finished writer_rc=$writer_rc bdf=$bdf"
    return 1
  fi
  if [[ "$writer_rc" -ne 0 ]]; then
    echo "FAIL: unbound but writer nonzero exit writer_rc=$writer_rc bdf=$bdf"
    return 1
  fi

  echo "OK: unbound bdf=$bdf writer_rc=0"
  return 0
}
```

**Limitation (stated clearly):** No userspace mechanism can cancel a blocking kernel sysfs `unbind`. This helper only **detects** HUNG within 15s and refuses further mutation. Mock validation used a **sysfs-coupled** writer (unbind work + exit in the same task). A FIFO mock cannot fully emulate “write returns only after store completes”; do not treat FIFO tests as proof of kernel behavior.

---

### Phase A — Snapshot

```bash
# NOT EXECUTED
for d in $GPU $AUD; do
  echo "driver=$(basename $(readlink -f /sys/bus/pci/devices/$d/driver))"
  echo "override=[$(cat /sys/bus/pci/devices/$d/driver_override)]"
  # Exact values — store PREV_POWER_CONTROL[$d]=...
  echo "power_control=$(cat /sys/bus/pci/devices/$d/power/control)"
  echo "power_state=$(cat /sys/bus/pci/devices/$d/power_state)"
done
basename "$(readlink -f /sys/bus/pci/devices/$PCH/driver)"   # expect snd_hda_intel
KWIN_PID=$(pgrep -n kwin_wayland)
XWL_PID=$(pgrep -n Xwayland)
wpctl status
```

**Expected:** host drivers; recorded exact `power/control` strings.

---

### Phase B — Drain WirePlumber (hard gate)

As in WirePlumber section above. **Abort** if `controlC0` remains held.

---

### Phase C — Arm overrides (no unbind yet)

```bash
# NOT EXECUTED — root
echo nvidia > /sys/bus/pci/devices/$GPU/driver_override
echo snd_hda_intel > /sys/bus/pci/devices/$AUD/driver_override
# Verify overrides stuck:
cat /sys/bus/pci/devices/$GPU/driver_override   # nvidia
cat /sys/bus/pci/devices/$AUD/driver_override   # snd_hda_intel
# Transition PM: set on for both (snapshot already saved exact originals)
echo on > /sys/bus/pci/devices/$GPU/power/control
echo on > /sys/bus/pci/devices/$AUD/power/control
```

**Policy:** Keep `driver_override` set through final verification. Clearing is **optional only after a complete Phase I pass**.

---

### Phase D — Unbind audio, then PCH continuity gate

```bash
# NOT EXECUTED — root
bg_unbind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD"
# If return 2 → HUNG → reboot only. Stop.
# If unbound, immediately:
test "$(basename "$(readlink -f /sys/bus/pci/devices/$PCH/driver)")" = "snd_hda_intel"
wpctl status    # default sink must still be PCH/ACE
fuser -v /dev/snd/controlC1   # must remain usable (WirePlumber or none — not an error if WP stopped)
# If ANY PCH check fails → do NOT unbind GPU; attempt:
#   echo $AUD > /sys/bus/pci/drivers/snd_hda_intel/bind
#   restore WP; restore power/control from snapshot if safe
#   if audio still broken → reboot
```

**Expected:** `02:00.1` unbound; `80:1f.3` still `snd_hda_intel`; default sink PCH/ACE; `controlC1` usable.

---

### Phase E — Unbind GPU

```bash
# NOT EXECUTED — root — only if Phase D PCH checks passed
bg_unbind_and_poll /sys/bus/pci/drivers/nvidia "$GPU"
# If return 2 → HUNG → reboot only.
# Optional recoverable note: if GPU still nvidia and audio already rebound attempt was needed, do not FLR.
```

**Expected:** `02:00.0` unbound; KWin/Xwayland PIDs unchanged; Intel panel lit.

---

### Phase F — Dwell unbound

```bash
# NOT EXECUTED
sleep 3
# record drivers, panel, PIDs, journal tail
```

---

### Phase G — Rebind GPU, then audio (gated)

```bash
# NOT EXECUTED — root
# modules expected still loaded; if nvidia missing: modprobe nvidia nvidia_modeset nvidia_drm nvidia_uvm
echo "$GPU" > /sys/bus/pci/drivers/nvidia/bind

for i in $(seq 1 $TIMEOUT_REBIND_S); do
  [[ -e /dev/dri/by-path/pci-0000:02:00.0-card ]] && break
  sleep 1
done

# GATE: audio bind ONLY if GPU successfully on nvidia
test "$(basename "$(readlink -f /sys/bus/pci/devices/$GPU/driver)")" = "nvidia"
# If not nvidia → do NOT bind audio; reboot recovery

nvidia-modprobe -c0 -u 2>/dev/null || true
echo "$AUD" > /sys/bus/pci/drivers/snd_hda_intel/bind
# If audio bind fails but GPU is nvidia → recoverable: retry audio bind only
```

---

### Phase H — Restore exact runtime PM

```bash
# NOT EXECUTED — use snapshotted strings, not assumed "auto"
echo "$PREV_POWER_CONTROL_GPU" > /sys/bus/pci/devices/$GPU/power/control
echo "$PREV_POWER_CONTROL_AUD" > /sys/bus/pci/devices/$AUD/power/control
# Leave driver_override set (nvidia / snd_hda_intel) through Phase I
```

---

### Phase I — Restore WirePlumber

```bash
# NOT EXECUTED — user
# If WP was stopped: systemctl --user start wireplumber
rm -f ~/.config/wireplumber/wireplumber.conf.d/50-dynamicgpu-disable-nvidia-hdmi.conf
systemctl --user restart wireplumber
# Confirm PCH/ACE still default; NVIDIA HDMI may reappear with profile off
```

---

### Phase J — Verification (pass criteria)

All required:

1. **Drivers:** `02:00.0`→`nvidia`; `02:00.1`→`snd_hda_intel`; `00:02.0`→`i915`; `80:1f.3`→`snd_hda_intel`
2. **Overrides:** still `nvidia` / `snd_hda_intel` (expected until optional post-pass clear)
3. **PM:** `power/control` matches snapshotted originals
4. **`nvidia-smi`** lists RTX 5060
5. **DRM:** `/dev/dri/by-path/pci-0000:02:00.0-card` and `-render` exist
6. **Char devices:** `/dev/nvidiactl` and `/dev/nvidia0` exist (after modprobe if needed)
7. **PCH continuity:** default sink PCH/ACE; `controlC1` usable
8. **PID continuity:** `pgrep -n kwin_wayland` == `$KWIN_PID`; Xwayland == `$XWL_PID`
9. **R0:** AMS GPU 0 only; lease Intel-only; `KWIN_DRM_DEVICES` still set
10. **Panel:** Intel eDP connected; session usable
11. **Journal:** no `usage_count` hang left behind; no WPR2 / `RmInitAdapter` / fatal Xid for this window (`journalctl -b -k` / dmesg for `NVRM|WPR2|Xid|02:00|snd_hda`)

Optional after **complete pass only:**

```bash
# NOT EXECUTED — optional cleanup
echo > /sys/bus/pci/devices/$GPU/driver_override
echo > /sys/bus/pci/devices/$AUD/driver_override
```

---

## Rollback / recovery map

| Stage | Class | Recovery (**NOT EXECUTED**) |
| --- | --- | --- |
| Before PCI writes | Abort | Remove WP rule; `systemctl --user start/restart wireplumber` |
| Audio unbound; PCH OK; GPU still nvidia | Recoverable | `echo 0000:02:00.1 > /sys/bus/pci/drivers/snd_hda_intel/bind`; restore WP; restore snapshotted `power/control` |
| Audio unbound; PCH broken | Abort | Do not unbind GPU; reboot if needed |
| Unbind poll HUNG (audio or GPU) | **HUNG** | **`systemctl reboot`** — GRUB `Arch Linux`. No FLR, no second unbind, no vfio |
| Both unbound; GPU rebind fails | Failed | Reboot only (do not bind audio; do not FLR; do not vfio) |
| GPU nvidia; audio bind fails | Recoverable | Retry `echo 0000:02:00.1 > …/snd_hda_intel/bind` |
| Desktop / panel / PID failure | Failed | Reboot |

This experiment **must not** bind `vfio-pci` as consolation.

---

## Commands appendix (all NOT EXECUTED)

```bash
# ===== NOT EXECUTED — revised NVIDIA → unbound → NVIDIA =====
set -euo pipefail
GPU=0000:02:00.0
AUD=0000:02:00.1
PCH=0000:80:1f.3

# Preconditions + WP hard drain already done
# PREV_POWER_CONTROL_* already snapshotted

echo nvidia > /sys/bus/pci/devices/$GPU/driver_override
echo snd_hda_intel > /sys/bus/pci/devices/$AUD/driver_override
echo on > /sys/bus/pci/devices/$GPU/power/control
echo on > /sys/bus/pci/devices/$AUD/power/control

# Audio unbind: background + 15s poll (see helper). HUNG → reboot only.
# PCH checks: 80:1f.3, default sink, controlC1 — fail → do not GPU unbind

# GPU unbind: background + 15s poll. HUNG → reboot only.

# Rebind GPU; verify driver==nvidia; only then bind audio

echo "$PREV_POWER_CONTROL_GPU" > /sys/bus/pci/devices/$GPU/power/control
echo "$PREV_POWER_CONTROL_AUD" > /sys/bus/pci/devices/$AUD/power/control
# overrides remain set through verification
```

---

## Mock validation (no real PCI / no real sysfs writes)

Exercised the monitor logic against temporary mock paths only (`/tmp/dg-unbind-mock.*`):

| Case | Result |
| --- | --- |
| ok (unbind then writer exit 0) | `OK` exit 0 |
| slow_ok (~2s then unbind+exit 0) | `OK` exit 0 |
| stuck_still_bound (writer lives, still bound) | `HUNG` unbound=0 exit 2 |
| stuck_after_unbound (symlink gone, writer still alive) | `HUNG` unbound=1 exit 2 |
| fail_writer_rc (unbound, writer exit 7) | `FAIL_WRITER_RC` exit 1 |

Harness killed leftover mock sleepers only after classifying HUNG — the **plan forbids** killing a real sysfs writer.

## Remaining uncertainties (execution must resolve)

1. NVRM `usage_count` despite empty `fuser`
2. logind DRM masters not visible to user `fuser`
3. Whether WP rule alone frees `controlC0` (stop WP if not)
4. GSP after brief unbound dwell with modules kept loaded
5. Char-node recreate without `nvidia-persistenced`
6. Real sysfs writer exit codes on I/O error (mock covered nonzero path; kernel may surface as shell write failure)

---

## Stop

**Do not execute** until the operator explicitly approves this revised sequence. No VFIO, VM, FLR, module unload, boot changes, or compositor restart.
