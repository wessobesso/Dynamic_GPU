"""Host-side mirror of SSDT_NPCF_MAILBOX.dsl SNAP/UPDT acceptance rules.

This does not execute AML. It encodes the same checks the guest methods
apply to a 16-byte UART frame so Phase C/D can verify daemon frames against
AML logic without QEMU.
"""

from __future__ import annotations

from dataclasses import dataclass

from .mailbox_v1 import (
    FLAG_AC_ONLINE,
    FLAG_VALID_POWER,
    FLAG_VALID_TEMPERATURES,
    FRAME_LEN,
    HEADER,
    Snapshot,
)
from .ownership import Owner, is_permitted


@dataclass(frozen=True)
class GuestSnapResult:
    ok: bool
    reason: str = ""
    snapshot: Snapshot | None = None


def aml_checksum_ok(frame: bytes) -> bool:
    """AML SNAP accumulates every byte including CHK; accept if sum & 0xFF == 0."""
    if len(frame) != FRAME_LEN:
        return False
    return (sum(frame) & 0xFF) == 0


def guest_snap_accept(frame: bytes, expected_seq: int) -> GuestSnapResult:
    """Mirror SNAP() success conditions after a full 16-byte read."""
    if len(frame) != FRAME_LEN:
        return GuestSnapResult(False, "length")
    if frame[0] != HEADER:
        return GuestSnapResult(False, "header")
    if frame[1] != (expected_seq & 0xFF):
        return GuestSnapResult(False, "sequence")
    if not aml_checksum_ok(frame):
        return GuestSnapResult(False, "checksum")
    try:
        snap = Snapshot.decode(frame)
    except ValueError as exc:
        return GuestSnapResult(False, str(exc))
    return GuestSnapResult(True, "ok", snap)


def guest_updt_power_accept(frame: bytes, expected_seq: int) -> GuestSnapResult:
    """Mirror UPDT(2) gates used before DSM function 2 fills PBD2.

    AML rejects any owner other than WINDOWS_OWNED (Local1 != 0).
    """
    snap_result = guest_snap_accept(frame, expected_seq)
    if not snap_result.ok or snap_result.snapshot is None:
        return snap_result
    snap = snap_result.snapshot
    if not is_permitted(snap.owner):
        if snap.owner == Owner.LINUX_OWNED:
            return GuestSnapResult(False, "owner_not_windows", snap)
        return GuestSnapResult(False, "owner_quiesced_or_error", snap)
    if not (snap.flags & FLAG_AC_ONLINE):
        return GuestSnapResult(False, "ac_offline", snap)
    if not (snap.flags & FLAG_VALID_POWER):
        return GuestSnapResult(False, "invalid_power", snap)
    return GuestSnapResult(True, "ok", snap)


def guest_updt_temp_accept(frame: bytes, expected_seq: int) -> GuestSnapResult:
    """Mirror UPDT(non-2) temperature gates."""
    snap_result = guest_snap_accept(frame, expected_seq)
    if not snap_result.ok or snap_result.snapshot is None:
        return snap_result
    snap = snap_result.snapshot
    if not is_permitted(snap.owner):
        if snap.owner == Owner.LINUX_OWNED:
            return GuestSnapResult(False, "owner_not_windows", snap)
        return GuestSnapResult(False, "owner_quiesced_or_error", snap)
    if not (snap.flags & FLAG_AC_ONLINE):
        return GuestSnapResult(False, "ac_offline", snap)
    if not (snap.flags & FLAG_VALID_TEMPERATURES):
        return GuestSnapResult(False, "invalid_temperatures", snap)
    return GuestSnapResult(True, "ok", snap)
