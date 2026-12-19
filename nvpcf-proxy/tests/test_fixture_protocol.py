#!/usr/bin/env python3
"""Phase C/D host-side mailbox tests (no QEMU, no guest, no hardware)."""

from __future__ import annotations

import os
import socket
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from protocol.guest_snap import (  # noqa: E402
    aml_checksum_ok,
    guest_snap_accept,
    guest_updt_power_accept,
)
from protocol.mailbox_v1 import (  # noqa: E402
    FLAG_AC_ONLINE,
    FLAG_FIXTURE,
    FLAG_VALID_POWER,
    FRAME_LEN,
    HEADER,
    REQ,
    Snapshot,
    fixture_snapshot,
    pack_flags,
)
from protocol.ownership import (  # noqa: E402
    PERMITTED_OWNERS,
    Owner,
    is_permitted,
    parse_owner_text,
    read_ownership_file,
)
from protocol.socket_security import (  # noqa: E402
    DEFAULT_SOCKET_GROUP,
    DEFAULT_SOCKET_MODE,
    libvirt_qemu_identity,
    plan_is_safe_for_libvirt_qemu,
    qemu_can_connect,
)
from protocol.startup import (  # noqa: E402
    assert_proxy_before_vm,
    check_proxy_ready,
    wait_proxy_ready,
)
from protocol.vfio_gate import (  # noqa: E402
    DEFAULT_AUDIO_BDF,
    DEFAULT_GPU_BDF,
)


def _start_daemon(
    sock_path: Path,
    owner: str = "WINDOWS_OWNED",
    *,
    owner_file: Path | None = None,
) -> subprocess.Popen[bytes]:
    cmd = [
        sys.executable,
        str(ROOT / "daemon" / "nvpcf_proxy.py"),
        str(sock_path),
        "--listen",
        "--no-dac",
        "--owner",
        owner,
    ]
    if owner_file is not None:
        cmd.extend(["--owner-file", str(owner_file)])
    # DEVNULL avoids pipe-buffer deadlock when the multi-accept daemon logs.
    return subprocess.Popen(
        cmd,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def _wait_ready(sock_path: Path, timeout: float = 2.5) -> None:
    result = wait_proxy_ready(sock_path, timeout_s=timeout)
    if not result.ok:
        raise TimeoutError(f"daemon ready failed: {result.reason}")


def _recv_exact(sock: socket.socket, nbytes: int = FRAME_LEN) -> bytes:
    """Read exactly ``nbytes`` or raise on disconnect / short read."""
    buf = b""
    while len(buf) < nbytes:
        chunk = sock.recv(nbytes - len(buf))
        if not chunk:
            raise ConnectionError(
                f"peer closed after {len(buf)}/{nbytes} bytes"
            )
        buf += chunk
    return buf


def _exchange(sock_path: Path, payload: bytes, recv_len: int = FRAME_LEN) -> bytes:
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    client.settimeout(2.0)
    client.connect(str(sock_path))
    try:
        client.sendall(payload)
        return _recv_exact(client, recv_len)
    finally:
        client.close()


def _assert_response_frame(
    frame: bytes,
    *,
    sequence: int,
    owner: Owner,
    usable: bool,
) -> Snapshot:
    """Validate header, sequence, AML checksum, ownership, and validity flags."""
    assert len(frame) == FRAME_LEN, f"length {len(frame)}"
    assert (sum(frame) % 256) == 0, "checksum"
    assert aml_checksum_ok(frame)
    assert frame[0] == HEADER, f"header 0x{frame[0]:02x}"
    assert frame[1] == (sequence & 0xFF), f"sequence 0x{frame[1]:02x}"
    snap = Snapshot.decode(frame)
    assert snap.sequence == (sequence & 0xFF)
    assert snap.owner == owner
    if usable:
        assert snap.usable_power
        assert snap.flags & FLAG_VALID_POWER
        assert snap.flags & FLAG_AC_ONLINE
        assert is_permitted(snap.owner)
    else:
        assert not snap.usable_power
        assert not (snap.flags & FLAG_VALID_POWER)
        assert not (snap.flags & FLAG_AC_ONLINE)
        assert not is_permitted(snap.owner)
    return snap


def _stop(proc: subprocess.Popen[bytes]) -> None:
    proc.terminate()
    try:
        proc.wait(timeout=2)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=2)


