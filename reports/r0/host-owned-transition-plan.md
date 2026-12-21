# HOST_OWNED transition plan (prepare only — not executed)

> **Historical document (status updated 2026-12-20).** The switching it plans or gates has since been carried out and verified on this machine, including guest GPU use. See the [verification record](../../docs/VERIFICATION.md).

**Date:** 2026-12-17 ~19:50 EST  
**Mode:** discovery + preparation only  
**Executed:** nothing (no reboot, logout, bind change, boot/R0/VM/NVPCF edits)

---

## Verdict

**Ready to propose** the existing Phase 4 dual-mode reboot into default **Linux GPU / HOST_OWNED**.

**Requires reboot:** **Yes** (documented architecture; live unbind is NO-GO).

**Do not invent live switching.** Use GRUB entry `Arch Linux` → `/boot/initramfs-linux.img`.

**Awaiting operator approval before any reboot.**

---

## Phase 1 — Discovery (verified facts)

### Current state (this boot)

| Item | Verified |
| --- | --- |
| Cmdline | `… quiet dynamicgpu.mode=vm` |
| GRUB entry used | `Arch Linux VFIO / Windows VM mode` → `initramfs-linux-vfio.img` |
| `0000:00:02.0` | `i915` |
| `0000:02:00.0` | **`vfio-pci`** |
| `0000:02:00.1` | **`vfio-pci`** |
| `/dev/nvidia*` / NVIDIA DRM | Absent |
| VMs | **`dynamicgpu-win11` RUNNING** (qemu:///system); holds both `0000:02:00.{0,1}` via vfio-pci hostdevs; `dynamicgpu-gopdiag` shut off. Session `virsh list` without URI was empty/misleading. |
| Global `/etc/modprobe.d/` VFIO IDs | **Absent** (empty dir aside from `.` / `..`) |
| VFIO IDs location | `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` (initramfs-only injection path) |
| R0 files | Present and unchanged |
| `nvpcf-proxy` | Unit **disabled**; process **active** this boot; ExecStartPre logged `WINDOWS_OWNED` (both vfio) |

### Exact existing HOST_OWNED procedure

From `docs/history/PHASE4_REVISED_ARCHITECTURE.md` and implemented GRUB/`mkinitcpio` assets:

1. Ensure no Windows VM is running (hold GPU).
2. Reboot into **default** GRUB entry **`Arch Linux`** (`GRUB_DEFAULT=0`).
3. That entry loads:
   - kernel: `/vmlinuz-linux`
   - initrd: `/intel-ucode.img` + **`/initramfs-linux.img`**
   - cmdline: `root=UUID=@ROOT_UUID@ rw loglevel=3 quiet` — **no** `dynamicgpu.mode=vm`
4. After switch-root, udev binds host NVIDIA stack (no global VFIO softdep).

**Not the path:** live VFIO→NVIDIA restore (demonstrated once historically; architecture forbids it as normal).  
**Not the path:** logout-only (insufficient for ownership change).  
**CLI:** `dynamicgpu boot linux` is designed but **not implemented** in current binary (`vm` is placeholder; no `boot` subcommand).

### Reboot required?

| Transition | Documented? | This host |
| --- | --- | --- |
| VM_OWNED → HOST_OWNED | Full reboot into Linux GPU GRUB entry | **Required** |
| Live unbind / session restart | NO-GO | Do not use |

### Expected bindings after HOST_OWNED boot

| Device | Expected driver |
| --- | --- |
| `0000:00:02.0` | `i915` |
| `0000:02:00.0` | `nvidia` |
| `0000:02:00.1` | `snd_hda_intel` |

Evidence: `docs/history/reports/phase4/linux-gpu-boot-verification.md` (prior successful Linux GPU boot). Image hashes have changed since that report (kernel `7.3.9-arch1-1`, images rebuilt **2026-12-17 07:18**); behavior is **expected by design**, not re-proven on this exact image pair in this task.

### Required NVIDIA device nodes (HOST_OWNED)

| Node / path | Role |
| --- | --- |
| `/dev/dri/by-path/pci-0000:02:00.0-card` | NVIDIA KMS card |
| `/dev/dri/by-path/pci-0000:02:00.0-render` | NVIDIA render |
| `/dev/nvidiactl`, `/dev/nvidia0` (and related) | Char devices for CUDA/PRIME |
| `nvidia-smi` usable | Host driver alive |

**Note:** Card indices swap across boots. Prior Linux GPU boot had NVIDIA as `card0` and Intel as `card1`. R0 uses PCI-matched `/dev/dri/intel-*` symlinks — **compatible**.

### Windows VM cannot start while Linux owns GPU

| Layer | Fact vs assumption |
| --- | --- |
| Architecture | **Fact:** VM start forbidden unless both functions on `vfio-pci` |
| Libvirt | Domain XML historically attaches both PCI hostdevs; with devices on `nvidia`/`snd_hda_intel`, VFIO hostdev open **fails** (standard libvirt/QEMU behavior) |
| Automated DynamicGPU `vm start` gate | **Assumption / incomplete:** CLI `vm` is still a placeholder; no `libvirt` qemu hooks installed under `/etc/libvirt/hooks` |
| Operational rule | **Do not** start `dynamicgpu-win11` (or any GPU guest) on HOST_OWNED |

### NVPCF proxy ownership

| Mode | Required owner | Verified mechanism |
| --- | --- | --- |
| VFIO / VM | `WINDOWS_OWNED` | `nvpcf_set_owner.py` gate: both on `vfio-pci` |
| Linux GPU | `LINUX_OWNED` | Same gate; refuse usable mailbox budgets |
| Transition | `QUIESCED` | Documented; not needed if proxy is stopped across reboot |

**This boot:** proxy running as `WINDOWS_OWNED`. Unit is **disabled**, so a HOST_OWNED reboot will **not** auto-start it unless enabled later. R0 validation does **not** require the proxy. Do not modify proxy/VM XML for this transition.

### R0 compatibility

| R0 piece | Survives reboot? | Compatible with HOST_OWNED? |
| --- | --- | --- |
| udev intel symlinks | Yes (PCI match) | Yes — recreates regardless of `cardN` |
| Plasma env script | Yes | Yes — activates on **login** |
| SDDM Wayland conf | Yes | Yes — activates when **SDDM starts** (i.e. this reboot will apply greeter policy) |

**Implication:** The HOST_OWNED reboot will also pick up R0 SDDM Wayland greeter. First login will load R0 Plasma env. That is desirable for R0 §5 under HOST_OWNED; recovery remains remove `/etc/sddm.conf.d/10-dynamicgpu-wayland.conf` from TTY if greeter fails.

### Boot assets verified present

| Asset | Present |
| --- | --- |
| `/boot/initramfs-linux.img` | Yes (SHA-256 `13bdc129…`; no `dynamicgpu-vfio.conf`; no vfio.ko paths matched) |
| `/boot/initramfs-linux-vfio.img` | Yes (contains VFIO IDs + verify units) |
| `/boot/initramfs-linux-pre-vfio.img` | Yes (recovery) |
| `/boot/initramfs-linux-vfio-keep.img` | Yes |
| GRUB `Arch Linux` default | Yes (`GRUB_DEFAULT=0`) |
| GRUB VFIO + pre-VFIO entries | Yes (`/etc/grub.d/40_custom`) |

---

## Phase 2 — Preparation (commands — do not run until approved)

### Pre-transition safety checks

```bash
# 1) No VM holding the GPU (MUST use system URI)
virsh -c qemu:///system list --all
# BLOCKER as of prep time: dynamicgpu-win11 is running — stop it before reboot
# Approved stop only (do not destroy unless operator chooses force):
#   virsh -c qemu:///system shutdown dynamicgpu-win11
#   # wait until shut off; confirm QEMU gone and /dev/vfio/12 free of qemu
#   virsh -c qemu:///system list --all

# 2) Confirm still VM mode (expected before transition)
cat /proc/cmdline | tr ' ' '\n' | grep dynamicgpu
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"

# 3) Linux GPU image still present and free of VFIO ID file
test -r /boot/initramfs-linux.img
lsinitcpio /boot/initramfs-linux.img | grep -E 'dynamicgpu-vfio.conf|vfio-pci.ko' || echo 'OK: no VFIO ID/module paths'

# 4) R0 files intact (must remain for post-boot validation)
test -r /etc/udev/rules.d/99-dynamicgpu-dri-intel.rules
test -r /etc/sddm.conf.d/10-dynamicgpu-wayland.conf
test -x ~/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh

# 5) Optional: stop NVPCF proxy before reboot (unit already disabled)
# systemctl stop nvpcf-proxy   # only if approved; not required for ownership switch
```

### Exact transition commands

**Preferred (interactive GRUB):**

1. Save work; close apps that need a clean session.
2. Reboot: `systemctl reboot` (or DE reboot).
3. At GRUB (timeout 5s), select **`Arch Linux`** (default entry 0) — **not** `Arch Linux VFIO / Windows VM mode`, **not** Windows Boot Manager.
4. Log in once Plasma is up (R0 env applies at session start).

**Optional one-shot next-boot selection (still requires reboot):**

```bash
sudo grub-reboot 'gnulinux-simple-@ROOT_UUID@'
# or menu title if supported by installed grub tools:
# sudo grub-reboot 'Arch Linux'
sudo systemctl reboot
```

Do **not** change `GRUB_DEFAULT`. Do **not** rebuild initramfs. Do **not** edit R0/VM/NVPCF.

### Expected post-reboot hardware state

| Check | Expect |
| --- | --- |
| Cmdline | **No** `dynamicgpu.mode=vm` |
| Drivers | `i915` / `nvidia` / `snd_hda_intel` |
| NVIDIA DRM by-path | Present for `02:00.0` |
| `/dev/nvidiactl` | Present |
| Intel DRM | Present; `/dev/dri/intel-card` → Intel PCI |
| `nvidia-smi` | Lists RTX 5060 |
| VM start | Forbidden / will fail hostdev if attempted |
| R0 greeter | SDDM Wayland + Intel GreeterEnvironment (first activation) |

### Rollback (if Linux GPU boot fails)

| Situation | Action |
| --- | --- |
| Dark panel / unbootable default image | GRUB → **`Arch Linux pre-VFIO fallback`** |
| Need VFIO isolation again | GRUB → **`Arch Linux VFIO / Windows VM mode`** |
| R0 greeter broken after HOST_OWNED boot | TTY login → `sudo rm /etc/sddm.conf.d/10-dynamicgpu-wayland.conf` → `sudo systemctl restart sddm` |
| Full R0 file rollback | `sudo @DYNAMICGPU_ROOT@/host/r0/rollback-r0.sh` then re-login / restart SDDM later |

Do **not** live-rebind PCI as recovery.

### Post-transition verification (before claiming HOST_OWNED)

```bash
# Ownership
for d in 0000:00:02.0 0000:02:00.0 0000:02:00.1; do
  printf '%s %s\n' "$d" "$(basename "$(readlink -f /sys/bus/pci/devices/$d/driver)")"
done
# Expect: i915 / nvidia / snd_hda_intel

# Cmdline must NOT contain dynamicgpu.mode=vm
grep -o 'dynamicgpu.mode=vm' /proc/cmdline || echo 'OK: not VM mode'

# NVIDIA nodes
ls -la /dev/dri/by-path/pci-0000:02:00.0-card \
       /dev/dri/by-path/pci-0000:02:00.0-render \
       /dev/nvidiactl /dev/nvidia0

# Intel R0 symlinks still PCI-correct
readlink -f /dev/dri/intel-card /dev/dri/intel-render
udevadm info -n /dev/dri/intel-card -q property | grep ID_PATH=

nvidia-smi -L

# Then proceed to R0 §5 activation validation (separate approved step if login already done by this reboot)
```

---

## Phase 3 — Risks / blockers / fact vs assumption

### Blockers to approving reboot

| Item | Status |
| --- | --- |
| Dual-mode assets present | **No blocker** |
| **`dynamicgpu-win11` running with GPU passthrough** | **BLOCKER** — architecture requires VM stopped before `boot linux` + reboot. QEMU holds `0000:02:00.0` and `0000:02:00.1`. |
| Need to modify bootloader/initramfs first | **No** — already dual-mode |
| Live-only path required | N/A — reboot is the path |

**Do not reboot into HOST_OWNED while the guest still owns the GPU.** After an approved clean shutdown (or explicit force-stop), re-check `virsh -c qemu:///system list --all` shows shut off, then reboot to `Arch Linux`.

### Risks

| Risk | Notes |
| --- | --- |
| First SDDM Wayland greeter activation | R0 conf already on disk; X11 packages remain for rollback |
| GSP / WPR2 after VFIO boots | Documented residual; keep Intel panel; power-cycle only if GPU inaccessible |
| Card index swap | Expected; R0 PCI symlinks handle it |
| `nvpcf-proxy` leftover | Disabled unit; stop before reboot if desired; do not reconfigure |
| Linux GPU image not re-verified on `7.3.9` + current SHA | Prior verification was older image/kernel — **assumption** that rebuild remains good |
| No automated VM-start refuse CLI | Rely on operator discipline + libvirt VFIO requirement |

### Explicitly out of scope for this transition

- Live PCI rebind
- Editing GRUB/default/initramfs
- Changing R0 files
- Changing VM XML / NVPCF / SSDT / Windows NVMe

---

## Stop

**No transition executed.** Awaiting approval to reboot into **`Arch Linux`** (Linux GPU / HOST_OWNED), then run HOST_OWNED + R0 §5 validation.
