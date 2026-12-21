# Phase 4B VFIO boot isolation audit

> **Historical document (status updated 2026-12-20).** Runtime switching is now verified on this machine, so this boot-time design is an optional fallback. Guest GPU use and performance are also verified. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16  
**Mode:** read-only audit of `docs/history/PHASE4A_BOOT_IMPLEMENTATION_PLAN.md`  
**Host files edited:** none  
**Initramfs rebuilt:** no  
**GRUB regenerated:** no  
**Driver bindings changed:** no  
**Reboot:** no  

This audit checks whether the Phase 4A plan can isolate the RTX 5060 and its audio function on VFIO-mode boots, keep Linux GPU mode free of VFIO ID capture, and preserve recovery.

## Verdict

**NO-GO to implement the Phase 4A plan as written.**

The plan correctly isolates the VFIO ID file from Linux GPU mode, preserves the fallback image, and keeps VFIO IDs off the kernel command line. It does **not** guarantee VFIO early binding.

The proposed custom hook is a build-time file installer. This host boots a systemd initramfs. Runtime mkinitcpio hooks do not run. `MODULES` order and softdeps are not proof of bind order. On the installed systemd 262.2 initramfs, `systemd-modules-load.service` and `systemd-udev-trigger.service` start together with no ordering between them.

The current isolation boot succeeded. That success depended on competing host drivers being absent from the initramfs, not on a guaranteed load-before-probe sequence.

**GO only after the corrected implementation steps in this report are adopted**, including VFIO-image-only systemd ordering, staged image replacement, and the verification commands below.

## Scope and current evidence

Inspected:

| Item | Path or source |
| --- | --- |
| Phase 4A plan | `docs/history/PHASE4A_BOOT_IMPLEMENTATION_PLAN.md` |
| mkinitcpio | 42.2 `/usr/bin/mkinitcpio`, `/usr/lib/initcpio/install/systemd`, `autodetect`, `kms`, `modconf` |
| systemd | 262.2-1-arch units under `/usr/lib/systemd/system/` |
| udev | `/usr/lib/udev/rules.d/80-drivers.rules` |
| Current default image | `/boot/initramfs-linux.img` |
| Fallback image | `/boot/initramfs-linux-pre-vfio.img` |
| GRUB | `/boot/grub/grub.cfg`, `/etc/default/grub`, `/etc/grub.d/40_custom` |
| This boot journal | isolation boot of 2026-12-16 18:45 |

Live state during the audit: GPU on `nvidia`, audio on `snd_hda_intel`, Intel on `i915`. That live state is the restored session, not the boot-time isolation state.

## 1. VFIO early-binding guarantee

### What the proposed custom hook actually does

Phase 4A proposes `/etc/initcpio/install/dynamicgpu-vfio`. That file is an install hook. mkinitcpio sources install hooks while building the image.

The hook can:

- copy the VFIO ID file into the VFIO image
- add VFIO modules to the image

The hook cannot:

- run during a systemd initramfs boot
- load `vfio-pci`
- delay udev
- bind either PCI function

Evidence:

- This host `HOOKS` line uses `systemd`, not the busybox `udev` runtime hook.
- `/usr/lib/initcpio/install/systemd` states that other hooks with runtime components will not work as intended.
- Busybox runtime sequencing exists only in `/usr/lib/initcpio/init` and `/usr/lib/initcpio/hooks/udev`. Those files are not the initramfs PID 1 on this host.
- The systemd hook writes `/etc/modules-load.d/MODULES.conf` from the active config `MODULES` array. Explicit early load comes from that file and `systemd-modules-load.service`, not from the custom hook.

The custom hook is still useful for putting the ID file only into the VFIO image. It is not an early-binding guarantee.

### PCI probing happens before initramfs userspace

`CONFIG_PCI=y`. `vfio_pci`, `nvidia`, and `snd_hda_intel` are modules, not builtins.

On this boot the kernel enumerated both NVIDIA functions before systemd started:

