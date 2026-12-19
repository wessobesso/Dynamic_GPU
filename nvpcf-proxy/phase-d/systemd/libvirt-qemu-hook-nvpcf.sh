#!/bin/bash
# Design-only libvirt qemu hook fragment — do NOT install without approval.
#
# Place under /etc/libvirt/hooks/qemu.d/ (or call from /etc/libvirt/hooks/qemu)
# so prepare/begin refuses domain start when the proxy is not ready.
#
# Args from libvirt: $1 domain, $2 operation, ...
set -euo pipefail

DOMAIN="${1:-}"
OP="${2:-}"
SOCK="${NVPCF_SOCK:-/run/dynamicgpu/nvpcf.sock}"
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
# When installed system-wide, point PYTHONPATH at the packaged tree instead.
export PYTHONPATH="${NVPCF_PROXY_ROOT:-$ROOT}:${PYTHONPATH:-}"

# Only gate the Windows GPU domain that uses the NVPCF chardev.
if [[ "$DOMAIN" != "dynamicgpu-win11" ]]; then
  exit 0
fi

case "$OP" in
  prepare|start)
    python3 - <<'PY' "$SOCK"
import sys
from pathlib import Path
from protocol.startup import assert_proxy_before_vm

assert_proxy_before_vm(Path(sys.argv[1]))
PY
    ;;
esac

exit 0
