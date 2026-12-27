# Programs on the primary GPU

## Automatically

With an NVIDIA primary GPU, programs can use it by themselves. This is part of DynamicGPU's settings, which are only written after you agree. After an upgrade from 0.1.0, switch it on with:

```bash
sudo dynamicgpu setup install
```

It counts from the next program on; no logout is needed. Open programs as usual, from the menu, the task bar, Dolphin or a terminal window. While Linux has the GPU they render on it; while the GPU is away they use the host GPU. The desktop itself always stays on the host GPU.

| File | Purpose |
| --- | --- |
| `~/.config/systemd/user/app-.service.d/50-dynamicgpu-apps.conf` | Plasma starts each program as a systemd unit named `app-<name>@<id>.service`. This file adds the settings below to all of them. KWin, Xwayland and Plasma have other unit names, so it cannot reach them |
| `/etc/dynamicgpu/primary.env`, `host.env` | The settings for each GPU |
| `/run/dynamicgpu/apps.env` | A link to the one that counts now |
| `/etc/udev/rules.d/99-dynamicgpu-apps.rules` | Changes that link when the primary GPU's render device appears or disappears: at boot, after a VM, or if something else moves the GPU |
| `/etc/dynamicgpu/autostart.env`, `/etc/dynamicgpu/app/*.env` | What always stays on the host GPU |

Settings are read when a program starts. **A program that is already open keeps its GPU until you close it.** A switch to the VM first points the link at the host GPU, so nothing new opens the primary GPU while it leaves.

### Before a switch

Linux cannot release a GPU that a program has open, so **close the programs that use it first**. More programs do now: browsers, games, and some with no visible 3D. A refused switch names them, and so does `sudo dynamicgpu status`. Konsole, Kate and Dolphin did not open the GPU when tested.

### Keeping a program on the host GPU

Use the name of its desktop file, without `.desktop`. For `firefox.desktop`:

```bash
sudo ln -s ../host.env /etc/dynamicgpu/app/firefox.env
```

This counts from the next start. Delete the link to undo it. These always stay there:

| Program | Why |
| --- | --- |
| Programs started at login | They have no window to close, so they would block a switch unnoticed |
| DynamicGPU and Veyron | They start the switch, and would block it themselves |
| Brave | In its Wayland mode it draws on the desktop's GPU anyway, but keeps the primary GPU open |

### Brave on the primary GPU

Optional. This changes only Brave, only for you. DynamicGPU does not write or remove these two files.

1. Create `~/.config/systemd/user/app-brave\x2dbrowser@.service.d/60-primary-gpu.conf`:

   ```ini
   [Service]
   EnvironmentFile=-/run/dynamicgpu/apps.env
   ```

2. Add the line `--ozone-platform=x11` to `~/.config/brave-flags.conf`. Text may look less sharp if your screen is scaled.
3. Run `systemctl --user daemon-reload`, close every Brave window, and open Brave from the menu.

Brave then has to be closed before every switch.

### Switching it off

Without touching the settings that a switch needs, create `~/.config/systemd/user/app-.service.d/60-host-gpu.conf`:

```ini
[Service]
EnvironmentFile=
```

Then run `systemctl --user daemon-reload`. Programs opened from now on use the host GPU; `dynamicgpu run` still works. Delete the file to switch it on again.

`sudo dynamicgpu setup remove`, and removing the package, delete these settings together with all others that DynamicGPU wrote. Files that you made or edited are kept.

### What it does not reach

- **Chromium and programs built on it, in their Wayland mode,** draw on the GPU of the desktop whatever these settings say, but still open the primary GPU. Either keep them on the host GPU or start them with `--ozone-platform=x11`, which does use the primary GPU. Brave opened from its menu entry is kept on the host GPU by default; Brave started by typing `brave` in a terminal, or from the entry of an installed web app, is not.
- **A terminal window opened before the GPU moved** passes on the old settings. Open a new window after a switch. In an old one, OpenGL programs that use GLX fail with `BadValue` while the GPU is away; Vulkan and EGL programs fall back to the host GPU.
- **Programs started through D-Bus** (`DBusActivatable=true` in the desktop file) are not `app-` units and stay on the host GPU.
- **Whatever an autostarted program starts,** such as games from a Steam that opens at login. Start Steam from the menu instead.

