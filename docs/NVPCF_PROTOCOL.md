# NVPCF mailbox protocol

**Date:** 2026-12-17  
**Status:** Phase B design + Phase C fixture implementation  
**Transport (Phase C):** QEMU unix-chardev ↔ guest ISA UART (`0x5E0`, 8 ports)  
**Endianness:** little-endian  
**Version:** `0x0001`

## Phase C implementation status

| Item | Status |
| --- | --- |
| 16-byte SNAPSHOT_V1 frame (`0xA6` + SEQ → response) | **Implemented** (daemon + `mailbox_v1.py`) |
| Ownership in FLAGS[6:4]; AML rejects QUIESCED/ERROR | **Implemented** |
| FIXTURE flag | **Implemented** |
| Guest AML SNAP/UPDT/DSM (source + `iasl`) | **Implemented** (not injected into VM) |
| Host mirror of AML accept rules | **Implemented** (`protocol/guest_snap.py`) |
| QEMU UART ↔ unix chardev bridge | **Not tested** (Phase D) |
| Protocol version negotiation | **Not implemented** (single v1 frame only) |
| PING / SET_OWNERSHIP logical IDs | **Not implemented** |
| Live host reads / 2 s stale snapshot expiry | **Not implemented** (fixture only) |
| Orphan-REQ idle timeout | **Not implemented** (cleared on disconnect) |

## Design principles

1. Guest AML never receives host physical addresses.
2. Every response is fixed-size or explicitly length-prefixed with a hard max.
3. Daemon ignores unexpected bytes outside a request (no guest-visible error frame in v1).
4. Version negotiation is reserved for a future frame; Phase C is implicitly v1.
5. Ownership state is visible in every snapshot header (FLAGS[6:4]).

## UART framing (Phase C)

Compatible with the proven Legion broker framing, extended with version and ownership.

### Guest → host request

| Byte | Name | Value |
| --- | --- | --- |
| 0 | `REQ` | `0xA6` |
| 1 | `SEQ` | 8-bit sequence (guest increments) |

Timeouts (AML):

- TX ready wait: 50 ms class (`Timer` delta `50000` hundred-ns units in reference ASL)
- RX full frame: 150 ms class (`1500000`)

### Host → guest response (**16 bytes total**)

15-byte body + 1 checksum so AML can reuse a 16-byte `SNAP` read loop.

| Offset | Size | Name | Description |
| --- | --- | --- | --- |
| 0 | 1 | `HEADER` | `0xA5` |
| 1 | 1 | `SEQ` | Echo request sequence |
| 2 | 1 | `FLAGS` | Bitfield (below) |
| 3 | 2 | `ACBT` | AC total GPU power budget (OEM units) |
| 5 | 2 | `ATPP` | AC TPP |
| 7 | 2 | `AMAT` | AC max |
| 9 | 2 | `AMIT` | AC min (often negative-as-u16) |
| 11 | 1 | `DBAC` | Dynamic Boost AC flag 0/1 |
| 12 | 1 | `DBDC` | Dynamic Boost DC flag 0/1 |
| 13 | 1 | `CTMP` | CPU temp °C |
| 14 | 1 | `GTMP` | GPU temp °C |
| 15 | 1 | `CHK` | `(-sum(bytes[0..14])) & 0xFF` |

### `FLAGS`

| Bit | Mask | Meaning |
| --- | --- | --- |
| 0 | `0x01` | `VALID_POWER` — bytes 3–12 meaningful |
| 1 | `0x02` | `VALID_TEMPERATURES` — bytes 13–14 meaningful |
| 2 | `0x04` | `AC_ONLINE` |
| 3 | `0x08` | `FIXTURE` — simulated data (Phase C) |
| 4–6 | `0x70` | `OWNER` (see below) |
| 7 | `0x80` | Reserved (zero)

### `OWNER` (FLAGS bits 4–6)

| Value | Meaning | AML / daemon behavior |
| --- | --- | --- |
| `0` | `WINDOWS_OWNED` | Only permitted state for usable power/temp budgets |
| `1` | `LINUX_OWNED` | Reject — clear valid bits; AML UPDT fails (`owner ≠ 0`) |
| `2` | `QUIESCED` | Handoff in progress; AML returns `0x80000002` |
| `3` | `ERROR` | Daemon unhealthy |

Request byte `0xA6` with no following sequence: Phase C leaves the daemon awaiting SEQ until the next byte or client disconnect (no idle timeout yet). SEQ may equal `0xA6`.

## ACPI DSM mapping onto mailbox

| DSM func | Uses mailbox? | Notes |
| --- | --- | --- |
| 0 | No | Return OEM bitmap `07 07 00 00` |
| 1 | No | Static 14-byte table |
| 2 | **Yes** | `UPDT(2)` before fill; require `AC_ONLINE|VALID_POWER` for AC policy path |
| 3 | No | Static |
| 4 | No | Static |
| 5 | Optional | Temp subcommand may call `UPDT(5)`; Phase C can return `0x80000002` for temp until validated |
| 6 | No | Return `0x80000002` (block SystemIO) |
| 7 | No | Return `Zero` |
| 8 | No | Static |
| 9 | No | Return `Zero` without EC write (or `0x80000002`) |
| 10 | No | Static/`TPPL` |
| 11+ | No | `0x80000002` |

DSM revision: accept `0x0200` only in guest AML (OEM behavior). Driver also probes `0x0100` / `0x0300` on some paths; returning `0x80000001` for unsupported revisions is correct.

### Function 0 capability bitmap

OEM and current guest SSDT:

```text
0x00000707 → functions 0,1,2,8,9,10
```

Do **not** advertise 6/7/11 unless a verified implementation exists. The driver contains call sites for 6/7/11, but they are expected to be gated by this bitmap / capability tables.

## Host daemon request IDs (internal)

Above the UART frame, the daemon’s logical API (for logging and future non-UART transports):

| ID | Name | Payload | Response |
| --- | --- | --- | --- |
| `1` | `SNAPSHOT_V1` | `seq` | 16-byte frame |
| `2` | `PING` | none | `OWNER` + version |
| `3` | `SET_OWNERSHIP` | enum | ack (host-local only; never from guest) |

Guest AML only triggers `SNAPSHOT_V1` via `0xA6`/`SEQ`.

## Validation rules

| Check | Action |
| --- | --- |
| `HEADER != 0xA5` | AML discards frame |
| `SEQ` mismatch | AML discards frame |
| Checksum fail | AML discards frame |
| `ACBT..AMIT` outside `0..0xFFFF` after host read | Daemon clears `VALID_POWER` |
| Temps not in `1..125` | Daemon clears `VALID_TEMPERATURES` |
| `DBAC`/`DBDC` not in `{0,1}` | Daemon clears `VALID_POWER` |
| Snapshot older than 2 s | Daemon returns `OWNER=ERROR` or clears valid bits |
| Ownership `QUIESCED` | AML fails DSM with `0x80000002` |

## Future transport: shared-memory mailbox (Phase D candidate)

If UART is insufficient, define a 4 KiB ivshmem region:

```text
offset 0x0000: magic "NPCF" / version / ownership / seq
offset 0x0040: request slot
offset 0x0200: response slot
offset 0x0F00: ring log (host only)
```

Guest doorbell via MMIO write; host via eventfd. Do not implement until UART prototype proves insufficient.

## Error codes returned to Windows (ACPI)

| Value | Meaning |
| --- | --- |
| `0` | Success with empty/ignored payload (funcs 7/9) |
| Buffer | Success |
| `0x80000001` | Unsupported revision |
| `0x80000002` | Unsupported function / failed mailbox / quiesced |
