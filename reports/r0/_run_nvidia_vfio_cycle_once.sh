#!/bin/bash
# DynamicGPU: NVIDIA → VFIO → NVIDIA (host PCI only)
# One-shot execution wrapper — complete helpers, no placeholders, no auto-retry.
# Authorization required before run. Never launch from an automatic retry loop.
#
# Usage: sudo bash reports/r0/_run_nvidia_vfio_cycle_once.sh
#
# Restrictions enforced by this script's control flow:
# - Only 0000:02:00.0 and 0000:02:00.1
# - No FLR/reset sysfs writes, no NVIDIA rmmod, no VM, no WP/R0/boot edits
# - Never kill a live sysfs writer; HUNG → EXIT=2 (reboot-only guidance)

set -u
# Intentionally NO set -e and NO set -o pipefail.
# Required steps check return codes explicitly so optional greps cannot fail the run.

# ---------------------------------------------------------------------------
# Baked live snapshot (generated at write time 2026-12-18)
# ---------------------------------------------------------------------------
GPU=0000:02:00.0
AUD=0000:02:00.1
PCH=0000:80:1f.3
IOMMU_GROUP=12
POLL_S=15
TIMEOUT_BIND_S=30

KWIN_PID="${KWIN_PID:-$(pgrep -n kwin_wayland)}"
XWL_PID="${XWL_PID:-$(pgrep -n Xwayland)}"
PREV_POWER_CONTROL_GPU='auto'
PREV_POWER_CONTROL_AUD='auto'
PREV_OVERRIDE_GPU='nvidia'
PREV_OVERRIDE_AUD='snd_hda_intel'

RUN_ID='vfio-cycle-20261218T103855'
LOG_DIR=/var/tmp/dynamicgpu
LOG=$LOG_DIR/${RUN_ID}.log
STATUS=$LOG_DIR/${RUN_ID}.status

HOST_USER="${HOST_USER:-${SUDO_USER:-}}"
if [[ -z "$HOST_USER" || "$HOST_USER" == "root" ]]; then
  echo "Set HOST_USER or run via sudo from the desktop account." >&2
  exit 1
fi
HOST_UID="${HOST_UID:-$(id -u "$HOST_USER")}"
HOST_RUNTIME=/run/user/${HOST_UID}
HOST_DBUS=unix:path=${HOST_RUNTIME}/bus
HOST_WAYLAND=wayland-1

# NVIDIA HDMI ALSA control (by-path); do not assume card index forever
NVIDIA_SND_CTRL=/dev/snd/by-path/pci-0000:02:00.1
PCH_SND_CTRL=/dev/snd/by-path/pci-0000:80:1f.3

JOURNAL_CURSOR=''

# ---------------------------------------------------------------------------
# Logging / one-shot lock
# ---------------------------------------------------------------------------
mkdir -p "$LOG_DIR"
chmod 0755 "$LOG_DIR"

if [[ -e "$STATUS" ]]; then
  if grep -q '^EXIT=' "$STATUS" 2>/dev/null; then
    echo "REFUSE: prior completed STATUS exists: $STATUS" >&2
    echo "One-shot lock: will not auto-rerun. Human must clear after review." >&2
    exit 99
  fi
  echo "REFUSE: incomplete prior STATUS exists: $STATUS" >&2
  echo "One-shot lock: human review required before any new run." >&2
  exit 99
fi

# Root-owned empty log + status from the first byte
: >"$LOG"
: >"$STATUS"
chown root:root "$LOG" "$STATUS" 2>/dev/null || true
chmod 0644 "$LOG" "$STATUS"

# Reliable append logging (avoids process-substitution tee races that lost prior transcripts)
log() {
  # shellcheck disable=SC2034
  local IFS=' '
  printf '%s\n' "$*" | tee -a "$LOG"
}

milestone() {
  local m="$*"
  log "MILESTONE $(date -Is) $m"
  printf '%s\n' "$m" >>"$STATUS"
}

die() {
  local rc=$1
  shift
  log "FATAL rc=$rc: $*"
  printf 'EXIT=%s\n' "$rc" >>"$STATUS"
  exit "$rc"
}

need_root() {
  [[ "$(id -u)" -eq 0 ]] || die 10 "must run as root"
}

pci_driver() {
  local bdf=$1
  local link
  link=$(readlink -f "/sys/bus/pci/devices/$bdf/driver" 2>/dev/null) || { echo none; return 0; }
  basename "$link"
}