## One program by hand

`dynamicgpu run` does not need any of the above. It also refuses clearly when the GPU is away, and a switch waits for what it started. While Linux has the primary GPU:

```bash
dynamicgpu run -- PROGRAM [ARGUMENTS...]
```

For example:

```bash
dynamicgpu run -- vkcube
dynamicgpu run -- ./GravityMark.x64 -vk -benchmark 1
cd ~/FurMark_linux64 && dynamicgpu run -- ./furmark --demo furmark-gl
```

Run it as yourself, not with `sudo`. Everything after `--` is passed to the program unchanged, and so is the rest of its environment.

## Why this is needed

The desktop file from `dynamicgpu setup`, `~/.config/plasma-workspace/env/50-dynamicgpu-host-gpu.sh`, keeps KWin on the host GPU, so that the primary GPU can leave Linux at any time. Every program started from the desktop inherits two of its settings:

- `VK_DRIVER_FILES` lists only the host GPU's Vulkan driver.
- `__EGL_VENDOR_LIBRARY_FILENAMES` lists only Mesa's EGL library.

Without the automatic settings, programs therefore render on the host GPU, even after the primary GPU has returned to Linux. `nvidia-smi` still sees the GPU, because it talks to the kernel driver directly and never reads these settings.

`dynamicgpu run` lifts these limits for one program only. KWin and the rest of the desktop stay on the host GPU.

## What it does

1. Refuses if it runs as root.
2. Takes DynamicGPU's lock, shared. A switch cannot start until the program has started, and if a switch is running, `run` refuses.
3. Checks, without changing anything:
   - the GPU roles are confirmed;
   - the last switch put the GPU with Linux, or there was none during this boot;
   - every part of the primary GPU is on its Linux driver, not VFIO;
   - DynamicGPU knows how to start programs on this vendor's GPU, and the GPU uses that driver;
   - Linux has made a render device for it.
4. Removes `VK_DRIVER_FILES`, `VK_ICD_FILENAMES` and `__EGL_VENDOR_LIBRARY_FILENAMES` from the program's environment. `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` stay, because only KWin reads them.
5. Adds the vendor's settings and the mark `DYNAMICGPU_OFFLOAD=<GPU address>`.
6. Becomes the program (`exec`). The lock is released at that moment.

Because DynamicGPU becomes the program, the exit status is the program's own, and signals such as Ctrl+C reach the program directly. If DynamicGPU itself fails, it uses the exit codes of `env`:

| Code | Meaning |
| --- | --- |
| 125 | DynamicGPU refused. The reason is printed |
| 126 | The program could not be run |
| 127 | The program was not found |

## Vendors

