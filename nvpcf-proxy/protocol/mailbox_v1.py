"""NVPCF mailbox v1 framing (UART snapshot).

Wire format is 16 bytes total (15-byte body + checksum), matching the
proven Legion NVPCF SNAP loop length. Ownership lives in FLAGS[6:4].
"""

from __future__ import annotations

from dataclasses import dataclass
import struct

from .ownership import Owner, is_permitted

REQ = 0xA6
HEADER = 0xA5
FRAME_LEN = 16  # 15-byte body + checksum

FLAG_VALID_POWER = 0x01
FLAG_VALID_TEMPERATURES = 0x02
FLAG_AC_ONLINE = 0x04
FLAG_FIXTURE = 0x08
FLAG_OWNER_SHIFT = 4
FLAG_OWNER_MASK = 0x70  # bits 4..6


def pack_flags(
    *,
    valid_power: bool,
    valid_temperatures: bool,
    ac_online: bool,
    fixture: bool,
    owner: Owner,
) -> int:
    flags = 0
    if valid_power:
        flags |= FLAG_VALID_POWER
    if valid_temperatures:
        flags |= FLAG_VALID_TEMPERATURES
    if ac_online:
        flags |= FLAG_AC_ONLINE
    if fixture:
        flags |= FLAG_FIXTURE
    flags |= (int(owner) & 0x7) << FLAG_OWNER_SHIFT
    return flags


def unpack_owner(flags: int) -> Owner:
    value = (flags & FLAG_OWNER_MASK) >> FLAG_OWNER_SHIFT
    try:
        return Owner(value)
    except ValueError:
        return Owner.ERROR


@dataclass(frozen=True)
class Snapshot:
    sequence: int
    flags: int
    acbt: int = 0
    atpp: int = 0
    amat: int = 0
    amit: int = 0
    dbac: int = 0
    dbdc: int = 0
    ctmp: int = 0
    gtmp: int = 0

    @property
    def owner(self) -> Owner:
        return unpack_owner(self.flags)

    def encode(self) -> bytes:
        if not 0 <= self.sequence <= 0xFF:
            raise ValueError("sequence out of range")
        if not 0 <= self.flags <= 0xFF:
            raise ValueError("flags out of range")
        for name, value, limit in (
            ("acbt", self.acbt, 0xFFFF),
            ("atpp", self.atpp, 0xFFFF),
            ("amat", self.amat, 0xFFFF),
            ("amit", self.amit, 0xFFFF),
            ("dbac", self.dbac, 1),
            ("dbdc", self.dbdc, 1),
            ("ctmp", self.ctmp, 0xFF),
            ("gtmp", self.gtmp, 0xFF),
        ):
            if not 0 <= value <= limit:
                raise ValueError(f"{name} out of range")
        body = struct.pack(
            "<BBB4H4B",
            HEADER,
            self.sequence & 0xFF,
            self.flags & 0xFF,
            self.acbt,
            self.atpp,
            self.amat,
            self.amit,
            self.dbac,
            self.dbdc,
            self.ctmp,
            self.gtmp,
        )
        if len(body) != FRAME_LEN - 1:
            raise RuntimeError("unexpected body size")
        chk = (-sum(body)) & 0xFF
        return body + bytes((chk,))

    @staticmethod
    def decode(frame: bytes) -> Snapshot:
        if len(frame) != FRAME_LEN:
            raise ValueError("frame length")
        if (-sum(frame[:-1]) & 0xFF) != frame[-1]:
            raise ValueError("checksum")
        header, seq, flags, acbt, atpp, amat, amit, dbac, dbdc, ctmp, gtmp = (
            struct.unpack_from("<BBB4H4B", frame, 0)
        )
        if header != HEADER:
            raise ValueError("header")
        return Snapshot(
            sequence=seq,
            flags=flags,
            acbt=acbt,
            atpp=atpp,
            amat=amat,
            amit=amit,
            dbac=dbac,
            dbdc=dbdc,
            ctmp=ctmp,
            gtmp=gtmp,
        )

    @property
    def usable_power(self) -> bool:
        return (
            is_permitted(self.owner)
            and bool(self.flags & FLAG_VALID_POWER)
            and bool(self.flags & FLAG_AC_ONLINE)
        )


def fixture_snapshot(sequence: int, owner: Owner = Owner.WINDOWS_OWNED) -> Snapshot:
    """Deterministic fixture response (no host hardware).

    Usable budgets are returned only when ``owner`` is permitted
    (WINDOWS_OWNED). LINUX_OWNED / QUIESCED / ERROR yield reject frames
    with valid-power bits cleared.
    """
    if not is_permitted(owner):
        flags = pack_flags(
            valid_power=False,
            valid_temperatures=False,
            ac_online=False,
            fixture=True,
            owner=owner,
        )
        return Snapshot(sequence=sequence, flags=flags)

    flags = pack_flags(
        valid_power=True,
        valid_temperatures=True,
        ac_online=True,
        fixture=True,
        owner=owner,
    )
    return Snapshot(
        sequence=sequence,
        flags=flags,
        acbt=0x50,
        atpp=0x0168,
        amat=0x78,
        amit=0xFF88,
        dbac=0,
        dbdc=0,
        ctmp=52,
        gtmp=61,
    )
