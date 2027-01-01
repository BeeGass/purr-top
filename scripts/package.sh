#!/usr/bin/env bash
# Create the independent downloads, then exercise files extracted from each one.
set -euo pipefail
if [[ $# != 4 ]]; then
    echo 'Usage: bash scripts/package.sh VERSION TARGET BIN_DIR ARCHIVE_DIR' >&2
    exit 2
fi
version=$1 target=$2 binaries=$3 output=$4
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$output" "$scratch/unpacked"
extension=
python=python3
if [[ $target == *-windows-msvc ]]; then
    extension=.exe
    python=python
fi

for package in purr-top purr-top-widget; do
    name="$package-$version-$target"
    stage="$scratch/$name"
    mkdir "$stage"
    cp LICENSE "$binaries/$package$extension" "$stage/"
    if [[ $package == purr-top ]]; then
        mkdir "$stage/licenses"
        cp assets/fonts/{OFL.txt,FALLBACK-NOTICES.txt,Apache-2.0.txt} "$stage/licenses/"
    elif [[ $target == *-linux-* ]]; then
        cp -R gnome examples "$stage/"
        cp gnome/cat.svg "$stage/examples/waybar/cat.svg"
    fi

    archive="$output/$name.tar.gz"
    COPYFILE_DISABLE=1 tar -czf "$archive" -C "$scratch" "$name"
    if [[ $extension == .exe ]]; then
        "$python" -m zipfile -c "$output/$name.zip" "$stage"
    fi
    tar -xzf "$archive" -C "$scratch/unpacked"
    unpacked="$scratch/unpacked/$name"
    binary="$unpacked/$package$extension"
    cmp "$binaries/$package$extension" "$binary"
    if [[ $target == *-apple-darwin ]]; then
        arch=x86_64
        if [[ $target == aarch64-* ]]; then arch=arm64; fi
        lipo "$binary" -verify_arch "$arch"
        if [[ $(uname -m) != "$arch" ]]; then
            printf '%s cross-built for %s. Verified architecture and bytes only.\n' "$package" "$arch"
            continue
        fi
    fi
    test "$("$binary" --version)" = "$package $version"
    if [[ $package == purr-top ]]; then
        "$binary" --help | grep -F 'purr-top [--backend'
    else
        "$binary" --backend mock --format json --once | "$python" -c '
import json, sys
frame = json.load(sys.stdin)
if frame["backend"] != "Mock cluster" or frame["offline"] or not frame["summary"]["jobs"]:
    raise SystemExit("Expected a nonempty mock queue from the packaged widget")
'
        if [[ $target == *-linux-* ]]; then
            export XDG_DATA_HOME="$scratch/data"
            bash "$unpacked/gnome/install.sh" "$binary"
            host="$XDG_DATA_HOME/gnome-shell/extensions/purr-top@beegass.github.io"
            test "$host/purr-top-widget" -ef "$binary"
            test ! -L "$host/purr-top"
            for asset in extension.js preview.js stylesheet.css metadata.json cat.svg; do
                cmp "$host/$asset" "gnome/$asset"
            done
        fi
    fi
done
