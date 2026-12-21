# DynamicGPU VM Phase 4: Windows 11 VM definition

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:59 EST  
**Mode:** libvirt domain definition and inactive XML audit  
**VM defined:** yes, `dynamicgpu-win11`  
**VM started:** no  
**Autostart:** disabled  
**PCI bindings changed:** no  
**Host boot configuration modified:** no  
**Windows NVMe touched:** no  
**Reboot:** no  
**Disk or RAM increased:** no  

This phase defines the Windows 11 guest in libvirt and validates the inactive XML. The guest remains shut off.

## Verdict

**GO for the inactive VM definition.**

`dynamicgpu-win11` is defined with 8 vCPUs, 8 GiB RAM, the existing 25 GiB QCOW2 disk, OVMF UEFI, emulated TPM 2.0, Q35, VirtIO NAT, both installation ISOs, and exclusive assignment of `0000:02:00.0` and `0000:02:00.1`.

**NO-GO to start the VM from this phase.** The domain is defined and shut off. Start was not requested and was not performed.

## Confirmed storage boundary

| Role | Identity | Current name | Action taken |
| --- | --- | --- | --- |
| Guest files | Arch NVMe serial `@LINUX_NVME_SERIAL@` | `/dev/nvme1n1` | XML, QCOW2, VirtIO ISO, and Windows ISO paths only |
| Off-limits | Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | `/dev/nvme0n1` | Identity read from sysfs only |

The inactive XML contains no `nvme0`, no Windows serial `@WINDOWS_NVME_SERIAL@`, no NTFS UUID `@WINDOWS_OS_UUID@`, and no `/dev/nvme*` host disk.

Windows partitions remained unmounted.

## Live host state at definition time

| Item | Observed |
| --- | --- |
| Boot ID | `@BOOT_ID@` |
| Command line | `BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm` |
| Intel `0000:00:02.0` | `i915`, IOMMU group 0 |
| GPU `0000:02:00.0` | `vfio-pci`, `10de:2d59`, IOMMU group 12 |
| Audio `0000:02:00.1` | `vfio-pci`, `10de:22eb`, IOMMU group 12 |
| IOMMU group 12 members | exactly those two NVIDIA functions |
| `/dev/vfio/12` | present, unused |
| QEMU guest process | none |
| Domain state after define | `shut off` |

PCI drivers were the same before and after `virsh define`.

## Specification compliance

| Requested item | Defined value | Result |
| --- | --- | --- |
| 8 vCPUs | `<vcpu>8</vcpu>`, topology 1×8×1 | pass |
| 8 GiB RAM | `8388608` KiB memory and currentMemory | pass |
| 25 GiB QCOW2 | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2`, virtio `vda` | pass |
| OVMF UEFI | `firmware='efi'`, `OVMF_CODE.4m.fd` + VARS template | pass |
| TPM 2.0 swtpm | `tpm-crb`, emulator backend version `2.0` | pass |
| Q35 | `pc-q35-11.1` | pass |
| RTX 5060 passthrough | hostdev `0000:02:00.0`, vfio, managed | pass |
| NVIDIA audio passthrough | hostdev `0000:02:00.1`, vfio, managed | pass |
| VirtIO NAT | virtio NIC on libvirt network `default` | pass |
| Windows 11 ISO | `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso`, SATA CDROM, boot order 1 | pass |
| VirtIO driver ISO | `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso`, SATA CDROM | pass |
| Storage directory | `/home/@HOST_USER@/VMs/dynamicgpu-win11` | pass |

Allocations were not increased. The QCOW2 virtual size remains `26843545600` bytes. RAM remains 8 GiB.

## Domain identity

| Item | Value |
| --- | --- |
| Name | `dynamicgpu-win11` |
| UUID | `@WIN11_VM_UUID@` |
| Persistent | yes |
| State | shut off |
| Autostart | disable |
| Hypervisor | KVM |
| Emulator | `/usr/bin/qemu-system-x86_64` |
| Machine | `pc-q35-11.1` |
| CPU | `host-passthrough` |
| Defined by | `virsh define` |
| Schema | `virt-xml-validate` passed for source XML and inactive dump |

Canonical inactive XML is saved at:

- `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.xml`
- this report, below

## Exclusive GPU and audio assignment

Both NVIDIA functions are assigned only to this guest. No other domain exists.

| Function | Host address | PCI ID | Guest address | Backend |
| --- | --- | --- | --- | --- |
| GeForce RTX 5060 Max-Q / Mobile | `0000:02:00.0` | `10de:2d59` | `0000:06:00.0` multifunction | `vfio`, managed |
| GB206 HD Audio | `0000:02:00.1` | `10de:22eb` | `0000:06:00.1` | `vfio`, managed |

The pair is presented to the guest as one multifunction PCI device. That matches IOMMU group 12, which contains only these two functions. Intel `0000:00:02.0` is not assigned.

`managed='yes'` means libvirt will keep the devices on `vfio-pci` for the guest when the VM is later started. This phase did not start the VM, so live bindings stayed unchanged.

Current exclusivity:

| Check | Result |
| --- | --- |
| Both functions in this domain XML | yes |
| Any other defined domain | no |
| Any running QEMU process | no |
| `/dev/vfio/12` opened by a guest | no |
| Host NVIDIA driver owning the GPU | no |
| Devices still on `vfio-pci` after define | yes |

The assignment is exclusive in the definition. It becomes a live guest attachment only at start.

## Firmware, TPM, and Windows features

| Item | Defined value |
| --- | --- |
| Firmware type | EFI |
| Loader | `/usr/share/edk2/x64/OVMF_CODE.4m.fd` |
| NVRAM template | `/usr/share/edk2/x64/OVMF_VARS.4m.fd` |
| NVRAM file | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` |
| Secure Boot | disabled |
| Enrolled keys | disabled |
| TPM | CRB, swtpm emulator, version 2.0 |
| Hyper-V enlightenments | relaxed, vapic, spinlocks, vpindex, runtime, synic, stimer, reset, vendor_id `DynamicGPU`, frequencies |
| KVM hidden | on |
| Clock | localtime, Hyper-V clock on, HPET off |

