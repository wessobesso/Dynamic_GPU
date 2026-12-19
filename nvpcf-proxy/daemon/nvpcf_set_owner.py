#!/usr/bin/env python3
"""ExecStartPre helper: set nvpcf ownership from live VFIO binds.

Fail-closed:
  - Both 0000:02:00.0 and 0000:02:00.1 on vfio-pci → write WINDOWS_OWNED, exit 0
  - Any other bind state → write QUIESCED, exit 1 (service must not start)

Never reads a pre-existing owner file to decide ownership.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from protocol.vfio_gate import (  # noqa: E402
    DEFAULT_AUDIO_BDF,
    DEFAULT_GPU_BDF,
    apply_vfio_owner_gate,
)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--owner-file",
        type=Path,
        default=Path("/run/dynamicgpu/owner"),
        help="Path rewritten with the gated ownership token",
    )
    parser.add_argument(
        "--sysfs-root",
        type=Path,
        default=Path("/sys"),
        help="Sysfs root (override for tests)",
    )
    parser.add_argument("--gpu-bdf", default=DEFAULT_GPU_BDF)
    parser.add_argument("--audio-bdf", default=DEFAULT_AUDIO_BDF)
    args = parser.parse_args()

    try:
        result = apply_vfio_owner_gate(
            owner_file=args.owner_file,
            sysfs_root=args.sysfs_root,
            gpu_bdf=args.gpu_bdf,
            audio_bdf=args.audio_bdf,
        )
    except OSError as exc:
        print(f"nvpcf-set-owner: write failed: {exc}", file=sys.stderr)
        return 2

    print(
        f"nvpcf-set-owner: owner={result.owner.name} reason={result.reason} "
        f"gpu={result.gpu.bdf}:{result.gpu.driver or 'unbound'} "
        f"audio={result.audio.bdf}:{result.audio.driver or 'unbound'}",
        flush=True,
    )
    return 0 if result.ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
