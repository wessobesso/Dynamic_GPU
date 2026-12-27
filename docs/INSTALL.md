# Installation and configuration

For Arch Linux and Arch-based distributions with KDE Plasma on Wayland.

There is one package, and it contains everything. Only NVIDIA cards can be moved for now; see [what works](../README.md#what-works).

## Requirements

| Requirement | Details |
| --- | --- |
| Two GPUs | One for the Linux desktop, one discrete NVIDIA GPU to move |
| Screen | Connected to the host GPU |
| Firmware | VT-d (Intel) or AMD-Vi/IOMMU (AMD) switched on |
| Desktop | KDE Plasma on Wayland, with PipeWire and WirePlumber |
| System | systemd as the init system, which every Arch-based system has |

The first launch checks all of this and helps with what is missing; see [the menu](USAGE.md#menu).

| Package | Needed for | Installed by the first launch? |
| --- | --- | --- |
| `coreutils`, `kmod`, `sudo`, `qt6-tools`, `wayland-utils`, `wireplumber`, `pipewire` | Loading VFIO, checking the desktop and its sound during a switch, and asking the sound server to let go of the GPU's audio (`timeout` from `coreutils` ends that request in every case) | Yes, after you type "yes" |
| `systemd` | Blocking sleep, kernel messages, the desktop session | No, part of the system |
| `kwin`, `plasma-workspace` | The desktop that stays on the host GPU | No, part of KDE Plasma |
| `nvidia-utils` | An NVIDIA primary GPU | No, part of the NVIDIA driver. On Arch Linux: `nvidia-open`, or `nvidia-open-dkms` for other kernels |
| `vulkan-intel` or `vulkan-radeon` | Keeps Vulkan programs on an Intel or AMD host GPU. Optional | No, named by the check |
| `libvirt`, `qemu-desktop`, `edk2-ovmf` | Virtual machines. Optional | No, shown with a command |
| `hwdata` | GPU model names. Optional | No, shown with a command |
| `procps-ng`, `psmisc`, `util-linux` | Only the hidden `reset` diagnostics for the reference laptop: `pgrep` (required there), `fuser` and `dmesg` (optional). Part of every Arch system | No, and not checked at launch |
| `rust`, `gcc` | Only to build from source, never to run a package | Yes, by the launcher, if there is nothing to start |

The list comes from one place, `crates/dynamicgpu-core/src/requirements.rs`. The first launch, `dynamicgpu setup`, the `reset` diagnostics and the PKGBUILD follow it, and tests check that this table and the PKGBUILD do too.

The package declares all required packages, so pacman installs them with it. The check at each launch covers running from the project folder and packages removed later.

The program itself needs only `glibc` and `libgcc`, which every Arch system has. The kernel must provide the VFIO modules and `/sys/bus/pci`, as Arch kernels do. Changing a GPU needs root.

## Install

```bash
cd packaging/arch
makepkg -si
```

`makepkg` builds from source, so it needs `cargo` (from `rust`, or from `rustup`) and `gcc` (from `base-devel`) once. The package file it makes, `dynamicgpu-*.pkg.tar.zst`, installs on another computer with `sudo pacman -U` and needs no build tools there.

Then open **DynamicGPU** in the application menu, or run `dynamicgpu`. The menu entry opens a terminal window; Plasma needs `konsole` for that.

To try it without installing, run `./dynamicgpu` in the project folder, without `sudo`. It builds the program from source first. libvirt can use its check only with the installed package.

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

## First launch

Start `dynamicgpu` from the account that uses the desktop. It asks for your password through `sudo`; answer `n` to look around without changing anything. Then:

1. **Requirements.** Missing packages, with an offer to install them.
2. **GPUs.** Which GPU stays with Linux and which one moves.
3. **Compatibility.** Supported, supported but not verified on this exact computer, or not supported yet, with every reason. For an AMD or Intel card, no settings are changed after this.
4. **Settings.** The [files below](#the-files). If libvirt was already running, it has to be restarted once to notice its new check; DynamicGPU offers that too, but not while a VM runs.

At the end it says what is left:

| It says | Why | When |
| --- | --- | --- |
| Setup is complete | | Nothing to do |
| Log out and back in once | KDE chooses its GPU at login, and this session started before the settings | Whenever you like. Until then everything works as before, but moving the GPU is refused |
| Restart the computer once | The host GPU could not get its fixed name while running, or a kernel update is waiting for a restart | The same |
| Still to do: ... | Something only you can change, such as a [firmware setting](#left-to-you) | Before the first switch |

Afterwards, open DynamicGPU again. It does not repeat the setup: it checks that the change worked and opens the menu. It asks again only if something is missing, for example after a GPU moved to another slot.

Any answer but `yes` changes nothing, and choice 3 in the menu offers the settings again.

**Ready means active, not installed.** The check looks at the result: whether the fixed name points at the host GPU, whether the running session uses it, whether WirePlumber runs, and whether libvirt started after its check was added.

| Verdict | Meaning |
| --- | --- |
| READY | Set up, and this exact hardware and software is recorded as verified |
| READY, HARDWARE NOT VERIFIED | Set up. Every switch still starts with its own checks. This exact combination has not passed the [full test](COMPATIBILITY.md#8-testing) |
| NOT SUPPORTED YET | An AMD or Intel card, which DynamicGPU has never moved on real hardware |
| BLOCKED | A switch would be refused; each reason is listed |
| INCOMPLETE | Started without root, so the checks of a real switch could not run |

The same steps as single commands, for scripts and troubleshooting: `dynamicgpu setup` (check), `setup show` (print the files), `sudo dynamicgpu setup install`, `sudo dynamicgpu roles confirm` and `sudo dynamicgpu switch-to-vm --check`.

### The files

| File | Purpose |
| --- | --- |
| `/etc/udev/rules.d/99-dynamicgpu-host-gpu.rules` | Gives the host GPU the fixed names `/dev/dri/host-card` and `/dev/dri/host-render` |
| `~/.config/plasma-workspace/env/50-dynamicgpu-host-gpu.sh` | Starts the desktop on that GPU only |
| `/etc/libvirt/hooks/qemu.d/50-dynamicgpu` | Refuses to start a VM whose GPU has not been moved. Added only if libvirt is installed |
| `50-dynamicgpu-apps.conf`, `99-dynamicgpu-apps.rules` and `/etc/dynamicgpu/` | Let programs use an NVIDIA primary GPU while Linux has it. See [OFFLOAD.md](OFFLOAD.md#automatically) |

If the names are missing, the second file does nothing, so the desktop still starts. If a GPU moves to another slot, confirm the roles again; the menu then offers to update the files.

The installer never replaces a file it did not write, or one of its own that you have edited. If something else already chooses the desktop's GPU, it adds only the libvirt file.

### Programs on the primary GPU

Programs opened from the desktop use an NVIDIA primary GPU while Linux has it, and the host GPU otherwise. Close them before a switch to the VM. One program can also be started on it by hand:

```bash
dynamicgpu run -- program [arguments]
```

A switch to the VM is refused while such programs, or anything they started, are running. AMD and Intel primary GPUs are not supported by `run` yet. See [OFFLOAD.md](OFFLOAD.md).

## Left to you

DynamicGPU explains these but never changes them:

| What | Why it is not automatic |
| --- | --- |
| Switching on the IOMMU in the firmware | No program can do that safely |
| GPU drivers | The right one depends on the GPU, kernel and distribution, and a wrong one can stop the desktop from starting |
| Kernel options | They depend on the boot loader, and a mistake can stop the computer from starting |
| One logout after the first setup | KDE chooses its GPU at login, and only you know when your work is saved |
| Replacing PulseAudio, starting a disabled WirePlumber | It changes your sound setup |
| Creating or editing a VM | Its disks and settings are yours. See [below](#virtual-machine-configuration) |
| `sudo pacman -Syu` when package lists are outdated | A full upgrade is your decision |

**Kernel options.** Usually none are needed. If `dynamicgpu setup` says the IOMMU is off although the firmware has it on, an Intel computer may need `intel_iommu=on`:

- **systemd-boot:** add it to the `options` line of your entry in `/boot/loader/entries/`.
- **GRUB:** add it to `GRUB_CMDLINE_LINUX_DEFAULT` in `/etc/default/grub`, then run `sudo grub-mkconfig -o /boot/grub/grub.cfg`.
- **Other boot loaders:** see their documentation.

Remove `pcie_acs_override`, `vfio-pci.ids` and `options vfio-pci ids=...` if present. The first hides unsafe isolation. The others give GPUs to VFIO by model at boot, which would also take an identical host GPU.

**Initramfs.** No change is needed. The GPU starts on its Linux driver, and VFIO is loaded only when switching.

This includes boot-time isolation: DynamicGPU needs none, and giving the GPU to VFIO at boot would take it away from Linux.

**Services.** DynamicGPU has no background service. `nvidia-powerd` and `nvidia-persistenced` keep an NVIDIA GPU open; DynamicGPU stops the ones that run just before a switch and starts them again when the GPU is back. It never enables or disables them.

**Sound.** WirePlumber keeps the control device of the GPU's audio part open. DynamicGPU asks it to let go through the desktop's device reservation (`pw-reserve`). No setting is needed, and other sound devices are not affected.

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

## Upgrade

Installing a newer package keeps the GPU roles, the settings and the logs. If a new version needs different settings, the menu offers to replace DynamicGPU's own files. Files you have edited are left alone and named. Settings that only add something, such as [programs on the primary GPU](OFFLOAD.md#automatically), are not offered by themselves; choice 3 in the menu or `sudo dynamicgpu setup install` adds them.

## Uninstall

```bash
sudo pacman -R dynamicgpu
```

This also deletes the files DynamicGPU added, except those you have edited, which it names. The desktop uses all GPUs again after the next restart. It is the same as `sudo dynamicgpu setup remove`, which works without uninstalling.

- Programs that are open keep their settings until they are closed. Files you added yourself in `/etc/dynamicgpu/app/` or `~/.config/systemd/user/` are kept; without DynamicGPU they do nothing.
- Return the GPU to Linux first. While a VM side has it, pacman stops before removing anything.
- The GPU roles and logs stay in `/var/lib/dynamicgpu`. To delete them too: `sudo rm -r /var/lib/dynamicgpu`
- After this, nothing checks a VM before it starts. Remove the GPU from your VMs or keep to the order above.

## Testing cards that are not supported yet

The code for AMD and Intel cards exists, but has only run in simulation. It may freeze the computer. If you want to help testing it, save all work, have a second way to reach the computer, such as SSH, and read the plan for [AMD](AMD_SWITCHING.md) or [Intel](INTEL_SWITCHING.md) first.

```bash
sudo dynamicgpu setup install           # the settings are not offered by themselves
sudo dynamicgpu switch-to-vm --check    # changes nothing
sudo dynamicgpu switch-to-vm --trial
```

In the menu, choice 2 asks you to type `trial` instead of `yes`. A trial allows only this; it skips no check. NVIDIA cards never need it.
