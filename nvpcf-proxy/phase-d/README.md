# Phase D libvirt XML proposal for `dynamicgpu-win11`

**Status:** draft only — **not applied** to libvirt.  
**Baseline:** inactive domain XML dumped 2026-12-17 (`virsh dumpxml --inactive`).  
**Validation:** `virt-xml-validate` passed for baseline and proposed XML.  
**UART read-only audit:** 2026-12-17 (no define/start/host changes).  
**Blocker design (in-repo):** socket DAC, multi-accept daemon, strict ownership, proxy-before-VM ordering — see `ORDERING.md` and `PRE_APPLICATION_AUDIT.md`.

## Files

| File | Role |
| --- | --- |
| `dynamicgpu-win11.inactive.baseline.xml` | Exact inactive XML before Phase D |
| `dynamicgpu-win11.phase-d.proposed.xml` | Proposed inactive XML (draft args; see recommended UART below) |
| `dynamicgpu-win11.phase-d.unified.diff` | baseline → proposed |
| `dynamicgpu-win11.phase-d.rollback.diff` | proposed → baseline |
| `SSDT_NPCF_MAILBOX.aml` / `.dsl` | Mailbox AML to install at apply time |
| `ORDERING.md` | Proxy-before-VM + RuntimeDirectory DAC design |
| `PROXY_ONLY_HOST_PROCEDURE.md` | Proxy-only install/verify/rollback (exact recv + checksum) |
| `systemd/` | Design-only unit, tmpfiles, libvirt hook (not installed) |
| `PRE_APPLICATION_AUDIT.md` | Apply gate + remaining host blockers |

## Intended delta (only)

1. Keep `-acpitable file=.../SSDT1.dat` unchanged.
2. Replace `SSDT_NPCF.aml` with `SSDT_NPCF_MAILBOX.aml` (same host acpi directory).
3. Add QEMU unix chardev client to `/run/dynamicgpu/nvpcf.sock`.
4. Add `isa-serial` at guest I/O base `0x5e0` (8-byte 16550 window `0x5e0–0x5e7`).

No changes to VFIO hostdevs, OVMF/Secure Boot loader, NVRAM, TPM, disks, CPU, memory, or networking.

---

## Read-only UART / IRQ validation

### 1. Existing serial devices on this VM

Inactive XML:

| Device | Type | Notes |
| --- | --- | --- |
| `serial` / `console` | `isa-serial` port `0` | PTY backend; sole ISA UART in XML |
| `virtio-serial0` | virtio-serial-pci | Spice vdagent channel only (not ISA I/O/IRQ) |

Live QEMU `info qtree` (`dynamicgpu-win11` running):

```text
dev: isa-serial, id "serial0"
  index = 0
  iobase = 0x3f8
  irq = 4
```

Live process argv (libvirt):

```text
-chardev pty,id=charserial0
-device {"driver":"isa-serial","chardev":"charserial0","id":"serial0","index":0}
…
-acpitable file=…/SSDT1.dat
-acpitable file=…/SSDT_NPCF.aml
```

`qemu:commandline` args are appended **after** `serial0`. No second ISA UART today.

### 2. IRQ 3 conflict check

Live `info pic` / `info irq` on this domain:

| IOAPIC pin | State | Evidence |
| --- | --- | --- |
| 3 | **masked**, no irq counter | Unused |
| 4 | active (serial0 / other) | In use; matches `serial0` irq=4 |
| 1, 12 | active | Keyboard/mouse class traffic |

**Conclusion:** IRQ 3 is free on the current guest. No existing ISA serial uses it.

### 3. QEMU `isa-serial` when `index` is omitted

QEMU **v11.1.4** `hw/char/serial-isa.c` (fetched for this audit):

```c
static const int isa_serial_io[MAX_ISA_SERIAL_PORTS]  = { 0x3f8, 0x2f8, 0x3e8, 0x2e8 };
static const int isa_serial_irq[MAX_ISA_SERIAL_PORTS] = { 4, 3, 4, 3 };

// realize: if index==-1 → assign static counter; then always counter++
// if iobase==-1 → isa_serial_io[index]
// if irq==-1    → isa_serial_irq[index]
```

Local dry-run (`q35`, first `isa-serial` then second with `iobase=0x5e0` and **no** `index`):

```text
s0: index=0 iobase=0x3f8 irq=4
s1: index=1 iobase=0x5e0 irq=3   # irq defaulted from index 1 table
```

Omitting `irq` but setting `iobase=0x5e0` still yielded **irq=3** once index became 1.

