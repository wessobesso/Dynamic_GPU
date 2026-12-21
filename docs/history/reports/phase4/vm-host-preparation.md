# DynamicGPU VM Phase 2: host prerequisites and storage preparation

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:53 EST  
**Mode:** host package, service, and storage preparation  
**VM created:** no  
**VM started:** no  
**Virtual disk created:** no  
**Disk partitioned or formatted:** no  
**Windows NVMe touched:** no  
**PCI bindings changed:** no  
**Reboot:** no  

This phase installs the Arch hypervisor stack, enables modular libvirt sockets, prepares the VM storage directory on the Arch NVMe, and verifies the Windows ISO. It stops before guest disk or VM creation.

## Verdict

**GO for host prerequisites and storage preparation.**

QEMU/KVM, libvirt, OVMF, and `swtpm` are installed. Modular libvirt sockets are enabled. The default NAT network is active. `/home/@HOST_USER@/VMs/dynamicgpu-win11` exists on the Arch root filesystem. The Windows ISO checksum matches the published English x64 26H2 hash, and the original file is unchanged.

**NO-GO to create or start a VM.** This phase did not create a virtual disk, a domain definition, or a guest.

## Confirmed storage boundary

| Role | Identity | Current name | Action taken |
| --- | --- | --- | --- |
| VM storage | Arch NVMe serial `@LINUX_NVME_SERIAL@` | `/dev/nvme1n1` | Directory created on `/` only |
| Off-limits | Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | `/dev/nvme0n1` | Identity read from sysfs only |

Disk names can swap. Identity was taken from model, serial, WWID, and by-id path, not from `nvme0`/`nvme1` order.

| Disk | Model | Serial | WWID | by-id | PCI |
| --- | --- | --- | --- | --- | --- |
| Arch | `WDC PC SN730 SDBQNTY-256G-1001` | `@LINUX_NVME_SERIAL@` | `@LINUX_NVME_WWID@` | `/dev/disk/by-id/nvme-WDC_PC_SN730_SDBQNTY-256G-1001_@LINUX_NVME_SERIAL@` | `0000:83:00.0` |
| Windows | `WD PC SN7100S SDFPMSL-1T00-1101` | `@WINDOWS_NVME_SERIAL@` | `@WINDOWS_NVME_WWID@` | `/dev/disk/by-id/nvme-WD_PC_SN7100S_SDFPMSL-1T00-1101_@WINDOWS_NVME_SERIAL@` | `0000:01:00.0` |

Windows partitions remained unmounted:

| Partition | UUID | Mounted |
| --- | --- | --- |
| `nvme0n1p1` | `@WINDOWS_ESP_UUID@` | no |
| `nvme0n1p2` | `@WINDOWS_MSR_UUID@` | no |
| `nvme0n1p3` | `@WINDOWS_OS_UUID@` | no |
| `nvme0n1p4` | `@WINDOWS_RECOVERY_UUID@` | no |

No partition table, filesystem, or file on serial `@WINDOWS_NVME_SERIAL@` was opened for write.

## Live host state during this phase

| Item | Observed |
| --- | --- |
| Kernel | `7.3.4-arch1-2` |
| Command line | `BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm` |
| Intel `0000:00:02.0` | `i915` |
| NVIDIA GPU `0000:02:00.0` | `vfio-pci` |
| HDMI audio `0000:02:00.1` | `vfio-pci` |
| CPU virtualization | VT-x / `vmx` |
| `/dev/kvm` | present, `0666`, group `kvm` |
| QEMU guest process | none |
| Domain XML | none |

PCI bindings were inspected only. They were not changed.

## 1. Installed packages

Requested packages were installed with `pacman -S --needed --noconfirm`. The transaction completed successfully. Some configured mirrors returned HTTP 404 during download; pacman continued against remaining mirrors and finished the install.

| Package | Version | Purpose |
| --- | --- | --- |
| `qemu-desktop` | `11.1.3-1` | QEMU desktop metapackage |
| `qemu-base` | `11.1.3-1` | QEMU base |
| `qemu-system-x86` | `11.1.3-1` | x86_64 system emulator |
| `qemu-img` | `11.1.3-1` | later disk-image tool; unused this phase |
| `libvirt` | `1:12.9.0-1` | hypervisor management |
| `edk2-ovmf` | `202608-1` | guest UEFI firmware |
| `swtpm` | `0.10.2-2` | TPM 2.0 emulator |
| `libtpms` | `0.10.2-2` | TPM backend for `swtpm` |
| `dnsmasq` | `2.93-1` | libvirt default NAT DHCP/DNS |
| `dmidecode` | `3.7-1` | already present before this phase |
| `seabios` | `1.17.0-2` | BIOS firmware pulled by QEMU |
| `virtiofsd` | `1.14.0-1` | host virtiofs daemon pulled by QEMU |

Runtime versions:

