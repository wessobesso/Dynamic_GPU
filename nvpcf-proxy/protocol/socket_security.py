"""Unix socket DAC helpers for nvpcf-proxy ↔ libvirt-qemu.

Target model (systemd RuntimeDirectory):
  Directory: /run/dynamicgpu          mode 0750  root:libvirt-qemu
  Socket:    /run/dynamicgpu/nvpcf.sock  mode 0660  <proxy_user>:libvirt-qemu

Only the proxy process owner and group members of libvirt-qemu may connect.
"""

from __future__ import annotations

from dataclasses import dataclass
import grp
import os
from pathlib import Path
import pwd
import stat


DEFAULT_SOCKET_GROUP = "libvirt-qemu"
DEFAULT_SOCKET_MODE = 0o660
DEFAULT_RUNTIME_DIR_MODE = 0o750


@dataclass(frozen=True)
class SocketAccessPlan:
    path: Path
    mode: int = DEFAULT_SOCKET_MODE
    group_name: str = DEFAULT_SOCKET_GROUP

    @property
    def group_gid(self) -> int:
        return grp.getgrnam(self.group_name).gr_gid


def qemu_can_connect(
    *,
    socket_uid: int,
    socket_gid: int,
    socket_mode: int,
    peer_uid: int,
    peer_gid: int,
    peer_gids: set[int] | None = None,
) -> bool:
    """Return True if peer may connect under classic Unix DAC for a socket."""
    mode = stat.S_IMODE(socket_mode)
    groups = set(peer_gids or ())
    groups.add(peer_gid)
    if peer_uid == socket_uid:
        return bool(mode & stat.S_IRUSR) and bool(mode & stat.S_IWUSR)
    if socket_gid in groups:
        return bool(mode & stat.S_IRGRP) and bool(mode & stat.S_IWGRP)
    return bool(mode & stat.S_IROTH) and bool(mode & stat.S_IWOTH)


def plan_is_safe_for_libvirt_qemu(
    *,
    socket_mode: int = DEFAULT_SOCKET_MODE,
    socket_group: str = DEFAULT_SOCKET_GROUP,
    world_writable: bool | None = None,
) -> tuple[bool, str]:
    """Static check used by tests: 0660 + libvirt-qemu group, not world-accessible."""
    mode = stat.S_IMODE(socket_mode)
    if world_writable is None:
        world_writable = bool(mode & (stat.S_IROTH | stat.S_IWOTH))
    if world_writable:
        return False, "socket must not be world-accessible"
    if mode != DEFAULT_SOCKET_MODE:
        return False, f"expected mode {DEFAULT_SOCKET_MODE:o}, got {mode:o}"
    if socket_group != DEFAULT_SOCKET_GROUP:
        return False, f"expected group {DEFAULT_SOCKET_GROUP!r}, got {socket_group!r}"
    try:
        grp.getgrnam(socket_group)
    except KeyError:
        return False, f"group {socket_group!r} not present on this host"
    return True, "ok"


def apply_socket_permissions(
    path: Path,
    *,
    mode: int = DEFAULT_SOCKET_MODE,
    group_name: str = DEFAULT_SOCKET_GROUP,
    uid: int | None = None,
) -> None:
    """chmod + chown socket for proxy_user:libvirt-qemu.

    chown requires privileges when changing group to libvirt-qemu from a
    non-member user. Systemd units should run the proxy as a user that can
    own the RuntimeDirectory and set the group (e.g. root or a dedicated
    user with the libvirt-qemu group).
    """
    path.chmod(mode)
    gid = grp.getgrnam(group_name).gr_gid
    owner = os.getuid() if uid is None else uid
    os.chown(path, owner, gid)


def apply_runtime_dir_permissions(
    path: Path,
    *,
    mode: int = DEFAULT_RUNTIME_DIR_MODE,
    group_name: str = DEFAULT_SOCKET_GROUP,
) -> None:
    path.mkdir(parents=True, exist_ok=True)
    path.chmod(mode)
    gid = grp.getgrnam(group_name).gr_gid
    os.chown(path, os.getuid(), gid)


def libvirt_qemu_identity() -> tuple[int, set[int]]:
    """Return (uid, primary+known supplementary gids) for libvirt-qemu."""
    pw = pwd.getpwnam("libvirt-qemu")
    gids = {pw.pw_gid}
    # Observed on this host: libvirt-qemu ∈ kvm (990). Include that gid when
    # the group exists so DAC simulations match the live QEMU process.
    for name in ("kvm",):
        try:
            gids.add(grp.getgrnam(name).gr_gid)
        except KeyError:
            continue
    return pw.pw_uid, gids
