# R0 — Read-only Intel-only session audit

> **Historical document (status updated 2026-12-20).** The switching it plans or gates has since been carried out and verified on this machine, including guest GPU use. See the [verification record](../../docs/VERIFICATION.md).

**Generated:** 2026-12-17 19:26–19:30 EST  
**Mode:** read-only (no config, bind, unbind, reset, module, VM, or NVMe changes)  
**Architecture target:** Intel-only compositor + NVIDIA render broker + exclusive PCI handoff  

**Limitation:** `kwin_wayland` has non-dumpable `/proc` (fd/environ/maps not readable as user; passwordless sudo unavailable). KWin DRM/GL state taken from D-Bus `supportInformation`, Wayland globals, and peer processes.

---

## 1. Current verified configuration

### Host / ownership snapshot

| Item | Verified value |
| --- | --- |
| Kernel | `7.3.9-arch1-1` |
| Boot | `dynamicgpu.mode=vm` on cmdline; `vfio_pci: add [10de:2d59]` / `[10de:22eb]` at boot |
| GPU `0000:02:00.0` | `10de:2d59` → **`vfio-pci`**, override `(null)`, `D0` |
| Audio `0000:02:00.1` | `10de:22eb` → **`vfio-pci`**, override `(null)`, `D0` |
| Intel `0000:00:02.0` | `8086:7d67` → **`i915`**, `D0` |
| NVIDIA DRM / `/dev/nvidia*` | **Absent** (no `card1`, no `renderD129`, no char-dev nodes) |
| `nvidia` / `nvidia_drm` modules | **Not loaded** (only `nvidia_wmi_ec_backlight`) |
| Packages | KWin **6.8.4**, Plasma **6.8.4**, SDDM **0.21.0**, Xwayland **24.1.15**, nvidia-open **620.85.02** |

This boot is already “Intel displays the desktop; NVIDIA is not host-bound.” That is **accidental isolation** (VFIO boot), not an Intel-only **policy**.

### Session / display manager

| Item | Verified value |
| --- | --- |
| logind session 2 | `@HOST_USER@`, seat0, VT1, **Type=wayland**, Desktop=KDE, active |
| KWin | PID **846**, DRM backend, OpenGL ES, **Intel ARL** renderer |
| Xwayland | PID **1047**, `:1`, rootless |
| plasmashell | PID **857** |
| SDDM | PID **725**; greeter stack still running |
| Leftover greeter Xorg | PID **729**, **root**, **VT2**, modesetting on **`/dev/dri/card0` only** |
| SDDM DisplayServer | Package default **`x11`** (`/usr/lib/sddm/sddm.conf.d/default.conf`); no `/etc/sddm.conf` / `/etc/sddm.conf.d` overrides |

### KWin DRM / env policy (absent)

| Control | Present? |
| --- | --- |
| `KWIN_DRM_DEVICES` | **No** — empty in KWin “Environment variables”; not in `/etc/environment`, no `environment.d`, no `~/.config/plasma-workspace/env/` |
| `KWIN_RENDER_NODES` | **No** |
| `KWIN_DISABLE_VULKAN` | **No** |
| `__EGL_VENDOR_LIBRARY_FILENAMES` | **No** (session processes) |
| `VK_DRIVER_FILES` / `VK_ICD_FILENAMES` | **No** |

KWin `supportInformation`:

- Output backend: **DRM**
- **Atomic Mode Setting on GPU 0: true** only (no GPU 1)
- OpenGL vendor/renderer/driver: **Intel** / Mesa Intel ARL / Intel
- Only one `wp_drm_lease_device_v1` advertised: **`/dev/dri/card0`**

### DRM nodes / symlinks

```text
/dev/dri/card0          → Intel
/dev/dri/renderD128     → Intel
/dev/dri/by-path/pci-0000:00:02.0-card → ../card0
/dev/dri/by-path/pci-0000:00:02.0-render → ../renderD128
```

No NVIDIA `by-path` entries. Path names contain **colons**; `KWIN_DRM_DEVICES` splits on `:`, so raw by-path strings are unsafe without a colon-free symlink.

Connectors (Intel only): `eDP-1` connected+enabled; `DP-1`/`DP-2` disconnected.

### EGL / Vulkan ICDs installed (system-wide)

| Path | Content |
| --- | --- |
| `/usr/share/glvnd/egl_vendor.d/10_nvidia.json` | `libEGL_nvidia.so.0` (**higher priority than Mesa**) |
| `/usr/share/glvnd/egl_vendor.d/50_mesa.json` | `libEGL_mesa.so.0` |
| `/usr/share/vulkan/icd.d/nvidia_icd.json` | NVIDIA ICD present |
| `/usr/share/vulkan/icd.d/intel_icd.json` | Intel ICD present |
| NVIDIA Wayland/GBM EGL external platforms | Present under `/usr/share/egl/egl_external_platform.d/` |

### Audio

| Item | Verified |
| --- | --- |
| ALSA cards | Only **`PCH`** (`HDA Intel PCH`) — no NVIDIA HDMI card |
| WirePlumber | Holds **`/dev/snd/controlC0` only** |
| `wpctl` devices | Intel ACE / PCH path only; **no** `pci-0000_02_00.1` |