def test_encode_roundtrip() -> None:
    snap = fixture_snapshot(0x2A)
    frame = snap.encode()
    assert len(frame) == FRAME_LEN
    decoded = Snapshot.decode(frame)
    assert decoded.sequence == 0x2A
    assert decoded.usable_power
    assert decoded.owner == Owner.WINDOWS_OWNED
    assert decoded.acbt == 0x50
    assert decoded.atpp == 0x0168
    assert aml_checksum_ok(frame)


def test_quiesced_not_usable() -> None:
    snap = fixture_snapshot(1, owner=Owner.QUIESCED)
    assert not snap.usable_power
    assert snap.owner == Owner.QUIESCED
    result = guest_updt_power_accept(snap.encode(), 1)
    assert not result.ok
    assert result.reason == "owner_quiesced_or_error"


def test_linux_owned_fixture_rejected() -> None:
    """Phase D: LINUX_OWNED must not serve usable fixture budgets."""
    assert Owner.LINUX_OWNED not in PERMITTED_OWNERS
    assert not is_permitted(Owner.LINUX_OWNED)
    snap = fixture_snapshot(5, owner=Owner.LINUX_OWNED)
    assert snap.owner == Owner.LINUX_OWNED
    assert not snap.usable_power
    assert snap.acbt == 0
    assert snap.atpp == 0
    result = guest_updt_power_accept(snap.encode(), 5)
    assert not result.ok
    assert result.reason == "owner_not_windows"


def test_only_windows_owned_permitted() -> None:
    for owner in Owner:
        if owner == Owner.WINDOWS_OWNED:
            assert is_permitted(owner)
            assert fixture_snapshot(1, owner=owner).usable_power
        else:
            assert not is_permitted(owner)
            assert not fixture_snapshot(1, owner=owner).usable_power


def test_bad_checksum_rejected() -> None:
    frame = bytearray(fixture_snapshot(3).encode())
    frame[-1] ^= 0xFF
    try:
        Snapshot.decode(bytes(frame))
        raise AssertionError("expected checksum failure")
    except ValueError as exc:
        assert "checksum" in str(exc)
    assert not aml_checksum_ok(bytes(frame))
    assert guest_snap_accept(bytes(frame), 3).reason == "checksum"


def test_bad_header_rejected_by_aml_mirror() -> None:
    frame = bytearray(fixture_snapshot(4).encode())
    frame[0] = 0x00
    assert guest_snap_accept(bytes(frame), 4).reason == "header"


def test_sequence_mismatch_rejected() -> None:
    frame = fixture_snapshot(0x10).encode()
    assert guest_snap_accept(frame, 0x11).reason == "sequence"


def test_unknown_owner_bits_map_to_error() -> None:
    flags = pack_flags(
        valid_power=True,
        valid_temperatures=True,
        ac_online=True,
        fixture=True,
        owner=Owner.WINDOWS_OWNED,
    )
    flags = (flags & ~0x70) | (0x7 << 4)
    snap = Snapshot(
        sequence=1,
        flags=flags,
        acbt=1,
        atpp=1,
        amat=1,
        amit=1,
    )
    assert snap.owner == Owner.ERROR
    assert not snap.usable_power


def test_ownership_file_parse() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "owner"
        path.write_text("LINUX_OWNED\n")
        assert read_ownership_file(path) == Owner.LINUX_OWNED
        assert parse_owner_text("windows_owned") == Owner.WINDOWS_OWNED


def test_daemon_socket_fixture() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            frame = _exchange(sock_path, bytes((REQ, 0x11)))
            snap = _assert_response_frame(
                frame, sequence=0x11, owner=Owner.WINDOWS_OWNED, usable=True
            )
            assert snap.flags & FLAG_FIXTURE
            mirror = guest_updt_power_accept(frame, 0x11)
            assert mirror.ok, mirror.reason
        finally:
            _stop(proc)


