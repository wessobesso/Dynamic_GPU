"""GPU ownership gate for nvpcf-proxy.

Only an explicitly permitted ownership state may yield usable mailbox
payloads. DynamicGPU VFIO / Windows-VM mode maps to WINDOWS_OWNED.
LINUX_OWNED, QUIESCED, and ERROR are never serviceable.
"""

from __future__ import annotations

from enum import IntEnum
from pathlib import Path


class Owner(IntEnum):
    WINDOWS_OWNED = 0
    LINUX_OWNED = 1
    QUIESCED = 2
    ERROR = 3


# Sole state in which the proxy may return VALID_POWER / AC_ONLINE data.
PERMITTED_OWNERS: frozenset[Owner] = frozenset({Owner.WINDOWS_OWNED})


def is_permitted(owner: Owner) -> bool:
    return owner in PERMITTED_OWNERS


def parse_owner_text(text: str) -> Owner:
    value = text.strip().upper()
    if not value:
        raise ValueError("empty ownership value")
    try:
        return Owner[value]
    except KeyError as exc:
        raise ValueError(
            f"unknown owner {value!r}; expected {[o.name for o in Owner]}"
        ) from exc


def read_ownership_file(path: Path) -> Owner:
    """Read a single-line ownership token from a state file.

    Expected contents: one of WINDOWS_OWNED, LINUX_OWNED, QUIESCED, ERROR.
    """
    return parse_owner_text(path.read_text(encoding="utf-8"))


def resolve_owner(*, owner: Owner | None = None, owner_file: Path | None = None) -> Owner:
    """Resolve current ownership from CLI default and optional state file.

    When ``owner_file`` is set, its contents are authoritative and are always
    re-read. Missing or unreadable files raise — callers must not substitute
    WINDOWS_OWNED. Sticky CLI ``owner`` is only used when ``owner_file`` is
    omitted.
    """
    if owner_file is not None:
        return read_ownership_file(owner_file)
    if owner is None:
        raise ValueError("owner or owner_file required")
    return owner