NVIDIA HDMI audio is **not** held — the function is on `vfio-pci`, so `snd_hda_intel` never bound it this boot.

### DynamicGPU code relevance

| Area | Status |
| --- | --- |
| `crates/dynamicgpu-core` | Discovery + reset **preflight** only; reads `KWIN_DRM_DEVICES` if set; **no** broker, handoff daemon, or Intel-only enforcer |
| `docs/PHASE4_*` / `reports/phase3/*` | Prior architecture docs; reboot dual-mode + live-release NO-GO evidence |
| `nvpcf-proxy/` | Unrelated to R0 GPU ownership (out of scope per task) |

**No existing R0 policy files or broker implementation in-tree.**

---

## 2. Every process / subsystem currently accessing NVIDIA

### PCI / kernel

| Accessor | Access |
| --- | --- |
| `vfio-pci` | Bound to both `02:00.0` and `02:00.1` |
| `/dev/vfio/12` | Exists (`libvirt-qemu` owned); **no** `fuser` users observed in this audit |
| NVRM probe attempts | Journal: `GPU … already bound to vfio-pci` / `No NVIDIA devices probed` (udev still tries `nvidia`) |

### DRM / char devices

**None.** No process holds `/dev/nvidia*` or NVIDIA DRM nodes (nodes absent).

### Userspace libraries (important)

Even with GPU on VFIO, these session processes have **NVIDIA EGL stacks mapped**:

| Process | Evidence |
| --- | --- |
| Xwayland (1047) | maps `libEGL_nvidia.so.620.85.02`, `libnvidia-egl-*`, `libnvidia-eglcore`, etc., **and** `libEGL_mesa` |
| plasmashell (857) | same NVIDIA EGL library set mapped |

KWin maps not readable (non-dumpable). Compositor GL is Intel per D-Bus; library mapping for KWin itself is **unverified** this pass.

### Not accessing NVIDIA device nodes (Intel DRM only)

Xwayland fds: `card0` + `renderD128` only.  
plasmashell: `renderD128` only.  
Also on `renderD128`: Cursor, Firefox, ChatGPT GPU process, Firefox RDD — **Intel render node**, not NVIDIA.

### Greeter Xorg (729)

`/var/log/Xorg.0.log`: only `/dev/dri/card0` (Intel). Default DRM hotplug remains; if NVIDIA DRM appears later, this leftover Xorg **can** open `card1` (prior Phase 3 observation class).

---

## 3. Exact changes R0 would require (proposed; not applied)

### A. Colon-free Intel DRM symlinks (udev)

**File:** `/etc/udev/rules.d/99-dynamicgpu-dri-intel.rules` (proposed)

```text
# Intel iGPU — colon-free names for KWIN_* env vars
SUBSYSTEM=="drm", KERNEL=="card[0-9]*", KERNELS=="0000:00:02.0", SYMLINK+="dri/intel-card"
SUBSYSTEM=="drm", KERNEL=="renderD[0-9]*", KERNELS=="0000:00:02.0", SYMLINK+="dri/intel-render"
```

Expected: `/dev/dri/intel-card` → cardN, `/dev/dri/intel-render` → renderDN.

### B. KWin / session Intel-only policy

**Preferred file:** `/etc/environment.d/50-dynamicgpu-intel-compositor.conf`  
(or `/home/@HOST_USER@/.config/plasma-workspace/env/dynamicgpu-intel.sh` executable for user-only scope)

Proposed settings:

```text
KWIN_DRM_DEVICES=/dev/dri/intel-card
KWIN_RENDER_NODES=/dev/dri/intel-render
KWIN_DISABLE_VULKAN=1
__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json
```

Notes:

- `KWIN_DISABLE_VULKAN=1` reduces KWin opening foreign render nodes via Vulkan (KDE#521814 class).
- EGL/VK filters apply to **session** processes that inherit them; brokered NVIDIA apps must **override** these for PRIME (R1), not inherit compositor lockdown blindly—or use a dedicated broker env that clears/replaces them.

### C. SDDM: stop leftover X11 greeter holding DRM hotplug

**File:** `/etc/sddm.conf.d/10-wayland.conf` (proposed)

```text
[General]
DisplayServer=wayland
```

Optional: document killing leftover Xorg on VT2 after Wayland login if ReuseSession leaves it around—needs a later operational rule, not done in R0 audit.

### D. Optional: prevent compositor inheritance for greeter

If greeter is Wayland, set the same Intel-only variables in `GreeterEnvironment=` so the greeter never opens NVIDIA when host-owned.

### E. DynamicGPU follow-ups (after R0, not this task)

- Broker wrapper that sets PRIME + NVIDIA EGL/VK **for child apps only**.
- Preflight that fails HOST→VM if KWin/Xwayland hold NVIDIA DRM fds.
- No R0 code exists yet in `crates/`.

---

## 4. Potential conflicts / risks

| Risk | Detail |
| --- | --- |
| **Policy vs current boot** | Today looks “Intel-only” only because NVIDIA is on VFIO. After restore to `nvidia`, **unset** `KWIN_*` will let KWin hot-add `card1` (prior demonstrated failure mode). |
| **Colon split** | Using `/dev/dri/by-path/pci-0000:00:02.0-card` in `KWIN_DRM_DEVICES` **will break** parsing. |
| **EGL priority** | `10_nvidia.json` sorts before Mesa; without `__EGL_VENDOR_LIBRARY_FILENAMES`, glvnd still loads NVIDIA EGL (already seen in Xwayland/plasmashell maps). |
| **Broker vs lockdown** | Session-wide Mesa-only EGL/VK will break PRIME unless broker overrides per app / scope. |
| **SDDM X11 greeter** | Leftover Xorg on VT2 is a latent NVIDIA DRM client after host restore. |
| **Flatpak/Snap** | May ignore host `environment.d`; need separate overrides later. |
| **NVIDIA-connected displays** | Intentionally invisible to KWin under Intel-only DRM list. |
| **Verification gap** | Full proof under **HOST_OWNED** needs NVIDIA bound + new compositor session; cannot be completed on this VFIO boot alone. |
| **KWin `/proc` hardening** | fd audits need root; plan verification scripts accordingly. |

---

## 5. Verification procedure (Intel-exclusive compositor)

Run **after** R0 files are applied **and** a new Plasma session has started. Prefer a boot/session where `0000:02:00.0` is on **`nvidia`** (HOST_OWNED), so hot-add can be proven blocked.

1. **Env present in compositor**  
   `tr '\\0' '\\n' < /proc/$(pgrep -n kwin_wayland)/environ | rg 'KWIN_|EGL_VENDOR|VK_DRIVER'` (as root if non-dumpable).

2. **KWin reports single GPU**  
   `qdbus6 org.kde.KWin /KWin org.kde.KWin.supportInformation | rg -i 'Atomic Mode Setting|OpenGL vendor|OpenGL renderer|Driver:'`  
   Expect: GPU 0 only; Intel vendor/renderer/driver; **no** GPU 1 AMS line.

3. **Lease globals**  
   `wayland-info -i wp_drm_lease_device_v1`  
   Expect: **only** Intel card path (e.g. `/dev/dri/card0` or `/dev/dri/intel-card` target).

4. **FDs** (root)  
   For `kwin_wayland` and `Xwayland`, resolve `/proc/<pid>/fd/*` → must **not** include NVIDIA `card*` / `renderD*` / `/dev/nvidia*`.

5. **Maps** (root for KWin; user for Xwayland)  
   Prefer **no** `libEGL_nvidia` / `libGLX_nvidia` in compositor processes when EGL filter is set. (Apps under broker may still map them.)

6. **Negative control**  
   With NVIDIA DRM present (`ls /dev/dri/by-path | rg 02:00.0`), confirm KWin still ignores it (no second lease global; AMS only GPU 0).

7. **Audio** (when `snd_hda_intel` owns `02:00.1`)  
   Confirm WirePlumber does not need NVIDIA for panel audio; treat HDMI hold as a separate drain checklist for handoff (R2), not R0 success.

**Pass criteria for R0:** steps 1–6 pass on a HOST_OWNED session after one clean Plasma start with the new env.

---

## 6. Can R0 be implemented without a one-time logout/restart?

| Action | Without logout? |
| --- | --- |
| Write udev rules, `environment.d`, SDDM conf | **Yes** (files only) |
| Create `/dev/dri/intel-*` symlinks | Needs `udevadm trigger` (still not a logout; was not run this audit) |
| Make **running** KWin 846 honor new `KWIN_*` / EGL / VK | **No** — KWin reads GPU policy at startup |
| Prove Intel-only when NVIDIA is host-bound | **No** on this VFIO boot; needs HOST_OWNED + **new** compositor start |

**Answer:** Config can be staged without logout. **Activation and proof require one Plasma logout/login (or KWin restart / reboot).** Current session already has Intel-only **DRM** because NVIDIA has no host DRM nodes; that must not be mistaken for durable R0 policy.

---

## GO / NO-GO

### Recommendation: **GO to implement R0 configuration** (next task), with gates

**GO** because:

1. Target controls are identified and currently **unset**.
2. This boot proves the desktop can run on Intel alone.
3. Leftover SDDM X11 greeter and glvnd NVIDIA EGL priority are concrete, fixable blockers for later HOST_OWNED handoff.
4. DynamicGPU has no conflicting compositor policy in-tree.

**Conditions / honesty:**

1. Implementation is **file-level**; do not claim R0 “done” until verification §5 passes under **nvidia**-bound GPU.  
2. Expect **one** session recycle to activate.  
3. Do **not** proceed to R2 release experiments until R0 verification passes on HOST_OWNED.  
4. Broker env design (R1) must be specified before applying session-wide EGL/VK lockdown so PRIME apps are not broken by accident.

**NO-GO** for claiming “already Intel-only forever” on the live session without policy + recycle, and **NO-GO** for skipping logout if the success metric is “running KWin adopts KWIN_DRM_DEVICES.”