def test_daemon_linux_owned_rejected_by_aml_mirror() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path, owner="LINUX_OWNED")
        try:
            _wait_ready(sock_path)
            frame = _exchange(sock_path, bytes((REQ, 0x33)))
            _assert_response_frame(
                frame, sequence=0x33, owner=Owner.LINUX_OWNED, usable=False
            )
            result = guest_updt_power_accept(frame, 0x33)
            assert not result.ok
            assert result.reason == "owner_not_windows"
        finally:
            _stop(proc)


def test_daemon_quiesced_rejected_by_aml_mirror() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path, owner="QUIESCED")
        try:
            _wait_ready(sock_path)
            frame = _exchange(sock_path, bytes((REQ, 0x22)))
            _assert_response_frame(
                frame, sequence=0x22, owner=Owner.QUIESCED, usable=False
            )
            result = guest_updt_power_accept(frame, 0x22)
            assert not result.ok
            assert result.reason == "owner_quiesced_or_error"
        finally:
            _stop(proc)


def test_daemon_owner_file_flip_rejects() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        owner_file = Path(tmp) / "owner"
        owner_file.write_text("WINDOWS_OWNED\n")
        proc = _start_daemon(sock_path, owner_file=owner_file)
        try:
            _wait_ready(sock_path)
            frame = _exchange(sock_path, bytes((REQ, 0x01)))
            _assert_response_frame(
                frame, sequence=0x01, owner=Owner.WINDOWS_OWNED, usable=True
            )
            owner_file.write_text("LINUX_OWNED\n")
            frame2 = _exchange(sock_path, bytes((REQ, 0x02)))
            _assert_response_frame(
                frame2, sequence=0x02, owner=Owner.LINUX_OWNED, usable=False
            )
        finally:
            _stop(proc)


def test_daemon_seq_may_equal_req_byte() -> None:
    """SEQ is unrestricted; 0xA6 is a valid sequence, not a re-REQ."""
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            frame = _exchange(sock_path, bytes((REQ, REQ)))
            _assert_response_frame(
                frame, sequence=REQ, owner=Owner.WINDOWS_OWNED, usable=True
            )
            assert guest_snap_accept(frame, REQ).ok
        finally:
            _stop(proc)


def test_daemon_repeated_connections() -> None:
    """After disconnect the daemon keeps listening for the next QEMU connect."""
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            for seq in (0x10, 0x20, 0x30):
                frame = _exchange(sock_path, bytes((REQ, seq)))
                _assert_response_frame(
                    frame, sequence=seq, owner=Owner.WINDOWS_OWNED, usable=True
                )
                assert proc.poll() is None, "daemon exited after client disconnect"
            assert sock_path.exists()
            assert check_proxy_ready(sock_path).ok
        finally:
            _stop(proc)


def test_daemon_disconnect_recovery_orphan_req() -> None:
    """Orphan REQ is cleared by disconnect; next client starts clean."""
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            client.settimeout(2.0)
            client.connect(str(sock_path))
            client.sendall(bytes((REQ,)))  # no SEQ
            client.close()
            deadline = time.monotonic() + 2.0
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    raise AssertionError("daemon exited after orphan disconnect")
                time.sleep(0.05)
                try:
                    frame = _exchange(sock_path, bytes((REQ, 0x44)))
                    _assert_response_frame(
                        frame,
                        sequence=0x44,
                        owner=Owner.WINDOWS_OWNED,
                        usable=True,
                    )
                    break
                except (ConnectionRefusedError, FileNotFoundError, OSError):
                    continue
            else:
                raise AssertionError("reconnect after orphan REQ failed")
        finally:
            _stop(proc)


def test_daemon_ignore_noise_then_request() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            frame = _exchange(sock_path, bytes((0x00, 0xFF, REQ, 0x07)))
            _assert_response_frame(
                frame, sequence=0x07, owner=Owner.WINDOWS_OWNED, usable=True
            )
        finally:
            _stop(proc)


