"""VFIO bind gate for nvpcf-proxy ownership bootstrap.

Ownership is decided only from live PCI driver links. An existing owner
file is never consulted — callers always rewrite it after a fresh check.
"""

from __future__ import annotations

import os
from dataclasses import dataclass
from pathlib import Path

from .ownership import Owner

DEFAULT_GPU_BDF = "0000:02:00.0"
DEFAULT_AUDIO_BDF = "0000:02:00.1"
REQUIRED_DRIVER = "vfio-pci"


@dataclass(frozen=True)
class DeviceBind:
    bdf: str
    driver: str | None

    @property
    def is_vfio(self) -> bool:
        return self.driver == REQUIRED_DRIVER


@dataclass(frozen=True)
class VfioGateResult:
    ok: bool
    owner: Owner
    reason: str
    gpu: DeviceBind
    audio: DeviceBind


def pci_driver_name(sysfs_root: Path, bdf: str) -> str | None:
    """Return the bound driver name for ``bdf``, or None if unbound/missing."""
    link = sysfs_root / "bus" / "pci" / "devices" / bdf / "driver"
    try:
        if link.is_symlink() or link.exists():
            return Path(os.readlink(link)).name
    except OSError:
        return None
    return None


def check_vfio_pair(
    *,
    sysfs_root: Path,
    gpu_bdf: str = DEFAULT_GPU_BDF,
    audio_bdf: str = DEFAULT_AUDIO_BDF,
) -> VfioGateResult:
    """Fail-closed VFIO exclusivity check for GPU + audio functions."""
    gpu = DeviceBind(gpu_bdf, pci_driver_name(sysfs_root, gpu_bdf))
    audio = DeviceBind(audio_bdf, pci_driver_name(sysfs_root, audio_bdf))

    if gpu.is_vfio and audio.is_vfio:
        return VfioGateResult(
            ok=True,
            owner=Owner.WINDOWS_OWNED,
            reason="both_vfio_pci",
            gpu=gpu,
            audio=audio,
        )

    if gpu.is_vfio ^ audio.is_vfio:
        reason = "partial_vfio"
    elif gpu.driver is None and audio.driver is None:
        reason = "both_unbound"
    else:
        reason = "non_vfio"

    return VfioGateResult(
        ok=False,
        owner=Owner.QUIESCED,
        reason=reason,
        gpu=gpu,
        audio=audio,
    )


def write_owner_file(path: Path, owner: Owner) -> None:
    """Atomically replace the owner file with a single ownership token."""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(owner.name + "\n", encoding="utf-8")
    tmp.replace(path)


def apply_vfio_owner_gate(
    *,
    owner_file: Path,
    sysfs_root: Path = Path("/sys"),
    gpu_bdf: str = DEFAULT_GPU_BDF,
    audio_bdf: str = DEFAULT_AUDIO_BDF,
) -> VfioGateResult:
    """Re-check VFIO binds, rewrite owner file, return gate result.

    Never reads ``owner_file`` to decide the outcome. Always overwrites it.
    """
    result = check_vfio_pair(
        sysfs_root=sysfs_root, gpu_bdf=gpu_bdf, audio_bdf=audio_bdf
    )
    write_owner_file(owner_file, result.owner)
    return result
