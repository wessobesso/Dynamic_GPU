#!/bin/bash
set -uo pipefail
LOG=/tmp/dg-nvidia-cycle-20261218T102429.log
STATUS=/tmp/dg-nvidia-cycle-status
exec >>"$LOG" 2>&1

GPU=0000:02:00.0
AUD=0000:02:00.1
PCH=0000:80:1f.3
POLL_UNBIND_S=15
TIMEOUT_REBIND_S=30
PREV_POWER_CONTROL_GPU='auto'
PREV_POWER_CONTROL_AUD='auto'
HOST_USER="${HOST_USER:-${SUDO_USER:-}}"
if [[ -z "$HOST_USER" || "$HOST_USER" == "root" ]]; then
  echo "Set HOST_USER or run via sudo from the desktop account." >&2
  exit 1
fi
HOST_UID="${HOST_UID:-$(id -u "$HOST_USER")}"
KWIN_PID="${KWIN_PID:-$(pgrep -n kwin_wayland)}"
XWL_PID="${XWL_PID:-$(pgrep -n Xwayland)}"

bg_unbind_and_poll() {
  local driver_path="$1"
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
      echo "EXIT:2" > "$STATUS"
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

echo
echo "======== ROOT START $(date -Is) uid=$(id -u) ========"

echo
echo '======== ROOT FD AUDIT ========'
for pid in "$KWIN_PID" "$XWL_PID" "$(pgrep -n systemd-logind)"; do
  echo "--- pid=$pid ($(tr '\0' ' ' </proc/$pid/comm 2>/dev/null)) ---"
  for fd in /proc/$pid/fd/*; do
    target=$(readlink "$fd" 2>/dev/null) || continue
    case "$target" in
      *nvidia*|*dri/card0*|*dri/renderD129*|*/0000:02:00.0*)
        echo "NVIDIA_FD $fd -> $target"
        ;;
    esac
  done
done
echo '--- fuser nvidia nodes ---'
fuser -v /dev/nvidia0 /dev/nvidiactl /dev/dri/card0 /dev/dri/renderD129 2>&1 || true

echo
echo '======== FINAL PRE-PCI GATE ========'
test "$(basename "$(readlink -f /sys/bus/pci/devices/$GPU/driver)")" = "nvidia" || { echo ABORT_BAD_GPU_DRV; echo EXIT:10 >"$STATUS"; exit 10; }
test "$(basename "$(readlink -f /sys/bus/pci/devices/$AUD/driver)")" = "snd_hda_intel" || { echo ABORT_BAD_AUD_DRV; echo EXIT:10 >"$STATUS"; exit 10; }
test "$(basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)")" = "i915" || { echo ABORT_BAD_INTEL; echo EXIT:10 >"$STATUS"; exit 10; }
test "$(basename "$(readlink -f /sys/bus/pci/devices/$PCH/driver)")" = "snd_hda_intel" || { echo ABORT_BAD_PCH; echo EXIT:10 >"$STATUS"; exit 10; }
test "$(pgrep -n kwin_wayland)" = "$KWIN_PID" || { echo ABORT_KWIN_PID; echo EXIT:10 >"$STATUS"; exit 10; }
test "$(pgrep -n Xwayland)" = "$XWL_PID" || { echo ABORT_XWL_PID; echo EXIT:10 >"$STATUS"; exit 10; }
if fuser /dev/snd/controlC0 >/dev/null 2>&1; then echo ABORT_CONTROLC0_HELD; echo EXIT:10 >"$STATUS"; exit 10; fi
if pgrep -a qemu-system >/dev/null 2>&1; then echo ABORT_QEMU; echo EXIT:10 >"$STATUS"; exit 10; fi
echo "PREV_POWER_CONTROL_GPU=$PREV_POWER_CONTROL_GPU PREV_POWER_CONTROL_AUD=$PREV_POWER_CONTROL_AUD"
echo PRE_PCI_GATE_OK