# ---------------------------------------------------------------------------
# Hang-safe sysfs helpers (never kill writer)
# ---------------------------------------------------------------------------
bg_unbind_and_poll() {
  local driver_path=$1
  local bdf=$2
  local deadline=${3:-$POLL_S}
  local dev="/sys/bus/pci/devices/$bdf"
  local wpid unbound=0 writer_done=0 writer_rc=999 i=0 state

  log "UNBIND_START driver_path=$driver_path bdf=$bdf deadline=${deadline}s"
  ( echo "$bdf" >"$driver_path/unbind" ) &
  wpid=$!

  while (( i < deadline )); do
    sleep 1
    i=$((i + 1))
    if [[ ! -e "$dev/driver" ]]; then
      unbound=1
    fi
    if [[ ! -d "/proc/$wpid" ]]; then
      wait "$wpid"
      writer_rc=$?
      writer_done=1
      break
    fi
    state=$(awk '/^State:/{print $2}' "/proc/$wpid/status" 2>/dev/null || true)
    if [[ "$state" == "Z" ]]; then
      wait "$wpid"
      writer_rc=$?
      writer_done=1
      break
    fi
  done

  if [[ "$writer_done" -eq 0 ]]; then
    if [[ -d "/proc/$wpid" ]]; then
      state=$(awk '/^State:/{print $2}' "/proc/$wpid/status" 2>/dev/null || echo '?')
      if [[ ! -e "$dev/driver" ]]; then unbound=1; else unbound=0; fi
      log "HUNG: bdf=$bdf wpid=$wpid state=$state unbound=$unbound after ${deadline}s"
      log "Recovery: reboot only. Do not kill writer, unbind again, FLR, or force sysfs."
      return 2
    fi
    wait "$wpid"
    writer_rc=$?
    writer_done=1
  fi

  if [[ ! -e "$dev/driver" ]]; then unbound=1; else unbound=0; fi

  if [[ "$unbound" -ne 1 ]]; then
    log "FAIL: still bound after writer finished writer_rc=$writer_rc bdf=$bdf driver=$(pci_driver "$bdf")"
    return 1
  fi
  if [[ "$writer_rc" -ne 0 ]]; then
    log "FAIL: unbound but writer nonzero exit writer_rc=$writer_rc bdf=$bdf"
    return 1
  fi

  log "OK: unbound bdf=$bdf writer_rc=0"
  return 0
}

bg_bind_and_poll() {
  local driver_path=$1
  local bdf=$2
  local expect_drv=$3
  local deadline=${4:-$POLL_S}
  local wpid writer_done=0 writer_rc=999 i=0 state cur

  log "BIND_START driver_path=$driver_path bdf=$bdf expect=$expect_drv deadline=${deadline}s"
  ( echo "$bdf" >"$driver_path/bind" ) &
  wpid=$!

  while (( i < deadline )); do
    sleep 1
    i=$((i + 1))
    if [[ ! -d "/proc/$wpid" ]]; then
      wait "$wpid"
      writer_rc=$?
      writer_done=1
      break
    fi
    state=$(awk '/^State:/{print $2}' "/proc/$wpid/status" 2>/dev/null || true)
    if [[ "$state" == "Z" ]]; then
      wait "$wpid"
      writer_rc=$?
      writer_done=1
      break
    fi
  done

  if [[ "$writer_done" -eq 0 ]]; then
    if [[ -d "/proc/$wpid" ]]; then
      state=$(awk '/^State:/{print $2}' "/proc/$wpid/status" 2>/dev/null || echo '?')
      cur=$(pci_driver "$bdf")
      log "HUNG: bind bdf=$bdf wpid=$wpid state=$state driver=$cur after ${deadline}s"
      log "Recovery: reboot only. Do not kill writer."
      return 2
    fi
    wait "$wpid"
    writer_rc=$?
    writer_done=1
  fi

  cur=$(pci_driver "$bdf")
  if [[ "$cur" != "$expect_drv" ]]; then
    log "FAIL: bind expected $expect_drv got $cur writer_rc=$writer_rc bdf=$bdf"
    return 1
  fi
  if [[ "$writer_rc" -ne 0 ]]; then
    log "FAIL: bound correctly but writer nonzero exit writer_rc=$writer_rc bdf=$bdf"
    return 1
  fi

  log "OK: bound bdf=$bdf driver=$cur writer_rc=0"
  return 0
}

# ---------------------------------------------------------------------------
# Recoverable audio restore (documented only — used on abort before GPU vfio)
# ---------------------------------------------------------------------------
recover_audio_to_host() {
  log "RECOVERY: restoring audio $AUD to snd_hda_intel (documented recoverable path)"
  echo snd_hda_intel >"/sys/bus/pci/devices/$AUD/driver_override" || true
  local cur
  cur=$(pci_driver "$AUD")
  if [[ "$cur" == "vfio-pci" ]]; then
    bg_unbind_and_poll /sys/bus/pci/drivers/vfio-pci "$AUD" || {
      log "RECOVERY: audio vfio unbind failed rc=$? — reboot guidance"
      return 1
    }
  fi
  cur=$(pci_driver "$AUD")
  if [[ "$cur" == "none" || "$cur" == "" ]]; then
    bg_bind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD" snd_hda_intel || {
      log "RECOVERY: audio host bind failed"
      return 1
    }
  elif [[ "$cur" != "snd_hda_intel" ]]; then
    log "RECOVERY: unexpected audio driver $cur"
    return 1
  fi
  echo "$PREV_POWER_CONTROL_AUD" >"/sys/bus/pci/devices/$AUD/power/control" || true
  echo "$PREV_POWER_CONTROL_GPU" >"/sys/bus/pci/devices/$GPU/power/control" || true
  # Restore GPU override to host positive if we had changed only audio path
  if [[ "$(cat /sys/bus/pci/devices/$GPU/driver_override)" == "vfio-pci" ]]; then
    # GPU still on nvidia expected in recoverable audio-only aborts
    echo nvidia >"/sys/bus/pci/devices/$GPU/driver_override" || true
  fi
  log "RECOVERY: audio restore attempted; driver=$(pci_driver "$AUD")"
  return 0
}