| Tool | Version |
| --- | --- |
| `qemu-system-x86_64` | QEMU emulator version 11.1.3 |
| `virsh` | libvirt 12.9.0, hypervisor QEMU 11.1.3 |
| `swtpm` | TPM emulator version 0.10.2 |

Firmware files now present:

| Path | Role |
| --- | --- |
| `/usr/share/edk2/x64/OVMF_CODE.4m.fd` | read-only UEFI code |
| `/usr/share/edk2/x64/OVMF_VARS.4m.fd` | NVRAM template |
| `/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` | present; later guest Secure Boot choice is not made here |
| `/usr/share/qemu/firmware/60-edk2-ovmf-x86_64-4m.json` | QEMU firmware descriptor for the 4M split files |

Package install created system groups and users `libvirt`, `libvirt-qemu`, `qemu`, and `dnsmasq`.

### Initramfs side effect

The pacman `linux` hook rebuilt both mkinitcpio presets after the hypervisor packages were installed:

| Image | SHA-256 after rebuild | Inspection |
| --- | --- | --- |
| `/boot/initramfs-linux.img` | `c23ced9aa401312314b0684a0f9d960674b00de0996fde5404dfea9b12443525` | no VFIO IDs, no DynamicGPU units |
| `/boot/initramfs-linux-vfio.img` | `aca540b7c170b6ead71c7fb4c67255890012feeb91be5ccacf4caff902dd44da` | VFIO IDs `10de:2d59,10de:22eb`, VFIO units, `i915` present, NVIDIA host modules absent |
| `/boot/initramfs-linux-vfio-keep.img` | `66a0baf4945ae0bc475b8707fdd3fd373ddb42b9f345a32bdb99f1bb799df982` | unchanged recovery copy |
| `/boot/initramfs-linux-pre-vfio.img` | `59889532e47f81d4d8a04870536ebbb54e4690ff5def99af316933df800e9142` | unchanged pre-VFIO fallback |
| `/boot/vmlinuz-linux` | `be373165e6d54bfee8e95b6ba6ffd7e5726544fbb571893773d45c806ba18ef9` | unchanged kernel |

The live VFIO boot still uses the image loaded at 19:39. No reboot was performed. The rebuilt images were inspected only.

## 2. Host virtualization services

Arch libvirt 12 uses the modular daemon set. The monolithic `libvirtd` units were left disabled. `virtqemud.socket` conflicts with `libvirtd.socket`, so only the modular path is enabled.

Enabled and started sockets:

| Unit | Enabled | Active | Role |
| --- | --- | --- | --- |
| `virtqemud.socket` | yes | yes | QEMU driver |
| `virtnetworkd.socket` | yes | yes | virtual networks |
| `virtstoraged.socket` | yes | yes | storage driver |
| `virtnodedevd.socket` | yes | yes | host device enumeration |
| `virtinterfaced.socket` | yes | yes | host interface driver |
| `virtnwfilterd.socket` | yes | yes | network filters |
| `virtsecretd.socket` | yes | yes | secrets |
| `virtproxyd.socket` | yes | yes | `qemu:///system` compatibility socket |
| `virtlogd.socket` | yes | yes | guest logging |
| `virtlockd.socket` | yes | yes | disk locking |
| `libvirtd.service` | no | inactive | monolithic daemon, unused |
| `libvirtd.socket` | no | inactive | monolithic socket, unused |
| `dnsmasq.service` | no | inactive | system dnsmasq left unused |

Socket activation started the matching daemons on the first `virsh` query. `virtqemud`, `virtnetworkd`, and `virtstoraged` were running with the default idle timeout. No `qemu-system-*` process was started.

User access:

| Item | State |
| --- | --- |
| `@HOST_USER@` added to `libvirt` | yes, `libvirt:x:961:@HOST_USER@` |
| `@HOST_USER@` added to `kvm` | yes, `kvm:x:990:libvirt-qemu,qemu,@HOST_USER@` |
| current session groups | still `@HOST_USER@,wheel` until logout/login |
| current session `virsh -c qemu:///system` | succeeded through existing `wheel` polkit |

`/etc/libvirt/qemu.conf` was left at package defaults: QEMU still runs as root unless a later phase changes that. `/dev/vfio/12` remains `0600` root. Guest VFIO ACLs were not changed in this phase.

### Default NAT network

The libvirt `default` network was started and marked for autostart. That is host networking only. No guest is attached.

| Item | Observed |
| --- | --- |
| Name | `default` |
| State | active |
| Autostart | yes |
| Forward | NAT |
| Bridge | `virbr0` |
| Host address | `192.168.122.1/24` |
| DHCP | `192.168.122.2`–`192.168.122.254` |
| `virbr0` operstate | `DOWN` with no guest tap |
| DHCP helper | libvirt-managed `dnsmasq` for `/var/lib/libvirt/dnsmasq/default.conf` |

Defined domains: none. Defined storage pools: none. `/var/lib/libvirt/images` is empty.

## 3. VirtIO Windows driver source