echo
echo '======== PHASE C: arm overrides + PM on ========'
echo nvidia > /sys/bus/pci/devices/$GPU/driver_override
echo snd_hda_intel > /sys/bus/pci/devices/$AUD/driver_override
echo "GPU override=$(cat /sys/bus/pci/devices/$GPU/driver_override)"
echo "AUD override=$(cat /sys/bus/pci/devices/$AUD/driver_override)"
echo on > /sys/bus/pci/devices/$GPU/power/control
echo on > /sys/bus/pci/devices/$AUD/power/control
echo "GPU power/control=$(cat /sys/bus/pci/devices/$GPU/power/control)"
echo "AUD power/control=$(cat /sys/bus/pci/devices/$AUD/power/control)"

echo
echo '======== PHASE D: unbind audio ========'
set +e
bg_unbind_and_poll /sys/bus/pci/drivers/snd_hda_intel "$AUD" "$POLL_UNBIND_S"
rc=$?
set -e
echo "audio_unbind_rc=$rc"
if [[ $rc -eq 2 ]]; then echo STOP_HUNG_AUDIO; echo EXIT:2 >"$STATUS"; exit 2; fi
if [[ $rc -ne 0 ]]; then echo STOP_FAIL_AUDIO_UNBIND; echo EXIT:1 >"$STATUS"; exit 1; fi

echo '--- PCH continuity ---'
pch_drv=$(basename "$(readlink -f /sys/bus/pci/devices/$PCH/driver)")
echo "PCH_driver=$pch_drv"
if [[ "$pch_drv" != "snd_hda_intel" ]]; then
  echo "PCH_FAIL — rebinding NVIDIA audio, NOT unbinding GPU"
  echo "$AUD" > /sys/bus/pci/drivers/snd_hda_intel/bind || true
  echo EXIT:11 >"$STATUS"
  exit 11
fi
if [[ ! -e /dev/snd/controlC1 ]]; then
  echo "controlC1 missing — abort before GPU unbind; rebind audio"
  echo "$AUD" > /sys/bus/pci/drivers/snd_hda_intel/bind || true
  echo EXIT:11 >"$STATUS"
  exit 11
fi
fuser -v /dev/snd/controlC1 2>&1 || true
echo PCH_GATE_OK

echo
echo '======== PHASE E: unbind GPU ========'
set +e
bg_unbind_and_poll /sys/bus/pci/drivers/nvidia "$GPU" "$POLL_UNBIND_S"
rc=$?
set -e
echo "gpu_unbind_rc=$rc"
if [[ $rc -eq 2 ]]; then echo STOP_HUNG_GPU; echo EXIT:2 >"$STATUS"; exit 2; fi
if [[ $rc -ne 0 ]]; then echo STOP_FAIL_GPU_UNBIND; echo EXIT:1 >"$STATUS"; exit 1; fi

echo
echo '======== PHASE F: dwell ========'
sleep 3
echo "GPU_driver=$(basename "$(readlink -f /sys/bus/pci/devices/$GPU/driver 2>/dev/null)" 2>/dev/null || echo none)"
echo "AUD_driver=$(basename "$(readlink -f /sys/bus/pci/devices/$AUD/driver 2>/dev/null)" 2>/dev/null || echo none)"
echo "KWIN_now=$(pgrep -n kwin_wayland) expect=$KWIN_PID"
echo "XWL_now=$(pgrep -n Xwayland) expect=$XWL_PID"
cat /sys/class/drm/card1-eDP-1/status
ls -l /dev/dri/by-path/ 2>&1 || true
ls -l /dev/nvidia* 2>&1 || true

if [[ "$(pgrep -n kwin_wayland)" != "$KWIN_PID" ]] || [[ "$(pgrep -n Xwayland)" != "$XWL_PID" ]]; then
  echo STOP_PID_CONTINUITY; echo EXIT:12 >"$STATUS"; exit 12
fi
if [[ "$(cat /sys/class/drm/card1-eDP-1/status)" != "connected" ]]; then
  echo STOP_PANEL; echo EXIT:12 >"$STATUS"; exit 12
