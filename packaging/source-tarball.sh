#!/usr/bin/env bash
# Pack the source release: packaging/source-tarball.sh <output folder>
#
# The same files always give the same tarball, whatever the date, the commit or
# the owner. Packages that build DynamicGPU can therefore pin its checksum before
# it is published. Attach exactly this file to the GitHub release: GitHub's own
# tarballs contain the commit, so they have another checksum.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=$(mkdir -p "$1" && cd "$1" && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
tarball=$out/dynamicgpu-$version.tar.gz

cd "$root"
# What git knows or would add, so no build output and no local files.
git ls-files --cached --others --exclude-standard -z |
  while IFS= read -r -d '' file; do
    if [ -f "$file" ]; then printf '%s\0' "$file"; fi
  done | LC_ALL=C sort -zu |
  tar --null --no-recursion -T - --format=ustar --mtime='2026-01-01 00:00:00Z' \
    --owner=0 --group=0 --numeric-owner --mode='u=rwX,go=rX' \
    --transform="s,^,Dynamic_GPU-$version/,S" -cf - | gzip -9n >"$tarball"
(cd "$out" && sha256sum "${tarball##*/}")