NVRAM and swtpm state files were not created, because the VM was not started. Libvirt will create them from the OVMF VARS template and swtpm on first start.

Secure Boot was left disabled. The user asked for OVMF UEFI and TPM 2.0. Arch documents that its `OVMF_CODE.secboot.4m.fd` path is not a complete enrolled Secure Boot set. A later start may need an explicit Secure Boot decision if Windows 11 Setup requires it.

## Storage and installation media

| Device | Path | Bus | Boot |
| --- | --- | --- | --- |
| Guest disk | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` | virtio `vda` | order 2 |
| Windows ISO | `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso` | SATA `sda` CDROM | order 1 |
| VirtIO ISO | `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso` | SATA `sdb` CDROM | none |

All three files resolve to `/dev/nvme1n1p2` on Arch serial `@LINUX_NVME_SERIAL@`. The Windows ISO remains in Downloads and was not modified. During Setup, the VirtIO storage driver path is `viostor\w11\amd64\` for the virtio-blk disk.

`/home/@HOST_USER@` is mode `0700`. The current libvirt QEMU default still runs as root, so a later start can traverse that directory. No permission change was made in this phase.

## Network

| Item | Value |
| --- | --- |
| Type | NAT via libvirt network `default` |
| Model | virtio |
| MAC | `@WIN11_VM_MAC@` |
| Host network state | `default` active, autostart yes |

## Install console

The passed-through laptop GPU is assigned exclusively, but this Legion internal panel is driven by Intel. The definition therefore also includes a local install console:

| Item | Value |
| --- | --- |
| Graphics | SPICE, listen `127.0.0.1` |
| Video | VGA, primary, 16 MiB |
| Input | USB tablet and keyboard |

This VGA device is emulated. It does not share the NVIDIA GPU with the host. Looking Glass is still not installed and is not part of this definition.

No emulated ICH9 audio device was added. Guest audio is intended to come from the passed-through NVIDIA HDMI function. Libvirt added a SPICE audio backend associated with the install console.

## Additional libvirt-normalized devices

Libvirt filled in Q35 defaults after define:

- PCIe root ports
- virtio-serial controller
- USB xHCI controller
- PS/2 mouse and keyboard
- virtio balloon
- virtio RNG
- ITCO watchdog

These do not change the requested CPU, RAM, or disk sizes.

## Validation checks

| Check | Result |
| --- | --- |
| Source XML schema | pass |
| Inactive dump schema | pass |
| Domain listed as shut off | pass |
| Autostart disabled | pass |
| No `qemu-system-*` process | pass |
| Memory exactly 8 GiB | pass |
| vCPU count exactly 8 | pass |
| QCOW2 virtual size 25 GiB | pass |
| Both NVIDIA hostdevs present | pass |
| GPU and audio share guest slot `06:00` | pass |
| Intel GPU not assigned | pass |
| Native Windows disk absent from XML | pass |
| PCI bindings unchanged | pass |
| Boot ID unchanged | pass |
| NVRAM not created before start | pass |

## What this phase did not do

- Did not start the VM.
- Did not enable autostart.
- Did not change PCI bindings.
- Did not modify GRUB, mkinitcpio, or other host boot files.
- Did not mount or write Windows NVMe serial `@WINDOWS_NVME_SERIAL@`.
- Did not resize the QCOW2 or raise RAM above 8 GiB.
- Did not reboot.

## Remaining start prerequisites

A later start still needs an explicit go-ahead and must re-check:

1. Both `0000:02:00.0` and `0000:02:00.1` are on `vfio-pci`.
2. No other process holds `/dev/vfio/12`.
3. The guest is still the only domain assigned those functions.
4. Windows Setup loads `viostor\w11\amd64\` when the virtio disk is not listed.
5. Secure Boot policy if the 26H2 installer requires it.

## Defined VM XML

```xml
<domain type='kvm'>
  <name>dynamicgpu-win11</name>
  <uuid>@WIN11_VM_UUID@</uuid>
  <title>DynamicGPU Windows 11</title>
  <description>Windows 11 guest with exclusive RTX 5060 and NVIDIA HDMI audio passthrough. Do not start unless both @GPU_BDF@ and @AUDIO_BDF@ are on vfio-pci.</description>
  <memory unit='KiB'>8388608</memory>
  <currentMemory unit='KiB'>8388608</currentMemory>
  <vcpu placement='static'>8</vcpu>
  <os firmware='efi'>
    <type arch='x86_64' machine='pc-q35-11.1'>hvm</type>
    <firmware>
      <feature enabled='no' name='enrolled-keys'/>
      <feature enabled='no' name='secure-boot'/>
    </firmware>
    <loader readonly='yes' type='pflash' format='raw'>/usr/share/edk2/x64/OVMF_CODE.4m.fd</loader>
    <nvram template='/usr/share/edk2/x64/OVMF_VARS.4m.fd' templateFormat='raw' format='raw'>/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd</nvram>
  </os>
  <features>
    <acpi/>
    <apic/>
    <hyperv mode='custom'>
      <relaxed state='on'/>
      <vapic state='on'/>
      <spinlocks state='on' retries='8191'/>
      <vpindex state='on'/>
      <runtime state='on'/>
      <synic state='on'/>
      <stimer state='on'/>
      <reset state='on'/>
      <vendor_id state='on' value='DynamicGPU'/>
      <frequencies state='on'/>
    </hyperv>
    <kvm>
      <hidden state='on'/>
    </kvm>
    <vmport state='off'/>
  </features>
  <cpu mode='host-passthrough' check='none' migratable='on'>
    <topology sockets='1' dies='1' clusters='1' cores='8' threads='1'/>
  </cpu>
  <clock offset='localtime'>
    <timer name='rtc' tickpolicy='catchup'/>
    <timer name='pit' tickpolicy='delay'/>
    <timer name='hpet' present='no'/>
    <timer name='hypervclock' present='yes'/>
  </clock>
  <on_poweroff>destroy</on_poweroff>
  <on_reboot>restart</on_reboot>
  <on_crash>destroy</on_crash>
  <pm>
    <suspend-to-mem enabled='no'/>
    <suspend-to-disk enabled='no'/>
  </pm>
  <devices>
    <emulator>/usr/bin/qemu-system-x86_64</emulator>
    <disk type='file' device='disk'>
      <driver name='qemu' type='qcow2' discard='unmap'/>
      <source file='/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2'/>
      <target dev='vda' bus='virtio'/>
      <boot order='2'/>
      <address type='pci' domain='0x0000' bus='0x04' slot='0x00' function='0x0'/>
    </disk>
    <disk type='file' device='cdrom'>
      <driver name='qemu' type='raw'/>
      <source file='/home/@HOST_USER@/Downloads/@WINDOWS_ISO@'/>
      <target dev='sda' bus='sata'/>
      <readonly/>
      <boot order='1'/>
      <address type='drive' controller='0' bus='0' target='0' unit='0'/>
    </disk>
    <disk type='file' device='cdrom'>
      <driver name='qemu' type='raw'/>
      <source file='/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso'/>
      <target dev='sdb' bus='sata'/>
      <readonly/>
      <address type='drive' controller='0' bus='0' target='0' unit='1'/>
    </disk>
    <controller type='usb' index='0' model='qemu-xhci' ports='15'>
      <address type='pci' domain='0x0000' bus='0x02' slot='0x00' function='0x0'/>
    </controller>
    <controller type='sata' index='0'>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x1f' function='0x2'/>
    </controller>
    <controller type='pci' index='0' model='pcie-root'/>
    <controller type='pci' index='1' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='1' port='0x10'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x0' multifunction='on'/>
    </controller>
    <controller type='pci' index='2' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='2' port='0x11'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x1'/>
    </controller>
    <controller type='pci' index='3' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='3' port='0x12'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x2'/>
    </controller>
    <controller type='pci' index='4' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='4' port='0x13'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x3'/>
    </controller>
    <controller type='pci' index='5' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='5' port='0x14'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x4'/>
    </controller>
    <controller type='pci' index='6' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='6' port='0x15'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x5'/>
    </controller>
    <controller type='pci' index='7' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='7' port='0x16'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x6'/>
    </controller>
    <controller type='pci' index='8' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='8' port='0x17'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x7'/>
    </controller>
    <controller type='virtio-serial' index='0'>
      <address type='pci' domain='0x0000' bus='0x03' slot='0x00' function='0x0'/>
    </controller>
    <interface type='network'>
      <mac address='@WIN11_VM_MAC@'/>
      <source network='default'/>
      <model type='virtio'/>
      <address type='pci' domain='0x0000' bus='0x01' slot='0x00' function='0x0'/>
    </interface>
    <serial type='pty'>
      <target type='isa-serial' port='0'>
        <model name='isa-serial'/>
      </target>
    </serial>
    <console type='pty'>
      <target type='serial' port='0'/>
    </console>
    <channel type='spicevmc'>
      <target type='virtio' name='com.redhat.spice.0'/>
      <address type='virtio-serial' controller='0' bus='0' port='1'/>
    </channel>
    <input type='tablet' bus='usb'>
      <address type='usb' bus='0' port='1'/>
    </input>
    <input type='keyboard' bus='usb'>
      <address type='usb' bus='0' port='2'/>
    </input>
    <input type='mouse' bus='ps2'/>
    <input type='keyboard' bus='ps2'/>
    <tpm model='tpm-crb'>
      <backend type='emulator' version='2.0'/>
    </tpm>
    <graphics type='spice' autoport='yes' listen='127.0.0.1'>
      <listen type='address' address='127.0.0.1'/>
    </graphics>
    <audio id='1' type='spice'/>
    <video>
      <model type='vga' vram='16384' heads='1' primary='yes'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x01' function='0x0'/>
    </video>
    <hostdev mode='subsystem' type='pci' managed='yes'>
      <driver name='vfio'/>
      <source>
        <address domain='0x0000' bus='@GPU_PCI_BUS@' slot='@GPU_PCI_SLOT@' function='0x0'/>
      </source>
      <rom bar='on'/>
      <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x0' multifunction='on'/>
    </hostdev>
    <hostdev mode='subsystem' type='pci' managed='yes'>
      <driver name='vfio'/>
      <source>
        <address domain='0x0000' bus='@GPU_PCI_BUS@' slot='@GPU_PCI_SLOT@' function='0x1'/>
      </source>
      <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x1'/>
    </hostdev>
    <watchdog model='itco' action='reset'/>
    <memballoon model='virtio'>
      <address type='pci' domain='0x0000' bus='0x05' slot='0x00' function='0x0'/>
    </memballoon>
    <rng model='virtio'>
      <backend model='random'>/dev/urandom</backend>
      <address type='pci' domain='0x0000' bus='0x07' slot='0x00' function='0x0'/>
    </rng>
  </devices>
</domain>
```

## GO / NO-GO

**GO** for the inactive Windows 11 VM definition.

**NO-GO** to start the VM. The domain is defined, validated, and shut off.
