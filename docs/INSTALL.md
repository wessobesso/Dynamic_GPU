# Installation and configuration

For Arch Linux and Arch-based distributions with KDE Plasma on Wayland.

Normal builds can check a computer but cannot move a GPU. [Hardware tests](#hardware-tests) need a separate build.

## Requirements

| Requirement | Details |
| --- | --- |
| Two GPUs | One for the Linux desktop, one discrete GPU to move |
| Screen | Connected to the host GPU |
| Firmware | VT-d (Intel) or AMD-Vi/IOMMU (AMD) switched on |
| Desktop | KDE Plasma on Wayland, with PipeWire and WirePlumber |
| System | systemd as the init system, which every Arch-based system has |

The first launch of `sudo ./dynamicgpu` checks all of this and helps with what is missing; see [the menu](USAGE.md#menu).

| Package | Needed for | Installed by the first launch? |
| --- | --- | --- |
| `kmod`, `sudo`, `qt6-tools`, `wayland-utils`, `wireplumber` | Loading VFIO, and checking the desktop and its sound during a switch | Yes, after you type "yes" |
| `systemd` | Blocking sleep, kernel messages, the desktop session | No, part of the system |
| `kwin` | The desktop that stays on the host GPU | No, part of KDE Plasma |
| `nvidia-utils` | An NVIDIA primary GPU | No, part of the NVIDIA driver |
| `libvirt`, `qemu-desktop`, `edk2-ovmf` | Virtual machines. Optional | No, shown with a command |
| `hwdata` | GPU model names. Optional | No, shown with a command |
| `procps-ng`, `psmisc`, `util-linux` | Only the hidden `reset` diagnostics for the reference laptop: `pgrep` (required there), `fuser` and `dmesg` (optional). Part of every Arch system | No, and not checked at launch |
| `rust`, `gcc` | Only to build from source, never to run a package | Yes, by the launcher, if there is nothing to start |

The list comes from one place, `crates/dynamicgpu-core/src/requirements.rs`. The first launch, `dynamicgpu setup`, the `reset` diagnostics and the PKGBUILD follow it, and tests check that this table and the PKGBUILD do too.

The program itself needs only `glibc` and `gcc-libs`, which every Arch system has. The kernel must provide the VFIO modules and `/sys/bus/pci`, as Arch kernels do. Changing a GPU needs root.

## Install

```bash
cd packaging/arch
makepkg -si
```

`makepkg` builds from source, so it needs `cargo` (from `rust`, or from `rustup`) and `gcc` (from `base-devel`) once. The package file it makes, `dynamicgpu-*.pkg.tar.zst`, installs on another computer with `sudo pacman -U` and needs no build tools there.

Then start it with `sudo dynamicgpu menu`.

To try it without installing, run `sudo ./dynamicgpu` in the project folder. DynamicGPU is never compiled as root, so the first time, run `./dynamicgpu` once without `sudo`: it builds the program from source, then start it again with `sudo`.

### When pacman fails

DynamicGPU installs packages with `pacman -S --needed` only, after you type "yes". It never updates the system itself. Before it starts pacman it checks that pacman has package lists and that no other pacman is running. It finds pacman's database folder the way pacman does, from `DBPath` or `RootDir` in `/etc/pacman.conf` (following `Include`), without running pacman. If that file cannot be read, or the folder cannot be opened, it says the lists could not be checked and still offers to install; pacman then reports the problem itself. If pacman fails, it names the likely cause from pacman's messages:

| pacman says | Usual cause | What to do |
| --- | --- | --- |
| `target not found`, `database file ... does not exist` | Package lists missing or outdated | `sudo pacman -Syu` |
| `failed retrieving file`, `404` | Package lists outdated, the mirror no longer has that version | `sudo pacman -Syu` |
| `unable to lock database` | Another pacman is running | Wait. Remove the lock file pacman names only if none is running |
| `signature ... unknown trust`, `invalid or corrupted package (PGP signature)` | Signing keys outdated | `sudo pacman -Sy archlinux-keyring && sudo pacman -Su` |
| `conflicting files`, `are in conflict` | Another package or file is in the way | Decide by hand |

Updating only the lists (`pacman -Sy`) and then installing can leave a partly upgraded system, so DynamicGPU always suggests the full `-Syu`.

## Configure

1. **See what was found:** `dynamicgpu discover`
2. **Confirm which GPU moves:** start `sudo ./dynamicgpu` (or `sudo dynamicgpu menu` with the package). The first launch asks for it
3. **See what is missing:** `dynamicgpu setup`
4. **Read the files DynamicGPU would add:** `dynamicgpu setup show`
5. **Add them:** `sudo dynamicgpu setup install`, then restart the computer
6. **Run every check:** `sudo dynamicgpu switch-to-vm --check`

Only steps 2 and 5 write anything. Both ask first.

### The files

| File | Purpose |
| --- | --- |
| `/etc/udev/rules.d/99-dynamicgpu-host-gpu.rules` | Gives the host GPU the fixed names `/dev/dri/host-card` and `/dev/dri/host-render` |
| `~/.config/plasma-workspace/env/50-dynamicgpu-host-gpu.sh` | Starts the desktop on that GPU only |
| `/etc/libvirt/hooks/qemu.d/50-dynamicgpu` | Refuses to start a VM whose GPU has not been moved. Added only if libvirt is installed |

If the names are missing, the second file does nothing, so the desktop still starts. If a GPU moves to another slot, confirm the roles again, then remove and install the files again.

The installer never replaces a file it did not write. If something else already chooses the desktop's GPU, it adds only the libvirt file. That is the case on the reference laptop, which was set up from `host/r0/`.

### Programs on the primary GPU

Programs started from the desktop now use the host GPU. While Linux has the primary GPU, one program can be moved to it:

```bash
# NVIDIA
env -u VK_DRIVER_FILES -u __EGL_VENDOR_LIBRARY_FILENAMES \
    __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia program

# AMD or Intel
env -u VK_DRIVER_FILES -u __EGL_VENDOR_LIBRARY_FILENAMES DRI_PRIME=1 program
```

Close such programs before switching. DynamicGPU refuses while any are running.

## Things DynamicGPU explains but never changes

**Kernel options.** Usually none are needed. If `dynamicgpu setup` says the IOMMU is off although the firmware has it on, an Intel computer may need `intel_iommu=on`:

- **systemd-boot:** add it to the `options` line of your entry in `/boot/loader/entries/`.
- **GRUB:** add it to `GRUB_CMDLINE_LINUX_DEFAULT` in `/etc/default/grub`, then run `sudo grub-mkconfig -o /boot/grub/grub.cfg`.
- **Other boot loaders:** see their documentation.

Remove `pcie_acs_override`, `vfio-pci.ids` and `options vfio-pci ids=...` if present. The first hides unsafe isolation. The others give GPUs to VFIO by model at boot, which would also take an identical host GPU.

**Initramfs.** No change is needed. The GPU starts on its Linux driver, and VFIO is loaded only when switching.

**Services.** DynamicGPU has no background service. `nvidia-persistenced` may keep an NVIDIA GPU open and block switching.

**Sleep.** Nothing to configure. While the GPU is away from Linux, DynamicGPU adds one temporary file that [blocks sleep](USAGE.md#sleep-protection).

**Virtual machine.** See below.

## Virtual machine configuration

Required for every VM that uses the primary GPU:

1. The VM belongs to the system connection, `qemu:///system`.
2. It has the GPU and its audio device, as listed by `dynamicgpu status`, each with **`managed='no'`**:

   ```xml
   <hostdev mode='subsystem' type='pci' managed='no'>
     <source>
       <address domain='0x0000' bus='0x02' slot='0x00' function='0x0'/>
     </source>
   </hostdev>
   ```

3. The libvirt file from `setup install` is in place, and DynamicGPU is installed as a package, so that `/usr/bin/dynamicgpu` exists.
4. VM autostart is off.
5. The GPU is never added to a running VM (`virsh attach-device`). libvirt does not call the file for that.

Then always in this order: switch to the VM side → start the VM → shut the VM down → switch to the host.

### Why the libvirt file is needed

Neither setting is safe without it. This follows from the [source of libvirt 12.10](https://github.com/libvirt/libvirt/blob/v12.10.0/src/hypervisor/virhostdev.c), the version on the reference laptop.

| Setting | VM started too early, without the file |
| --- | --- |
| `managed='yes'` | libvirt detaches the GPU from Linux itself. It does not check for programs using it, so an NVIDIA driver can hang |
| `managed='no'`, first time | libvirt refuses |
| `managed='no'`, after an earlier VM session | libvirt may still remember the GPU and skip that check. If a part of the card cannot be reset alone, like the audio device of the reference laptop, it then **resets the whole card while Linux is using it** |

libvirt forgets the GPU when its service stops, normally two minutes after last use.

With the file, libvirt asks DynamicGPU before it touches any device. The answer is no if any part of the card is not on VFIO, a switch is running, the last switch failed, or the [sleep protection](USAGE.md#sleep-protection) is missing. It only reads, and VMs without a GPU are not affected.

Once the GPU is on VFIO, libvirt leaves it there with either setting, also after the VM ends. The exception is Intel: many Arc cards match Intel's own VFIO driver. With `managed='yes'`, libvirt would switch to that driver, and give the GPU back to Linux by itself when the VM ends. DynamicGPU therefore refuses `managed='yes'` for Intel GPUs.

To change an existing VM, shut it down and run `sudo virsh edit <name>`. DynamicGPU never changes a VM.

## Uninstall

```bash
sudo dynamicgpu setup remove     # first: the files above
sudo pacman -R dynamicgpu
sudo rm -r /var/lib/dynamicgpu   # saved roles and logs
```

After this, nothing checks a VM before it starts. Remove the GPU from your VMs or keep to the order above.

`setup remove` keeps any file that was edited after installation and tells you where it is. Restart the computer afterwards.

## Hardware tests

> Real switching has never been tested with this program. Save all work first, and have a second way to reach the computer, such as SSH.

```bash
cargo build --release --features physical-switching
sudo target/release/dynamicgpu switch-to-vm --trial
sudo target/release/dynamicgpu switch-to-host --trial
```

The menu works with the test build too: `sudo ./dynamicgpu`. The launcher never rebuilds or replaces a test build, with or without `sudo`; it says so if the build is older than the code.

Install the package as well: libvirt needs it for its check. The package is a normal build and works together with the test build.

Each command asks for a typed "yes". `--trial` allows hardware that has not been verified; it does not skip any check. The order of tests is in [COMPATIBILITY.md](COMPATIBILITY.md#8-testing) and the vendor documents: [NVIDIA](NVIDIA_SWITCHING.md), [AMD](AMD_SWITCHING.md), [Intel](INTEL_SWITCHING.md).
