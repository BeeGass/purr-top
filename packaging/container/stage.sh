#!/usr/bin/env bash
# Build a minimal Docker context directly from the Linux widget archives.
set -euo pipefail
if [[ $# -lt 4 ]]; then
    echo 'Usage: bash packaging/container/stage.sh VERSION ARCHIVES CONTEXT ARCH...' >&2
    exit 2
fi
version=$1 archives=$2 context=$3
shift 3
for arch in "$@"; do
    case $arch in
        amd64) cpu=x86_64 ;;
        arm64) cpu=aarch64 ;;
        *) echo "Unknown image architecture $arch" >&2; exit 2 ;;
    esac
    name="purr-top-widget-$version-$cpu-unknown-linux-gnu"
    mkdir -p "$context/$arch"
    tar -xOf "$archives/$name.tar.gz" "$name/purr-top-widget" > "$context/$arch/purr-top-widget"
    test -s "$context/$arch/purr-top-widget"
    tar -xOf "$archives/$name.tar.gz" "$name/LICENSE" | cmp LICENSE -
done
cp LICENSE "$context/"
