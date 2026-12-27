# Commands and troubleshooting

## Commands

| Command | Purpose | Changes anything? |
| --- | --- | --- |
| *(none)*, or `menu` | The numbered menu | Only what you confirm: packages, roles, settings, switches |
| `status` | Who has each GPU, and what to do if something is wrong | No |
| `discover` | Hardware, drivers, related devices and GPU users | No |
| `roles` | Show the GPU roles | No |
| `roles confirm` | Save the roles after you type "yes" | Saves `roles.json` |
| `roles forget` | Delete the saved roles | Deletes `roles.json` |
| `check` | Matching implementations and everything that blocks switching | No |
| `setup` | Check packages, boot options, settings and whether they are active | No |
| `setup show` | Print the files an installation would write | No |
| `setup install`, `setup remove` | Add or update, or delete, those files | Up to 11 files, 8 of them for [programs on an NVIDIA GPU](OFFLOAD.md#automatically), and libvirt is restarted if it has to notice its check. Asks first; see [INSTALL.md](INSTALL.md) |
| `switch-to-vm --check`, `switch-to-host --check` | Run every check for a real switch | No |
| `switch-to-vm`, `switch-to-host` | Switch. Asks for `yes` | The primary GPU's driver |
| `switch-to-vm --json --authorize …`, `switch-to-host --json --authorize …` | Switch without questions, for programs; see [INTEGRATION.md](INTEGRATION.md) | The primary GPU's driver |
| `run -- program [arguments]` | Start one program on the primary GPU while Linux has it; see [OFFLOAD.md](OFFLOAD.md) | No |
| `sleep` | Show whether sleep is blocked, and why | No |
| `sleep block` | Put a missing sleep block back | One file in `/run` |
| `sleep allow` | Remove a leftover block. Refused unless the GPU is verifiably with Linux | One file in `/run` |
| `logs` | The log of the last switch; `--list` for all | No |
| `capture -o file.json` | Save a redacted hardware snapshot | Writes that file |

`status`, `discover` and `check` accept `--json`. The switch commands accept it too: they then never ask, and print one JSON object for every outcome. A real switch in that mode needs `--authorize`; see [INTEGRATION.md](INTEGRATION.md). Run `status` and the switch checks with `sudo`, because only root can see every program that uses a GPU.

The hidden commands `diagnostics` and `reset` date from the first project phases and are only for the reference laptop. In the package, `reset` cannot reset anything.

## Menu

```bash
dynamicgpu       # the installed package, or DynamicGPU in the application menu
./dynamicgpu     # from the project folder
```

It asks to continue with `sudo`, because the GPU roles, the settings and switching need root. Answer `n` to only look. `sudo dynamicgpu` works too.

What the launcher in the project folder does:

| Situation | What happens |
| --- | --- |
| A build in `target/release` that is up to date | Starts it |
| A build that is older than the code | Rebuilds it, then starts it |
| No build, but the build tools are there | Builds it from source |
| No build and no build tools | Uses the installed package if there is one; a package needs no build tools. Otherwise it offers to install `rust` and `gcc` |
| `rustup` without a toolchain | Asks you to run `rustup default stable`. It does not offer `rust`, which conflicts with `rustup` |
| Started with `sudo` | Never builds. Run it once without `sudo` first |

During development, use `cargo run -- menu` instead.

**First launch.** An overview comes first, then four numbered steps; see [INSTALL.md](INSTALL.md#first-launch). Later launches skip all of it.

**Requirements.** Before the menu opens, the program checks everything it needs. It does this on every launch, but only shows something if a requirement is missing. If something DynamicGPU may install is missing, it shows the setup screen:

```text
DynamicGPU - Initial Setup

Some required dependencies are missing.

Missing:
  [x] wpctl (package wireplumber): checks that sound survives a switch

Would you like DynamicGPU to install them?

1. Install missing dependencies
2. Show installation commands
3. Exit
```

Choice 1 lists the packages and why each is needed. It asks you to type `yes`, then runs `sudo pacman -S --needed ...` without `--noconfirm`, so pacman shows its own summary as well. Afterwards, it checks each requirement again instead of trusting pacman. If something is still missing, it shows the command to run by hand, and the likely cause if pacman's messages name one ([when pacman fails](INSTALL.md#when-pacman-fails)). Optional packages are listed but never installed from here.

Installing is not offered while pacman has no package lists or another pacman is running. If the lists are more than a week old, it says so first. It never updates the system: that stays your decision (`sudo pacman -Syu`).

GPU drivers, systemd, the desktop, kernel options and the IOMMU are not installed or changed. If one of them is missing, the program explains it and opens the menu, but switching will be refused until it is fixed. The [requirements](INSTALL.md#requirements) list everything.

**GPU roles.** Next, if the GPU roles are not confirmed (or the saved ones no longer match the hardware), it shows the detected GPUs and the suggested roles: the host GPU stays with Linux and keeps the desktop; the primary GPU moves to the VM when you switch. Type `yes` to save them, and the menu opens. Nothing else is accepted as a yes. Confirming only writes `/var/lib/dynamicgpu/roles.json`; no GPU is switched, unbound or reset.

| Situation | What happens |
| --- | --- |
| One integrated and one discrete GPU, or two discrete GPUs and only one drives a screen | Roles are suggested; you confirm them |
| Two discrete GPUs that both, or neither, drive a screen, or a GPU of unclear type | Nothing is suggested. You type the number of the GPU that moves, then confirm |
| Anything but two GPUs, or two integrated GPUs | Explained; the program exits |
| You declined `sudo` | The roles are shown, then it asks you to start it again. Nothing is saved |
| You answer anything but `yes` | Nothing is saved. It explains why the roles are needed and exits; it asks again next time |
| A switch is running, or the GPU is with the VM | Roles are not changed. It exits |

If the suggestion is wrong, `sudo dynamicgpu roles confirm --host <address> --primary <address>` sets the roles by PCI address. It uses the same checks and also asks for `yes`.

**System settings.** After the GPU roles are confirmed, it offers to write [DynamicGPU's files](INSTALL.md#the-files), or to update its own after an upgrade. If libvirt was already running, it offers to restart it once. The desktop settings work after one logout; if only that is left, it explains it and ends instead of opening the menu. For AMD and Intel cards nothing is offered, because they are not supported yet. Any answer but `yes` changes nothing and opens the menu; choice 3 offers it again.

The menu shows the primary GPU, its PCI address, its driver, who owns it, its state, the other parts of the card that move with it (such as GPU audio), whether sleep is blocked, and whether the computer is ready. It reads everything again after each choice.

| Choice | What it does |
| --- | --- |
| 1. Check this computer | Lists everything that was checked, runs every check of a real switch, and ends with one [verdict](INSTALL.md#first-launch). Changes nothing |
| 2. Move the GPU to the VM side | The same as `switch-to-vm`: unbinds the GPU from Linux, then binds it to VFIO |
| 3. Set up or repair DynamicGPU's settings | Writes or updates DynamicGPU's own files, asks first, and checks the result |
| 4. Return the GPU to Linux | The same as `switch-to-host`: unbinds the GPU from VFIO, then binds it to its driver |
| 5. Refresh | Reads the state again |
| 6. Exit | |

For 2 and 4, the menu shows the target GPU and its other parts. It refuses requests that do not fit the current state. It then runs every check of the real switch, and asks you to type `yes`. For an AMD or Intel card it warns that this is not supported yet and asks for `trial` instead. Afterwards it reads the hardware again and says whether the GPU really reached the new state. It never tries to repair anything by itself.

| State shown | Meaning |
| --- | --- |
| Bound to NVIDIA, AMD or Intel driver | With Linux |
| Bound to VFIO | Ready for a VM. "in use by a VM" means a VM has it open |
| Unbound from all drivers | Something went wrong. Restart the computer |
| Unknown or inconsistent | The parts of the card disagree, or the GPU has a driver DynamicGPU does not use. Restart the computer |

## Who has the GPU open

The menu and `status` say for each process what it means for a switch:

| Shown as | Typical processes | What happens |
| --- | --- | --- |
| the desktop | `kwin_wayland`, `Xwayland`; also `systemd` and `systemd-logind`, which hold KWin's devices for it | Blocks switching. Run `sudo dynamicgpu setup install` once, then log out and back in |
| a driver service | `nvidia-powerd`, `nvidia-persistenced` | Stopped just before the switch, started again when the GPU is back |
| watches the GPU's audio | `wireplumber` | Asked to let go during the switch; takes the audio back by itself |
| close it | Any other program, such as a browser | Blocks switching. Close it. DynamicGPU never does |

KWin opens every GPU when the session starts, also one without a screen. That is normal KDE behaviour and not a sign that the GPU draws the desktop. Browsers do the same until the desktop settings are active.

## Owners

| `status` says | Meaning |
| --- | --- |
| Linux | The normal driver has the GPU |
| VFIO, ready for a VM | Moved, but unused |
| a VM, through VFIO | A VM is using it. Shut the VM down before switching back |
| split between Linux and VFIO | Something went wrong. Restart the computer |
| nobody | No usable driver. Restart the computer |

**A driver service did not start again.** The GPU is back with Linux all the same. systemd refuses to start a service that was started too often, which has happened once with `nvidia-powerd`. DynamicGPU then says so, and does not try again at later switches. Start it yourself: `sudo systemctl reset-failed nvidia-powerd`, then `sudo systemctl start nvidia-powerd`.

## Why a switch was refused

A refusal means that nothing was changed.

| Message | What to do |
| --- | --- |
| The GPU is in use by ... | Close that program. If the message names the desktop, see [above](#who-has-the-gpu-open) |
| `nvidia-powerd.service` did not stop | See `systemctl status nvidia-powerd` |
| Programs started with dynamicgpu run are still running | Close them; `sudo dynamicgpu status` lists them |
| Some processes could not be inspected | Use `sudo` |
| libvirt was started before DynamicGPU's check was added | Choose 3 in the menu; it offers to restart libvirt. `libvirtd` looks for hooks only when it starts |
| This session started without them | Log out and back in once |
| WirePlumber is not running | As yourself, not with `sudo`: `systemctl --user enable --now wireplumber` |
| ... was changed after DynamicGPU wrote it | It is yours now. Move it away to get DynamicGPU's version from choice 3 |
| Moving AMD, or Intel, GPUs is not supported yet | See [testing](INSTALL.md#testing-cards-that-are-not-supported-yet) |
| pacman: the GPU is not with Linux | Return the GPU, then remove the package |
| The GPU roles have not been confirmed | Open DynamicGPU again; it asks for them |
| The saved GPU is missing or has moved | A card changed slots. Confirm the roles again |
| KWin ... not the host GPU, or no fixed GPU | Follow [INSTALL.md](INSTALL.md#first-launch) |
| The primary GPU is driving a screen | Connect the screen to the host GPU |
| Sound is playing through the primary GPU | Choose another sound output |
| IOMMU group also contains ... | The mainboard does not isolate this slot. Try another slot |
| Unplug ... from the graphics card's USB-C port | Unplug it |
| A virtual machine is running | Shut it down |
| The computer is going to sleep | Try again when it is awake |
| The computer could still sleep | Another file in `/etc/systemd/sleep.conf.d` allows it. Rename or remove that file |
| `... has not been moved to the VM side` when starting a VM | Switch to the VM side first |
| Another DynamicGPU command is already running | Wait for it to finish |
| The GPU stopped responding after the VM | Linux keeps working. Shut down fully to recover the GPU |

## Sleep protection

Suspend and hibernation are blocked while the primary GPU is away from Linux. `status` and `sleep` show this:

| Shown | Meaning |
| --- | --- |
| allowed | The GPU is with Linux, where sleeping is safe. This is correct before a switch; the block is added by the switch itself |
| blocked, because ... | Intended. The block goes away after `switch-to-host` or a restart |
| blocked, but no longer needed | Left over from an interruption. Run `sudo dynamicgpu sleep allow` |
| **NOT BLOCKED**, although ... | Do not let the computer sleep. Run `sudo dynamicgpu sleep block` |

**How it works.** Before the first change, DynamicGPU writes `/run/systemd/sleep.conf.d/zz-dynamicgpu.conf`, which switches off every kind of sleep. It then asks systemd-logind to confirm this, and checks that no sleep has already begun. If any of that fails, the switch is refused. The file is removed only after the GPU's return has been verified from scratch.

The file does not depend on a running program, so it stays if DynamicGPU crashes. Everything in `/run` is cleared by a restart, so the computer can never lose sleep permanently.

| Event | Sleep |
| --- | --- |
| Switch refused, rolled back or returned successfully | Allowed again, once the GPU is verified on Linux |
| DynamicGPU crashed or was killed during a switch | Blocked until a restart |
| Rollback failed, or a driver is stuck | Blocked until a restart |
| Shutdown or restart | Possible at any time, except while a switch is running |

**While sleep is blocked:**

- **Closing the lid does not suspend the laptop.** Do not put it in a bag.
- It cannot save itself by hibernating when the battery runs out. Keep it plugged in.
- `systemctl soft-reboot` is not enough to clear a problem, because the kernel keeps running. Use a full restart.

**What it cannot stop:** programs run as root that bypass systemd, such as `rtcwake` or a direct write to `/sys/power/state`. The older scripts in `reports/r0/` do not block sleep either. After using them, run `sudo dynamicgpu sleep block`; it needs confirmed roles. After they return the GPU, run `sudo dynamicgpu sleep allow`.

## When something went wrong

Start with `sudo dynamicgpu status`, then `dynamicgpu logs`.

| Result | Meaning | What to do |
| --- | --- | --- |
| The GPU is back on Linux | The switch failed and was undone | Read the reason, then try again |
| Needs attention | It could not be undone completely | Read the log, then restart |
| A driver is stuck | The kernel will not finish | Save your work and restart. Do not retry, and do not stop the stuck process |
| Interrupted | DynamicGPU or the computer stopped part-way | Restart |

After a restart the GPU begins with Linux again, and the old record no longer counts. If the GPU is still missing, shut down fully, wait a few seconds and start again.

If the desktop does not start after `setup install`, log in on a text console (Ctrl+Alt+F3), run `sudo dynamicgpu setup remove` and restart.

## Safety

- A device is written to only after you typed `yes`, or a program gave its [authorization](INTEGRATION.md#authorization). Everything else, including `--check`, only reads.
- Only the confirmed primary GPU and parts of its card can be changed.
- One switch runs at a time, and the computer is kept from sleeping or shutting down meanwhile.
- DynamicGPU never stops programs, unloads GPU drivers or starts and stops VMs. The only services it stops, and starts again, are `nvidia-powerd` and `nvidia-persistenced`.
- Every result is checked again from scratch.
- libvirt refuses to start a VM whose GPU has not been moved, once the [libvirt file](INSTALL.md#virtual-machine-configuration) is installed.
- After updating the kernel or GPU driver, restart before switching. Otherwise the returning GPU may meet a driver that no longer matches.
- The computer cannot suspend or hibernate while the GPU is away from Linux. See [sleep protection](#sleep-protection).
