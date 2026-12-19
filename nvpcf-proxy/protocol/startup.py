"""Proxy-before-VM startup ordering helpers.

QEMU is configured as a unix chardev *client* (`server=off`). If the proxy
is not listening when the domain starts, QEMU fails the chardev connect and
the VM start aborts. These helpers encode the fail-closed readiness gate
used by systemd units / libvirt hooks (design only until apply).

Important: readiness must **not** `connect()` to the listen socket. A probe
connect would be accepted by the daemon and steal the single backlog slot
from QEMU. The `.ready` marker is written only after bind+listen(+DAC).
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import stat
import time


@dataclass(frozen=True)
class ReadinessResult:
    ok: bool
    reason: str
    socket_path: Path
    ready_path: Path


def ready_marker(socket_path: Path) -> Path:
    return socket_path.with_name(socket_path.name + ".ready")


def check_proxy_ready(socket_path: Path) -> ReadinessResult:
    """Fail-closed readiness probe without consuming accept().

    Requires the listen socket inode and the `.ready` marker written after
    bind+listen. Does not connect.
    """
    ready = ready_marker(socket_path)
    if not ready.exists():
        return ReadinessResult(False, "ready_marker_missing", socket_path, ready)
    if not socket_path.exists():
        return ReadinessResult(False, "socket_missing", socket_path, ready)
    try:
        mode = socket_path.lstat().st_mode
    except OSError as exc:
        return ReadinessResult(
            False, f"socket_stat_failed:{exc.errno}", socket_path, ready
        )
    if not stat.S_ISSOCK(mode):
        return ReadinessResult(False, "not_a_socket", socket_path, ready)
    return ReadinessResult(True, "ok", socket_path, ready)


def wait_proxy_ready(
    socket_path: Path,
    *,
    timeout_s: float = 10.0,
    poll_s: float = 0.05,
) -> ReadinessResult:
    """Poll until ready or timeout. On timeout return the last failure reason."""
    deadline = time.monotonic() + timeout_s
    last = check_proxy_ready(socket_path)
    while not last.ok and time.monotonic() < deadline:
        time.sleep(poll_s)
        last = check_proxy_ready(socket_path)
    if last.ok:
        return last
    return ReadinessResult(
        False,
        f"timeout:{last.reason}",
        socket_path,
        ready_marker(socket_path),
    )


def assert_proxy_before_vm(socket_path: Path) -> None:
    """Raise RuntimeError if VM start must be refused (proxy not ready)."""
    result = check_proxy_ready(socket_path)
    if not result.ok:
        raise RuntimeError(
            f"refuse VM start: nvpcf-proxy not ready ({result.reason}) "
            f"at {socket_path}"
        )