```text
18:45:45.802  pci 0000:02:00.0: [10de:2d59]
18:45:45.803  pci 0000:02:00.1: [10de:22eb]
18:45:45.818  systemd[1]: Running in initrd.
```

The relevant question is therefore not whether `vfio-pci` loads before PCI enumeration. Enumeration already happened. The relevant question is whether `vfio-pci` binds both unbound functions before any competing driver binds them.

### systemd and udev coldplug are unordered

Both units are pulled into initramfs `sysinit.target`:

- `/usr/lib/systemd/system/systemd-modules-load.service`
- `/usr/lib/systemd/system/systemd-udev-trigger.service`
- `/usr/lib/systemd/system/systemd-udevd.service`

Shared properties:

- `DefaultDependencies=no`
- `Before=sysinit.target`
- no `After=systemd-modules-load.service` on udev coldplug or udevd

This boot started them together:

```text
18:45:45.818306  Starting Load Kernel Modules...
18:45:45.818329  Starting Coldplug All udev Devices...
18:45:45.818354  Starting Rule-based Manager for Device Events and Files...
18:45:45.818384  Started Rule-based Manager for Device Events and Files.
```

`80-drivers.rules` then does:

```text
ENV{MODALIAS}=="?*", RUN{builtin}+="kmod load"
```

GPU modalias resolution on this host:

```text
nouveau
nvidia_drm
nvidia
```

Audio modalias resolution:

```text
snd_hda_intel
```

`vfio_pci` is not selected by the ordinary PCI modalias. Its alias is `vfio_pci:v*d*...`. udev coldplug will not load `vfio-pci` for `10de:2d59` or `10de:22eb`. Coldplug will try the host drivers.

`systemd-modules-load` used 3 probe threads on this boot. Listing `vfio` before `vfio_pci` in `MODULES` does not serialize runtime insertion. `vfio_pci` still pulls `vfio-pci-core` and `vfio` through hard dependencies.

Softdeps are also not proof. They change load order only when the named module is requested. They do not stop udev from probing an unbound device, and Phase 4A correctly removes the global softdeps.

### What this boot actually did

This boot used the current VFIO image, which contains:

- `MODULES.conf`: `vfio_pci`, `vfio`, `vfio_iommu_type1`
- `/etc/modprobe.d/dynamicgpu-vfio.conf` with `ids=10de:2d59,10de:22eb`
- `i915.ko`, `xe.ko`, `nouveau.ko`
- no `nvidia.ko`
- no `nvidia-drm.ko`
- no `snd-hda-intel.ko`

Observed bind order:

```text
18:45:45.800  Inserted module 'vfio'
18:45:45.841  vfio-pci 0000:02:00.0 bound
18:45:45.841  vfio_pci: add [10de:2d59]
18:45:45.866  vfio_pci: add [10de:22eb]
18:45:45.867  Inserted module 'vfio_pci'
18:45:45.870  Finished Load Kernel Modules.
18:45:45.883  Finished Coldplug All udev Devices.
18:45:46.161  i915 0000:00:02.0 probed
18:45:48.382  Switching root.
18:45:48.915  nvidia: loading out-of-tree module
18:45:48.993  NVRM: GPU 0000:02:00.0 is already bound to vfio-pci.
```

This is evidence that isolation can succeed. It is not evidence that udev waited for `vfio-pci`. Coldplug started in the same millisecond as modules-load. VFIO won this boot because:

1. `nvidia.ko` was absent, so udev could not bind the GPU to `nvidia`
2. `snd_hda_intel` was absent, so udev could not bind the audio function
3. `nouveau` is blacklisted by `/usr/lib/modprobe.d/nvidia-utils.conf`
4. `vfio_pci` inserted with `ids=` while both functions were still unbound

If a future VFIO image contains `nvidia.ko` or `snd_hda_intel`, udev can bind first. `ids=` cannot steal a bound device. The Phase 4A plan does not make that race impossible.

### Autodetect does not currently add the competing drivers

Current autodetect inputs include:

```text
nvidia
nvidia_drm
snd_hda_intel
nouveau
i915
xe
```

