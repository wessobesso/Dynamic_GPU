# DynamicGPU

DynamicGPU moves a graphics card between Linux and a virtual machine, **without a restart or logout**. It is for computers with two GPUs running Arch Linux: one GPU keeps the desktop running while the other one moves.

## Status

| | State |
| --- | --- |
| Software | Feature-complete for Intel, AMD and NVIDIA |
| Simulated tests | Pass |
| Physically verified | **One laptop, with the older scripts only** |

The program in this repository has never moved a real GPU. Normal builds can check a computer but cannot switch. On the [reference laptop](docs/VERIFICATION.md) (Intel + NVIDIA RTX 5060), switching, GPU use in Windows and performance were verified with the scripts in `reports/r0/`. Those scripts work only on that laptop.

| Primary GPU | Implemented | Simulated | Physically verified |
| --- | --- | --- | --- |
| [NVIDIA](docs/NVIDIA_SWITCHING.md) | Yes | Yes | Scripts only, one GPU |
| [AMD](docs/AMD_SWITCHING.md) | Yes | Yes | No |
| [Intel Arc](docs/INTEL_SWITCHING.md) | Yes | Yes | No |

The computer and the host GPU can be from any of these vendors, in any mix except two NVIDIA GPUs.

## Start DynamicGPU

### Running from the project folder

Open a terminal in the `DynamicGPU` folder.

**First launch:**

```bash
./dynamicgpu
```

This builds DynamicGPU if it hasn't been built yet. Building as your normal user is intentional: DynamicGPU never compiles code with root privileges.

Once the build finishes, launch it with root permissions:

```bash
sudo ./dynamicgpu
```

**Future launches:**

```bash
sudo ./dynamicgpu
```

You no longer need to run the build command separately unless the executable needs rebuilding.

If the executable needs rebuilding, run `./dynamicgpu` without sudo first, then launch again using `sudo ./dynamicgpu`.

### Running an installed package

If you installed DynamicGPU through the Arch package manager, run:

```bash
sudo dynamicgpu menu
```

No Rust or GCC toolchain is needed when using the installed package.

### First-launch setup

On first launch, DynamicGPU detects your GPUs and suggests which one should remain with Linux and which one should be assigned to the VM.

Review the suggestions and explicitly confirm that they are correct. No GPU is switched during this confirmation.

Once confirmed, the main menu opens.

For requirements and troubleshooting, see [Installation](docs/INSTALL.md) and [Menu usage](docs/USAGE.md).

## Limits

- Exactly two GPUs, Arch-based systems, and KDE Plasma on Wayland.
- Screens must be connected to the host GPU.
- Some GPUs do not recover after a VM. Known cases are [refused or come with a warning](docs/COMPATIBILITY.md#4-gpu-vendors).
- Unclear or unsupported hardware is refused, not guessed.
- An update of the kernel, GPU driver or firmware requires the hardware to be verified again.

## Documentation

| Document | Content |
| --- | --- |
| [INSTALL](docs/INSTALL.md) | Requirements, setup, removal, hardware test build |
| [USAGE](docs/USAGE.md) | Commands, refusals, troubleshooting, safety |
| [OFFLOAD](docs/OFFLOAD.md) | Starting one program on the primary GPU: `dynamicgpu run` |
| [INTEGRATION](docs/INTEGRATION.md) | Switching from another application: `--json --authorize`, response, exit codes |
| [ARCHITECTURE](docs/ARCHITECTURE.md) | Design, safety rules and roadmap |
| [COMPATIBILITY](docs/COMPATIBILITY.md) | Hardware combinations and physical tests |
| [VERIFICATION](docs/VERIFICATION.md) | What has been proven on real hardware |

Older phase documents and research reports are kept in [docs/history](docs/history/README.md). `nvpcf-proxy/` holds separate, optional fixes for NVIDIA laptops in a Windows guest.

## Development

```bash
cargo test --workspace
```

The tests use simulated computers and never change a device. They do not read the package database or the list of running programs. The command-line tests run only commands that stop before reading the hardware.

```text
crates/dynamicgpu-core/   discovery, selection, switching, setup
crates/dynamicgpu-cli/    the dynamicgpu command and its tests
dynamicgpu                the menu launcher
host/desktop/, host/libvirt/   the files that setup installs
host/r0/                  setup of the reference laptop
host/boot-isolation/      optional boot-time isolation (reference laptop)
nvpcf-proxy/, artifacts/  optional guest fixes for NVIDIA laptops
packaging/arch/           package recipe
reports/r0/               the verified scripts (reference laptop only)
docs/                     current documentation; docs/history/ is the archive
```

## License

MIT. See the `LICENSE` file; the package installs it to `/usr/share/licenses/dynamicgpu/`.
