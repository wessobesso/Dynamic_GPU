# DynamicGPU VM Phase 5: pre-boot audit of dynamicgpu-win11

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 20:01 EST  
**Mode:** read-only inspection  
**VM started:** no  
**Configuration modified:** no  
**PCI bindings changed:** no  
**Reboot:** no  

This audit inspects the inactive `dynamicgpu-win11` definition and the live VFIO host. Nothing was started, edited, rebound, or rebooted.

## Verdict

**NO-GO to start Windows 11 installation.**

The domain is defined, shut off, and mostly coherent: VFIO ownership is intact, both NVIDIA functions are assigned, OVMF and TPM 2.0 are configured, both ISOs are attached, and every guest storage path is on Arch NVMe serial `@LINUX_NVME_SERIAL@`.

The guest disk is **25 GiB**. Microsoft requires **64 GB or greater** storage for Windows 11, including on a VM. That capacity is an installation blocker. Secure Boot is also disabled, while Windows 11 requires UEFI firmware that is Secure Boot capable.

**GO only for the current shut-off definition state.** The VM remains unstarted.

## Check results

| # | Check | Result |
| --- | --- | --- |
| 1 | Complete inactive libvirt XML | **PASS** |
| 2 | GPU and audio PCI hostdev assignments | **PASS** |
| 3 | IOMMU group isolation and current VFIO ownership | **PASS** |
| 4 | OVMF firmware and NVRAM configuration | **PASS**, with Secure Boot disabled |
| 5 | TPM 2.0 configuration and swtpm state | **PASS**, swtpm state not created until first start |
| 6 | Windows 11 ISO and VirtIO ISO attachment | **PASS** |
| 7 | QCOW2 format, capacity, and backing file | **FAIL for Windows 11 capacity**; format and backing chain pass |
| 8 | CPU, RAM, Q35, and networking | **PASS** |
| 9 | Storage paths on Arch NVMe serial `@LINUX_NVME_SERIAL@` | **PASS** |
| 10 | No references to Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | **PASS** |
| 11 | VM remains shut off | **PASS** |

## Live host state

| Item | Observed |
| --- | --- |
| Time | 2026-12-16 20:01 EST |
| Boot ID | `@BOOT_ID@` |
| Kernel | `7.3.4-arch1-2` |
| Command line | `BOOT_IMAGE=/vmlinuz-linux root=UUID=@ROOT_UUID@ rw loglevel=3 quiet dynamicgpu.mode=vm` |
| Domain | `dynamicgpu-win11` |
| UUID | `@WIN11_VM_UUID@` |
| State | shut off |
| Autostart | disable |
| Persistent | yes |
| QEMU guest process | none |
| swtpm process | none |
| `/dev/vfio/12` | present, unused, `0600 root:root` |

The boot ID matches the earlier VFIO boot verification. This is the same VFIO session, not a reboot.

## 1. Complete inactive libvirt XML

`virsh dumpxml --inactive dynamicgpu-win11` succeeded. `virt-xml-validate` accepted the dump. The saved file `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.xml` matches the inactive dump. The defined copy is `/etc/libvirt/qemu/dynamicgpu-win11.xml`.

The inactive XML is complete for this guest: firmware, CPU, memory, disks, NICs, TPM, and both PCI hostdevs are present.

