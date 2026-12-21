# DynamicGPU VM Phase 3: Windows guest storage and installation media

> **Historical document (status updated 2026-12-20).** Guest GPU use and performance have since been personally verified and benchmarked by the project owner. Findings below describe the state when this was written. See the [verification record](../../../VERIFICATION.md).

**Generated:** 2026-12-16 19:56 EST  
**Mode:** guest disk and driver-media preparation  
**VM created:** no  
**VM defined:** no  
**VM started:** no  
**Disk partitioned or formatted:** no  
**Windows NVMe touched:** no  
**PCI bindings changed:** no  
**Reboot:** no  

This phase creates the dynamically allocated guest disk, downloads and inspects the Fedora VirtIO driver ISO, and verifies OVMF and `swtpm`. It stops before domain definition.

## Verdict

**GO for guest storage and installation media.**

A 25 GiB QCOW2 disk and the stable VirtIO ISO are present in `/home/@HOST_USER@/VMs/dynamicgpu-win11`. Both files sit on Arch NVMe serial `@LINUX_NVME_SERIAL@`. OVMF 4M firmware and `swtpm` TPM 2.0 support are available.

**NO-GO to create or start a VM.** No domain XML exists, and no guest was launched.

## Confirmed storage boundary

| Role | Identity | Current name | Action taken |
| --- | --- | --- | --- |
| VM files | Arch NVMe serial `@LINUX_NVME_SERIAL@` | `/dev/nvme1n1` | QCOW2 and VirtIO ISO written here |
| Off-limits | Windows NVMe serial `@WINDOWS_NVME_SERIAL@` | `/dev/nvme0n1` | Identity read from sysfs only |

Disk names can swap. Identity was taken from serial, model, and WWID.

| Disk | Model | Serial | WWID | Backing path used |
| --- | --- | --- | --- | --- |
| Arch | `WDC PC SN730 SDBQNTY-256G-1001` | `@LINUX_NVME_SERIAL@` | `@LINUX_NVME_WWID@` | `/dev/nvme1n1p2` ext4 UUID `@ROOT_UUID@` mounted at `/` |
| Windows | `WD PC SN7100S SDFPMSL-1T00-1101` | `@WINDOWS_NVME_SERIAL@` | `@WINDOWS_NVME_WWID@` | unmounted; not used |

Windows partitions remained unmounted. No file on serial `@WINDOWS_NVME_SERIAL@` was opened for write.

## 1. Guest virtual disk

Created with `qemu-img create -f qcow2`. The disk is dynamically allocated: the virtual size is 25 GiB, and the current file occupies only QCOW2 metadata.

| Item | Value |
| --- | --- |
| Path | `/home/@HOST_USER@/VMs/dynamicgpu-win11/dynamicgpu-win11.qcow2` |
| Format | qcow2, compat 1.1 |
| Virtual size | 25 GiB (`26843545600` bytes) |
| File size | `197008` bytes |
| Allocated size | `200704` bytes (`196` KiB) |
| Cluster size | 65536 |
| Owner | `@HOST_USER@:@HOST_USER@` |
| Mode | `0644` |
| SHA-256 | `a29ea2d5b04cf5160136e3aeb3ab08039eec0fedb6dc152519df3e5de3f15041` |
| `qemu-img check` | no errors |
| Filesystem | `/dev/nvme1n1p2` ext4 |
| Disk serial | `@LINUX_NVME_SERIAL@` |

The disk was not attached to a VM.

## 2. Fedora VirtIO driver ISO

The official stable URL was used:

`https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/virtio-win.iso`

That URL redirected to the versioned archive object:

`https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/archive-virtio/virtio-win-0.1.302-1/virtio-win-0.1.302.iso`