Those names enter the autodetect cache. They are added to the image only if a later hook asks for matching module paths.

- `kms` adds `/drivers/gpu/drm/`, which matches `nouveau`, `i915`, and `xe`
- `nvidia.ko` and `nvidia-drm.ko` live in `extramodules/`, so `kms` does not add them
- `snd-hda-intel.ko` lives under `kernel/sound/`, so `kms`, `block`, and `filesystems` do not add it
- `MODULES=` is the path that currently adds VFIO modules, independent of autodetect

That is why the current VFIO image has no `nvidia.ko` and no `snd-hda-intel.ko` even though those drivers are in use now. The plan must still verify those modules are absent after every VFIO image build. Autodetect behavior is not a permanent guarantee if hooks or module paths change.

### Answers to the four guarantee questions

| Question | Answer |
| --- | --- |
| Does the custom hook guarantee `vfio-pci` is loaded before PCI device probing? | **No.** PCI enumeration happens in the kernel before initramfs userspace. The hook does not run at boot. |
| Does it guarantee both `0000:02:00.0` and `0000:02:00.1` bind to VFIO? | **No.** Bind happens only if `vfio_pci` inserts with the ID file while both functions are still unbound. |
| Does it guarantee neither NVIDIA nor another driver can claim either function first? | **No.** udev coldplug is unordered against modules-load. Safety currently depends on competing modules being absent and `nouveau` remaining blacklisted. |
| Does the guarantee hold on every VFIO-mode boot? | **No.** The plan has no deterministic ordering and no proof across future image rebuilds. |

### Deterministic alternative

Keep the Phase 4A ID-file isolation. Add VFIO-image-only boot ordering.

The custom install hook should also install these initramfs drop-ins:

`/etc/systemd/system/systemd-udevd.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
After=systemd-modules-load.service
```

`/etc/systemd/system/systemd-udev-trigger.service.d/dynamicgpu-vfio-order.conf`

```ini
[Unit]
After=systemd-modules-load.service
Requires=systemd-modules-load.service
```

Required companion rules:

1. VFIO image `MODULES` still lists `vfio_pci vfio vfio_iommu_type1`.
2. The image-local modprobe file still contains only `options vfio-pci ids=10de:2d59,10de:22eb`.
3. `nvidia.ko`, `nvidia_drm`, `nvidia_modeset`, `nvidia_uvm`, and `snd_hda_intel` remain absent from the VFIO image.
4. `nvidia-utils.conf` remains present and still blacklists `nouveau`, `nova_core`, and `nova_drm`.
5. Linux GPU image does **not** receive these drop-ins.
6. After every VFIO image build, verify the drop-ins, `MODULES.conf`, ID file, and absent competing modules.
7. After every VFIO boot, verify both functions are on `vfio-pci` before any VM start.

Why this is the deterministic alternative:

- `systemd-modules-load.service` inserts `vfio_pci` with the image-local IDs and binds still-unbound `10de:2d59` and `10de:22eb`.
- udev coldplug then runs. Already-bound functions stay on `vfio-pci`.
- `i915` still loads from coldplug after VFIO bind. This boot already probed `i915` after VFIO bind, so Intel display remains available.
- If `systemd-modules-load` fails, `Requires=` prevents coldplug from claiming the NVIDIA functions. The Intel desktop may start later or degraded. VM start remains forbidden. Recovery is reboot to Linux GPU mode or fallback.

Do not use these as the guarantee:

- `MODULES` list order
- softdeps
- kernel command line `vfio-pci.ids=`
- the custom hook alone

`Requires=` on udevd itself is optional. Ordering udevd `After=systemd-modules-load.service` is still required so queued kernel events are not processed by udevd before VFIO bind.

## 2. Linux GPU mode isolation

The Phase 4A isolation design is sound **after** the global file is removed and the rebuilt default image is verified. It is not true of the current host.

### Current host is not Linux GPU boot mode

Current default image still contains:

```text
etc/modules-load.d/MODULES.conf
  vfio_pci
  vfio
  vfio_iommu_type1
etc/modprobe.d/dynamicgpu-vfio.conf
```