# ---------------------------------------------------------------------------
# Intel desktop ownership gate (required)
# ---------------------------------------------------------------------------
no_nvidia_fds() {
  local pid=$1 label=$2
  local fd t bad=0
  if [[ ! -r "/proc/$pid/fd" ]]; then
    log "FD_AUDIT: cannot read /proc/$pid/fd for $label"
    return 1
  fi
  for fd in /proc/$pid/fd/*; do
    t=$(readlink "$fd" 2>/dev/null) || continue
    case "$t" in
      *nvidia*|*dri/card0*|*dri/renderD129*|*/0000:02:00.0*|*/0000:02:00.1*)
        log "FD_AUDIT FAIL $label $fd -> $t"
        bad=1
        ;;
    esac
  done
  [[ "$bad" -eq 0 ]] || return 1
  log "FD_AUDIT OK $label pid=$pid (no NVIDIA DRM/char deps)"
  return 0
}

intel_desktop_gate() {
  local tag=$1
  local expect_kwin=$2
  local expect_xwl=$3
  local sess kwin_pid xwl_pid info lease_out panel intel_drv

  log "======== INTEL_DESKTOP_GATE ($tag) ========"

  sess=$(loginctl show-session "$(loginctl | awk -v user="$HOST_USER" '$1 && $0 ~ user && /seat0/{print $1; exit}')" -p Type --value 2>/dev/null || true)
  [[ "$sess" == "wayland" ]] || { log "FAIL($tag): session Type=$sess (want wayland)"; return 1; }
  log "OK($tag): session wayland"

  kwin_pid=$(pgrep -n kwin_wayland) || { log "FAIL($tag): no kwin_wayland"; return 1; }
  xwl_pid=$(pgrep -n Xwayland) || { log "FAIL($tag): no Xwayland"; return 1; }
  [[ "$kwin_pid" == "$expect_kwin" ]] || { log "FAIL($tag): KWin PID $kwin_pid != $expect_kwin"; return 1; }
  [[ "$xwl_pid" == "$expect_xwl" ]] || { log "FAIL($tag): Xwayland PID $xwl_pid != $expect_xwl"; return 1; }
  log "OK($tag): PIDs kwin=$kwin_pid xwl=$xwl_pid"

  # Plasma / KDE still present
  pgrep -x plasmashell >/dev/null || { log "FAIL($tag): plasmashell not running"; return 1; }
  log "OK($tag): plasmashell running"

  info=$(sudo -u "$HOST_USER" env DBUS_SESSION_BUS_ADDRESS="$HOST_DBUS" \
    qdbus6 org.kde.KWin /KWin org.kde.KWin.supportInformation 2>/dev/null || true)
  [[ -n "$info" ]] || { log "FAIL($tag): empty KWin supportInformation"; return 1; }

  printf '%s\n' "$info" | grep -Fq 'KWIN_DRM_DEVICES=/dev/dri/intel-card' \
    || { log "FAIL($tag): KWIN_DRM_DEVICES"; return 1; }
  printf '%s\n' "$info" | grep -Fq 'KWIN_RENDER_NODES=/dev/dri/intel-render' \
    || { log "FAIL($tag): KWIN_RENDER_NODES"; return 1; }
  printf '%s\n' "$info" | grep -Fq 'OpenGL vendor string: Intel' \
    || { log "FAIL($tag): OpenGL vendor not Intel"; return 1; }
  printf '%s\n' "$info" | grep -Fq 'OpenGL renderer string: Mesa Intel(R) Graphics (ARL)' \
    || { log "FAIL($tag): OpenGL renderer not Intel ARL"; return 1; }
  log "OK($tag): KWin DRM env + Intel ARL OpenGL"

  lease_out=$(sudo -u "$HOST_USER" env XDG_RUNTIME_DIR="$HOST_RUNTIME" WAYLAND_DISPLAY="$HOST_WAYLAND" \
    wayland-info -i wp_drm_lease_device_v1 2>/dev/null || true)
  printf '%s\n' "$lease_out" | grep -Fq '/dev/dri/card1' \
    || { log "FAIL($tag): DRM lease not /dev/dri/card1"; log "$lease_out"; return 1; }
  log "OK($tag): DRM lease /dev/dri/card1"

  [[ "$(readlink -f /dev/dri/intel-card)" == "/dev/dri/card1" ]] \
    || { log "FAIL($tag): intel-card symlink"; return 1; }
  [[ "$(readlink -f /dev/dri/intel-render)" == "/dev/dri/renderD128" ]] \
    || { log "FAIL($tag): intel-render symlink"; return 1; }

  panel=$(cat /sys/class/drm/card1-eDP-1/status 2>/dev/null || echo missing)
  [[ "$panel" == "connected" ]] || { log "FAIL($tag): Intel eDP status=$panel"; return 1; }
  log "OK($tag): Intel panel connected"

  intel_drv=$(pci_driver 0000:00:02.0)
  [[ "$intel_drv" == "i915" ]] || { log "FAIL($tag): Intel driver=$intel_drv"; return 1; }

  no_nvidia_fds "$kwin_pid" "kwin_wayland" || return 1
  no_nvidia_fds "$xwl_pid" "Xwayland" || return 1

  log "INTEL_DESKTOP_GATE_OK ($tag)"
  return 0
}