| Item | Value |
| --- | --- |
| Saved path | `/home/@HOST_USER@/VMs/dynamicgpu-win11/virtio-win.iso` |
| Volume label | `virtio-win-0.1.302` |
| Version | `0.1.302` |
| Size | `877373440` bytes (`837` MiB) |
| Content type | `application/octet-stream` |
| File type | ISO 9660 CD-ROM |
| Owner | `@HOST_USER@:@HOST_USER@` |
| Mode | `0644` |
| SHA-256 | `303f7ae40dad495d6ae474fdc571df58958a4dbc5c37a522d80f9a203867949d` |
| Filesystem | `/dev/nvme1n1p2` ext4 |
| Disk serial | `@LINUX_NVME_SERIAL@` |

The Fedora `CHECKSUM` file for this release lists MD5 hashes for the RPM packages only:

```
66f65c16ab3e8dfe12c2855a0d1ac303  virtio-win-0.1.302-1.noarch.rpm
09c1acd2ff72263c16a6afbf7a5f2e69  virtio-win-0.1.302-1.src.rpm
66f65c16ab3e8dfe12c2855a0d1ac303  virtio-win.noarch.rpm
09c1acd2ff72263c16a6afbf7a5f2e69  virtio-win.src.rpm
```

It does not publish an ISO hash. The downloaded ISO SHA-256 matches the Nixpkgs pin for `virtio-win` `0.1.302-1`. Driver catalogs on the ISO remain the Windows-side signature check at install time.

The original Windows ISO was left unchanged at `/home/@HOST_USER@/Downloads/Windows11_Client_x64_en-us_26300_9457.iso`.

## 3. Windows 11 drivers on the ISO

The ISO contains Windows 11 amd64 driver trees. Install-time storage media should use:

| Purpose | Path on ISO | Driver version |
| --- | --- | --- |
| VirtIO block, needed if the guest disk is `virtio-blk` | `viostor\w11\amd64\` | `07/22/2026,100.103.104.30200` |
| VirtIO SCSI, needed if the guest disk is `virtio-scsi` | `vioscsi\w11\amd64\` | `07/22/2026,100.103.104.30200` |
| Network after Setup | `NetKVM\w11\amd64\` | `07/22/2026,100.103.104.30200` |
| Full guest tools after install | `virtio-win-guest-tools.exe` | present, `31642483` bytes |

`viostor.inf` identifies `Red Hat VirtIO SCSI controller`. `vioscsi.inf` identifies `Red Hat VirtIO SCSI pass-through controller`. Both INFs target `NTamd64.10.0`.

The `viostor/w11/amd64/` and `vioscsi/w11/amd64/` entries are ISO hard links to the real files under `amd64/w11/`. Windows Setup can still browse the conventional `viostor\w11\amd64\` path.

Windows 11 amd64 driver directories present:

| Directory | Role |
| --- | --- |
| `viostor/w11/amd64` | VirtIO block storage |
| `vioscsi/w11/amd64` | VirtIO SCSI storage |
| `NetKVM/w11/amd64` | VirtIO network |
| `Balloon/w11/amd64` | memory balloon |
| `viorng/w11/amd64` | VirtIO RNG |
| `vioserial/w11/amd64` | VirtIO serial |
| `vioinput/w11/amd64` | VirtIO input |
| `viofs/w11/amd64` | virtiofs |
| `viogpudo/w11/amd64` | VirtIO GPU DOD |
| `viomem/w11/amd64` | VirtIO memory |
| `viosock/w11/amd64` | VirtIO sockets |
| `fwcfg/w11/amd64` | QEMU fw_cfg |
| `qemufwcfg/w11/amd64` | QEMU fw_cfg helper INF |
| `pvpanic/w11/amd64` | pvpanic |
| `qemupciserial/w11/amd64` | QEMU PCI serial |
| `smbus/w11/amd64` | QEMU SMBus |
| `sriov/w11/amd64` | VirtIO SR-IOV |

Also present: `virtio-win-gt-x64.msi` (`4887552` bytes) and `virtio-win_license.txt`.

No driver was installed, because no guest exists.

## 4. OVMF firmware and swtpm

Verified on the host. Guest NVRAM and TPM state were not created, because that belongs with VM definition.

| Item | Observed |
| --- | --- |
| Package `edk2-ovmf` | `202608-1` |
| `/usr/share/edk2/x64/OVMF_CODE.4m.fd` | present, `3653632` bytes |
| OVMF_CODE.4m SHA-256 | `2febd26c0b4cf95a636a941afa37d64a552723443ed9ac72f763f6840da98cb4` |
| `/usr/share/edk2/x64/OVMF_VARS.4m.fd` | present, `540672` bytes |
| OVMF_VARS.4m SHA-256 | `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e` |
| QEMU firmware descriptor | `/usr/share/qemu/firmware/60-edk2-ovmf-x86_64-4m.json` maps those two files for q35/i440fx |
| Package `swtpm` | `0.10.2-2` |
| Package `libtpms` | `0.10.2-2` |
| `swtpm` binary | `/usr/bin/swtpm`, TPM emulator version 0.10.2 |
| TPM 2.0 | `swtpm socket --tpm2` supported |
| `swtpm_setup` | present, `--tpm2` supported |
| QEMU TPM devices | `tpm-crb`, `tpm-tis` |

`/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd` is also present. Guest Secure Boot selection remains a later decision.

## 5. File placement on Arch NVMe

Every new guest-storage file resolved to the Arch root filesystem:

| Path | Mount source | FS UUID | Disk serial |
| --- | --- | --- | --- |
| `/home/@HOST_USER@/VMs/dynamicgpu-win11` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |
| `dynamicgpu-win11.qcow2` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |
| `virtio-win.iso` | `/dev/nvme1n1p2` | `@ROOT_UUID@` | `@LINUX_NVME_SERIAL@` |

Directory listing:

```
/home/@HOST_USER@/VMs/dynamicgpu-win11/
├── dynamicgpu-win11.qcow2    197008 bytes
└── virtio-win.iso            877373440 bytes
```

## 6. Checksums, sizes, and remaining space

| Object | Size | SHA-256 |
| --- | --- | --- |
| `dynamicgpu-win11.qcow2` | `197008` bytes on disk; 25 GiB virtual | `a29ea2d5b04cf5160136e3aeb3ab08039eec0fedb6dc152519df3e5de3f15041` |
| `virtio-win.iso` | `877373440` bytes | `303f7ae40dad495d6ae474fdc571df58958a4dbc5c37a522d80f9a203867949d` |
| `OVMF_CODE.4m.fd` | `3653632` bytes | `2febd26c0b4cf95a636a941afa37d64a552723443ed9ac72f763f6840da98cb4` |
| `OVMF_VARS.4m.fd` | `540672` bytes | `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e` |

Arch root after this phase:

| Item | Value |
| --- | --- |
| Filesystem | `/dev/nvme1n1p2` ext4 |
| Size | 233G |
| Used | 38G |
| Available | 184G |
| Available bytes | `196754939904` |
| Use | 18% |

The QCOW2 will grow toward 25 GiB as Windows is installed. 184G free is enough for that growth plus the existing ISOs.

## Live host state

| Item | Observed |
| --- | --- |
| Command line | `dynamicgpu.mode=vm` still active |
| Intel `0000:00:02.0` | `i915` |
| NVIDIA GPU `0000:02:00.0` | `vfio-pci` |
| HDMI audio `0000:02:00.1` | `vfio-pci` |
| Defined domains | none |
| `qemu-system-*` process | none |

PCI bindings were inspected only.

## What this phase did not do

- Did not define a libvirt domain.
- Did not start a VM.
- Did not copy OVMF VARS or create TPM state.
- Did not attach the QCOW2 or ISOs to a guest.
- Did not change PCI bindings.
- Did not partition or format any disk.
- Did not mount or write the Windows NVMe.
- Did not reboot.

## Remaining work for a later phase

1. Define the Windows 11 domain.
2. Copy OVMF VARS into guest NVRAM storage.
3. Create `swtpm` TPM 2.0 state for the guest.
4. Attach the Windows ISO, VirtIO ISO, and QCOW2.
5. Load `viostor\w11\amd64\` or `vioscsi\w11\amd64\` during Setup, matching the chosen disk bus.

## GO / NO-GO

**GO** for guest disk and VirtIO installation media.

**NO-GO** to define or start the VM. That remains the next phase.