Current root still contains `/etc/modprobe.d/dynamicgpu-vfio.conf` with IDs and softdeps. A reboot of the current default entry would isolate VFIO again.

### Proposed Linux GPU image

After the plan changes:

- `/etc/mkinitcpio.conf` `MODULES=()`
- default `HOOKS` does not include `dynamicgpu-vfio`
- global `/etc/modprobe.d/dynamicgpu-vfio.conf` is deleted
- `modconf` copies only the cleaned `/etc/modprobe.d` and `/usr/lib/modprobe.d`

Expected default image:

- empty or absent DynamicGPU `MODULES.conf` entries
- no `/etc/modprobe.d/dynamicgpu-vfio.conf`
- no custom VFIO systemd drop-ins
- `i915.ko` present
- `nvidia.ko` still absent, matching the historical host boot

`/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` is not a kmod, udev, or `modconf` search path. kmod reads:

- `/etc/modprobe.d`
- `/run/modprobe.d`
- `/usr/local/lib/modprobe.d`
- `/usr/lib/modprobe.d`
- `/lib/modprobe.d`

None of those currently contain VFIO IDs except `/etc/modprobe.d/dynamicgpu-vfio.conf`. After that file is removed, no remaining vendor file contains `10de:2d59` or `10de:22eb`.

### Accidental VFIO bind on Linux GPU mode

`vfio-pci` binds a PCI function only when:

- the device has `driver_override=vfio-pci`, or
- `vfio_pci` was inserted with matching `ids=`

Without IDs, ordinary PCI modalias lookup does not select `vfio_pci`. Even if `vfio_pci` is loaded later from the root filesystem, it will not claim `0000:02:00.0` or `0000:02:00.1`.

Reboot clears the current live `driver_override=nvidia` / `snd_hda_intel` values.

Linux GPU mode therefore cannot accidentally bind either NVIDIA function to VFIO if and only if:

1. the default image contains no VFIO ID file
2. the root modprobe paths contain no VFIO ID file
3. nothing writes `driver_override=vfio-pci`

### NVIDIA loads normally in Linux GPU mode

On this host, `nvidia.ko` is `/usr/lib/modules/7.3.4-arch1-2/extramodules/nvidia.ko.zst`. The historical and proposed Linux GPU images leave it out of initramfs. After switch-root, udev `kmod load` of the GPU modalias loads `nvidia`.

That path works only if the root softdep `nvidia pre: vfio-pci` is gone. The current global file still has that softdep. Phase 4A is correct to delete it before rebuilding the default image.

Audio follows the same rule. `snd_hda_intel` binds `0000:02:00.1` after switch-root when no VFIO ID or softdep sends that probe through `vfio-pci`.

### Linux GPU proof conditions

Linux GPU mode is proven only after image inspection **and** a later approved boot:

Image:

- no `dynamicgpu-vfio.conf`
- no VFIO systemd drop-ins
- no `ids=10de:2d59`

Post-switch-root:

- `/etc/modprobe.d` has no DynamicGPU file
- `/usr/lib/modprobe.d` has no VFIO IDs
- GPU driver is `nvidia`
- audio driver is `snd_hda_intel`

Until those checks pass, Linux GPU isolation is planned, not proven.

## 3. Recovery

### Fallback remains independently bootable

Verified now:

| Item | Value |
| --- | --- |
| Fallback image | `/boot/initramfs-linux-pre-vfio.img` exists |
| Fallback image modules | `i915`, `nouveau`, `xe`; no VFIO modules; no `nvidia.ko`; no `snd-hda-intel.ko` |
| Fallback `MODULES.conf` | empty |
| Fallback GRUB entry | present |
| Kernel | `/boot/vmlinuz-linux` exists |
| Microcode | `/boot/intel-ucode.img` exists |
| ESP UUID | `@ESP_UUID@` matches GRUB `search --fs-uuid` |
| Root UUID | `@ROOT_UUID@` |

The fallback entry can boot without the default image. It is independently bootable as a recovery ramdisk.

