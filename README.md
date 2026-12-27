# DynamicGPU

DynamicGPU moves a graphics card between Linux and a virtual machine, **without a restart or logout**. It is for computers with two GPUs running Arch Linux: one GPU keeps the desktop running while the other one moves.

> **Early release.** Only **NVIDIA** cards can be moved for now, and only one laptop has been tested. AMD and Intel cards are **not supported yet**. See [what works](#what-works).

## Install

In the `DynamicGPU` folder:

```bash
cd packaging/arch
makepkg -si
```

Then open **DynamicGPU** in the application menu, or run:

```bash
dynamicgpu
```

## First start

DynamicGPU asks for your password, then guides you through four steps. Each change is explained first and needs your `yes`. No GPU is moved during the setup.

| Step | What happens |
| --- | --- |
| 1. Requirements | Finds missing packages and offers to install them |
| 2. GPUs | Finds both GPUs and suggests which one stays with Linux |
| 3. Compatibility | Says whether this computer is supported |
| 4. Settings | Keeps the desktop on one GPU, and stops virtual machines from starting too early |

At the end, it says if you have to **log out or restart once**, and why. Usually it is one logout, because KDE chooses its GPU at login. You can do that whenever you like. Then open DynamicGPU again: it remembers the setup, checks it and opens the menu.

You can stop at any time and continue later. DynamicGPU never overwrites your own files. It does not change GPU drivers, kernel options, firmware settings or virtual machines; it explains what to do instead. See [what is left to you](docs/INSTALL.md#left-to-you).

## Move the GPU

| Goal | In the menu | As a command |
| --- | --- | --- |
| Check without changing anything | 1 | `sudo dynamicgpu switch-to-vm --check` |
| Give the GPU to the VM side | 2 | `sudo dynamicgpu switch-to-vm` |
| Return it to Linux | 4 | `sudo dynamicgpu switch-to-host` |

1. Close programs that use the GPU, and save your work.
2. Choose 2. DynamicGPU runs all its checks and asks for `yes`.
3. Start your virtual machine. It must be [set up for the GPU](docs/INSTALL.md#virtual-machine-configuration) once.
4. When you are done, shut the virtual machine down and choose 4.

The computer does not sleep while the GPU is away. If a check fails, nothing is changed and the reason is shown.

## Programs on the primary GPU

While Linux has an NVIDIA card, the programs you open can use it by themselves, with the desktop still on the other GPU. The settings for this are part of step 4. After an upgrade from 0.1.0, switch them on once:

```bash
sudo dynamicgpu setup install
```

- **A program that is already open keeps its GPU until you close it.** This also applies after `setup install` and after the GPU has moved: close the program and open it again.
- **Close programs that use the card before a switch.** Linux cannot release it while they have it open.
- **Browsers and apps built on Chromium**, in their Wayland mode, draw on the desktop's GPU (Intel on the tested laptop) but still keep the NVIDIA card open. Started with `--ozone-platform=x11` they use the NVIDIA card.
- **Programs started at login, DynamicGPU, Veyron and Brave** stay on the desktop's GPU.

See [programs on the primary GPU](docs/OFFLOAD.md) for how it works, how to add exceptions, and how to switch it off. One program can also be started on the card by hand, with `dynamicgpu run -- program`.

## What works

| GPU to move | Status |
| --- | --- |
| **NVIDIA** | **Works, on one tested laptop** (Intel graphics + RTX 5060): moved to VFIO and back 16 times with the desktop running. 14 of these were for a Windows 11 virtual machine, which ran in 13 |
| AMD | **Not supported yet.** The code is unfinished work: it has only run in simulation |
| Intel Arc | **Not supported yet.** The same as AMD |

| NVIDIA function | Tested on real hardware |
| --- | --- |
| Moving the GPU to VFIO and back while the desktop runs | Yes, 16 round trips in a row without a restart |
| Desktop settings and sleep protection | Yes, on that laptop |
| A virtual machine running with the GPU after a switch | Yes, Windows 11, in 13 sessions of up to 15 hours. What Windows did with the GPU was not recorded |
| Recovery from a failed switch | Not yet, only in simulation: no switch has failed |
| Programs using the GPU by themselves | Only with temporary copies of the settings. Not yet with the files that `setup install` writes, nor together with a switch |
| Other NVIDIA cards, desktop computers, AMD processors or AMD graphics for the desktop | Not yet, only in simulation |

DynamicGPU says so when your computer differs from the tested one. The details are in the [verification record](docs/VERIFICATION.md). Planned next: the rest of the [full test](docs/COMPATIBILITY.md#8-testing), then AMD and Intel cards.

## Requirements

- Arch Linux or an Arch-based distribution
- KDE Plasma on Wayland, with PipeWire
- Exactly two GPUs: one for the desktop, and a separate NVIDIA card to move. Two NVIDIA GPUs are not supported
- Your screens connected to the desktop's GPU
- VT-d (Intel) or IOMMU (AMD) switched on in the firmware settings

## If something goes wrong

- **A switch fails:** DynamicGPU returns the GPU to Linux by itself, or tells you to restart. A restart always brings the GPU back to Linux.
- **"The GPU is in use":** close the program it names.
- **Anything else:** run `dynamicgpu status`, or see [troubleshooting](docs/USAGE.md#why-a-switch-was-refused).
- **The desktop does not start after the setup:** press Ctrl+Alt+F3, log in, run `sudo dynamicgpu setup remove` and restart.

To uninstall: `sudo pacman -R dynamicgpu`. This removes only what DynamicGPU added, and keeps files you have edited.

## Documentation

| Document | Content |
| --- | --- |
| [INSTALL](docs/INSTALL.md) | Requirements, setup, what is left to you, virtual machines, upgrades, removal |
| [USAGE](docs/USAGE.md) | Commands, refusals, troubleshooting, safety |
| [OFFLOAD](docs/OFFLOAD.md) | Programs on the primary GPU: automatically, or one by hand with `dynamicgpu run` |
| [INTEGRATION](docs/INTEGRATION.md) | Switching from another application: `--json --authorize`, response, exit codes |
| [ARCHITECTURE](docs/ARCHITECTURE.md) | Design, safety rules and roadmap |
| [COMPATIBILITY](docs/COMPATIBILITY.md) | Hardware combinations and physical tests |
| [VERIFICATION](docs/VERIFICATION.md) | What has been proven on real hardware |
| [CHANGELOG](CHANGELOG.md) | What each version contains, and its known limitations |

Older phase documents and research reports are kept in [docs/history](https://github.com/wessobesso/Dynamic_GPU/blob/v1.0/docs/history/README.md). `nvpcf-proxy/` holds separate, optional fixes for NVIDIA laptops in a Windows guest.

## Development

```bash
cargo test --workspace
```

The tests use simulated computers and never change a device. They do not read the package database or the list of running programs. The command-line tests run only commands that stop before reading the hardware.

```text
crates/dynamicgpu-core/   discovery, selection, switching, setup
crates/dynamicgpu-cli/    the dynamicgpu command and its tests
dynamicgpu                builds and starts it from this folder: ./dynamicgpu
host/desktop/, host/libvirt/   the files that setup installs
host/r0/                  setup of the reference laptop
host/boot-isolation/      optional boot-time isolation (reference laptop)
nvpcf-proxy/, artifacts/  optional guest fixes for NVIDIA laptops
packaging/                the Arch package and the application menu entry
reports/r0/               the verified scripts (reference laptop only)
docs/                     current documentation; docs/history/ is the archive
```

## License

MIT. See the `LICENSE` file; the package installs it to `/usr/share/licenses/dynamicgpu/`.
