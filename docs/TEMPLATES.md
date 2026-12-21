# Configuration templates

These templates belong to the reference laptop. Other computers use `dynamicgpu setup`, which needs no manual editing; see [INSTALL.md](INSTALL.md).

DynamicGPU uses `@TOKEN@` placeholders for machine-specific values. Installation templates and report redactions are separate.

The installed copies under `/etc`, `/boot`, and libvirt are independent of these files. Filling a template in the repository does not change a live system.

## Installation placeholders

Replace every installation token before copying a template onto a host. Do not copy a template onto a live system until every installation token in that file is gone.

| Token | Meaning | Example form |
| --- | --- | --- |
| `@ROOT_UUID@` | Host root filesystem UUID | `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` |
| `@ESP_UUID@` | Host EFI system partition UUID | `XXXX-XXXX` |
| `@DYNAMICGPU_ROOT@` | Absolute path to this repository or install prefix | `/opt/DynamicGPU` |
| `@GPU_BDF@` | Discrete GPU PCI address | `0000:02:00.0` |
| `@AUDIO_BDF@` | Discrete GPU HDMI audio PCI address | `0000:02:00.1` |
| `@IGPU_BDF@` | Integrated GPU PCI address | `0000:00:02.0` |
| `@GPU_PCI_BUS@` | Host PCI bus of the discrete GPU, as a libvirt hex byte | `0x02` |
| `@GPU_PCI_SLOT@` | Host PCI slot of the discrete GPU, as a libvirt hex byte | `0x00` |
| `@GPU_PCI_ID@` | Discrete GPU vendor:device | `10de:2d59` |
| `@AUDIO_PCI_ID@` | Discrete GPU audio vendor:device | `10de:22eb` |
| `@IGPU_PCI_ID@` | Integrated GPU vendor:device | `8086:7d67` |
| `@WIN11_VM_UUID@` | libvirt domain UUID for the Windows guest | generate a new UUID |
| `@WIN11_VM_MAC@` | Guest NIC MAC address | generate a new `52:54:00:xx:xx:xx` |
| `@WINDOWS_ISO@` | Windows installation ISO filename | `Windows11_Client_x64_en-us_26300_9457.iso` |

### Files that must be filled before install

- `host/boot-isolation/40_custom`
- `host/boot-isolation/dynamicgpu-vfio.conf`
- `host/boot-isolation/initrd/dynamicgpu-vfio-ids`
- `host/boot-isolation/initrd/dynamicgpu-vfio-verify`
- `host/r0/udev/99-dynamicgpu-dri-intel.rules`
- `nvpcf-proxy/phase-d/systemd/nvpcf-proxy.service`
- `nvpcf-proxy/phase-d/dynamicgpu-win11.phase-d.proposed.xml`
- `nvpcf-proxy/phase-d/dynamicgpu-win11.inactive.baseline.xml`

R0 install and rollback scripts take the desktop account from `SUDO_USER`. Run them with `sudo` from that account.

Discover host values with:

```bash
findmnt -no UUID /
findmnt -no UUID /boot
lspci -nn
```

## Report-redaction placeholders

These tokens replace personal or machine-unique values in reports and historical notes. They are not install inputs. Leave them in published reports, or substitute the local value only in a private working copy.

Some installation tokens also appear in reports. Those remain listed above.

| Token | Meaning | Example form |
| --- | --- | --- |
| `@HOST_USER@` | Desktop account that owned the recorded session | `alice` |
| `@HOST_UID@` | Numeric UID of `@HOST_USER@` | `1000` |
| `@WINDOWS_ESP_UUID@` | Native Windows EFI partition UUID | `XXXX-XXXX` |
| `@WINDOWS_MSR_UUID@` | Native Windows MSR partition UUID | `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` |
| `@WINDOWS_OS_UUID@` | Native Windows OS partition UUID | `XXXXXXXXXXXXXXXX` |
| `@WINDOWS_RECOVERY_UUID@` | Native Windows recovery partition UUID | `XXXXXXXXXXXXXXXX` |
| `@LINUX_NVME_SERIAL@` | Host Linux NVMe serial | `XXXXXXXXXXXX` |
| `@WINDOWS_NVME_SERIAL@` | Native Windows NVMe serial | `XXXXXXXXXXXX` |
| `@LINUX_NVME_WWID@` | Host Linux NVMe WWID | `eui.xxxxxxxxxxxxxxxx` |
| `@WINDOWS_NVME_WWID@` | Native Windows NVMe WWID | `eui.xxxxxxxxxxxxxxxx` |
| `@BOOT_ID@` | Recorded kernel boot ID | `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` |
| `@GOPDIAG_VM_UUID@` | Diagnostic domain UUID | `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` |
| `@GOPDIAG_BYPASS_VM_UUID@` | Bypass diagnostic domain UUID | `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` |
| `@QCOW2_INODE@` | Recorded guest-disk inode | `12345678` |
| `@VARS_INODE@` | Recorded guest-NVRAM inode | `12345678` |
| `@WINDOWS_ISO_INODE@` | Recorded Windows ISO inode | `12345678` |
| `@QEMU_PID@` | Recorded diagnostic QEMU PID | `12345` |
| `@QEMU_VGA_VIDEO_ID@` | Recorded guest QEMU VGA VideoID | `XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX` |
| `@NVIDIA_VIDEO_ID@` | Recorded guest NVIDIA VideoID | `XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX` |
| `@DRIVER_PACKAGE_GUID@` | Recorded Windows driver-package temp GUID | `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` |