pch_audio_ok() {
  local pch_drv sink_info audio_block default_sink
  pch_drv=$(pci_driver "$PCH")
  [[ "$pch_drv" == "snd_hda_intel" ]] || { log "FAIL: PCH driver=$pch_drv"; return 1; }
  [[ -e "$PCH_SND_CTRL" || -e /dev/snd/controlC1 ]] || { log "FAIL: PCH control node missing"; return 1; }

  sink_info=$(sudo -u "$HOST_USER" env XDG_RUNTIME_DIR="$HOST_RUNTIME" \
    wpctl status 2>/dev/null || true)
  # wpctl tree uses box-drawing prefixes (e.g. " │  *   40. ACE..."); match '*' not ^\s+\*
  # Restrict to the Audio section (before Video) to avoid the empty Video Sinks list.
  audio_block=$(printf '%s\n' "$sink_info" | sed -n '/^Audio$/,/^Video$/p')
  default_sink=$(printf '%s\n' "$audio_block" | sed -n '/Sinks:/,/Sources:/p' | grep -E '\*' | head -n1 || true)
  [[ -n "$default_sink" ]] || {
    log "FAIL: no default sink (*) in Audio section"
    log "$sink_info"
    return 1
  }
  log "default_sink_line=$default_sink"
  if printf '%s\n' "$default_sink" | grep -qiE 'nvidia|GB206|hdmi'; then
    log "FAIL: default sink looks like NVIDIA HDMI"
    return 1
  fi
  if ! printf '%s\n' "$default_sink" | grep -qiE 'ACE|Chipset|Analog'; then
    log "FAIL: default sink not PCH/ACE-like: $default_sink"
    return 1
  fi
  log "OK: PCH/ACE audio continuity"
  return 0
}

nvidia_hdmi_ctrl_free() {
  # Prefer by-path; fall back to controlC0 if by-path missing
  local node=$NVIDIA_SND_CTRL
  if [[ ! -e "$node" ]]; then
    node=/dev/snd/controlC0
  fi
  if [[ ! -e "$node" ]]; then
    log "OK: NVIDIA HDMI control node absent (already unbound/disabled)"
    return 0
  fi
  if fuser "$node" >/dev/null 2>&1; then
    log "FAIL: NVIDIA HDMI control held: $node"
    fuser -v "$node" 2>&1 | tee -a "$LOG" || true
    return 1
  fi
  log "OK: NVIDIA HDMI control free ($node)"
  return 0
}

iommu_group_exact() {
  local dir=/sys/kernel/iommu_groups/$IOMMU_GROUP/devices
  local list
  list=$(ls "$dir" 2>/dev/null | tr '\n' ' ')
  log "IOMMU group $IOMMU_GROUP devices: $list"
  [[ -e "$dir/$GPU" && -e "$dir/$AUD" ]] || return 1
  # Exactly two entries
  local count
  count=$(ls -1 "$dir" | wc -l)
  [[ "$count" -eq 2 ]] || { log "FAIL: IOMMU group count=$count"; return 1; }
  return 0
}

# ===========================================================================
# MAIN
# ===========================================================================
need_root
milestone "PHASE=START uid=$(id -u) run=$RUN_ID"
log "Baked: KWIN_PID=$KWIN_PID XWL_PID=$XWL_PID"
log "Baked: PM gpu=$PREV_POWER_CONTROL_GPU aud=$PREV_POWER_CONTROL_AUD"
log "Baked: override gpu=$PREV_OVERRIDE_GPU aud=$PREV_OVERRIDE_AUD"
log "WP rule: untouched by this script"

# --- Preconditions ---
milestone "PHASE=PRECHECKS"

if grep -Eq 'dynamicgpu\.mode=vm' /proc/cmdline; then
  die 10 "HOST_OWNED required; found dynamicgpu.mode=vm"
fi
log "OK: cmdline HOST_OWNED (no dynamicgpu.mode=vm)"

# R0 startup log evidence for this boot / this KWin PID
if ! journalctl -b --no-pager 2>/dev/null \
    | grep -F "kwin_wayland[${KWIN_PID}]: KWIN environment variables" \
    | grep -Fq 'KWIN_DRM_DEVICES=/dev/dri/intel-card'; then
  die 10 "R0 startup log evidence missing for kwin_wayland[$KWIN_PID]"
fi
log "OK: R0 startup journal evidence for kwin[$KWIN_PID]"

