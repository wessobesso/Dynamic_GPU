# Programs on the primary GPU

While Linux has the primary GPU, one program at a time can be started on it:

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

The desktop file from `dynamicgpu setup` (on the reference laptop, `~/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh` from `host/r0/`) keeps KWin on the host GPU, so that the primary GPU can leave Linux at any time. Every program started from the desktop inherits two of its settings:

- `VK_DRIVER_FILES` lists only the host GPU's Vulkan driver.
- `__EGL_VENDOR_LIBRARY_FILENAMES` lists only Mesa's EGL library.

So programs render on the host GPU, even after the primary GPU has returned to Linux. `nvidia-smi` still sees the GPU, because it talks to the kernel driver directly and never reads these settings.

`dynamicgpu run` lifts these limits for one program only. Ordinary programs, KWin and the rest of the desktop stay on the host GPU.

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
- **Desktop entries and Steam** are not changed. Use the command in a launcher or a Steam launch option: `dynamicgpu run -- %command%`.
- **A terminal started with `dynamicgpu run`** counts as a started program, and so does everything run from it, `sudo` included. Close that terminal before switching, and run the switch from another one.
- **Monitoring tools** such as Mission Center, FurMark and GravityMark open `/dev/nvidia*` for sensor readings, even when they render on the host GPU. A switch to the VM is refused while they run, by the device-file check, not by tracking.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| The program still reports Intel or Mesa | It was not started with `dynamicgpu run`, or it handed its work to a copy that was already running. Run `dynamicgpu run -- sh -c 'env \| grep -E "VK_\|EGL\|NV_\|GLX\|DYNAMICGPU"'`: `VK_DRIVER_FILES` and `__EGL_VENDOR_LIBRARY_FILENAMES` must be missing |
| `cannot start programs on an AMD/Intel primary GPU` | Not supported yet |
| `The primary GPU is not completely with Linux` | Run `dynamicgpu status` and follow its advice |
| `A switch is running right now` | Wait, then try again |
| A switch says programs are still running | Close them. `sudo dynamicgpu status` lists them |
| How to confirm the GPU is really used | `nvidia-smi pmon -c 1` shows the program with a `G` or `C+G` type and a non-zero `sm` value while it renders |