**Conflict with `serial0`?** Not when the new device is realized after `serial0` (libvirt’s current argv order). Auto-index then becomes 1, not 0.  
**Residual risk if omit `index`:** if realization order ever put the NVPCF UART first, auto-index 0 would collide with COM1 defaults. Prefer **explicit `index=1`**.

### 4. Polling vs IRQ assignment

`SSDT_NPCF_MAILBOX.dsl` SNAP/USND:

- Sets `UIER = Zero` after baud setup (16550 interrupts disabled).
- Waits on `ULSR` TX-ready (`bit5`) and RX-data (`bit0`) only.
- No AML path enables UART IRQs or uses Notify on this UART.

**Polling works without the guest needing IRQ 3 delivery** for SNAP/UPDT.

However, QEMU’s `isa-serial` **always** wires an ISA IRQ (`isa_get_irq`). There is no supported “no IRQ” mode in this QEMU. Omitting `irq=` still assigns the index’s default (IRQ 3 for index 1). So:

- AML mailbox: poll-safe with `UIER=0`.
- Device model: still exposes some IRQ line (recommend IRQ 3, currently free).

Windows may still see a serial resource in firmware/_CRS for the emulated UART; that is separate from AML polling and was **not** guest-tested.

### 5. Recommended exact UART arguments for this VM

Prefer explicit `index=1` (matches auto-assign after `serial0`, avoids order ambiguity):

```text
-chardev socket,id=nvpcf,path=/run/dynamicgpu/nvpcf.sock,server=off
-device isa-serial,chardev=nvpcf,iobase=0x5e0,index=1,irq=3
```

Libvirt `qemu:commandline` form:

```xml
<qemu:arg value='-chardev'/>
<qemu:arg value='socket,id=nvpcf,path=/run/dynamicgpu/nvpcf.sock,server=off'/>
<qemu:arg value='-device'/>
<qemu:arg value='isa-serial,chardev=nvpcf,iobase=0x5e0,index=1,irq=3'/>
```

| Parameter | Value | Evidence |
| --- | --- | --- |
| `server=off` | QEMU client | Matches Phase C daemon `--listen`; Legion NVPCF broker pattern |
| `iobase=0x5e0` | required | AML `SystemIO 0x5E0` length 8; QEMU option confirmed |
| `index=1` | required (explicit) | After live `serial0` index 0; QEMU source + local probe |
| `irq=3` | recommended | Free on this VM; QEMU default for index 1; AML does not need IRQ for poll |

**Proposed XML status:** `dynamicgpu-win11.phase-d.proposed.xml` includes `index=1` with `iobase=0x5e0` and `irq=3`. Unified and rollback diffs match that device line.

Equivalent without spelling `irq=3` (still gets IRQ 3 via index-1 default):

```text
-device isa-serial,chardev=nvpcf,iobase=0x5e0,index=1
```

Keep `irq=3` explicit for readability and to lock the choice against future QEMU default changes.

### Remaining uncertainties

- Guest Windows enumeration of a non-standard `0x5e0` UART (COM name, driver bind) — untested.
- Whether QEMU-generated ACPI `COM2`/_CRS for index 1 interacts oddly with injected NPCF SSDT — untested.
- Native libvirt `<serial type='unix'>` + `<address type='isa' iobase='0x5e0' irq='3'/>` — not validated on this domain.
- Socket path DAC/permissions for the QEMU user under `/run/dynamicgpu/` — apply-time only.
- End-to-end SNAP through real QEMU UART — not claimed.

---

## Apply checklist (do not run until approved)

1. Install AML: copy `SSDT_NPCF_MAILBOX.aml` to `/var/lib/libvirt/images/dynamicgpu-win11/acpi/`.
2. Install designed unit/hook per `ORDERING.md` (`RuntimeDirectory=dynamicgpu` → `0750 root:libvirt-qemu`).
3. Start only when both `0000:02:00.0` and `0000:02:00.1` are `vfio-pci` (`nvpcf_set_owner.py` enforces this; never hand-write `WINDOWS_OWNED` to bypass).
4. Confirm readiness gate (`nvpcf.sock` + `.ready`) **before** VM start; refuse start on failure.
5. `virsh define` on a **stopped** domain only after review.
6. Keep `SSDT_NPCF.aml` (or `.bak`) for rollback.

Do **not** create `/run/dynamicgpu`, enable units, or start the VM from this draft alone.

## Rollback

1. Stop the VM (when authorized).
2. Restore baseline `qemu:commandline` (`SSDT_NPCF.aml`, no NVPCF UART).
3. Stop the proxy.

`SSDT1.dat` is never removed by either direction of the diff.
