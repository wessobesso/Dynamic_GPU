#!/usr/bin/env python3
"""DynamicGPU nvpcf-proxy — Phase D fixture daemon.

Serves mailbox v1 snapshots over a QEMU unix chardev socket.
Does not touch EC, GPU MMIO, or host physical addresses.

Supports repeated QEMU connections: after a client disconnects the listen
socket remains up and the next accept() waits for the next connect.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import signal
import socket
import sys
import time
from typing import Callable

# Allow running from repo without installation.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from protocol.mailbox_v1 import (  # noqa: E402
    REQ,
    fixture_snapshot,
)
from protocol.ownership import (  # noqa: E402
    Owner,
    parse_owner_text,
    resolve_owner,
)
from protocol.socket_security import (  # noqa: E402
    DEFAULT_SOCKET_GROUP,
    DEFAULT_SOCKET_MODE,
    apply_runtime_dir_permissions,
    apply_socket_permissions,
)


def parse_owner(value: str) -> Owner:
    try:
        return parse_owner_text(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError(str(exc)) from exc


def serve(
    connection: socket.socket,
    owner_provider: Callable[[], Owner],
) -> None:
    """Serve one chardev client until disconnect.

    Framing: after REQ (0xA6), the next byte is SEQ (any value, including 0xA6)
    and elicits one 16-byte frame. Non-REQ bytes outside a request are ignored.

    Ownership is re-resolved for every snapshot so an owner-file flip takes
    effect without dropping the QEMU connection.
    """
    awaiting_seq = False
    while True:
        try:
            chunk = connection.recv(256)
        except ConnectionError as exc:
            print(f"{time.strftime('%H:%M:%S')} recv disconnect: {exc}", flush=True)
            return
        if not chunk:
            print(f"{time.strftime('%H:%M:%S')} client closed", flush=True)
            return
        for byte in chunk:
            if awaiting_seq:
                owner = owner_provider()
                frame = fixture_snapshot(byte, owner=owner).encode()
                try:
                    connection.sendall(frame)
                except (BrokenPipeError, ConnectionResetError, ConnectionError) as exc:
                    print(
                        f"{time.strftime('%H:%M:%S')} send failed seq={byte}: {exc}",
                        flush=True,
                    )
                    return
                print(
                    f"{time.strftime('%H:%M:%S')} snapshot seq={byte} "
                    f"owner={owner.name} bytes={frame.hex()}",
                    flush=True,
                )
                awaiting_seq = False
            elif byte == REQ:
                awaiting_seq = True
            else:
                print(
                    f"{time.strftime('%H:%M:%S')} ignore unexpected byte 0x{byte:02x}",
                    flush=True,
                )


def listen_loop(
    path: Path,
    owner_provider: Callable[[], Owner],
    *,
    socket_group: str = DEFAULT_SOCKET_GROUP,
    socket_mode: int = DEFAULT_SOCKET_MODE,
    apply_dac: bool = True,
) -> int:
    """Bind, advertise readiness, and accept clients until interrupted.

    Returns 0 on clean shutdown, 130 on KeyboardInterrupt / SIGTERM.
    """
    stopping = False

    def _request_stop(*_args: object) -> None:
        nonlocal stopping
        stopping = True

    signal.signal(signal.SIGTERM, _request_stop)

    if apply_dac:
        try:
            apply_runtime_dir_permissions(path.parent, group_name=socket_group)
        except (PermissionError, KeyError, OSError) as exc:
            # Directory may already exist with correct perms (systemd
            # RuntimeDirectory). Fall back to mkdir-only for local tests.
            print(
                f"{time.strftime('%H:%M:%S')} runtime-dir DAC skipped: {exc}",
                flush=True,
            )
            path.parent.mkdir(parents=True, exist_ok=True)
    else:
        path.parent.mkdir(parents=True, exist_ok=True)

    if path.exists():
        path.unlink()

    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(str(path))
    server.listen(1)
    server.settimeout(0.5)

    if apply_dac:
        try:
            apply_socket_permissions(
                path, mode=socket_mode, group_name=socket_group
            )
        except (PermissionError, KeyError, OSError) as exc:
            # Local unit tests often cannot chown to libvirt-qemu; still chmod.
            path.chmod(socket_mode)
            print(
                f"{time.strftime('%H:%M:%S')} socket chown skipped: {exc}; "
                f"mode={oct(socket_mode)}",
                flush=True,
            )
    else:
        path.chmod(socket_mode)

    ready = path.with_name(path.name + ".ready")
    ready.write_text("ready\n")
    print(
        f"listening on {path} mode={oct(socket_mode)} group={socket_group} "
        f"(multi-accept)",
        flush=True,
    )

    exit_code = 0
    try:
        while not stopping:
            try:
                connection, _ = server.accept()
            except socket.timeout:
                continue
            except KeyboardInterrupt:
                exit_code = 130
                break
            print(f"{time.strftime('%H:%M:%S')} client connected", flush=True)
            try:
                serve(connection, owner_provider)
            finally:
                connection.close()
                print(
                    f"{time.strftime('%H:%M:%S')} client session ended; "
                    "awaiting reconnect",
                    flush=True,
                )
        if stopping and exit_code == 0:
            exit_code = 130
    except KeyboardInterrupt:
        exit_code = 130
    finally:
        ready.unlink(missing_ok=True)
        path.unlink(missing_ok=True)
        server.close()
        print(f"{time.strftime('%H:%M:%S')} shutdown complete", flush=True)
    return exit_code


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "socket",
        type=Path,
        help="Unix socket path (QEMU chardev server or this process listens)",
    )
    parser.add_argument(
        "--listen",
        action="store_true",
        help="Listen on socket and accept repeated QEMU connections",
    )
    parser.add_argument(
        "--owner",
        type=parse_owner,
        default=Owner.WINDOWS_OWNED,
        help="Reported ownership state when --owner-file is unset "
        "(default WINDOWS_OWNED)",
    )
    parser.add_argument(
        "--owner-file",
        type=Path,
        default=None,
        help="Single-line ownership state file re-read on every snapshot",
    )
    parser.add_argument(
        "--socket-group",
        default=DEFAULT_SOCKET_GROUP,
        help=f"Group owning the listen socket (default {DEFAULT_SOCKET_GROUP})",
    )
    parser.add_argument(
        "--no-dac",
        action="store_true",
        help="Skip chown/RuntimeDirectory DAC (local tests only)",
    )
    parser.add_argument(
        "--fixture",
        action="store_true",
        default=True,
        help="Use simulated responses (only supported mode)",
    )
    args = parser.parse_args()
    if not args.fixture:
        print("live firmware mode is not enabled", file=sys.stderr)
        return 2

    def owner_provider() -> Owner:
        # When --owner-file is set, never fall back to --owner / WINDOWS_OWNED
        # on a missing or corrupt file (fail closed to ERROR reject frames).
        if args.owner_file is not None:
            try:
                return resolve_owner(owner_file=args.owner_file)
            except (OSError, ValueError) as exc:
                print(
                    f"{time.strftime('%H:%M:%S')} owner-file unreadable "
                    f"({exc}); serving ERROR",
                    flush=True,
                )
                return Owner.ERROR
        return resolve_owner(owner=args.owner)

    # Fail fast at startup if owner-file is required but absent/invalid.
    # Do not invent WINDOWS_OWNED from a missing file.
    if args.owner_file is not None:
        try:
            resolve_owner(owner_file=args.owner_file)
        except (OSError, ValueError) as exc:
            print(f"owner-file error: {exc}", file=sys.stderr)
            return 2

    path = args.socket
    if args.listen:
        return listen_loop(
            path,
            owner_provider,
            socket_group=args.socket_group,
            apply_dac=not args.no_dac,
        )

    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    client.connect(str(path))
    print(f"connected to {path}", flush=True)
    try:
        serve(client, owner_provider)
    finally:
        client.close()
        print(f"{time.strftime('%H:%M:%S')} shutdown complete", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