fi

echo
echo '======== PHASE G: rebind GPU then audio ========'
echo "$GPU" > /sys/bus/pci/drivers/nvidia/bind
for i in $(seq 1 $TIMEOUT_REBIND_S); do
  if [[ -e /dev/dri/by-path/pci-0000:02:00.0-card ]]; then
    echo "DRM appeared at ${i}s"
    break
  fi
  sleep 1
done
gpu_drv=$(basename "$(readlink -f /sys/bus/pci/devices/$GPU/driver 2>/dev/null)" 2>/dev/null || echo none)
echo "GPU_driver_after_bind=$gpu_drv"
if [[ "$gpu_drv" != "nvidia" ]]; then
  echo STOP_GPU_REBIND_FAIL — do not bind audio
  echo EXIT:13 >"$STATUS"
  exit 13
fi
nvidia-modprobe -c0 -u 2>/dev/null || true
nvidia-smi -L 2>&1 || { echo STOP_NVIDIA_SMI_FAIL; echo EXIT:13 >"$STATUS"; exit 13; }

echo "$AUD" > /sys/bus/pci/drivers/snd_hda_intel/bind
aud_drv=$(basename "$(readlink -f /sys/bus/pci/devices/$AUD/driver 2>/dev/null)" 2>/dev/null || echo none)
echo "AUD_driver_after_bind=$aud_drv"
if [[ "$aud_drv" != "snd_hda_intel" ]]; then
  echo "AUDIO_REBIND_FAIL — GPU ok; recoverable state recorded"
fi

echo
echo '======== PHASE H: restore exact power/control ========'
echo "$PREV_POWER_CONTROL_GPU" > /sys/bus/pci/devices/$GPU/power/control
echo "$PREV_POWER_CONTROL_AUD" > /sys/bus/pci/devices/$AUD/power/control
echo "GPU power/control=$(cat /sys/bus/pci/devices/$GPU/power/control)"
echo "AUD power/control=$(cat /sys/bus/pci/devices/$AUD/power/control)"
echo "GPU override=$(cat /sys/bus/pci/devices/$GPU/driver_override)"
echo "AUD override=$(cat /sys/bus/pci/devices/$AUD/driver_override)"

echo
echo '======== PHASE J: verification ========'
for d in 0000:00:02.0 $GPU $AUD $PCH; do
  echo "$d $(basename "$(readlink -f /sys/bus/pci/devices/$d/driver 2>/dev/null)" 2>/dev/null || echo none)"
done
ls -l /dev/dri/by-path/pci-0000:02:00.0-card /dev/dri/by-path/pci-0000:02:00.0-render 2>&1
ls -l /dev/nvidiactl /dev/nvidia0 2>&1
nvidia-smi 2>&1 | head -25
echo "KWIN_now=$(pgrep -n kwin_wayland) expect=$KWIN_PID"
echo "XWL_now=$(pgrep -n Xwayland) expect=$XWL_PID"
# qdbus may need user session — skip if unavailable under root
if [[ -S /run/user/${HOST_UID}/bus ]]; then
  sudo -u "$HOST_USER" env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/${HOST_UID}/bus     qdbus6 org.kde.KWin /KWin org.kde.KWin.supportInformation 2>/dev/null | rg -i 'KWIN_DRM_DEVICES|Atomic Mode Setting|OpenGL vendor|OpenGL renderer' || true
  sudo -u "$HOST_USER" env XDG_RUNTIME_DIR=/run/user/${HOST_UID} WAYLAND_DISPLAY=wayland-1     wayland-info -i wp_drm_lease_device_v1 2>&1 || true
fi
cat /sys/class/drm/card1-eDP-1/status
echo '--- journal window ---'
journalctl -b -k --since "2 minutes ago" --no-pager 2>/dev/null | rg -i 'NVRM|WPR2|Xid|usage_count|02:00|snd_hda|nvidia' | tail -80

echo EXPERIMENT_SCRIPT_DONE
echo EXIT:0 >"$STATUS"