```xml
<domain type='kvm'>
  <name>dynamicgpu-win11</name>
  <uuid>@WIN11_VM_UUID@</uuid>
  <title>DynamicGPU Windows 11</title>
  <description>Windows 11 guest with exclusive RTX 5060 and NVIDIA HDMI audio passthrough. Do not start unless both 0000:02:00.0 and 0000:02:00.1 are on vfio-pci.</description>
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
      <source file='/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso'/>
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
        <address domain='0x0000' bus='0x02' slot='0x00' function='0x0'/>
      </source>
      <rom bar='on'/>
      <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x0' multifunction='on'/>
    </hostdev>
    <hostdev mode='subsystem' type='pci' managed='yes'>
      <driver name='vfio'/>
      <source>
        <address domain='0x0000' bus='0x02' slot='0x00' function='0x1'/>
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

## 2. GPU and audio PCI hostdev assignments

| Function | Host address | Product | Guest address | Backend |
| --- | --- | --- | --- | --- |
| GPU | `0000:02:00.0` | `GB206M [GeForce RTX 5060 Max-Q / Mobile]` `10de:2d59` | `0000:06:00.0` multifunction | vfio, managed |
| Audio | `0000:02:00.1` | `GB206 High Definition Audio Controller` `10de:22eb` | `0000:06:00.1` | vfio, managed |

Both functions are present in the inactive XML. No other domain exists. Intel `0000:00:02.0` is not assigned.

The assignment is exclusive in the definition. It is not a live guest attachment, because the VM is shut off.

## 3. IOMMU group isolation and current VFIO ownership

| Device | Driver | IOMMU group | ID |
| --- | --- | --- | --- |
| `0000:00:02.0` | `i915` | 0 | `8086:7d67` |
| `0000:02:00.0` | `vfio-pci` | 12 | `10de:2d59` |
| `0000:02:00.1` | `vfio-pci` | 12 | `10de:22eb` |

Group 12 contains exactly `0000:02:00.0` and `0000:02:00.1`. Both are on `vfio-pci`. `/dev/vfio/12` is unused. No QEMU process holds the group.

Current ownership is host VFIO reservation, which is the required pre-start state.

## 4. OVMF firmware and NVRAM configuration

| Item | Observed |
| --- | --- |
| Firmware | EFI |
| Machine | `pc-q35-11.1` |
| Loader | `/usr/share/edk2/x64/OVMF_CODE.4m.fd` |
| Loader SHA-256 | `2febd26c0b4cf95a636a941afa37d64a552723443ed9ac72f763f6840da98cb4` |
| NVRAM template | `/usr/share/edk2/x64/OVMF_VARS.4m.fd` |
| Template SHA-256 | `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e` |
| NVRAM path | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11_VARS.fd` |
| NVRAM file now | absent |
| Secure Boot | disabled |
| Enrolled keys | disabled |

The firmware files exist and match the Phase 3 hashes. The NVRAM file is absent because the VM has never been started. Libvirt is configured to create it from the OVMF VARS template on first start.

Windows 11 requires UEFI and Secure Boot capable firmware. This definition uses UEFI. Secure Boot is explicitly off.

## 5. TPM 2.0 configuration and swtpm state

| Item | Observed |
| --- | --- |
| XML model | `tpm-crb` |
| Backend | emulator |
| Version | `2.0` |
| Package `swtpm` | `0.10.2-2` |
| Package `libtpms` | `0.10.2-2` |
| Binary | TPM emulator version 0.10.2 |
| swtpm process | none |
| `/var/lib/libvirt/swtpm` | empty directory |

The TPM 2.0 definition is present. Persistent swtpm state has not been created, which is expected while the guest is shut off.

## 6. Windows 11 ISO and VirtIO ISO attachment

| Media | Path | XML target | SHA-256 |
| --- | --- | --- | --- |
| Windows 11 ISO | `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso` | SATA `sda` CDROM, boot order 1, readonly | `bd4307df32bc8af33b39ccecb1174aeb345386630f89a2b86c7a4e36b55ea650` |
| VirtIO ISO | `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso` | SATA `sdb` CDROM, readonly | `303f7ae40dad495d6ae474fdc571df58958a4dbc5c37a522d80f9a203867949d` |

The Windows ISO hash still matches the published English x64 26H2 value. `file` reports bootable ISO 9660 media labeled `CCCOMA_X64FRE_EN-US_DV9`, size `9047330816` bytes. The image is UDF-based; the ISO 9660 view only exposes `README.TXT`.

The VirtIO ISO is `virtio-win-0.1.302`. It still contains `viostor/w11/amd64/viostor.inf`, `vioscsi/w11/amd64/vioscsi.inf`, and `virtio-win-guest-tools.exe`.

The guest disk is virtio-blk. Windows Setup will not list that disk until `viostor\w11\amd64\` is loaded. The driver ISO is attached, so that is an install step.

## 7. QCOW2 virtual disk format, capacity, and backing file

| Item | Observed |
| --- | --- |
| Path | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` |
| Format | qcow2, compat 1.1 |
| Virtual size | 25 GiB (`26843545600` bytes) |
| Decimal size | 26.84 GB |
| Allocated size | 196 KiB |
| Backing file | none |
| Backing chain | single image |
| `qemu-img check` | no errors |
| SHA-256 | `a29ea2d5b04cf5160136e3aeb3ab08039eec0fedb6dc152519df3e5de3f15041` |
| Dirty flag | false |

The image itself is healthy. The capacity is not sufficient for Windows 11.

Microsoft Learn, *Windows 11 requirements*:

- Physical devices: storage **64 GB or greater**
- Virtual machines: storage **64 GB or greater disk space**

