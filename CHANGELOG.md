# Changelog

DynamicGPU has two version numbers:

- **Application version**, such as `0.1.0`: changes when the program changes. `dynamicgpu --version` shows it.
- **Arch package release**, such as the `4` in `0.1.0-4`: counts the packages made of one application version.

What has been proven on real hardware is in the [verification record](docs/VERIFICATION.md).

## 0.2.0 (2026-12-27)

- Programs opened from the desktop use an NVIDIA primary GPU by themselves while Linux has it, and the host GPU while it is away. The desktop stays on the host GPU. See [OFFLOAD](docs/OFFLOAD.md#automatically).
- An upgrade does not switch this on. Choice 3 in the menu or `sudo dynamicgpu setup install` does.
- Programs started at login, DynamicGPU, Veyron and Brave stay on the host GPU.
- Programs that use the primary GPU have to be closed before a switch to the VM. There are more of them now.
- From the start of a switch to the VM, newly opened programs use the host GPU. Apart from that, switching is the same as in 0.1.0.
- `packaging/source-tarball.sh` packs the source release, always with the same checksum for the same files.

Since the release of 0.1.0, that version has moved the GPU of the tested laptop to the VM side and back 14 times for a Windows 11 virtual machine, which ran in 13 of them. See the [verification record](docs/VERIFICATION.md#switches-with-this-program).

**Not verified on real hardware yet:** a switch with 0.2.0, and the installed settings for programs. Only temporary copies of these settings have been [tried](docs/VERIFICATION.md#automatically).

## 0.1.0 (2026-12-24)

The first version in which the normal package moves a GPU. It is an early release: only NVIDIA cards can be moved, and only one laptop has been tested.

### GPU switching

- Moves an NVIDIA card and its audio device from Linux to VFIO and back, without a restart or logout.
- Works from a numbered menu, or with `switch-to-vm` and `switch-to-host`. `--check` runs every check and changes nothing.
- Pauses `nvidia-powerd` and `nvidia-persistenced`, and asks WirePlumber to let go of the GPU's audio. Both are undone when the GPU is back.
- `dynamicgpu run -- program` starts one program on the NVIDIA card while Linux has it.
- `--json --authorize` lets another application switch the GPU, with one JSON response and fixed exit codes.

### Setup

- A guided first start with four steps: requirements, GPUs, compatibility and settings. It asks for `sudo` itself.
- Every change is explained first and needs a typed `yes`.
- Offers to install missing packages through pacman. It never updates the system.
- Says whether a logout or a restart is needed, why, and what to do afterwards.
- Later starts recognise the existing setup. The menu can repair or update the settings.
- Never replaces files it did not write, or its own files after you have edited them.

### Safety checks

- Refuses if the GPU is in use, drives a screen, plays sound, or shares its IOMMU group with other hardware.
- Tells you before the question if your exact hardware and software is unverified.
- Blocks sleep while the GPU is away from Linux.
- Checks every result again from scratch, and tries to return the GPU to Linux if a switch fails.
- Stops at once if a driver hangs, and asks for a restart instead of forcing it.
- libvirt refuses to start a virtual machine whose GPU has not been moved.

### Packaging

- One Arch package with everything. The separate hardware test build is gone.
- An entry in the application menu.
- pacman refuses to remove the package while the GPU is away from Linux.
- Removal deletes only the files DynamicGPU added. Roles and logs are kept.

### Known limitations

- **AMD and Intel cards are not supported yet.** Their code has only run in simulation, and only an explicit trial starts it.
- The tested laptop has completed two round trips to VFIO and back, both without a virtual machine. Not tested on real hardware yet: a virtual machine using the GPU after a switch by this program, many switches in a row, recovery from a failed switch, and suspend after the GPU has returned.
- No other computer or NVIDIA card has been tested.
- Needs KDE Plasma on Wayland and exactly two GPUs. Two NVIDIA GPUs are refused.
- Screens connected to the card that moves cannot be used by the desktop.
- The guided setup has not been tested on a freshly installed KDE computer.

### Arch package releases

| Package | Contents |
| --- | --- |
| `0.1.0-4` | Corrected documentation and this changelog. The program is the same as in `0.1.0-3` |
| `0.1.0-3` | Switching in the normal package, guided setup, application menu entry, protection during removal. Local build |
| `0.1.0-1` | The earlier source, tagged `v1.0.0` on GitHub although its application version was `0.1.0`. Its normal build could not move a GPU |