[[ "$(pci_driver "$GPU")" == "nvidia" ]] || die 10 "GPU not on nvidia ($(pci_driver "$GPU"))"
[[ "$(pci_driver "$AUD")" == "snd_hda_intel" ]] || die 10 "AUD not on snd_hda_intel ($(pci_driver "$AUD"))"
[[ "$(pci_driver 0000:00:02.0)" == "i915" ]] || die 10 "Intel not on i915"
[[ "$(pci_driver "$PCH")" == "snd_hda_intel" ]] || die 10 "PCH not on snd_hda_intel"
iommu_group_exact || die 10 "IOMMU group $IOMMU_GROUP invalid"

if pgrep -a qemu-system >/dev/null 2>&1; then
  die 10 "qemu running — abort"
fi
if command -v virsh >/dev/null 2>&1; then
  if virsh list --name 2>/dev/null | grep -q .; then
    die 10 "libvirt domain running — abort"
  fi
fi
log "OK: no qemu / no running libvirt domains"

# NVIDIA holders
for n in /dev/nvidia0 /dev/nvidiactl /dev/dri/card0 /dev/dri/renderD129; do
  [[ -e "$n" ]] || continue
  if fuser "$n" >/dev/null 2>&1; then
    fuser -v "$n" 2>&1 | tee -a "$LOG" || true
    die 10 "holder on $n"
  fi
done
log "OK: no fuser holders on NVIDIA nodes"

nvidia_hdmi_ctrl_free || die 10 "NVIDIA HDMI control held — abort (WP rule left untouched)"
pch_audio_ok || die 10 "PCH audio precondition failed"

# Confirm snapshotted values still match live (abort if drift)
live_pm_g=$(cat /sys/bus/pci/devices/$GPU/power/control)
live_pm_a=$(cat /sys/bus/pci/devices/$AUD/power/control)
[[ "$live_pm_g" == "$PREV_POWER_CONTROL_GPU" ]] || die 10 "GPU power/control drift: live=$live_pm_g baked=$PREV_POWER_CONTROL_GPU"
[[ "$live_pm_a" == "$PREV_POWER_CONTROL_AUD" ]] || die 10 "AUD power/control drift: live=$live_pm_a baked=$PREV_POWER_CONTROL_AUD"
live_ov_g=$(cat /sys/bus/pci/devices/$GPU/driver_override)
live_ov_a=$(cat /sys/bus/pci/devices/$AUD/driver_override)
[[ "$live_ov_g" == "$PREV_OVERRIDE_GPU" ]] || die 10 "GPU override drift: live=$live_ov_g"
[[ "$live_ov_a" == "$PREV_OVERRIDE_AUD" ]] || die 10 "AUD override drift: live=$live_ov_a"

# vfio not required loaded; if loaded, forbid prior 10de dynamic IDs this boot
if lsmod | awk '{print $1}' | grep -qx vfio_pci; then
  log "NOTE: vfio_pci already loaded"
fi
if journalctl -b -k --no-pager 2>/dev/null | grep -E 'vfio_pci: add \[10de:'; then
  die 10 "vfio_pci dynamic 10de ID already present this boot — abort"
fi
log "OK: no vfio_pci 10de dynamic ID in boot journal so far"

intel_desktop_gate pre "$KWIN_PID" "$XWL_PID" || die 10 "intel_desktop_gate pre failed"

# ---------------------------------------------------------------------------
# Journal baseline BEFORE loading VFIO modules
# ---------------------------------------------------------------------------
milestone "PHASE=JOURNAL_BASELINE"
JOURNAL_CURSOR=$(journalctl -b -k -n0 --show-cursor 2>/dev/null | sed -n 's/^-- cursor: //p')
if [[ -z "$JOURNAL_CURSOR" ]]; then
  # Fallback: timestamp marker
  JOURNAL_CURSOR="TIME:$(date -Is)"
  log "WARN: no journal cursor; using time marker $JOURNAL_CURSOR"
else
  log "JOURNAL_CURSOR=$JOURNAL_CURSOR"
fi
printf 'JOURNAL_CURSOR=%s\n' "$JOURNAL_CURSOR" >>"$STATUS"
# Snapshot last few kernel lines for the record
log "--- journal baseline tail ---"
journalctl -b -k -n 20 --no-pager 2>/dev/null | tee -a "$LOG" >/dev/null || true

milestone "PHASE=PRE_PCI_OK"
log "All preconditions passed — beginning VFIO module load (still no PCI rebinds)"

# ---------------------------------------------------------------------------
# Phase 1 — Load VFIO modules (no ids=)
# ---------------------------------------------------------------------------
milestone "PHASE=VFIO_MODULES"
modprobe vfio || die 11 "modprobe vfio failed"
modprobe vfio_iommu_type1 || die 11 "modprobe vfio_iommu_type1 failed"
modprobe vfio-pci || die 11 "modprobe vfio-pci failed"
[[ -d /sys/bus/pci/drivers/vfio-pci ]] || die 11 "vfio-pci driver sysfs missing"
log "--- lsmod vfio* ---"
lsmod | awk '/^vfio/{print}' | tee -a "$LOG" || true