25 GiB is 39 GB short of 64 decimal GB, and 39 GiB short of 64 GiB. A clean 26H2 Pro install has been observed at about 25.9 GB used, which already exceeds this virtual disk before updates, pagefile, or NVIDIA drivers.

This audit did not resize the disk.

## 8. CPU, RAM, Q35, and networking

| Item | Defined | Host capacity | Windows 11 minimum |
| --- | --- | --- | --- |
| vCPU | 8, host-passthrough, 1×8×1 | 24 logical CPUs, Intel Core Ultra 9 275HX | 2 or more processors |
| RAM | 8 GiB (`8388608` KiB) | 30 GiB total, about 24 GiB available | 4 GB |
| Machine | Q35 `pc-q35-11.1` | QEMU 11.1.3 | Generation 2 / UEFI class |
| Network | virtio on libvirt `default` NAT | `default` active, `virbr0` | internet needed for some Setup paths |

CPU, RAM, Q35, and NAT meet the requested definition and the Windows 11 CPU/RAM minima. They do not repair the disk-capacity failure.

## 9. Storage paths on Arch NVMe serial @LINUX_NVME_SERIAL@

| Path | Mount source | FS UUID | Disk serial |
| --- | --- | --- | --- |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.xml` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |
| `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |
| `/usr/share/edk2/x64/OVMF_CODE.4m.fd` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |
| `/usr/share/edk2/x64/OVMF_VARS.4m.fd` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |

Arch disk identity: model `WDC PC SN730 SDBQNTY-256G-1001`, serial `@LINUX_NVME_SERIAL@`, WWID `@LINUX_NVME_WWID@`. Root currently appears as `/dev/nvme1n1p2`. 184G remains free on that filesystem.

`/home/@HOST_USER@` is mode `0700`. QEMU is still configured to run as root, so that permission is not a current access blocker.

## 10. No references to Windows NVMe serial @WINDOWS_NVME_SERIAL@

The inactive XML and `/etc/libvirt/qemu/dynamicgpu-win11.xml` contain none of:

- serial `@WINDOWS_NVME_SERIAL@`
- model `SDFPMSL-1T00-1101`
- `nvme0` / `/dev/nvme*`
- Windows partition UUIDs `@WINDOWS_ESP_UUID@`, `@WINDOWS_MSR_UUID@`, `@WINDOWS_OS_UUID@`, `@WINDOWS_RECOVERY_UUID@`

Windows disk identity remains model `WD PC SN7100S SDFPMSL-1T00-1101`, serial `@WINDOWS_NVME_SERIAL@`, currently `/dev/nvme0n1`. Its partitions are unmounted. This audit did not open that disk for write.

## 11. VM remains shut off

| Item | Observed |
| --- | --- |
| `virsh domstate` | shut off |
| Domain ID | none |
| Autostart | disable |
| QEMU process | none |
| Boot ID unchanged | `@BOOT_ID@` |

## Windows 11 installation blockers

### Hard blocker: 25 GiB guest disk

The virtual disk capacity is 25 GiB. Windows 11 requires 64 GB or greater. Setup is expected to reject this disk, and a completed install would not have room for updates.

### Likely blocker: Secure Boot disabled

Windows 11 requires UEFI firmware that is Secure Boot capable. Microsoft VM guidance also expects Secure Boot and TPM. This guest has UEFI and TPM 2.0, with Secure Boot explicitly disabled. Setup may fail the Windows 11 requirement check.

### Expected install step, not a definition failure

The system disk is virtio-blk. Setup will need `viostor\w11\amd64\` from the attached VirtIO ISO.

### Not blockers for this shut-off audit

| Item | Why it is not a current definition failure |
| --- | --- |
| NVRAM file absent | created from template on first start |
| swtpm state absent | created on first start |
| Looking Glass absent | install console is local SPICE/VGA |
| VirtIO NIC | driver ISO is attached |

## What this audit did not do

- Did not start the VM.
- Did not modify XML, disk size, firmware, or NVRAM.
- Did not change PCI bindings.
- Did not mount or write the Windows NVMe.
- Did not reboot.

## GO / NO-GO

**NO-GO** to start `dynamicgpu-win11` for Windows 11 installation.

The definition, VFIO ownership, media attachment, and Arch storage boundary are in place. The 25 GiB disk is below the Windows 11 64 GB requirement, and Secure Boot is disabled.

**GO** only to leave the guest shut off in the current VFIO boot.