It is **not** currently an independent NVIDIA recovery boot. Switch-root still mounts the current root, which still has global VFIO IDs and softdeps. After those root files are removed, fallback can again reach host NVIDIA after switch-root.

The fallback image is dated 2026-11-18 and is paired with the current kernel. The plan correctly leaves it outside every preset.

### Failed image generation and the only working image

mkinitcpio 42.2 writes a new image to `$out.tmp` when `/boot` has enough free space, then `mv`s it over the destination. `/boot` currently has 742 MiB free. A failed compress or generate step should leave the previous destination intact.

That is not enough for this migration.

Phase 4A Step 6 runs `mkinitcpio -p linux` after converting the default config. With the proposed preset, that command rebuilds `default` first and then `vfio`.

Failure modes the plan does not fully close:

1. A successful default rebuild replaces the current working VFIO default image before the replacement has been boot-tested.
2. Step 2 copies the current image to `/boot/initramfs-linux-vfio.img`, then Step 6 rebuilds that same filename. A successful but wrong VFIO rebuild overwrites the preserved copy.
3. `/root/dynamicgpu-phase4a-backup/` is not a GRUB-bootable path. Recovery then depends on the fallback entry or on manually restoring files.
4. Current default boot is still VFIO. Until the default image is replaced and verified, the only proven isolation image **is** the current default image.

Corrected rule: never overwrite the current default image or the preserved VFIO copy until the replacement image has been built to a staging name and inspected.

### GRUB entries, default mode, and paths

Current GRUB facts:

- `GRUB_DEFAULT=0`
- first entry is `Arch Linux`
- default kernel path: `/vmlinuz-linux`
- default initrd path: `/intel-ucode.img /initramfs-linux.img`
- advanced Arch entry uses the same kernel and initrd
- fallback uses `/vmlinuz-linux` and `/intel-ucode.img /initramfs-linux-pre-vfio.img`
- Windows Boot Manager chainloads UUID `@WINDOWS_ESP_UUID@` `/efi/Microsoft/Boot/bootmgfw.efi`
- UEFI Firmware Settings remains present

Those paths match the files on the ESP. GRUB paths are ESP-relative, not `/boot/...`.

Phase 4A keeps `GRUB_DEFAULT=0` and keeps the default entry on `/boot/initramfs-linux.img`. After a successful Linux GPU rebuild, that filename becomes Linux GPU mode. Until that rebuild, the default entry remains VFIO isolation.

The plan does not edit `10_linux` or `30_os-prober`. Fallback and Windows entries survive if `40_custom` keeps the fallback entry and `grub-mkconfig` is checked afterward. Windows title text may change; UUID `@WINDOWS_ESP_UUID@` and the Microsoft EFI path are the identity checks.

## Corrected implementation steps

These steps replace the unsafe parts of the Phase 4A sequence. They are not authorized by this audit.

1. Confirm Intel is on `i915` and `eDP-1` is connected.
2. Create `/root/dynamicgpu-phase4a-backup/` and copy the current images, kernel, GRUB files, mkinitcpio files, and the global VFIO modprobe file. Verify hashes.
3. Copy the current default image to two bootable preservation names:
   - `/boot/initramfs-linux-vfio-keep.img`
   - do **not** treat a later rebuild target as the only copy
4. Keep `/boot/initramfs-linux-pre-vfio.img` untouched.
5. Install `/etc/dynamicgpu/modprobe.d/dynamicgpu-vfio.conf` with IDs only.
6. Install the corrected custom hook so it adds, only to the VFIO image:
   - the ID file at `/etc/modprobe.d/dynamicgpu-vfio.conf`
   - the udevd and udev-trigger ordering drop-ins
7. Install `/etc/mkinitcpio-vfio.conf` with VFIO `MODULES` and the custom hook.
8. Update `linux.preset` to build `default` and `vfio`. Do not add the fallback or keep images to any preset.
9. Delete `/etc/modprobe.d/dynamicgpu-vfio.conf`. Confirm no remaining root modprobe file contains the NVIDIA IDs or the old softdeps.
10. Set default `MODULES=()`.
11. Build the Linux GPU image to a staging path:
    ```text
    mkinitcpio -c /etc/mkinitcpio.conf -g /boot/initramfs-linux-gpu.new
    ```
    Inspect it. Only then replace `/boot/initramfs-linux.img`.
