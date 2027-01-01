#!/usr/bin/env bash
# Assemble both packages from the release archives for this Linux target.
set -euo pipefail
if [[ $# != 3 ]]; then
    echo 'Usage: bash packaging/linux/build.sh VERSION TARGET ARCHIVE_DIR' >&2
    exit 2
fi
version=$1 target=$2
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+([.-][0-9A-Za-z]+)*)?$ ]]; then
    printf 'Invalid release version %s\n' "$version" >&2
    exit 2
fi
case $target in
    x86_64-unknown-linux-gnu) arch=amd64 native=x86_64 machine='Advanced Micro Devices X86-64' ;;
    aarch64-unknown-linux-gnu) arch=arm64 native=aarch64 machine=AArch64 ;;
    *) printf 'Unsupported Linux target %s\n' "$target" >&2; exit 2 ;;
esac

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
archives=$(realpath -- "$3")
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
glibc_floor=2.39
nfpm=goreleaser/nfpm:v2.49.2@sha256:e99e1949b642d2062086ad5d26e83259ff063ee5e05d7dfec2d031af6d3e9c61

for component in purr-top purr-top-widget; do
    stage="$scratch/$component"
    mkdir -p "$stage"
    tar -xzf "$archives/$component-$version-$target.tar.gz" --strip-components=1 \
        --no-same-owner --no-same-permissions -C "$stage"
    binary="$stage/$component"
    test -x "$binary"
    actual=$(LC_ALL=C readelf -hW "$binary" | sed -n 's/^ *Machine: *//p')
    if [[ $actual != "$machine" ]]; then
        printf '%s has machine %s, expected %s\n' "$component" "$actual" "$machine" >&2
        exit 1
    fi
    glibc=$(LC_ALL=C readelf -VW "$binary" |
        sed -nE 's/.* Name: GLIBC_([0-9]+(\.[0-9]+)+) .*/\1/p' | sort -V | tail -n 1)
    if [[ -z $glibc || $(printf '%s\n' "$glibc" "$glibc_floor" | sort -V | tail -n 1) != "$glibc_floor" ]]; then
        printf '%s requires glibc %s, expected at most %s\n' "$component" "${glibc:-unknown}" "$glibc_floor" >&2
        exit 1
    fi
done
install -m 644 "$here/purr-top.desktop" "$here/../../gnome/cat.svg" "$scratch/purr-top/"

assets=()
for component in purr-top purr-top-widget; do
    for format in deb rpm archlinux; do
        case $format in
            deb) asset="${component}_${version}_$arch.deb" ;;
            rpm) asset="$component-$version-1.$native.rpm" ;;
            archlinux) asset="$component-$version-1-$native.pkg.tar.zst" ;;
        esac
        docker run --rm --network none --user "$(id -u):$(id -g)" \
            -v "$scratch:/work" -v "$here:/recipes:ro" -w /work \
            -e "PURR_TOP_PACKAGE_ARCH=$arch" -e "PURR_TOP_PACKAGE_VERSION=$version" \
            -e "PURR_TOP_PACKAGE_GLIBC=$glibc_floor" \
            "$nfpm" package --packager "$format" --config "/recipes/$component.yaml" \
            --target "/work/$asset"
        test -s "$scratch/$asset"
        assets+=("$scratch/$asset")
    done
done
mv -- "${assets[@]}" "$archives/"