# Inspect ONLY messages after baseline for unexpected dynamic-ID additions
log "--- journal since baseline (dynamic ID check) ---"
post_j=''
if [[ "$JOURNAL_CURSOR" == TIME:* ]]; then
  post_j=$(journalctl -b -k --since "${JOURNAL_CURSOR#TIME:}" --no-pager 2>/dev/null || true)
else
  post_j=$(journalctl -b -k --after-cursor="$JOURNAL_CURSOR" --no-pager 2>/dev/null || true)
fi
printf '%s\n' "$post_j" | tee -a "$LOG" >/dev/null || true
if printf '%s\n' "$post_j" | grep -E 'vfio_pci: add \[10de:'; then
  die 11 "UNEXPECTED vfio_pci dynamic ID add for 10de after modprobe — abort before PCI bind"
fi
log "OK: no 10de vfio_pci dynamic ID add after modprobe"
milestone "PHASE=VFIO_MODULES_OK"

# ---------------------------------------------------------------------------
# Phase 2 — Arm VFIO overrides + PM on
# ---------------------------------------------------------------------------
milestone "PHASE=OVERRIDES_VFIO"
echo vfio-pci >"/sys/bus/pci/devices/$GPU/driver_override" || die 12 "GPU override write"
echo vfio-pci >"/sys/bus/pci/devices/$AUD/driver_override" || die 12 "AUD override write"
[[ "$(cat /sys/bus/pci/devices/$GPU/driver_override)" == "vfio-pci" ]] || die 12 "GPU override verify"
[[ "$(cat /sys/bus/pci/devices/$AUD/driver_override)" == "vfio-pci" ]] || die 12 "AUD override verify"
echo on >"/sys/bus/pci/devices/$GPU/power/control" || die 12 "GPU PM on"
echo on >"/sys/bus/pci/devices/$AUD/power/control" || die 12 "AUD PM on"
log "overrides+PM armed"
milestone "PHASE=OVERRIDES_VFIO_OK"

# ---------------------------------------------------------------------------
# Phase 3 — Audio → vfio-pci first
# ---------------------------------------------------------------------------
milestone "PHASE=AUD_TO_VFIO"
bg_unbind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD"
rc=$?
if [[ $rc -eq 2 ]]; then
  die 2 "HUNG audio unbind from snd_hda_intel — reboot only"
fi
if [[ $rc -ne 0 ]]; then
  die 13 "audio unbind failed rc=$rc"
fi

if ! pch_audio_ok; then
  log "PCH continuity failed after audio unbind — recoverable audio rebind; NOT touching GPU"
  recover_audio_to_host || true
  # Put GPU override back to host positive (we set both to vfio-pci)
  echo nvidia >"/sys/bus/pci/devices/$GPU/driver_override" || true
  die 13 "PCH audio failed after AUD unbind — stopped before GPU unbind"
fi

bg_bind_and_poll /sys/bus/pci/drivers/vfio-pci "$AUD" vfio-pci
rc=$?
if [[ $rc -eq 2 ]]; then
  die 2 "HUNG audio bind to vfio-pci — reboot only"
fi
if [[ $rc -ne 0 ]]; then
  log "audio vfio bind failed — attempting documented host audio recovery"
  recover_audio_to_host || true
  echo nvidia >"/sys/bus/pci/devices/$GPU/driver_override" || true
  die 13 "audio vfio bind failed"
fi
milestone "PHASE=AUD_VFIO_OK"

intel_desktop_gate after_aud_vfio "$KWIN_PID" "$XWL_PID" || {
  log "Intel gate failed with audio on vfio — documented recovery: return audio to host; do not vfio GPU"
  recover_audio_to_host || true
  echo nvidia >"/sys/bus/pci/devices/$GPU/driver_override" || true
  die 14 "intel_desktop_gate after audio vfio"
}

# ---------------------------------------------------------------------------
# Phase 4 — GPU → vfio-pci
# ---------------------------------------------------------------------------
milestone "PHASE=GPU_TO_VFIO"
bg_unbind_and_poll /sys/bus/pci/drivers/nvidia "$GPU"
rc=$?
if [[ $rc -eq 2 ]]; then
  die 2 "HUNG GPU unbind from nvidia — reboot only"
fi
if [[ $rc -ne 0 ]]; then
  die 15 "GPU unbind failed rc=$rc — do not improvise"
fi

bg_bind_and_poll /sys/bus/pci/drivers/vfio-pci "$GPU" vfio-pci
rc=$?
if [[ $rc -eq 2 ]]; then
  die 2 "HUNG GPU bind to vfio-pci — reboot only"
fi
if [[ $rc -ne 0 ]]; then
  die 15 "GPU vfio bind failed — reboot guidance (do not FLR)"
fi
milestone "PHASE=GPU_VFIO_OK"