| Primary GPU | Settings | State |
| --- | --- | --- |
| NVIDIA, `nvidia` driver | `__NV_PRIME_RENDER_OFFLOAD=1`, `__GLX_VENDOR_LIBRARY_NAME=nvidia`, `__VK_LAYER_NV_optimus=NVIDIA_only`. Also removes `DISABLE_LAYER_NV_OPTIMUS_1` | Verified on the reference laptop with an Intel host GPU. See [VERIFICATION.md](VERIFICATION.md#programs-on-the-primary-gpu) |
| AMD | None | Refused: not built until it can be tested on real hardware |
| Intel | None | Refused, for the same reason |

The settings for each vendor are in `crates/dynamicgpu-core/src/offload/<vendor>.rs`. Everything else, including the checks, the lock and tracking, is shared.

## Tracking and switching

Every process that a started program creates inherits the mark `DYNAMICGPU_OFFLOAD=<GPU address>`, including its children and grandchildren. A switch to the VM reads the environment that each process was started with, `/proc/<pid>/environ`, and refuses while any process carries the mark for the primary GPU:

```text
Programs started with dynamicgpu run are still running: GravityMark.x64 (PID 4000), helper (PID 4001). Close them first.
```

- **Nothing is written down.** Once a program exits or crashes, it is no longer found. If a program crashes but its children keep running, they are still found, because they may still be rendering. A reused process number belongs to a new process with its own environment.
- **Unrelated programs are never counted.** Only `dynamicgpu run` sets the mark, and the whole entry has to match, including the GPU's address. Typing the PRIME settings by hand does not set the mark.
- **No gap between the check and the start.** `run` holds the shared lock from before its checks until the program has started. A switch holds the lock exclusively, and checks for marked programs while holding it.
- **Root is needed to see every process.** The switch runs as root. If any process cannot be inspected, the switch is refused, and the message names those processes. Without root, `dynamicgpu status` lists only your own programs.
- **Zombies and exited first threads.** Linux refuses to show the environment of a zombie, a process that has exited but has not been collected by its parent yet, with "no such process", even to root. The same happens when a process's first thread has exited while its other threads keep running. DynamicGPU then reads the environment through a thread that still runs. If no thread is left, the process has no memory and no open files and cannot use the GPU, so it is not counted. Any other error still counts as "could not be inspected".
- **The older check still applies.** Independently of the mark, every switch refuses while any process has the GPU's device files open. That check also catches programs that started on the GPU some other way.

`dynamicgpu status` lists marked programs under the primary GPU:

```text
Primary GPU: NVIDIA GeForce RTX 5060 Laptop GPU [10de:2d59]
  Owner:   Linux
  Started: vkcube (PID 12345), with dynamicgpu run
```

## When the VM side has the GPU

`run` refuses with exit code 125 and starts nothing:

```text
dynamicgpu run: The primary GPU is with the VM side. Return it first: sudo dynamicgpu switch-to-host
```

It also refuses while a switch is running, and after a switch that did not finish cleanly.

## Limits

- **A program that hands its work to one that is already running** stays on the host GPU. For example, starting a second Steam asks the running Steam to do the work. Close the program first, then start it with `dynamicgpu run`.
- **A program that overwrites its own environment** while running loses its mark. Some programs do this to change the name shown in process lists. The check for open device files still stops the switch while such a program uses the GPU.
- **Vulkan device order.** With driver 620.85.02, `NVIDIA_only` puts the NVIDIA GPU first but still lists the Intel GPU after it. A program that lets you pick a device by number should use device 0.
- **Desktop entries and Steam** are not changed. Without the automatic settings, use the command in a launcher or a Steam launch option: `dynamicgpu run -- %command%`.
- **A terminal started with `dynamicgpu run`** counts as a started program, and so does everything run from it, `sudo` included. Close that terminal before switching, and run the switch from another one.
- **Monitoring tools** such as Mission Center, FurMark and GravityMark open `/dev/nvidia*` for sensor readings, even when they render on the host GPU. A switch to the VM is refused while they run, by the device-file check, not by tracking.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| The program still reports Intel or Mesa | It was open before the settings or the GPU changed, it is one of the [exceptions](#what-it-does-not-reach), or it handed its work to a copy that was already running. Run `dynamicgpu run -- sh -c 'env \| grep -E "VK_\|EGL\|NV_\|GLX\|DYNAMICGPU"'`: `VK_DRIVER_FILES` and `__EGL_VENDOR_LIBRARY_FILENAMES` must be missing |
| `cannot start programs on an AMD/Intel primary GPU` | Not supported yet |
| `The primary GPU is not completely with Linux` | Run `dynamicgpu status` and follow its advice |
| `A switch is running right now` | Wait, then try again |
| A switch says programs are still running | Close them. `sudo dynamicgpu status` lists them |
| How to confirm the GPU is really used | `nvidia-smi pmon -c 1` shows the program with a `G` or `C+G` type and a non-zero `sm` value while it renders |