Windows 11 does not ship inbox VirtIO storage or network drivers. The appropriate source for this host is the Fedora/virtio-win stable signed driver ISO, which ArchWiki names for Windows guests.

| Item | Decision |
| --- | --- |
| Source | Fedora virtio-win stable ISO |
| URL | `https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/virtio-win.iso` |
| Channel | stable, not latest or upstream |
| Arch official package | none; `pacman -Ss virtio-win` returned no match |
| Alternative packaging | AUR `virtio-win`, not used |
| Windows 11 storage driver path | `viostor\w11\amd64\` |
| Post-install guest tools | `virtio-win-guest-tools.exe` on the same ISO |
| Local copy this phase | not downloaded |

The ISO was not downloaded because this phase only needed to determine the source. A later install phase should fetch the stable ISO, verify its published checksum, and attach it as a second CD during Windows Setup.

## 4–5. VM storage directory

Created:

- `/home/@HOST_USER@/VMs`
- `/home/@HOST_USER@/VMs/dynamicgpu-win11`

| Check | Result |
| --- | --- |
| Path | `/home/@HOST_USER@/VMs/dynamicgpu-win11` |
| Owner | `@HOST_USER@:@HOST_USER@` |
| Mode | `0755` |
| Contents | empty |
| Filesystem | ext4 |
| Mount | `/` |
| Backing partition | `/dev/nvme1n1p2` |
| Root UUID | `@ROOT_UUID@` |
| Disk serial | `@LINUX_NVME_SERIAL@` |
| Disk model | `WDC PC SN730 SDBQNTY-256G-1001` |
| Capacity | 233G total, 37G used, 185G available, 17% used |
| Available bytes | `197644615680` |

`/home` is on the Arch root filesystem. The directory is not on the Windows NVMe.

No qcow2, raw, or img guest disk was created in `/home/@HOST_USER@/VMs` or `/var/lib/libvirt/images`.

## 6. Windows ISO checksum

Original ISO retained in place:

| Item | Value |
| --- | --- |
| Path | `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso` |
| Size | `9047330816` bytes |
| Owner | `@HOST_USER@:@HOST_USER@` |
| Mode | `0644` |
| mtime | `2026-11-19 00:19:22.569927241 -0500` |
| SHA-256 | `bd4307df32bc8af33b39ccecb1174aeb345386630f89a2b86c7a4e36b55ea650` |
| Published English 64-bit hash | `BD4307DF32BC8AF33B39CCECB1174AEB345386630F89A2B86C7A4E36B55EA650` |
| Match | yes |

The published value is the Microsoft Windows 11 x64 English hash for build 26300.9457. The file was hashed only. It was not copied, renamed, or rewritten. A same-size duplicate `Windows11_Client_x64_en-us_26300_9457(1).iso` remains in Downloads and was left unused.

## Storage layout

```
Arch NVMe  serial @LINUX_NVME_SERIAL@  (currently /dev/nvme1n1)
├─ nvme1n1p1  vfat  UUID @ESP_UUID@                                 /boot
└─ nvme1n1p2  ext4  UUID @ROOT_UUID@       /
   ├─ /home/@HOST_USER@/VMs/dynamicgpu-win11     empty VM directory
   └─ /home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso

Windows NVMe  serial @WINDOWS_NVME_SERIAL@  (currently /dev/nvme0n1)  OFF-LIMITS
├─ nvme0n1p1  EFI   UUID @WINDOWS_ESP_UUID@                                 unmounted
├─ nvme0n1p2  MSR   UUID @WINDOWS_MSR_UUID@      unmounted
├─ nvme0n1p3  NTFS  UUID @WINDOWS_OS_UUID@                          unmounted
└─ nvme0n1p4  NTFS  UUID @WINDOWS_RECOVERY_UUID@                          unmounted
```

`/boot` has 443M free. That is host firmware space, not VM disk space.

## What this phase did not do

- Did not create a virtual disk.
- Did not define or start a VM.
- Did not download the virtio-win ISO.
- Did not copy OVMF VARS or create a guest TPM state directory.
- Did not change PCI driver bindings.
- Did not change VFIO device-node permissions.
- Did not partition, format, mount, or write the Windows NVMe.
- Did not reboot.

## Remaining work for a later phase

1. Create the guest disk under `/home/@HOST_USER@/VMs/dynamicgpu-win11`.
2. Download and verify the stable virtio-win ISO.
3. Prepare guest OVMF VARS and `swtpm` state.
4. Define the Windows 11 domain, including both NVIDIA functions only after the existing VFIO ownership checks.
5. Re-login so the current session picks up `libvirt` and `kvm` group membership.
6. Decide guest Secure Boot firmware separately; Arch documents that `OVMF_CODE.secboot.4m.fd` is not a complete enrolled Secure Boot set.

## GO / NO-GO

**GO** for host hypervisor prerequisites and Arch-side VM directory preparation.

**NO-GO** to create the virtual disk, define a guest, or start a VM. Those remain later phases.