# ---------------------------------------------------------------------------
# Phase 5 — Mid-cycle VFIO + desktop verification
# ---------------------------------------------------------------------------
milestone "PHASE=MID_VFIO_VERIFY"
[[ "$(pci_driver "$GPU")" == "vfio-pci" ]] || die 16 "GPU not vfio-pci at mid"
[[ "$(pci_driver "$AUD")" == "vfio-pci" ]] || die 16 "AUD not vfio-pci at mid"
iommu_group_exact || die 16 "IOMMU group changed"
[[ -e /dev/vfio/$IOMMU_GROUP ]] || die 16 "/dev/vfio/$IOMMU_GROUP missing"
if fuser /dev/vfio/$IOMMU_GROUP >/dev/null 2>&1; then
  fuser -v /dev/vfio/$IOMMU_GROUP 2>&1 | tee -a "$LOG" || true
  die 16 "/dev/vfio/$IOMMU_GROUP has holders — VM must not be involved"
fi
log "OK: /dev/vfio/$IOMMU_GROUP exists and is free"
if [[ -e /dev/dri/by-path/pci-0000:02:00.0-card ]]; then
  die 16 "NVIDIA DRM by-path still present while on vfio"
fi
log "OK: NVIDIA DRM by-path absent"

pch_audio_ok || die 16 "PCH audio failed at mid-vfio"
intel_desktop_gate mid_vfio "$KWIN_PID" "$XWL_PID" || die 16 "intel_desktop_gate mid_vfio failed — reboot guidance"

# Optional observations (must not fail)
{
  log "OPTIONAL: nvidia-smi mid-vfio (expect failure)"
  nvidia-smi -L 2>&1 | tee -a "$LOG" || true
  log "OPTIONAL: journal notes since baseline (reset/Xid observation)"
  if [[ "$JOURNAL_CURSOR" == TIME:* ]]; then
    journalctl -b -k --since "${JOURNAL_CURSOR#TIME:}" --no-pager 2>/dev/null \
      | grep -Ei 'vfio|NVRM|Xid|WPR2|reset|02:00' | tee -a "$LOG" || true
  else
    journalctl -b -k --after-cursor="$JOURNAL_CURSOR" --no-pager 2>/dev/null \
      | grep -Ei 'vfio|NVRM|Xid|WPR2|reset|02:00' | tee -a "$LOG" || true
  fi
} || true

milestone "PHASE=MID_VFIO_VERIFY_OK"
log "Both functions on vfio-pci; Intel desktop OK"

# ---------------------------------------------------------------------------
# Phase 6 — Return to host (overrides first; unbind aud then gpu; bind gpu then aud)
# ---------------------------------------------------------------------------
milestone "PHASE=HOST_RETURN"
echo nvidia >"/sys/bus/pci/devices/$GPU/driver_override" || die 17 "set GPU host override"
echo snd_hda_intel >"/sys/bus/pci/devices/$AUD/driver_override" || die 17 "set AUD host override"
[[ "$(cat /sys/bus/pci/devices/$GPU/driver_override)" == "nvidia" ]] || die 17 "GPU override not nvidia"
[[ "$(cat /sys/bus/pci/devices/$AUD/driver_override)" == "snd_hda_intel" ]] || die 17 "AUD override not snd_hda_intel"

bg_unbind_and_poll /sys/bus/pci/drivers/vfio-pci "$AUD"
rc=$?
if [[ $rc -eq 2 ]]; then die 2 "HUNG audio vfio unbind — reboot only"; fi
if [[ $rc -ne 0 ]]; then die 17 "audio vfio unbind failed"; fi

bg_unbind_and_poll /sys/bus/pci/drivers/vfio-pci "$GPU"
rc=$?
if [[ $rc -eq 2 ]]; then die 2 "HUNG GPU vfio unbind — reboot only"; fi
if [[ $rc -ne 0 ]]; then die 17 "GPU vfio unbind failed"; fi

bg_bind_and_poll /sys/bus/pci/drivers/nvidia "$GPU" nvidia "$TIMEOUT_BIND_S"
rc=$?
if [[ $rc -eq 2 ]]; then die 2 "HUNG GPU nvidia bind — reboot only"; fi
if [[ $rc -ne 0 ]]; then
  die 17 "GPU nvidia bind failed — reboot only (do not FLR; do not bind audio improvisation beyond policy)"
fi

# Wait for DRM nodes
for i in $(seq 1 "$TIMEOUT_BIND_S"); do
  if [[ -e /dev/dri/by-path/pci-0000:02:00.0-card ]]; then
    log "DRM by-path appeared at ${i}s"
    break
  fi
  sleep 1
done
[[ -e /dev/dri/by-path/pci-0000:02:00.0-card ]] || die 17 "NVIDIA DRM by-path missing after bind"

# Node helper only — modules already loaded; do not rmmod
nvidia-modprobe -c0 -u 2>/dev/null || true

nsmi_out=$(nvidia-smi -L 2>&1) || {
  log "$nsmi_out"
  die 17 "nvidia-smi -L failed after GPU return"
}
log "$nsmi_out"
[[ -n "$nsmi_out" ]] || die 17 "nvidia-smi -L empty"
milestone "PHASE=GPU_HOST_OK"