def test_daemon_client_disconnect_during_idle() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            client.connect(str(sock_path))
            client.close()
            # Multi-accept: process must stay up and socket remain ready.
            time.sleep(0.2)
            assert proc.poll() is None
            assert check_proxy_ready(sock_path).ok
            frame = _exchange(sock_path, bytes((REQ, 0x55)))
            _assert_response_frame(
                frame, sequence=0x55, owner=Owner.WINDOWS_OWNED, usable=True
            )
        finally:
            _stop(proc)


def test_daemon_shutdown_removes_socket() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        ready = sock_path.with_name(sock_path.name + ".ready")
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            assert sock_path.exists()
            assert ready.exists()
            _stop(proc)
            deadline = time.monotonic() + 2.0
            while time.monotonic() < deadline:
                if not sock_path.exists() and not ready.exists():
                    break
                time.sleep(0.05)
            assert not sock_path.exists()
            assert not ready.exists()
        finally:
            if proc.poll() is None:
                _stop(proc)


def test_socket_permissions_plan_safe() -> None:
    ok, reason = plan_is_safe_for_libvirt_qemu()
    assert ok, reason
    bad, reason_bad = plan_is_safe_for_libvirt_qemu(socket_mode=0o666)
    assert not bad
    assert "world" in reason_bad or "660" in reason_bad or "mode" in reason_bad


def test_socket_permissions_qemu_can_connect_simulation() -> None:
    """0660 with group libvirt-qemu grants QEMU; 0660 desktop-user:desktop-user does not."""
    import grp

    qemu_uid, qemu_gids = libvirt_qemu_identity()
    qemu_gid = __import__("pwd").getpwnam("libvirt-qemu").pw_gid
    lq_gid = grp.getgrnam(DEFAULT_SOCKET_GROUP).gr_gid
    # Safe plan: owner root (0), group libvirt-qemu, mode 660.
    assert qemu_can_connect(
        socket_uid=0,
        socket_gid=lq_gid,
        socket_mode=DEFAULT_SOCKET_MODE,
        peer_uid=qemu_uid,
        peer_gid=qemu_gid,
        peer_gids=qemu_gids | {lq_gid},
    )
    # Unsafe: desktop-user:desktop-user 660 — QEMU is "other".
    desktop_uid = os.getuid()
    desktop_gid = os.getgid()
    assert not qemu_can_connect(
        socket_uid=desktop_uid,
        socket_gid=desktop_gid,
        socket_mode=DEFAULT_SOCKET_MODE,
        peer_uid=qemu_uid,
        peer_gid=qemu_gid,
        peer_gids=qemu_gids,
    )


def test_startup_refuses_when_proxy_missing() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        result = check_proxy_ready(sock_path)
        assert not result.ok
        assert result.reason == "ready_marker_missing"
        try:
            assert_proxy_before_vm(sock_path)
            raise AssertionError("expected RuntimeError")
        except RuntimeError as exc:
            assert "refuse VM start" in str(exc)


def test_startup_ready_when_daemon_listening() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        proc = _start_daemon(sock_path)
        try:
            _wait_ready(sock_path)
            result = check_proxy_ready(sock_path)
            assert result.ok, result.reason
            assert_proxy_before_vm(sock_path)  # must not raise
            mode = sock_path.lstat().st_mode
            assert stat.S_ISSOCK(mode)
        finally:
            _stop(proc)


def test_startup_timeout_failure() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "missing.sock"
        result = wait_proxy_ready(sock_path, timeout_s=0.2, poll_s=0.05)
        assert not result.ok
        assert result.reason.startswith("timeout:")


def test_aml_mirror_matches_python_checksum_definition() -> None:
    """AML sums all 16 bytes; Python stores (-sum(body)) & 0xFF as CHK."""
    for seq in (0, 1, 0x7F, 0xFF):
        frame = fixture_snapshot(seq).encode()
        assert frame[0] == HEADER
        assert frame[1] == seq
        assert aml_checksum_ok(frame)
        assert (-sum(frame[:-1]) & 0xFF) == frame[-1]