12. Build the VFIO image to a staging path:
    ```text
    mkinitcpio -c /etc/mkinitcpio-vfio.conf -g /boot/initramfs-linux-vfio.new
    ```
    Inspect it. Only then install `/boot/initramfs-linux-vfio.img`. Keep `/boot/initramfs-linux-vfio-keep.img` until the first VFIO boot is verified.
13. Add the VFIO GRUB entry, keep the fallback entry, regenerate GRUB, and verify default, VFIO, fallback, and Windows entries and paths.
14. Do not reboot in the same unattended step.
15. First approved boot: default Linux GPU mode. If it fails, use fallback.
16. Second approved boot: VFIO mode. Do not start a VM unless both functions are on `vfio-pci`.

After the first successful dual-image setup, later kernel updates may use `mkinitcpio -p linux`, but only after the preset builds both images and the operator still inspects the results.

## Remaining race conditions

1. **Current Phase 4A ordering race.** udev coldplug and modules-load start together. This remains until the VFIO-image drop-ins are added.
2. **Competing modules in a future VFIO image.** If `nvidia.ko` or `snd_hda_intel` enters that image, unordered udev can bind first. Image inspection remains mandatory even after the drop-ins.
3. **`ids=` apply only at first `vfio_pci` insert.** A missing or late ID file cannot be repaired after switch-root without a global ID policy, and a global policy would break Linux GPU mode.
4. **modules-load failure.** With the corrected `Requires=` drop-in, coldplug will not run. NVIDIA functions should stay unbound. VM start must still be refused. Intel display may be delayed or absent until recovery.
5. **Blacklist failure.** If `nouveau` is no longer blacklisted and the module is present, it can claim the GPU if VFIO has not yet bound.
6. **Linux GPU accidental `driver_override`.** A leftover or manual `driver_override=vfio-pci` would let `vfio-pci` bind without IDs. Normal reboot clears current overrides; implementation must not leave VFIO overrides behind.
7. **GRUB regeneration.** os-prober may change the Windows entry title. The entry must still chainload UUID `@WINDOWS_ESP_UUID@`.

## Verification commands

These commands are for later approved implementation and boots. They were not used to change the host.

### Image verification before GRUB changes

Linux GPU staging image:

```text
lsinitcpio /boot/initramfs-linux-gpu.new | grep -E 'vfio|dynamicgpu-vfio|nvidia.ko|snd-hda-intel|i915.ko|MODULES.conf|modprobe.d'
```

Extract and confirm:

```text
etc/modules-load.d/MODULES.conf
etc/modprobe.d/
etc/systemd/system/systemd-udevd.service.d/
etc/systemd/system/systemd-udev-trigger.service.d/
usr/lib/modprobe.d/nvidia-utils.conf
```

Linux GPU image pass:

- no `dynamicgpu-vfio.conf`
- no VFIO ordering drop-ins
- no `vfio-pci.ko` required; if present, still no ID file
- `i915.ko` present
- `nvidia.ko` absent
- `snd-hda-intel.ko` absent
- `nouveau` blacklist present

VFIO staging image pass:

- `MODULES.conf` lists `vfio_pci`, `vfio`, `vfio_iommu_type1`
- `vfio-pci.ko` present
- image `dynamicgpu-vfio.conf` contains `options vfio-pci ids=10de:2d59,10de:22eb` and no softdeps
- udev and udev-trigger drop-ins contain `After=systemd-modules-load.service`
- udev-trigger drop-in contains `Requires=systemd-modules-load.service`
- `nvidia.ko` absent
- `snd-hda-intel.ko` absent
- `i915.ko` present
- `8086:7d67` absent from the ID file
- `nouveau` blacklist present

Also:

```text
cmp /boot/initramfs-linux-pre-vfio.img /root/dynamicgpu-phase4a-backup/initramfs-linux-pre-vfio.img
test -f /boot/initramfs-linux-vfio-keep.img
```

### GRUB verification

```text
grep -n "menuentry \|linux\t\|initrd\t\|@WINDOWS_ESP_UUID@\|bootmgfw" /boot/grub/grub.cfg
```

Pass:

- default `Arch Linux` loads `/vmlinuz-linux` and `/initramfs-linux.img`
- default command line has no `dynamicgpu.mode=vm`
- VFIO entry loads `/initramfs-linux-vfio.img` and contains `dynamicgpu.mode=vm`
- fallback entry still loads `/initramfs-linux-pre-vfio.img`
- Windows entry still searches UUID `@WINDOWS_ESP_UUID@` and chainloads `/efi/Microsoft/Boot/bootmgfw.efi`
- `GRUB_DEFAULT=0`

### Linux GPU boot verification

```text
cat /proc/cmdline
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
ls -l /dev/dri/by-path/pci-0000:00:02.0-card /dev/dri/by-path/pci-0000:02:00.0-card
cat /sys/class/drm/card*-eDP-1/status
nvidia-smi
journalctl -b -k | grep -E 'vfio_pci: add|NVRM|nvidia|snd_hda_intel|i915'
grep -R "10de:2d59\|10de:22eb\|vfio-pci ids" /etc/modprobe.d /usr/lib/modprobe.d /run/modprobe.d || true
glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia glxinfo -B | grep -E 'OpenGL renderer|Device'
__NV_PRIME_RENDER_OFFLOAD=1 __VK_LAYER_NV_optimus=NVIDIA_only vulkaninfo --summary | grep deviceName
```

Pass:

- command line has no `dynamicgpu.mode=vm`
- Intel `i915`, GPU `nvidia`, audio `snd_hda_intel`
- internal panel enabled on Intel
- no VFIO ID file on root modprobe paths
- journal has no `vfio_pci: add [10de:2d59]` or `vfio_pci: add [10de:22eb]`
- default GL remains Intel
- PRIME uses the RTX 5060

### VFIO boot verification

```text
cat /proc/cmdline
basename "$(readlink -f /sys/bus/pci/devices/0000:00:02.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.0/driver)"
basename "$(readlink -f /sys/bus/pci/devices/0000:02:00.1/driver)"
lspci -nnk -s 02:00.0
lspci -nnk -s 02:00.1
ls /dev/dri/by-path/pci-0000:02:00.0-card /dev/nvidiactl
nvidia-smi
cat /sys/class/drm/card*-eDP-1/status
journalctl -b -o short-precise | grep -E 'Load Kernel Modules|Coldplug All udev|vfio_pci: add|Inserted module .vfio_pci|nvidia|snd_hda_intel|nouveau|i915'
```

Pass:

- command line contains `dynamicgpu.mode=vm`
- both NVIDIA functions are `vfio-pci`
- Intel remains `i915` and `eDP-1` is enabled
- NVIDIA DRM and `/dev/nvidiactl` are absent
- journal shows `vfio_pci: add` for both IDs
- journal shows `Finished Load Kernel Modules` before `Finished Coldplug All udev Devices`
- `nouveau` did not bind
- VM start remains forbidden unless every pass condition is true

## GO / NO-GO

**NO-GO** to implement `docs/history/PHASE4A_BOOT_IMPLEMENTATION_PLAN.md` unchanged.

The custom hook does not guarantee VFIO early binding. `MODULES` order and softdeps do not guarantee it either. The plan can also overwrite the current working default image before the replacement is proven.

**GO** to implement later only with the corrected steps in this report:

- isolated VFIO ID file
- VFIO-image-only systemd ordering of udevd and udev coldplug after `systemd-modules-load.service`
- staged image builds
- preserved fallback and a preserved known-good VFIO image
- GRUB default remaining Linux GPU mode after the verified default-image replacement
- boot verification of both modes before any VM start

**NO-GO** to change the host in this audit task.