bg_bind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD" snd_hda_intel
rc=$?
if [[ $rc -eq 2 ]]; then die 2 "HUNG audio snd_hda_intel bind — reboot only"; fi
if [[ $rc -ne 0 ]]; then
  log "Audio host bind failed once — documented single retry"
  bg_bind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD" snd_hda_intel
  rc=$?
  if [[ $rc -ne 0 ]]; then
    die 18 "audio host bind failed after one retry — reboot guidance"
  fi
fi
milestone "PHASE=AUD_HOST_OK"

# ---------------------------------------------------------------------------
# Phase 7 — Restore exact power/control; keep positive host overrides
# ---------------------------------------------------------------------------
milestone "PHASE=RESTORE_PM"
echo "$PREV_POWER_CONTROL_GPU" >"/sys/bus/pci/devices/$GPU/power/control" || die 19 "restore GPU PM"
echo "$PREV_POWER_CONTROL_AUD" >"/sys/bus/pci/devices/$AUD/power/control" || die 19 "restore AUD PM"
[[ "$(cat /sys/bus/pci/devices/$GPU/power/control)" == "$PREV_POWER_CONTROL_GPU" ]] || die 19 "GPU PM mismatch"
[[ "$(cat /sys/bus/pci/devices/$AUD/power/control)" == "$PREV_POWER_CONTROL_AUD" ]] || die 19 "AUD PM mismatch"
[[ "$(cat /sys/bus/pci/devices/$GPU/driver_override)" == "nvidia" ]] || die 19 "GPU override not nvidia"
[[ "$(cat /sys/bus/pci/devices/$AUD/driver_override)" == "snd_hda_intel" ]] || die 19 "AUD override not snd_hda_intel"
log "PM restored; positive host overrides retained"
milestone "PHASE=RESTORE_PM_OK"

# ---------------------------------------------------------------------------
# Phase 8 — Final verification
# ---------------------------------------------------------------------------
milestone "PHASE=FINAL_VERIFY"
[[ "$(pci_driver "$GPU")" == "nvidia" ]] || die 20 "final GPU driver"
[[ "$(pci_driver "$AUD")" == "snd_hda_intel" ]] || die 20 "final AUD driver"
[[ "$(pci_driver 0000:00:02.0)" == "i915" ]] || die 20 "final Intel driver"
[[ "$(pci_driver "$PCH")" == "snd_hda_intel" ]] || die 20 "final PCH driver"
[[ -e /dev/dri/by-path/pci-0000:02:00.0-card ]] || die 20 "final DRM card missing"
[[ -e /dev/dri/by-path/pci-0000:02:00.0-render ]] || die 20 "final DRM render missing"
nsmi_full=$(nvidia-smi 2>&1) || {
  log "$nsmi_full"
  die 20 "final nvidia-smi failed"
}
log "$nsmi_full"
pch_audio_ok || die 20 "final PCH audio"
intel_desktop_gate final "$KWIN_PID" "$XWL_PID" || die 20 "intel_desktop_gate final failed"

# Optional journal review (non-fatal)
{
  log "OPTIONAL: final journal window"
  if [[ "$JOURNAL_CURSOR" == TIME:* ]]; then
    journalctl -b -k --since "${JOURNAL_CURSOR#TIME:}" --no-pager 2>/dev/null \
      | grep -Ei 'NVRM|WPR2|Xid|RmInitAdapter|vfio|02:00|snd_hda' | tee -a "$LOG" || true
  else
    journalctl -b -k --after-cursor="$JOURNAL_CURSOR" --no-pager 2>/dev/null \
      | grep -Ei 'NVRM|WPR2|Xid|RmInitAdapter|vfio|02:00|snd_hda' | tee -a "$LOG" || true
  fi
} || true

# Fatal pattern check (required): Xid / WPR2 / RmInitAdapter in window → fail
fatal_j=''
if [[ "$JOURNAL_CURSOR" == TIME:* ]]; then
  fatal_j=$(journalctl -b -k --since "${JOURNAL_CURSOR#TIME:}" --no-pager 2>/dev/null || true)
else
  fatal_j=$(journalctl -b -k --after-cursor="$JOURNAL_CURSOR" --no-pager 2>/dev/null || true)
fi
if printf '%s\n' "$fatal_j" | grep -Eiq 'WPR2|RmInitAdapter|NVRM:.*Xid'; then
  die 20 "fatal NVRM/WPR2/Xid pattern in experiment journal window"
fi

log "======== FINAL STATE ========"
for d in 0000:00:02.0 "$GPU" "$AUD" "$PCH"; do
  log "$d driver=$(pci_driver "$d") power=$(cat /sys/bus/pci/devices/$d/power/control 2>/dev/null) override=$(cat /sys/bus/pci/devices/$d/driver_override 2>/dev/null)"
done
log "WP rule path left untouched: /home/${HOST_USER}/.config/wireplumber/wireplumber.conf.d/50-dynamicgpu-disable-nvidia-hdmi.conf"
log "vfio modules left loaded (not unloaded)"

milestone "PHASE=DONE"
printf 'EXIT=0\n' >>"$STATUS"
log "EXPERIMENT_PASS EXIT=0"
exit 0