def test_stale_snapshot_not_implemented_in_fixture() -> None:
    """Document gap: fixture frames have no timestamp / 2s expiry."""
    snap = fixture_snapshot(9)
    assert not hasattr(snap, "sampled_at")
    assert snap.usable_power


def test_uart_field_offsets_documented() -> None:
    """Static check: AML Field order must match 16550 at 0x5E0."""
    dsl = (ROOT / "aml" / "SSDT_NPCF_MAILBOX.dsl").read_text()
    assert "OperationRegion (NPCU, SystemIO, 0x5E0, 0x08)" in dsl
    idx = dsl.index("Field (NPCU")
    block = dsl[idx : idx + 200]
    order = ["UDAT", "UIER", "UFCR", "ULCR", "UMCR", "ULSR"]
    positions = [block.index(name) for name in order]
    assert positions == sorted(positions)
    assert "USND (0xA6)" in dsl
    assert "1500000" in dsl
    assert "50000" in dsl
    # Phase D ownership: reject any owner != WINDOWS_OWNED (0).
    assert "only WINDOWS_OWNED (0) permitted" in dsl
    assert "If ((Local1 != Zero))" in dsl


def test_systemd_unit_documents_runtime_directory() -> None:
    unit = (ROOT / "phase-d" / "systemd" / "nvpcf-proxy.service").read_text()
    assert "RuntimeDirectory=dynamicgpu" in unit
    assert "RuntimeDirectoryMode=0750" in unit
    assert "Group=libvirt-qemu" in unit
    assert "--listen" in unit
    assert "nvpcf_set_owner.py" in unit
    assert "printf WINDOWS_OWNED" not in unit
    ordering = (ROOT / "phase-d" / "ORDERING.md").read_text()
    assert "server=off" in ordering
    assert "fail-closed" in ordering.lower() or "Fail-closed" in ordering


def _fake_sysfs(root: Path, *, gpu_driver: str | None, audio_driver: str | None) -> Path:
    """Build a minimal PCI sysfs tree with optional driver symlinks."""
    drivers = root / "bus" / "pci" / "drivers"
    for name in ("vfio-pci", "nvidia", "snd_hda_intel"):
        (drivers / name).mkdir(parents=True, exist_ok=True)
    for bdf, driver in (
        (DEFAULT_GPU_BDF, gpu_driver),
        (DEFAULT_AUDIO_BDF, audio_driver),
    ):
        dev = root / "bus" / "pci" / "devices" / bdf
        dev.mkdir(parents=True, exist_ok=True)
        link = dev / "driver"
        if link.exists() or link.is_symlink():
            link.unlink()
        if driver is not None:
            link.symlink_to(f"../../../../bus/pci/drivers/{driver}")
    return root


def _run_set_owner(sysfs: Path, owner_file: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [
            sys.executable,
            str(ROOT / "daemon" / "nvpcf_set_owner.py"),
            "--owner-file",
            str(owner_file),
            "--sysfs-root",
            str(sysfs),
        ],
        text=True,
        capture_output=True,
        check=False,
    )


def test_set_owner_both_vfio_writes_windows_owned() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        sysfs = _fake_sysfs(base / "sys", gpu_driver="vfio-pci", audio_driver="vfio-pci")
        owner_file = base / "owner"
        # Stale file must be ignored / overwritten, never trusted.
        owner_file.write_text("LINUX_OWNED\n")
        proc = _run_set_owner(sysfs, owner_file)
        assert proc.returncode == 0, proc.stderr
        assert owner_file.read_text().strip() == "WINDOWS_OWNED"
        assert "both_vfio_pci" in proc.stdout


def test_set_owner_partial_vfio_quiesced_fail_closed() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        sysfs = _fake_sysfs(base / "sys", gpu_driver="vfio-pci", audio_driver="snd_hda_intel")
        owner_file = base / "owner"
        owner_file.write_text("WINDOWS_OWNED\n")  # stale claim must not win
        proc = _run_set_owner(sysfs, owner_file)
        assert proc.returncode == 1, proc.stdout
        assert owner_file.read_text().strip() == "QUIESCED"
        assert "partial_vfio" in proc.stdout


def test_set_owner_non_vfio_quiesced_fail_closed() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        sysfs = _fake_sysfs(base / "sys", gpu_driver="nvidia", audio_driver="snd_hda_intel")
        owner_file = base / "owner"
        proc = _run_set_owner(sysfs, owner_file)
        assert proc.returncode == 1, proc.stdout
        assert owner_file.read_text().strip() == "QUIESCED"
        assert "non_vfio" in proc.stdout


def test_set_owner_unbound_quiesced_fail_closed() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        sysfs = _fake_sysfs(base / "sys", gpu_driver=None, audio_driver=None)
        owner_file = base / "run" / "owner"
        proc = _run_set_owner(sysfs, owner_file)
        assert proc.returncode == 1, proc.stdout
        assert owner_file.read_text().strip() == "QUIESCED"
        assert "both_unbound" in proc.stdout


def test_daemon_missing_owner_file_fails_closed() -> None:
    """--owner-file without a file must not invent WINDOWS_OWNED."""
    with tempfile.TemporaryDirectory() as tmp:
        sock_path = Path(tmp) / "nvpcf.sock"
        missing = Path(tmp) / "missing-owner"
        proc = subprocess.Popen(
            [
                sys.executable,
                str(ROOT / "daemon" / "nvpcf_proxy.py"),
                str(sock_path),
                "--listen",
                "--no-dac",
                "--owner-file",
                str(missing),
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            rc = proc.wait(timeout=2)
            assert rc == 2
            err = proc.stderr.read() if proc.stderr else ""
            assert "owner-file error" in err
            assert not sock_path.exists()
        finally:
            if proc.poll() is None:
                _stop(proc)


def main() -> int:
    tests = [
        test_encode_roundtrip,
        test_quiesced_not_usable,
        test_linux_owned_fixture_rejected,
        test_only_windows_owned_permitted,
        test_bad_checksum_rejected,
        test_bad_header_rejected_by_aml_mirror,
        test_sequence_mismatch_rejected,
        test_unknown_owner_bits_map_to_error,
        test_ownership_file_parse,
        test_daemon_socket_fixture,
        test_daemon_linux_owned_rejected_by_aml_mirror,
        test_daemon_quiesced_rejected_by_aml_mirror,
        test_daemon_owner_file_flip_rejects,
        test_daemon_seq_may_equal_req_byte,
        test_daemon_repeated_connections,
        test_daemon_disconnect_recovery_orphan_req,
        test_daemon_ignore_noise_then_request,
        test_daemon_client_disconnect_during_idle,
        test_daemon_shutdown_removes_socket,
        test_socket_permissions_plan_safe,
        test_socket_permissions_qemu_can_connect_simulation,
        test_startup_refuses_when_proxy_missing,
        test_startup_ready_when_daemon_listening,
        test_startup_timeout_failure,
        test_aml_mirror_matches_python_checksum_definition,
        test_stale_snapshot_not_implemented_in_fixture,
        test_uart_field_offsets_documented,
        test_systemd_unit_documents_runtime_directory,
        test_set_owner_both_vfio_writes_windows_owned,
        test_set_owner_partial_vfio_quiesced_fail_closed,
        test_set_owner_non_vfio_quiesced_fail_closed,
        test_set_owner_unbound_quiesced_fail_closed,
        test_daemon_missing_owner_file_fails_closed,
    ]
    failed = 0
    for test in tests:
        try:
            test()
            print(f"PASS {test.__name__}")
        except Exception as exc:  # noqa: BLE001 — test runner
            failed += 1
            print(f"FAIL {test.__name__}: {exc}")
    if failed:
        print(f"{failed} test(s) failed")
        return 1
    print(f"{len(tests)} test(s) passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
